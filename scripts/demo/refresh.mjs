// Checks that a refresh keeps the page drawn: it changes the demo's data while a page is open, samples
// the page every animation frame, and fails on a frame that lost a section, the Say field's element,
// focus, value or caret, or that drew "Loading task". It also counts what each page reads once the
// revision moves, and checks the hidden tab, Back, a superseded refresh and a draw that throws.
// Usage: node scripts/demo/refresh.mjs DIR [CHROMIUM]
// DIR is the folder scripts/demo/serve.sh serves. CHROMIUM defaults to $CHROMIUM, then `chromium`.
// With $WEB set to crates/priory-core/web, the page loads its bundle, the review page's bundle, app.css,
// boot.js, the tokens and Cobalt's fonts in place of the server's, so a web change needs no Rust build to check.
// It drives Chromium over the DevTools protocol with Node's own WebSocket, so it needs no package, only the `sqlite3` command.
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { READ } from "./cells.mjs";

const [dir, chromium = process.env.CHROMIUM || "chromium"] = process.argv.slice(2);
if (!dir) throw new Error("usage: refresh.mjs DIR [CHROMIUM]");
// $BASE replaces it, as for a demo that serve.sh started with another PORT.
const BASE = process.env.BASE ?? "http://127.0.0.1:7391";
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const profile = mkdtempSync(join(tmpdir(), "priory-refresh-"));
const browser = spawn(chromium, ["--headless=new", "--no-sandbox", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
// A check that throws would leave the browser polling the server, which holds only four waits.
process.on("exit", () => browser.kill());
const address = await new Promise((resolve, reject) => {
  let seen = "";
  browser.stderr.on("data", (chunk) => {
    seen += chunk;
    const found = seen.match(/DevTools listening on (ws:\/\/\S+)/);
    if (found) resolve(found[1]);
  });
  browser.on("exit", () => reject(new Error(`chromium exited: ${seen}`)));
});

const socket = new WebSocket(address);
await new Promise((resolve) => socket.addEventListener("open", resolve, { once: true }));
let next = 0;
const waiting = new Map();
const web = process.env.WEB;
const served = {
  "/app.js": ["dist/app.js", "text/javascript"], "/app.css": ["app.css", "text/css"], "/boot.js": ["boot.js", "text/javascript"],
  "/tokens/structure.css": ["../../../design/tokens/structure.css", "text/css"], "/tokens/themes.css": ["../../../design/tokens/themes.css", "text/css"],
  "/fonts/geist-400-700.woff2": ["../../../design/fonts/geist-400-700.woff2", "font/woff2"], "/fonts/geist-mono-400-600.woff2": ["../../../design/fonts/geist-mono-400-600.woff2", "font/woff2"],
};
// Every page of the app is index.html, which names the dialogs the bundle draws in.
const PAGE = ["index.html", "text/html"];
const DIFF = /^\/diff\.[0-9a-f]+\//;
socket.addEventListener("message", ({ data }) => {
  const message = JSON.parse(data);
  if (message.method === "Fetch.requestPaused") {
    // no-store, as the daemon sends: without it Chrome keeps each page it leaves, and its 25 s event poll
    // with it, until six such polls take every connection to the demo and the next page waits.
    const path = new URL(message.params.request.url).pathname;
    // The review page's bundle sits under a folder named by its hash, as app.js names it.
    const [file, type] = message.params.resourceType === "Document" ? PAGE : DIFF.test(path) ? [`dist/diff/${path.replace(DIFF, "")}`, "text/javascript"] : served[path];
    page("Fetch.fulfillRequest", { requestId: message.params.requestId, responseCode: 200, responseHeaders: [{ name: "Content-Type", value: type }, { name: "Cache-Control", value: "no-store" }], body: readFileSync(join(web, file)).toString("base64") });
  }
  if (waiting.has(message.id)) {
    const { resolve, reject } = waiting.get(message.id);
    waiting.delete(message.id);
    message.error ? reject(new Error(message.error.message)) : resolve(message.result);
  }
});
const send = (method, params = {}, sessionId) => new Promise((resolve, reject) => {
  const id = ++next;
  waiting.set(id, { resolve, reject });
  socket.send(JSON.stringify({ id, method, params, sessionId }));
});

const { targetId } = await send("Target.createTarget", { url: "about:blank" });
const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
const page = (method, params) => send(method, params, sessionId);
const evaluate = async (expression) => {
  const { result, exceptionDetails } = await page("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description || exceptionDetails.text);
  return result.value;
};
const until = async (expression, what) => {
  for (let i = 0; i < 100; i++) {
    // An element React drew holds its whole tree, which DevTools cannot send.
    if (await evaluate(`Boolean(${expression})`)) return;
    await sleep(100);
  }
  throw new Error(`timed out waiting for ${what}`);
};
await page("Page.enable");
if (web) {
  await page("Network.enable");
  await page("Network.setBypassServiceWorker", { bypass: true });
  await page("Fetch.enable", { patterns: [...Object.keys(served).map((path) => ({ urlPattern: `*${path}*` })), { urlPattern: `${BASE}/diff.*` }, { urlPattern: `${BASE}/*`, resourceType: "Document" }] });
}
await page("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
// `reads` holds the paths the page read, and `hidden` is what the page says of its tab.
await page("Page.addScriptToEvaluateOnNewDocument", { source: `
  localStorage.setItem("priory.token", "demo-token");
  globalThis.reads = []; globalThis.hidden = false; globalThis.landed = 0;
  // What a check does to the requests: a view's layout, paths that fail, that answer late, at another revision or with a body
  // of its own (\`answers\`, keyed by the path without its query), and the answer of a POST.
  globalThis.hook = { fails: [], slow: {}, revision: {}, answers: {}, ...JSON.parse(sessionStorage.getItem("hook") || "{}") };
  if (hook.cold) for (const key of Object.keys(localStorage)) if (key.startsWith("priory.snapshot")) localStorage.removeItem(key);
  globalThis.posts = []; globalThis.marked = []; globalThis.polls = 0; globalThis.errors = []; globalThis.kept = 0; globalThis.clocks = new Set();
  addEventListener("error", (event) => errors.push(event.message));
  const { setInterval: every, clearInterval: stop } = globalThis;
  globalThis.setInterval = (run, ms, ...rest) => { const id = every(run, ms, ...rest); if (ms === 5000) clocks.add(id); return id; };
  globalThis.clearInterval = (id) => { clocks.delete(id); stop(id); };
  const setItem = Storage.prototype.setItem;
  Storage.prototype.setItem = function (key, value) { if (key.startsWith("priory.snapshot")) kept++; return setItem.call(this, key, value); };
  const read = fetch;
  globalThis.fetch = async (path, options) => {
    if (path === "/api/views" && hook.layout) {
      const views = await (await read(path, options)).json();
      views.views.default.layout = hook.layout;
      return new Response(JSON.stringify(views));
    }
    // \`hang\` never answers a POST to its path, as a page closed while it posts.
    if (options?.method === "POST" && hook.hang === path) {
      posts.push([path, JSON.parse(options.body)]);
      return new Promise(() => {});
    }
    // The demo runs no daemon, so a report's read is taken here, and a check writes it to the state.
    if (options?.method === "POST" && path === "/api/reports/read") {
      marked.push(JSON.parse(options.body).report);
      return new Response(JSON.stringify({ ok: "read" }));
    }
    // \`reply\` refuses a POST and \`accept\` takes it, as a daemon would, each after \`postMs\`.
    if (options?.method === "POST" && (hook.reply || hook.accept) && path !== "/api/seen") {
      posts.push([path, JSON.parse(options.body)]);
      await new Promise((done) => setTimeout(done, hook.postMs ?? 0));
      return hook.accept ? new Response(JSON.stringify({ ok: "Moved." })) : new Response(JSON.stringify(hook.reply), { status: 409 });
    }
    const counted = String(path).startsWith("/api/") && !String(path).startsWith("/api/events") && options?.method !== "POST";
    if (counted) reads.push(path);
    if (String(path).startsWith("/api/events")) polls++;
    if (hook.slow[path]) await new Promise((done) => setTimeout(done, hook.slow[path]));
    if (hook.fails.includes(path)) return new Response("{}", { status: 500 });
    const answer = hook.answers[String(path).split("?")[0]];
    if (answer) return new Response(JSON.stringify(answer));
    const named = hook.revision[path];
    if (named) return read(path, options).then(async (reply) => new Response(JSON.stringify({ ...(await reply.json()), revision: named }))).finally(() => { landed++; });
    const late = hook.late === path && await read(path, options);
    if (late) { hook.late = null; await new Promise((done) => setTimeout(done, 4000)); return late; }
    try { return await read(path, options); } finally { if (counted) landed++; }
  };
  Object.defineProperty(document, "hidden", { get: () => globalThis.hidden });
` });

// Changes a task the page does not show, so the listings change and the page reads again.
let changes = 0;
// `sql` changes the state too, in the same write.
const change = (sql = "") => execFileSync("sqlite3", [join(dir, "state.db"), `${sql} UPDATE tasks SET tldr = 'Probe ${++changes}' WHERE id = 2; UPDATE revision SET value = value + 1;`]);

// Samples every frame until the page read again and a second passed, then returns what it saw.
const SAMPLE = (probe) => `new Promise((done) => {
  const frames = [];
  const start = performance.now();
  const before = landed;
  let reread = 0;
  const tick = () => {
    if (landed > before) reread = reread || performance.now();
    frames.push((${probe})());
    if (reread && performance.now() - reread > 1000 || performance.now() - start > 30000) return done({ reread: Boolean(reread), frames });
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
})`;

const results = [];
function report(ok, name, detail = "") {
  results.push(ok);
  console.log(`${ok ? "ok" : "FAILED"} ${name}${detail ? `: ${detail}` : ""}`);
}

async function open(path, ready) {
  await page("Page.navigate", { url: BASE + path });
  await until(ready, `${path} to draw`);
}

async function check(name, path, ready, probe, bad, prepare = async () => {}) {
  await open(path, ready);
  // The page has read what it shows, and waits on the next event.
  await sleep(1500);
  await prepare();
  const sampled = evaluate(SAMPLE(probe));
  await sleep(300);
  change();
  const { reread, frames } = await sampled;
  const wrong = frames.map(bad).filter(Boolean);
  report(reread && wrong.length === 0, name, `${frames.length} frames${reread ? "" : ", the page never read again"}${wrong.length ? `, ${wrong.length} wrong, first: ${wrong[0]}` : ""}`);
}

// ONLY=<file> runs the own checks of pages/<file>.mjs alone, as after a change to that page.
if (process.env.ONLY) {
  const { check: own } = await import(new URL(`./pages/${process.env.ONLY}.mjs`, import.meta.url));
  const size = (width, height) => page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 1000 });
  // A check keeps its hook in the page's own storage, so the first one needs a page of the demo.
  await open("/", 'document.querySelector("#app nav")');
  await own({ open, holds, hooked, page, evaluate, until, sleep, change, report, screen: size });
  socket.close();
  browser.kill();
  await sleep(800);
  rmSync(profile, { recursive: true, force: true });
  process.exit(results.every(Boolean) ? 0 : 1);
}

// A task's thread keeps the entries it drew before the refresh, its open ask among them.
const sections = await (async () => {
  await open("/tasks/1", 'document.querySelector("#activity") && document.getElementById("ask-1")');
  return evaluate('["activity", "pr", "ask-1"].filter((id) => document.getElementById(id))');
})();
await check("a task's thread keeps its entries", "/tasks/1", 'document.getElementById("ask-1")',
  `() => ${JSON.stringify(sections)}.filter((id) => !document.getElementById(id))`,
  (missing) => (missing.length ? `no ${missing.join(", ")}` : null));

// The task page keeps the very Say field, focused, with its text, selection and scroll, and never says it is loading.
const SAY = `() => { const say = document.getElementById("say"); return { same: say === globalThis.saySeen, focused: document.activeElement === say, value: say?.value, from: say?.selectionStart, to: say?.selectionEnd, scroll: document.querySelector("#app .scroll").scrollTop, loading: document.getElementById("app").innerText.includes("Loading task") }; }`;
const wrongSay = (frame) => (!frame.same ? "another Say element" : !frame.focused ? "focus lost" : frame.value !== "hello" ? `text ${JSON.stringify(frame.value)}`
  : frame.from !== 2 || frame.to !== 4 ? `selection ${frame.from} to ${frame.to}` : frame.scroll !== 40 ? `scroll ${frame.scroll}` : frame.loading ? "Loading task drawn" : null);
const typeSay = async () => {
  await evaluate('globalThis.saySeen = document.getElementById("say"); saySeen.focus()');
  await page("Input.insertText", { text: "hello" });
  await evaluate('saySeen.setSelectionRange(2, 4); document.querySelector("#app .scroll").scrollTop = 40');
  await sleep(100);
};
await check("the Say field keeps its element, focus, text and selection", "/tasks/1", 'document.getElementById("say")', SAY, wrongSay, typeSay);

// And through a change of the task it shows.
await open("/tasks/1", 'document.getElementById("say")');
await sleep(1500);
await typeSay();
execFileSync("sqlite3", [join(dir, "state.db"), "UPDATE tasks SET tldr = 'A new title' WHERE id = 1; UPDATE revision SET value = value + 1;"]);
await until(`document.querySelector("h1.ttitle").textContent === "A new title"`, "the task's new title");
const after = wrongSay(await evaluate(`(${SAY})()`));
report(!after, "the Say field keeps them as its task changes on screen", after ?? "");
await evaluate(`document.querySelector('a.back, a.tback').click()`);
await until('location.pathname === "/work" && document.querySelector("#app .floor")', "Work");
await evaluate("history.back()");
await until('document.getElementById("say")', "Back to the task");
report((await evaluate('document.getElementById("say").value')) === "hello", "the Say draft outlives its page");

// Work's floor keeps the card that has the focus: the very element, the focus and its place on screen.
const CARD = `() => { const card = globalThis.cardSeen; return { same: document.querySelector(\`#app .fcard[data-key="\${card.dataset.key}"]\`) === card, focused: document.activeElement === card, moved: Math.abs(card.getBoundingClientRect().top - globalThis.cardTop) }; }`;
await check("Work's floor keeps the focused card, its focus and its place", "/work", 'document.querySelector("#app .fcard")', CARD,
  (frame) => (!frame.same ? "another card element" : !frame.focused ? "focus lost" : frame.moved > 1 ? `moved ${frame.moved} px` : null),
  () => evaluate('globalThis.cardSeen = [...document.querySelectorAll("#app .fcard")].at(-1); cardSeen.focus(); globalThis.cardTop = cardSeen.getBoundingClientRect().top'));

// The Desk draws autopilot's banner with Turn off, and keeps it through a refresh.
await check("the Desk keeps autopilot's Turn off", "/", 'document.querySelector("#app nav")',
  '() => document.getElementById("autopilot-off")?.textContent ?? null',
  (label) => (label === "Turn off" ? null : `the button reads ${JSON.stringify(label)}`));

// What each page reads once the revision moves.
// Each page's own file says it, so two ports touch no common line.
const folder = new URL("./pages/", import.meta.url);
const pages = await Promise.all(readdirSync(folder).sort().map((file) => import(new URL(file, folder))));
for (const [path, wanted] of pages.flatMap(({ reads }) => reads)) {
  await open(path, 'document.querySelector("#app nav")');
  await sleep(2000);
  await evaluate("reads.length = 0");
  change();
  // The pages left before may still hold the server's long polls, so this page's may come 5 s late.
  await until("reads.length", `${path} to read again`);
  await sleep(1500);
  const found = (await evaluate("reads")).sort().join(" ");
  report(found === wanted, `${path} reads only what it shows`, found);
}

// A hidden tab reads nothing, and reads once when it is shown.
const WORK = pages.flatMap(({ reads }) => reads).find(([path]) => path === "/work")[1];
await open("/work", 'document.querySelector("#app nav")');
await sleep(2000);
const TAB = (off) => `globalThis.hidden = ${off}; document.dispatchEvent(new Event("visibilitychange"))`;
await evaluate(`reads.length = 0; ${TAB(true)}`);
change();
await sleep(2500);
const unseen = (await evaluate("reads")).length;
await evaluate(TAB(false));
await sleep(1500);
const seen = (await evaluate("reads")).sort().join(" ");
report(unseen === 0 && seen === WORK, "a hidden tab reads nothing, and once when it is shown", `${unseen}, then ${seen}`);

// The page at PATH, after SCRIPT ran in it, must say true.
async function holds(name, path, ready, script) {
  await open(path, ready);
  await sleep(2000);
  const found = await evaluate(script);
  report(found === true, name, found === true ? "" : JSON.stringify(found));
}
const SETTLE = (ms) => `await new Promise((done) => setTimeout(done, ${ms}));`;
const ROW = 'document.querySelector(".row")';
// Follows a link to PATH, as a click on one the page drew.
const FOLLOW = (path) => `{ const link = Object.assign(document.createElement("a"), { href: "${path}" }); document.body.append(link); link.click(); link.remove(); }`;
const TITLE = (name) => `document.querySelector("#app h1")?.textContent === "${name}"`;
const WORKS = 'Boolean(document.querySelector("#app .work"))';

await holds("Back and forward draw the page of their address", "/work", WORKS,
  `(async () => { ${FOLLOW("/work/runbooks")} ${SETTLE(500)} const there = ${TITLE("Runbooks")} && location.pathname === "/work/runbooks";
    history.back(); ${SETTLE(500)} const back = ${WORKS}; history.forward(); ${SETTLE(500)} return there && back && ${TITLE("Runbooks")}; })()`);
await holds("a search string stays as it is written", "/work?view=lane&state=queued", WORKS,
  'location.href.endsWith("/work?view=lane&state=queued")');
await holds("a superseded refresh never draws", "/", ROW,
  `(async () => {
    const read = fetch; let hold = true;
    globalThis.fetch = async (path, options) => {
      const late = path === "/api/desk" && hold;
      if (late) hold = false;
      const reply = await read(path, { ...options, signal: undefined });
      if (!late) return reply;
      const body = { ...(await reply.json()), paused: "SUPERSEDED since 2026-01-01T00:00:00Z" };
      await new Promise((done) => setTimeout(done, 1500));
      return new Response(JSON.stringify(body), { status: 200 });
    };
    let seen = false;
    new MutationObserver(() => { seen ||= document.getElementById("app").innerText.includes("SUPERSEDED"); }).observe(document.getElementById("app"), { childList: true, subtree: true });
    const again = () => document.dispatchEvent(new Event("visibilitychange"));
    again(); ${SETTLE(300)} again(); ${SETTLE(3000)}
    return !hold && !seen;
  })()`);

await holds("a task page keeps its scroll through a refresh", "/tasks/1", 'document.getElementById("ask-1")',
  `(async () => { const part = () => document.getElementById("task-scroll"); part().scrollTop = 60; const at = part().scrollTop; document.dispatchEvent(new Event("visibilitychange")); ${SETTLE(1500)} return at > 0 && part().scrollTop === at; })()`);

// Each check opens a page with the requests hooked, and says true, or what it found instead.
async function hooked(name, path, ready, hook, look) {
  let found;
  try {
    // A blank page first: an open page would keep its snapshot again as it leaves.
    await evaluate(`sessionStorage.setItem("hook", ${JSON.stringify(JSON.stringify(hook))})`);
    await open(path, ready);
    found = await look();
  } catch (error) {
    found = error.message;
  }
  report(found === true, name, found === true ? "" : JSON.stringify(found));
  await evaluate('sessionStorage.removeItem("hook")').catch(() => {});
}
const screen = (width, height) => page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 1000 });
const key = (name) => evaluate(`document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "${name}", bubbles: true, cancelable: true }))`);
const refused = { error: "refused by the check" };
const OPTION = 'document.querySelector("#app .tdock .opt:not([aria-disabled=true])")';
const ASK = 'document.querySelector("#app .tdock .opt")';
// The answers sent, one per call: a second tap sends its call again, and the server keeps one.
const CALLS = (sent) => new Set(sent.map(([, body]) => body.call)).size;
const SAYS = 'document.getElementById("say")';

