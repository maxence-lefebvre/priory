// Draws the Desk and an ask's page with React's client renderer, and answers them in words as a
// person does: words go held 5 s where a tapped option would, and every way back returns them.
import { test } from "node:test";
import assert from "node:assert/strict";
import { makeDocument } from "./press.js";

const document = makeDocument();
Object.assign(globalThis, {
  document, IS_REACT_ACT_ENVIRONMENT: true,
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  location: { origin: "http://localhost" },
  matchMedia: () => ({ matches: false, addEventListener() {}, removeEventListener() {} }),
  addEventListener() {}, removeEventListener() {},
  requestAnimationFrame: (run) => setTimeout(run, 0), cancelAnimationFrame: clearTimeout,
  IntersectionObserver: class { observe() {} unobserve() {} disconnect() {} },
});
const dialog = document.body.appendChild(Object.assign(document.createElement("dialog"), { open: false, showModal() { this.open = true; }, close() { this.open = false; } }));
dialog.id = "answer";
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { cache } = await import("../data.js");
const { keyOf } = await import("../queries.js");
const { Place } = await import("./place.js");
const { DeskDrawer, deskKey } = await import("./Desk.jsx");
const { AskPage, answers, asksKey } = await import("./Asks.jsx");
const { history } = await import("../router.js");
globalThis.window = document.defaultView;

const you = { party: "you", why: "a turn" };
const askItem = (id) => ({ kind: "ask", id, task: id, key: `ENG-${id}`, step: "implement", what: `Q${id}`, question: `Q${id}`, since: "2026-11-25T09:00:00Z", priority: "ask", turn: you });
const ask = (id, extra = {}) => ({ id, task: id, key: `ENG-${id}`, step: "implement", state: "open", revision: 1, since: "2026-11-25T09:00:00Z", question: `Q${id}`, options: [`a${id}`, `b${id}`], recommendation: `a${id}`, refused: [], ...extra });
const PRESSED = { timeout: 20_000 };
const WORDS = "Rename the limit first.";
const wait = (ms) => act(() => new Promise((resolve) => setTimeout(resolve, ms)));
const press = (node) => act(async () => node.click());
const key = (handler, name) => act(async () => { handler({ key: name, repeat: false, target: document.body, preventDefault() {} }); });
const reply = (status, body = {}) => ({ ok: status >= 200 && status < 300, status, headers: { get: () => null }, json: async () => body });
const listed = (id) => cache.getQueryData(keyOf("asks")).asks.find((each) => each.id === id);
const setListed = (id, change) => act(async () => {
  const list = cache.getQueryData(keyOf("asks"));
  cache.setQueryData(keyOf("asks"), { ...list, asks: list.asks.map((each) => (each.id === id ? change(each) : each)) });
});

// A daemon of the page's writes: an answer with hold_ms is held, a DELETE withdraws it, any other
// answer applies. `refuse` maps a request to the status and body it gets instead.
function serve(t, refuse = () => null) {
  const sent = [];
  const fetched = globalThis.fetch;
  globalThis.fetch = (path, init = {}) => {
    if (!init.method) return new Promise(() => {});
    const body = JSON.parse(init.body ?? "null");
    sent.push([init.method, path, body]);
    const refused = refuse(init.method, body);
    if (refused) return Promise.resolve(reply(...refused));
    const before = listed(Number(path.split("/")[3]));
    const words = body?.text ?? body?.option;
    const out = init.method === "DELETE" ? { ok: "withdrawn", ask: { ...before, pending: null } }
      : body?.hold_ms ? { ok: "held", ask: { ...before, pending: { call: body.call, answer: words, by: "serve", due: new Date(Date.now() + body.hold_ms).toISOString(), left_ms: body.hold_ms } } }
        : { ok: "answered", ask: { ...before, state: "answered", answer: words } };
    return Promise.resolve(reply(200, out));
  };
  t.after(() => { globalThis.fetch = fetched; });
  const writes = (method) => sent.filter((one) => one[0] === method && one[1].startsWith("/api/asks/"));
  return { writes };
}

