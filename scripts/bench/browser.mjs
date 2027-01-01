// The browser's side of the speed benchmark: the first draw and one refresh of the Desk, Work, a task,
// Review, Abbots, a report and Reports' edition of the day, with no CPU throttle and at 4 times, on the demo's state and browser-state.sql.
// Usage: node scripts/bench/browser.mjs [--priory BIN] [--chromium PATH] [--web DIR] [--runs N]
//                                       [--pages Desk,Work,...] [--json FILE] [--comment]
// BIN is the `priory` that serves the state's reads, target/debug/priory by default. DIR is a folder
// shaped like crates/priory-core/web, this checkout's by default: a proxy serves its index.html,
// bundle, styles and fonts, with an ETag as the server does, and forwards the rest, so a web change
// needs no Rust build. It drives Chromium over the DevTools protocol with Node's own WebSocket.
//
// A first draw opens the page with no copy kept on the device and the bundle in the HTTP cache, and
// ends at the last change to the page once its reads landed and it stayed still for 500 ms. "busy" is
// the main thread's task time. A refresh changes one task that each page shows, or nothing but the
// revision, and counts the main thread's time from the change until the page is still again: the
// server's own time is not in it. With --comment, C turns on the report's comment mode after its first
// draw, so its refreshes run with the mode on.
import { spawn, execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync, existsSync } from "node:fs";
import { createServer, request } from "node:http";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const { values: options } = parseArgs({ options: {
  priory: { type: "string", default: join(ROOT, "target/debug/priory") },
  chromium: { type: "string", default: process.env.CHROMIUM || "chromium" },
  web: { type: "string", default: join(ROOT, "crates/priory-core/web") },
  runs: { type: "string", default: "5" },
  pages: { type: "string" },
  json: { type: "string" },
  comment: { type: "boolean", default: false },
} });
const RUNS = Number(options.runs);
// Task 1010 has an open ask, so the Desk, Work and its own page show it.
const PAGES = [["Desk", "/"], ["Work", "/work"], ["Task", "/tasks/1010"], ["Review", "/tasks/1/review"], ["Abbots", "/abbots/lookout"], ["Reports", "/reports/21"], ["Edition", "/reports"]]
  .filter(([name]) => !options.pages || options.pages.split(",").includes(name));
const CHANGED = 1010;
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const median = (values) => [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)];
const freePort = () => new Promise((done) => { const probe = createServer().listen(0, "127.0.0.1", () => { const { port } = probe.address(); probe.close(() => done(port)); }); });

// The state, served by `priory serve` for at most 15 minutes, as serve.sh does.
const dir = mkdtempSync(join(tmpdir(), "priory-browser-"));
const seed = join(dir, "seed.sql");
writeFileSync(seed, readFileSync(join(ROOT, "scripts/demo/seed.sql"), "utf8") + readFileSync(join(ROOT, "scripts/bench/browser-state.sql"), "utf8"));
const port = await freePort();
const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith("PRIORY_") && !key.startsWith("HERDR_")));
const server = spawn("sh", [join(ROOT, "scripts/demo/serve.sh"), join(dir, "demo"), options.priory], { env: { ...env, PORT: String(port), SEED: seed }, stdio: ["ignore", "pipe", "pipe"], detached: true });
let serverSaid = "";
const ready = new Promise((done, fail) => {
  const hear = (chunk) => { serverSaid += chunk; if (serverSaid.includes("serving on")) done(); };
  server.stdout.on("data", hear);
  server.stderr.on("data", hear);
  server.on("exit", (code) => fail(new Error(`serve.sh exited ${code}: ${serverSaid}`)));
});
let browser;
const cleanUp = () => {
  browser?.kill();
  try { process.kill(-server.pid); } catch {}
  rmSync(dir, { recursive: true, force: true });
};
process.on("exit", cleanUp);
process.on("SIGINT", () => process.exit(130));
await ready;