await screen(390, 844);
await hooked("a rotation keeps the Say field, its focus and caret", "/tasks/1", SAYS, {}, async () => {
  await sleep(1000);
  const seen = [];
  await evaluate(`globalThis.saySeen = ${SAYS}; saySeen.focus()`);
  await page("Input.insertText", { text: "hello" });
  await evaluate("saySeen.setSelectionRange(2, 4)");
  for (const [width, height] of [[844, 390], [390, 844], [1440, 900], [390, 844]]) {
    await screen(width, height);
    await sleep(400);
    seen.push(await evaluate(`saySeen === ${SAYS} && document.activeElement === saySeen && saySeen.selectionStart === 2 && saySeen.selectionEnd === 4 && saySeen.getClientRects().length > 0`));
  }
  return seen.every(Boolean) || seen;
});
await screen(1440, 900);

await hooked("a task read that keeps failing polls no faster, says so in its page, and locks nothing", "/tasks/1", SAYS, {}, async () => {
  await sleep(2500);
  await evaluate('hook.fails = ["/api/tasks/1"]; polls = 0; reads.length = 0');
  change();
  await sleep(9000);
  // Cancel task waits behind the back bar's More.
  await evaluate('document.querySelector(".tbmore").click()');
  await sleep(300);
  const found = await evaluate('({ polls, reads: reads.length, stale: document.querySelector(".stale")?.innerText ?? null, conn: document.querySelector(".conn")?.innerText ?? null, locked: document.querySelector("[role=menuitem]")?.hasAttribute("data-disabled") ?? "no menu", said: [...document.querySelectorAll("#task-scroll > .tcol > .note")].map((note) => note.innerText).join() })');
  await key("Escape");
  return (found.polls <= 4 && found.reads <= 12 && !found.stale && found.conn === null && found.locked === false && found.said.includes("Could not read task 1 again")) ? true : found;
});
await hooked("a Cancel on a cold task page sends the revision of the task on screen", "/tasks/1", 'document.querySelector(".tbmore")', { cold: true, reply: refused, slow: { "/api/tasks": 8000 }, revision: { "/api/tasks/1": 4242 } }, async () => {
  // More stays open while Cancel arms, so its second press sends.
  await evaluate('document.querySelector(".tbmore").click()');
  await sleep(300);
  for (let i = 0; i < 2; i++) {
    await evaluate('document.querySelector("[role=menuitem]").click()');
    await sleep(200);
  }
  const sent = await evaluate("posts");
  return sent.length === 1 && sent[0][0] === "/api/tasks/1/cancel" && sent[0][1].revision === 4242 ? true : sent;
});
await hooked("a first read that failed is read again within 6 s", "/work", 'document.querySelector("#app nav")', { cold: true, fails: ["/api/tasks"] }, async () => {
  await sleep(1500);
  await evaluate("hook.fails = []");
  await sleep(6000);
  const found = await evaluate('({ conn: document.querySelector(".conn")?.innerText ?? null, stale: document.querySelector(".stale")?.innerText ?? null, title: document.querySelector("#app h1")?.textContent })');
  return found.conn === null && !found.stale && found.title === "Work" ? true : found;
});
await hooked("a first read that fails after a move from a page that polls is read again within 8 s", "/menu", 'document.querySelector("#app nav")', { cold: true, fails: ["/api/queue"] }, async () => {
  await sleep(2500);
  await evaluate(FOLLOW("/work"));
  await sleep(1000);
  await evaluate("hook.fails = []");
  await sleep(8000);
  const found = await evaluate('({ conn: document.querySelector(".conn")?.innerText ?? null, title: document.querySelector("#app h1")?.textContent })');
  return found.conn === null && found.title === "Work" ? true : found;
});
await hooked("a queue that cannot be read again says so on its page, and the app stays live", "/work?view=turn", 'document.querySelector("#work-room .row")', {}, async () => {
  await sleep(1500);
  const rows = () => evaluate('document.getElementById("work-room").innerText.length');
  const before = await rows();
  await evaluate('hook.fails = ["/api/queue"]');
  change();
  await until('document.querySelector(".stale")', "the note");
  const found = await evaluate('({ conn: document.querySelector(".conn")?.innerText ?? null, said: document.querySelector(".stale").innerText })');
  const kept = (await rows()) === before;
  await evaluate('hook.fails = []; document.querySelector(".stale button").click()');
  await until('!document.querySelector(".stale")', "the note to go");
  return found.conn === null && found.said.startsWith("Could not read the queue again: /api/queue answered 500.") && kept ? true : { ...found, kept };
});
// A listing that fails keeps its last read and holds no other back: Work draws the tasks' new
// titles while the queue fails.
await hooked("Work draws the listing that read while another one fails", "/work?view=turn", 'document.querySelector("#work-room .row")', {}, async () => {
  await sleep(1500);
  await evaluate('hook.fails = ["/api/queue"]');
  execFileSync("sqlite3", [join(dir, "state.db"), "UPDATE tasks SET tldr = 'Landed beside a failure' WHERE id = 4; UPDATE revision SET value = value + 1;"]);
  await until('document.querySelector(".stale")', "the note");
  await sleep(1500);
  const drawn = await evaluate('document.querySelector("#app .work").innerText.includes("Landed beside a failure")');
  await evaluate('hook.fails = []');
  return drawn || "the task's new title is not drawn";
});
await hooked("a page whose first read failed says why, and the app stays live", "/work", 'document.querySelector("#app nav")', { cold: true, fails: ["/api/tasks"] }, async () => {
  await until('document.querySelector("#app .pagestate")?.innerText.includes("Details: GET /api/tasks, 500.")', "why the page has nothing");
  const found = await evaluate('({ conn: document.querySelector(".conn")?.innerText ?? null, strip: Boolean(document.querySelector(".stale")), retry: Boolean(document.querySelector("#app .pagestate button")) })');
  return found.conn === null && !found.strip && found.retry ? true : found;
});
await hooked("an ask answers while the tasks and its task cannot be read", "/tasks/1", OPTION, { reply: refused }, async () => {
  await sleep(1500);
  await evaluate('hook.fails = ["/api/tasks", "/api/tasks/1"]');
  change();
  await until('document.querySelector(".stale")', "the note");
  for (let i = 0; i < 2; i++) {
    await evaluate(`${OPTION}.click()`);
    await sleep(800);
  }
  const sent = await evaluate("posts");
  return CALLS(sent) === 1 || sent;
});
await hooked("a cold ask answers once while the tasks cannot be read", "/tasks/1", OPTION, { cold: true, reply: refused, fails: ["/api/tasks"] }, async () => {
  for (let i = 0; i < 2; i++) {
    await evaluate(`${OPTION}.click()`);
    await sleep(800);
  }
  const sent = await evaluate("posts");
  return CALLS(sent) === 1 || sent;
});
const OPEN_ASK = `document.querySelector(".list [href^='/asks/']")`;
// J and K skip the ask links of a task's thread and dock, so neither moves here either.
await hooked("keys on a cold task page: S, Enter, J and K do nothing, N opens Add", "/tasks/1", SAYS, { cold: true }, async () => {
  await until(OPEN_ASK, "the task's open ask");
  for (const name of ["s", "Enter", "Escape", "1", "j", "k"]) await key(name);
  await sleep(500);
  const still = await evaluate("location.pathname");
  const ask = await evaluate(`${OPEN_ASK}.getAttribute("href")`);
  const { errors } = await evaluate("({ errors })");
  await key("n");
  await until('document.getElementById("add").open', "Add by its key");
  return errors.length === 0 && still === "/tasks/1" && ask === "/asks/1" ? true : { errors, still, ask };
});
// The demo serves no tree, so the view's layout is the check's own.
await screen(1440, 260);
await hooked("a panel of a tree keeps its scroll and focus through a resize", "/asks", 'document.querySelectorAll(".tree .list").length === 2', { layout: { row: [{ panel: "asks" }, { panel: "history" }] } }, async () => {
  await sleep(1500);
  const at = () => evaluate('({ top: document.querySelector("#app .list .scroll").scrollTop, focus: document.activeElement.getAttribute("href") })');
  await evaluate('document.querySelector("#app .list .views a").focus(); document.querySelector("#app .list .scroll").scrollTop = 60');
  const seen = [await at()];
  for (const width of [800, 1440]) {
    await screen(width, 260);
    await sleep(800);
    seen.push(await at());
  }
  return seen[0].top > 0 && seen[0].focus && seen.every((each) => JSON.stringify(each) === JSON.stringify(seen[0])) ? true : seen;
});
await screen(1440, 900);
// The Desk's first read lands late, so the press comes before it, as it can on a slow link.
await hooked("the Add button opens Add on a cold task page", "/tasks/1", SAYS, { cold: true, slow: { "/api/desk": 3000 } }, async () => {
  await evaluate('document.querySelector("[data-action=add-open]").click()');
  await until('document.getElementById("add").open', "Add by its button");
  return true;
});
const FOLD = 'document.querySelector("#activity li.fold button")';
await open("/tasks/1", FOLD);
const FOLDS = 'document.querySelectorAll("#activity li.fold").length';
const folds = await evaluate(FOLDS);
const foldAt = await evaluate(`(() => { const button = ${FOLD}; const at = [...button.closest("ol").children].indexOf(button.parentElement); button.focus(); button.click(); return at; })()`);
await until(`${FOLDS} < ${folds}`, "the fold to open");
const focused = await evaluate('(() => { const row = document.activeElement; return { at: [...document.querySelector("#activity").children].indexOf(row), tag: row.tagName, tabIndex: row.tabIndex }; })()');
report(focused.at === foldAt && focused.tag === "LI" && focused.tabIndex === -1, "opening a fold of the thread moves the focus to its first revealed row", JSON.stringify({ foldAt, ...focused }));
await hooked("typing to another runner's task keeps the field", "/tasks/laptop:ENG-262", SAYS, {}, async () => {
  await sleep(1500);
  await until(SAYS, "the remote task's Say");
  await evaluate(`globalThis.saySeen = ${SAYS}; saySeen.focus()`);
  for (const text of ["a", "b"]) await page("Input.insertText", { text });
  await sleep(200);
  return (await evaluate(`saySeen === ${SAYS} && saySeen.value.endsWith("ab")`)) || "another field";
});
for (const [path, wanted] of [["/asks/%E0%A4%A", "No ask %E0%A4%A here"], ["/tasks/1#100%", "Say"], ["/batches/x", "No page lives at this address."]]) {
  await hooked(`${path} draws its page in the frame`, path, 'document.querySelector("#app nav")', {}, async () => {
    await until(`document.getElementById("app").innerText.includes(${JSON.stringify(wanted)})`, wanted);
    return true;
  });
}
await hooked("a link that does not decode draws its page in the frame", "/menu", 'document.querySelector("#app nav")', {}, async () => {
  await evaluate('document.querySelector("#app nav a").setAttribute("href", "/asks/100%"); document.querySelector("#app nav a").click()');
  await until('document.getElementById("app").innerText.includes("No ask 100% here")', "the ask's page");
  return true;
});