async function draw(t, part, href, asks, { size = "compact", here = "desk" } = {}) {
  history.push(href);
  answers.set({ ...answers.get(), pending: null, armed: null, notices: new Map(), drafts: new Map(), writing: new Set(), sheet: false });
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(keyOf("views"), { factory: "shop", views: { default: { layout: { tabs: [] } } } });
  const items = asks.map((each) => askItem(each.id));
  cache.setQueryData(keyOf("desk"), { revision: 4, counts: {}, items, ranked: items, next: null });
  cache.setQueryData(keyOf("asks"), { asks, bands: [], older: { answered: 0, withdrawn: 0 } });
  cache.setQueryData(keyOf("queue"), { running: [], waiting: [], asleep: [], up_next: [] });
  cache.setQueryData(keyOf("tasks"), { tasks: [], older: 0 });
  for (const each of asks) cache.setQueryData(["task", each.id], { id: each.id, key: each.key, runs: [] });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const place = () => ({ size, href: `${history.location.pathname}${history.location.search ?? ""}`, at: { here, ask: here === "asks" ? href.split("/")[2] : null }, trail: { list: "desk", listUrl: "/" }, entry: here === "asks" ? { list: "asks" } : {} });
  const Page = () => <QueryClientProvider client={cache}><Place.Provider value={place()}>{part()}</Place.Provider></QueryClientProvider>;
  await act(async () => root.render(<Page />));
  const stop = history.subscribe(() => { queueMicrotask(() => root.render(<Page />)); });
  t.after(async () => {
    stop();
    await act(async () => root.unmount());
    document.body.removeChild(host);
    cache.clear();
    history.push("/");
  });
  await wait(650);
  return host;
}

// Opens the write form, types `words` and sends them, with the focus on Send as a press leaves it.
async function writeAndSend(host, field, words = WORDS) {
  const id = (node) => { const raw = node.getAttribute("data-draft"); return /^\d+$/.test(raw) ? Number(raw) : raw; };
  const open = [...host.querySelectorAll("button")].find((button) => /^Write an answer/.test(button.textContent));
  if (open) await press(open);
  await act(async () => answers.set({ ...answers.get(), drafts: new Map(answers.get().drafts).set(id(host.querySelector(field)), words) }));
  host.querySelector('.writeform button[type="submit"]').focus();
  await act(async () => host.querySelector(".writeform").dispatchEvent({ type: "submit", bubbles: true, cancelable: true, preventDefault() { this.defaultPrevented = true; }, stopPropagation() {} }));
  await wait(0);
}

const onDesk = (t, asks) => draw(t, () => <DeskDrawer />, `/?card=ask%3A${asks[0].id}`, asks, { size: "wide" });
const onAskPage = (t, asks) => draw(t, () => <AskPage id={String(asks[0].id)} />, `/asks/${asks[0].id}`, asks, { here: "asks", size: "wide" });

test("words on the Desk go held 5 s, the reader moves on, and Z from the next ask brings them back with the focus", PRESSED, async (t) => {
  const { writes } = serve(t);
  const host = await onDesk(t, [ask(3), ask(8)]);
  await writeAndSend(host, "#deck-draft");
  const [[, path, body]] = writes("POST");
  assert.equal(path, "/api/asks/3/answer");
  assert.equal(body.text, WORDS);
  assert.equal(body.hold_ms, 5000);
  assert.equal(history.location.search, "?card=ask%3A8", "the Desk moves on as after a tapped option");
  assert.match(host.querySelector('.sent[data-ask="3"]').textContent, /Answered Rename the limit first\. to Q3\./);
  await key(deskKey, "z");
  await wait(0);
  assert.deepEqual(writes("DELETE").map(([, each]) => each), [`/api/asks/3/answer/${body.call}`]);
  await wait(0);
  assert.equal(history.location.search, "?card=ask%3A3", "Undo goes back to the ask");
  const field = host.querySelector("#deck-draft");
  assert.equal(field?.value, WORDS, "the words are back in the box");
  assert.equal(document.activeElement, field, "with the focus in it");
});