// The web files of options.web, each with the ETag of its bytes, and the rest from the server.
const web = options.web;
const design = join(web, "../../../design");
const FILES = { "/app.js": "dist/app.js", "/md-worker.js": "dist/md-worker.js", "/app.css": "app.css", "/boot.js": "boot.js" };
const fileOf = (path) => {
  if (FILES[path]) return join(web, FILES[path]);
  if (path.startsWith("/tokens/") || path.startsWith("/fonts/")) return join(design, path);
  const diff = path.match(/^\/diff\.[0-9a-f]+\/(.+)$/);
  if (diff) return join(web, "dist/diff", diff[1]);
  if (/^\/chart\.[0-9a-f]+\.js$/.test(path)) return join(web, "dist/chart.js");
  return null;
};
const TYPES = { js: "text/javascript", css: "text/css", woff2: "font/woff2", html: "text/html" };
const proxyPort = await freePort();
createServer((incoming, reply) => {
  const path = new URL(incoming.url, "http://x").pathname;
  const page = incoming.headers.accept?.includes("text/html") && !path.startsWith("/api/");
  const file = page ? join(web, "index.html") : fileOf(path);
  if (file && existsSync(file)) {
    const body = readFileSync(file);
    const tag = `"${createHash("sha256").update(body).digest("hex").slice(0, 16)}"`;
    const headers = { "Content-Type": TYPES[file.split(".").pop()] ?? "application/octet-stream", "Cache-Control": "no-cache", ETag: tag };
    if (incoming.headers["if-none-match"] === tag) return reply.writeHead(304, headers).end();
    return reply.writeHead(200, headers).end(body);
  }
  const forward = request({ host: "127.0.0.1", port, path: incoming.url, method: incoming.method, headers: { ...incoming.headers, host: `127.0.0.1:${port}`, origin: `http://127.0.0.1:${port}` } }, (answer) => {
    reply.writeHead(answer.statusCode, answer.headers);
    answer.pipe(reply);
  });
  forward.on("error", () => reply.destroy());
  incoming.pipe(forward);
}).listen(proxyPort, "127.0.0.1").unref();
const BASE = `http://127.0.0.1:${proxyPort}`;