// The frame: from 761 px the top bar holds the places and Settings, below it the bottom bar holds the places and the page top Add, and
// Settings' index and groups reach each group and the Flows, Journals and Memory candidates panels.
await hooked("the top bar holds the places and Settings, the bottom bar the places with Add in the page top, and Settings the rest", "/", 'document.querySelector("#app nav")', {}, async () => {
  const top = await evaluate('[...document.querySelectorAll("#app .wtop .places a"), document.querySelector("#app .wtop a[aria-label=Settings]")].map((link) => link?.getAttribute("href")).join(" ")');
  await screen(760, 900);
  await until('document.querySelector("#app nav.tabbar a[href=\'/reports\']") && !document.querySelector("#app nav.tabbar .add") && document.querySelector("#app [data-action=add-open]") && !document.querySelector("#app .wtop .places")', "the bottom bar's places and the top's Add");
  await screen(1440, 900);
  await until('document.querySelector("#app .wtop .places")', "the top bar's places");
  await evaluate('document.querySelector("#app .wtop a[aria-label=Settings]").click()');
  await until('location.pathname === "/menu" && document.querySelector("#app #sign-out") && [...document.querySelectorAll("#app .setmore")].some((link) => link.pathname === "/menu/journals")', "Settings and its journals");
  const rows = (await evaluate('[...document.querySelectorAll("#app .setpane a")].map((link) => link.getAttribute("href")).join(" ")')).split(" ");
  const missing = ["/menu?group=appearance", "/menu?group=factory", "/menu?group=notifications", "/menu/workflows", "/menu/journals", "/menu/memories"].filter((href) => !rows.includes(href));
  return /^\/ \/work \/history\S* \/abbots \/reports \/menu$/.test(top) && !missing.length ? true : { top, missing };
});