test("words on an ask's page stay on it held, and Undo opens the box with them and the focus", PRESSED, async (t) => {
  const { writes } = serve(t);
  const host = await onAskPage(t, [ask(3), ask(8)]);
  await writeAndSend(host, "#draft");
  assert.equal(writes("POST")[0][2].hold_ms, 5000);
  assert.equal(history.location.pathname, "/asks/3", "a held answer stays on its page");
  assert.equal(host.querySelector("#draft"), null, "the box closed with the words sent");
  await press(host.querySelector('.sent[data-ask="3"] .btn'));
  await wait(0);
  const field = host.querySelector("#draft");
  assert.equal(field?.value, WORDS);
  assert.equal(document.activeElement, field);
  assert.match(host.textContent, /Took back Rename the limit first\. to “Q3”\./);
});

test("Z on an ask's page takes back held words too", PRESSED, async (t) => {
  const { writes } = serve(t);
  const host = await onAskPage(t, [ask(3)]);
  await writeAndSend(host, "#draft");
  await key(asksKey, "z");
  await wait(0);
  assert.equal(writes("DELETE").length, 1);
  assert.equal(host.querySelector("#draft")?.value, WORDS);
});

test("words the daemon will not hold go at once without hold_ms, as before", PRESSED, async (t) => {
  const { writes } = serve(t, (method, body) => (method === "POST" && body.hold_ms ? [422, { error: "ask 9 lets a gate's results through: answer it without hold_ms" }] : null));
  // Another ask than the other tests': the page keeps, for this revision, that its words take no hold.
  const host = await onAskPage(t, [ask(9), ask(8)]);
  await writeAndSend(host, "#draft");
  const posts = writes("POST").map(([, , body]) => body);
  assert.deepEqual(posts.map((body) => [body.text, body.hold_ms]), [[WORDS, 5000], [WORDS, undefined]]);
  assert.notEqual(posts[0].call, posts[1].call, "the second send is a new call");
  assert.equal(host.querySelector(".sent"), null, "nothing is held");
  assert.equal(answers.get().notices.get(9), undefined, "no note asks for a second press");
});

test("an ask whose options take two taps sends its words at once, with no hold", PRESSED, async (t) => {
  for (const [name, extra] of [["irreversible", { risk: ["irreversible"] }], ["review", { review: true }], ["another runner's", { id: "west:3", runner: "west", submissions: [] }]]) {
    await t.test(name, async (each) => {
      const { writes } = serve(each);
      const host = await onAskPage(each, [ask(3, extra)]);
      await writeAndSend(host, "#draft");
      assert.equal(writes("POST")[0][2].hold_ms, undefined);
      assert.equal(writes("POST").length, 1);
    });
  }
});

test("a send that fails keeps the words in the box and gives it back the focus", PRESSED, async (t) => {
  for (const [name, status] of [["a dropped connection", 504], ["no daemon", 503]]) {
    await t.test(name, async (each) => {
      serve(each, () => [status, { error: "down" }]);
      const host = await onAskPage(each, [ask(3)]);
      await writeAndSend(host, "#draft");
      const field = host.querySelector("#draft");
      assert.equal(field?.value, WORDS);
      assert.equal(document.activeElement, field, "the focus leaves Send for the words");
      assert.ok(answers.get().notices.get(3), "the reason shows");
    });
  }
});

test("held words the daemon refuses at their deadline, as the question changed, come back under the reason", PRESSED, async (t) => {
  serve(t);
  const host = await onAskPage(t, [ask(3)]);
  await writeAndSend(host, "#draft");
  await setListed(3, (each) => ({ ...each, revision: 2, pending: null, refused: [{ revision: 1, answer: WORDS, by: "serve", why: "ask 3 is at revision 2", at: "2026-11-25T09:01:00Z" }] }));
  await wait(0);
  const field = host.querySelector("#draft");
  assert.equal(field?.value, WORDS);
  assert.equal(document.activeElement, field);
  assert.equal(answers.get().notices.get(3), "The question changed. Read revision 2 and answer again.");
});

test("held words that applied stay sent: an answered ask gives nothing back", PRESSED, async (t) => {
  serve(t);
  const host = await onAskPage(t, [ask(3)]);
  await writeAndSend(host, "#draft");
  await setListed(3, (each) => ({ ...each, state: "answered", answer: WORDS, pending: null }));
  await wait(0);
  assert.equal(answers.get().drafts.get(3), undefined);
  assert.equal(host.querySelector("#draft"), null);
});