const profile = join(dir, "profile");
browser = spawn(options.chromium, ["--headless=new", "--no-sandbox", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--window-size=1440,900", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
const address = await new Promise((done) => {
  let seen = "";
  browser.stderr.on("data", (chunk) => { seen += chunk; const found = seen.match(/DevTools listening on (ws:\/\/\S+)/); if (found) done(found[1]); });
});
const socket = new WebSocket(address);
await new Promise((done) => socket.addEventListener("open", done, { once: true }));
let next = 0;
const waiting = new Map();
socket.addEventListener("message", ({ data }) => {
  const message = JSON.parse(data);
  if (!waiting.has(message.id)) return;
  const { done, fail } = waiting.get(message.id);
  waiting.delete(message.id);
  message.error ? fail(new Error(message.error.message)) : done(message.result);
});
const send = (method, params = {}, sessionId) => new Promise((done, fail) => {
  const id = ++next;
  waiting.set(id, { done, fail });
  socket.send(JSON.stringify({ id, method, params, sessionId }));
});
const { targetId } = await send("Target.createTarget", { url: "about:blank" });
const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
const tab = (method, params) => send(method, params, sessionId);
await tab("Page.enable");
await tab("Performance.enable");
const evaluate = async (expression) => (await tab("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true })).result?.value;

// Before the page's own scripts: when the page last changed, and each read's start, end and size.
await tab("Page.addScriptToEvaluateOnNewDocument", { source: `
  localStorage.setItem("priory.token", "demo-token");
  globalThis.bench = { last: 0, reads: [] };
  new MutationObserver(() => { bench.last = performance.now(); }).observe(document, { subtree: true, childList: true, characterData: true });
  const read = fetch;
  globalThis.fetch = async (path, options) => {
    const counted = String(path).startsWith("/api/") && !String(path).startsWith("/api/events") && !options?.method;
    const entry = { start: performance.now() };
    if (counted) bench.reads.push(entry);
    try {
      const reply = await read(path, options);
      if (counted) reply.clone().arrayBuffer().then((body) => Object.assign(entry, { end: performance.now(), bytes: body.byteLength, status: reply.status }), () => { entry.end = performance.now(); });
      return reply;
    } catch (error) { entry.end = performance.now(); throw error; }
  };
` });
const busy = async () => (await tab("Performance.getMetrics")).metrics.find(({ name }) => name === "TaskDuration").value * 1000;
const still = async () => {
  for (const began = Date.now(); Date.now() - began < 20000; await sleep(100)) {
    const now = await evaluate("({ quiet: performance.now() - bench.last, open: bench.reads.some((read) => read.end === undefined) })");
    if (now && !now.open && now.quiet > 500) return;
  }
};
const reads = () => evaluate("({ count: bench.reads.length, bytes: bench.reads.reduce((sum, read) => sum + (read.bytes ?? 0), 0), drawn: bench.last, landed: Math.max(0, ...bench.reads.map((read) => read.end)), first: Math.min(...bench.reads.map((read) => read.start)) })");

// One refresh: `sql` changes the state and moves the revision, then the page reads again.
const refresh = async (sql) => {
  await sleep(1000);
  await evaluate("bench.reads.length = 0");
  const before = await busy();
  execFileSync("sqlite3", [join(dir, "demo/state.db"), `${sql} UPDATE revision SET value = value + 1;`]);
  for (let i = 0; i < 300 && !(await evaluate("bench.reads.length")); i++) await sleep(50);
  await still();
  const read = await reads();
  return { busy: (await busy()) - before, reads: read.count, kb: read.bytes / 1024, wall: read.drawn - read.first };
};

let changes = 0;
const rows = [];
await tab("Page.navigate", { url: `${BASE}/settings` });
await still();
for (const rate of [1, 4]) {
  await tab("Emulation.setCPUThrottlingRate", { rate });
  for (const [name, path] of PAGES) {
    const runs = [];
    for (let run = 0; run < RUNS; run++) {
      await evaluate('for (const key of Object.keys(localStorage)) if (key.startsWith("priory.snapshot")) localStorage.removeItem(key)');
      await tab("Page.navigate", { url: BASE + path });
      await sleep(200);
      await still();
      const draw = await reads();
      if (options.comment && name === "Reports") {
        for (const type of ["keyDown", "keyUp"]) await tab("Input.dispatchKeyEvent", { type, key: "c", code: "KeyC", text: type === "keyDown" ? "c" : undefined });
        await still();
      }
      const drawBusy = await busy();
      const changed = await refresh(`UPDATE tasks SET tldr = 'Busy task number 10, changed ${++changes}' WHERE id = ${CHANGED};`);
      const unchanged = await refresh("");
      runs.push({ draw: draw.drawn, drawBusy, drawReads: draw.count, drawKb: draw.bytes / 1024, changed, unchanged });
    }
    const row = {
      page: name, path, throttle: rate,
      draw_ms: median(runs.map((run) => run.draw)), draw_busy_ms: median(runs.map((run) => run.drawBusy)),
      draw_reads: median(runs.map((run) => run.drawReads)), draw_kb: median(runs.map((run) => run.drawKb)),
      refresh_busy_ms: median(runs.map((run) => run.changed.busy)), refresh_reads: median(runs.map((run) => run.changed.reads)),
      refresh_kb: median(runs.map((run) => run.changed.kb)), refresh_ms: median(runs.map((run) => run.changed.wall)),
      unchanged_busy_ms: median(runs.map((run) => run.unchanged.busy)), unchanged_reads: median(runs.map((run) => run.unchanged.reads)),
    };
    rows.push(row);
    console.error(`${name} at ${rate}x done`);
  }
}

const cell = (value, width) => String(typeof value === "number" ? Math.round(value) : value).padStart(width);
console.log(`\n${"page".padEnd(8)}${"cpu".padStart(5)}${"draw ms".padStart(9)}${"busy".padStart(7)}${"reads".padStart(7)}${"KB".padStart(7)}` +
  `${"refresh busy".padStart(14)}${"reads".padStart(7)}${"KB".padStart(7)}${"unchanged busy".padStart(16)}${"reads".padStart(7)}`);
for (const row of rows) {
  console.log(`${row.page.padEnd(8)}${cell(`${row.throttle}x`, 5)}${cell(row.draw_ms, 9)}${cell(row.draw_busy_ms, 7)}${cell(row.draw_reads, 7)}${cell(row.draw_kb, 7)}` +
    `${cell(row.refresh_busy_ms, 14)}${cell(row.refresh_reads, 7)}${cell(row.refresh_kb, 7)}${cell(row.unchanged_busy_ms, 16)}${cell(row.unchanged_reads, 7)}`);
}
if (options.json) writeFileSync(options.json, JSON.stringify({ runs: RUNS, pages: rows }, null, 1));
socket.close();
process.exit(0);