// A phone's Desk is the reader, which scrolls only once its turn is taller than the screen.
await screen(390, 500);
await hooked("Back keeps the scroll of the Desk's reader and of a task", "/?card=ask%3A3", 'document.querySelector("#app .rbar a[href^=\'/tasks/\']")', {}, async () => {
  const scroll = (top) => evaluate(`document.querySelector("#app .scroll").scrollTop ${top === undefined ? "" : `= ${top}`}`);
  await sleep(1500);
  await scroll(200);
  await sleep(200);
  const left = await scroll();
  await evaluate(`document.querySelector('#app .rbar a[href^="/tasks/"]').click()`);
  await until(SAYS + ' || document.querySelector("#task-scroll")', "a task");
  await sleep(500);
  const opened = await scroll();
  await scroll(100);
  await sleep(200);
  await evaluate("history.back()");
  await sleep(800);
  const card = await scroll();
  await evaluate("history.forward()");
  await sleep(800);
  const task = await scroll();
  // A task opens at its open ask, so only the reader's scroll and the one left on the task count.
  return left > 0 && card === left && task > 0 ? true : { left, opened, card, task };
});
await screen(1440, 900);

const REVISION = `${READ("/api/asks")}.then(({ asks }) => asks.find((ask) => ask.id === 1).revision)`;
await open("/tasks/1", OPTION);
await sleep(2000);
await hooked("an ask drawn from what this device kept answers with the revision it drew", "/tasks/1", OPTION, { reply: refused, slow: { "/api/asks": 6000 } }, async () => {
  const drawn = Number(await evaluate(REVISION));
  for (let i = 0; i < 2; i++) {
    await evaluate(`${OPTION}.click()`);
    await sleep(800);
  }
  const found = await evaluate('({ posts, landed: reads.length })');
  return CALLS(found.posts) === 1 && found.posts.every(([, body]) => body.revision === drawn) ? true : { drawn, ...found };
});
await hooked("a refused answer's ask stays, also once the page is left and opened again", "/tasks/1", OPTION, {}, async () => {
  await sleep(1500);
  await evaluate(`(async () => {
    const { asks } = await (await fetch("/api/asks", { headers: { Authorization: "Bearer demo-token" } })).json();
    hook.reply = { error: "the ask moved", ask: { ...asks.find((ask) => ask.id === 1), revision: 99 } };
    // An older read, begun before the answer, lands after its refusal; every later one fails.
    hook.late = "/api/asks";
    document.dispatchEvent(new Event("visibilitychange"));
    await new Promise((done) => setTimeout(done, 500));
    hook.fails = ["/api/asks"];
  })()`);
  for (let i = 0; i < 2; i++) {
    await evaluate(`${ASK}?.click()`);
    await sleep(800);
  }
  await until(ASK, "the refused ask");
  await sleep(5000);
  await evaluate(FOLLOW("/history"));
  await until('location.pathname === "/history"', "History");
  await evaluate("history.back()");
  await until(ASK, "the ask");
  await sleep(500);
  return (await evaluate(`Boolean(${ASK})`)) || "the ask is gone";
});
await hooked("one 5 s clock on a task page, none in a hidden tab, and one snapshot as it hides, none per refresh", "/tasks/1", SAYS, {}, async () => {
  await sleep(3000);
  const shown = await evaluate("clocks.size");
  await evaluate("kept = 0; landed = 0");
  change();
  await until("landed", "the refresh");
  await sleep(1500);
  const refreshed = await evaluate("kept");
  await evaluate(TAB(true));
  const hidden = await evaluate("clocks.size");
  const kept = await evaluate("kept");
  await evaluate(TAB(false));
  const again = await evaluate("clocks.size");
  return shown === 1 && refreshed === 0 && kept === 1 && hidden === 0 && again === 1 ? true : { shown, refreshed, kept, hidden, again };
});

for (const { check: own } of pages) if (own) await own({ open, holds, hooked, page, evaluate, until, sleep, change, report, screen });

socket.close();
browser.kill();
await sleep(800);
rmSync(profile, { recursive: true, force: true });
process.exit(results.every(Boolean) ? 0 : 1);
