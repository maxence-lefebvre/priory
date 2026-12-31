// Draws the Desk with React's client renderer in a small document, and presses its cards as a person
// does: taps that come fast, keys, and replies that come late or fail.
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
  // A frame comes in the task after the draw, as a browser's does once nothing else waits.
  requestAnimationFrame: (run) => setTimeout(run, 0), cancelAnimationFrame: clearTimeout,
  // The list keeps its focused control by a selector as it leaves.
  CSS: { escape: (text) => text.replace(/["\\]/g, "\\$&") },
});
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { cache } = await import("../data.js");
const { keyOf } = await import("../queries.js");
const { Place } = await import("./place.js");
const { DeskDrawer, DeskList, DeskPage, deskKey } = await import("./Desk.jsx");
const { answers } = await import("./Asks.jsx");
const { resort } = await import("./deck.js");
const { history } = await import("../router.js");
// React DOM reads the window's event as it schedules; the router read the address as it loaded.
globalThis.window = document.defaultView;

const you = { party: "you", why: "a turn" };
const todo = (id, what) => ({ kind: "todo", id, what, since: "2026-11-25T08:00:00Z", priority: "info", turn: you });
const askItem = (id, question) => ({ kind: "ask", id, task: id, key: `ENG-${id}`, step: "implement", what: question, question, since: "2026-11-25T09:00:00Z", priority: "warning", turn: you });
const ask = (id, question, extra = {}) => ({ id, task: id, key: `ENG-${id}`, step: "implement", state: "open", revision: 1, since: "2026-11-25T09:00:00Z", question, options: ["a", "b"], recommendation: "a", ...extra });
// A press test that fails leaves a countdown's timers behind: it ends at its timeout, not CI's.
const PRESSED = { timeout: 20_000 };
const deskOf = (items) => ({ revision: 4, counts: {}, items, ranked: items, next: null });
const wait = (ms) => act(() => new Promise((resolve) => setTimeout(resolve, ms)));
const press = (node) => act(async () => node.click());
const reply = (status, body = {}) => ({ ok: status >= 200 && status < 300, status, headers: { get: () => null }, json: async () => body });

// Every write the page sends. A write answers 200 at once unless `held` names its path: that one
// waits until the test calls its answer with a status and body. Reads answer 304-free bodies of {}.
function serve(t, held = []) {
  const sent = [];
  const waiting = new Map();
  const fetched = globalThis.fetch;
  globalThis.fetch = (path, init = {}) => {
    if (!init.method) return new Promise(() => {});
    sent.push([init.method, path, JSON.parse(init.body ?? "null")]);
    if (!held.includes(path)) return Promise.resolve(reply(200));
    return new Promise((resolve) => waiting.set(path, (status, body) => resolve(reply(status, body))));
  };
  t.after(() => { globalThis.fetch = fetched; });
  return { sent, answer: (path, status, body) => act(async () => { waiting.get(path)(status, body); await new Promise((resolve) => setTimeout(resolve, 0)); }) };
}

// `wide` draws the reader, where Write an answer and Later stand in its row; a phone keeps them behind More.
// `listed` draws the wide list beside it.
async function draw(t, desk, href, asks = [], wide = false, listed = false) {
  // Each draw is a new visit, whose order is the server's.
  resort();
  history.push(href);
  answers.set({ ...answers.get(), pending: null, notices: new Map(), drafts: new Map(), writing: new Set() });
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(keyOf("views"), { factory: "shop", views: { default: { layout: { tabs: [] } } } });
  cache.setQueryData(keyOf("desk"), desk);
  cache.setQueryData(keyOf("asks"), { asks, bands: [], older: { answered: 0, withdrawn: 0 } });
  cache.setQueryData(keyOf("queue"), { running: [], waiting: [], asleep: [], up_next: [] });
  cache.setQueryData(keyOf("tasks"), { tasks: [], older: 0 });
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  const place = () => ({ size: wide ? "wide" : "compact", href: `${history.location.pathname}${history.location.search ?? ""}`, at: { here: "desk", ask: null }, trail: { list: "desk", listUrl: "/" }, entry: {} });
  const Page = () => <QueryClientProvider client={cache}><Place.Provider value={place()}>{wide ? <>{listed ? <DeskList /> : null}<DeskDrawer /></> : <DeskPage />}</Place.Provider></QueryClientProvider>;
  const redraw = () => act(async () => root.render(<Page />));
  await redraw();
  // The page follows the address as the app's router would: each move draws it again.
  const stop = history.subscribe(() => { queueMicrotask(() => root.render(<Page />)); });
  t.after(async () => {
    stop();
    await act(async () => root.unmount());
    document.body.removeChild(host);
    cache.clear();
    history.push("/");
  });
  // The first card takes no tap for 600 ms.
  await wait(650);
  return { host, redraw };
}

test("two taps 250 ms apart on Done mark one to-do done: the next card's dock, and its keys, take no tap for 600 ms", PRESSED, async (t) => {
  const { sent } = serve(t);
  const items = [todo(5, "Call the bank"), todo(6, "Renew the domain"), todo(7, "Book the room")];
  const { host } = await draw(t, deskOf(items), "/?card=todo%3A5");
  await press(host.querySelector(".card .tdock button.act"));
  await wait(0);
  assert.match(host.querySelector("#card-q").textContent, /Renew the domain/, "the deck moved on");
  assert.equal(document.activeElement, host.querySelector("#card-q"), "the new card's title takes the focus, not the body");
  await wait(250);
  await press(host.querySelector(".card .tdock button.act"));
  await act(async () => { deskKey({ key: "l", repeat: false }); });
  const writes = () => sent.filter(([, path]) => path.startsWith("/api/todos") || path === "/api/snooze").map(([, path]) => path);
  assert.deepEqual(writes(), ["/api/todos/5/done"], "the second tap and a key on the new card press nothing");
  await wait(400);
  await press(host.querySelector(".card .tdock button.act"));
  assert.deepEqual(writes(), ["/api/todos/5/done", "/api/todos/6/done"], "after 600 ms it takes the tap");
});

test("Send takes the first tap: with the focus moved to Send, one press sends the written answer once", PRESSED, async (t) => {
  const { sent } = serve(t);
  const items = [askItem(3, "Which cluster?")];
  const { host } = await draw(t, deskOf(items), "/?card=ask%3A3", [ask(3, "Which cluster?")], true);
  await press([...host.querySelectorAll(".cmore button")].find((button) => button.textContent === "Write an answer"));
  const field = host.querySelector("#deck-draft");
  assert.equal(document.activeElement, field);
  await act(async () => answers.set({ ...answers.get(), drafts: new Map([[3, "staging-c"]]) }));
  const send = host.querySelector(".writeform button[type=\"submit\"]");
  // A press moves the focus from the field to Send, inside the form.
  send.focus();
  await act(async () => host.querySelector(".writeform").dispatchEvent({ type: "submit", bubbles: true, cancelable: true, preventDefault() { this.defaultPrevented = true; }, stopPropagation() {} }));
  assert.deepEqual(sent.filter(([, path]) => path === "/api/asks/3/answer").map(([, , body]) => body.text), ["staging-c"]);
});

test("a late reply leaves the focus on the card the person moved to, and its strip waits above that card with its own Undo", PRESSED, async (t) => {
  const { sent, answer } = serve(t, ["/api/asks/3/answer"]);
  const items = [askItem(3, "Which cluster?"), askItem(8, "Which region?")];
  const asks = [ask(3, "Which cluster?"), ask(8, "Which region?", { options: ["eu", "us"], recommendation: "eu" })];
  const { host } = await draw(t, deskOf(items), "/?card=ask%3A3", asks);
  await press(host.querySelector('.card .card-opts [data-answer="0"]'));
  assert.equal(sent.length, 1);
  await act(async () => history.push("/?card=ask%3A8"));
  await wait(650);
  const theirs = host.querySelector('.card .card-opts [data-answer="0"]');
  assert.equal(theirs.getAttribute("aria-disabled"), "true", "while an answer is sending, the next card's options look disabled");
  theirs.focus();
  const due = new Date(Date.now() + 5000).toISOString();
  await answer("/api/asks/3/answer", 200, { ok: "held", ask: { ...asks[0], pending: { call: sent[0][2].call, answer: "a", by: "serve", due, left_ms: 5000 } } });
  await wait(0);
  assert.equal(document.activeElement, host.querySelector('.card .card-opts [data-answer="0"]'), "the focus stays on the option the person is on, so Enter cannot undo the earlier answer");
  assert.equal(host.querySelectorAll(".dstrip .sent").length, 1, "the earlier answer's strip, above this card");
  assert.equal(host.querySelector('.card .card-opts [data-answer="0"]').getAttribute("aria-disabled"), null, "and this card's options work again");
});

test("an answer that fails after the person moved on says so above the card they are on, with the way back", PRESSED, async (t) => {
  const { answer } = serve(t, ["/api/asks/3/answer"]);
  const items = [askItem(3, "Which cluster?"), askItem(8, "Which region?")];
  const { host } = await draw(t, deskOf(items), "/?card=ask%3A3", [ask(3, "Which cluster?"), ask(8, "Which region?")]);
  await press(host.querySelector('.card .card-opts [data-answer="0"]'));
  await act(async () => history.push("/?card=ask%3A8"));
  await answer("/api/asks/3/answer", 500, { error: "the state is locked" });
  const lost = host.querySelector(".deck .lost");
  assert.ok(lost, "a line above the card");
  assert.match(lost.textContent, /Your answer to “Which cluster\?” did not go: .*the state is locked/);
  assert.equal(lost.querySelector("a").getAttribute("href"), "/?card=ask%3A3");
  await act(async () => history.push("/?card=ask%3A3"));
  await act(async () => history.push("/?card=ask%3A8"));
  assert.equal(host.querySelector(".deck .lost"), null, "once its card showed again, the line is gone");
});

test("two answers held at once each keep their strip and Undo, and a card's own held answer shows once", PRESSED, async (t) => {
  serve(t);
  const due = new Date(Date.now() + 4000).toISOString();
  const held = (id, answer) => ({ call: `c${id}`, answer, by: "serve", due, left_ms: 4000 });
  const items = [askItem(3, "Which cluster?"), askItem(8, "Which region?"), todo(5, "Call the bank")];
  const asks = [ask(3, "Which cluster?", { pending: held(3, "a") }), ask(8, "Which region?", { pending: held(8, "b") })];
  const { host } = await draw(t, deskOf(items), "/?card=todo%3A5", asks);
  assert.equal(host.querySelectorAll(".dstrip .sent").length, 2);
  await act(async () => history.push("/?card=ask%3A3"));
  assert.equal(host.querySelectorAll(".card .sent").length, 1, "one strip on its own card");
  assert.equal(host.querySelectorAll(".dstrip .sent").length, 1, "and the other ask's above it");
});

test("words being written stay, to copy, once someone else answers the ask", PRESSED, async (t) => {
  serve(t);
  const items = [askItem(3, "Which cluster?"), todo(5, "Call the bank")];
  const { host, redraw } = await draw(t, deskOf(items), "/?card=ask%3A3", [ask(3, "Which cluster?")], true);
  await press([...host.querySelectorAll(".cmore button")].find((button) => button.textContent === "Write an answer"));
  await act(async () => answers.set({ ...answers.get(), drafts: new Map([[3, "use staging-c, the others are full"]]) }));
  cache.setQueryData(keyOf("desk"), deskOf([items[1]]));
  cache.setQueryData(keyOf("asks"), { asks: [ask(3, "Which cluster?", { state: "answered", answer: "b", answered_by: "agent:lead", answered_at: new Date().toISOString() })], bands: [], older: { answered: 0, withdrawn: 0 } });
  await redraw();
  assert.match(host.querySelector(".gone").textContent, /Answered: b\./);
  assert.equal(host.querySelector(".keptdraft textarea").value, "use staging-c, the others are full");
});

test("a press on a ladder cell keeps the focus on the cell, and the caught-up page beside it stays the same page", PRESSED, async (t) => {
  serve(t);
  const alarm = { kind: "failed", id: 1, task: 1, key: "ENG-1", what: "Tests failed", since: "2026-11-25T07:00:00Z", priority: "alarm", turn: you };
  const items = [alarm, askItem(12, "Pick a name")];
  const { host } = await draw(t, deskOf(items), "/?card=ask%3A12&list=all", [ask(12, "Pick a name")], true, true);
  const cell = (list) => host.querySelector(`nav.rungs a[href="/?list=${list}"]`);
  const moveTo = async (list) => {
    cell(list).focus();
    await act(async () => history.push(`/?list=${list}`));
    await wait(0);
  };
  await moveTo("decide");
  assert.equal(document.activeElement, cell("decide"), "the reader's turn gives way to the caught-up page, and the focus stays on the cell");
  const page = host.querySelector(".drawer .dquiet");
  assert.match(page.querySelector(".dhero").textContent, /^2 turns wait on you now\.$/);
  await moveTo("limits");
  assert.equal(document.activeElement, cell("limits"), "an empty list keeps the focus on its cell too");
  assert.equal(host.querySelector(".drawer .dquiet"), page, "a move between lists keeps the same page: no redraw, no flash, no lost scroll");
  assert.match(page.querySelector(".dhero").textContent, /^2 turns wait on you now\.$/, "an empty list says what waits elsewhere");
});

test("the reader counts and J step through the rows in the order the list shows them", PRESSED, async (t) => {
  serve(t);
  const alarm = (id, what) => ({ kind: "failed", id, task: id, key: `ENG-${id}`, what, since: "2026-11-25T07:00:00Z", priority: "alarm", turn: you });
  const read = (id, question) => ({ ...askItem(id, question), priority: "warning" });
  // An order that interleaves the bands: the list draws each band in the order it came.
  const items = [alarm(1, "Tests failed"), read(11, "Read the plan"), alarm(2, "Disk full"), askItem(12, "Pick a name"), todo(13, "Call the bank"), askItem(14, "Pick a port"), alarm(3, "Deploy red"), askItem(15, "Pick a cursor"), read(16, "Read the diff")];
  const asks = [ask(11, "Read the plan", { approves_plan: true }), ask(12, "Pick a name"), ask(14, "Pick a port"), ask(15, "Pick a cursor"), ask(16, "Read the diff", { options: [] })];
  const { host } = await draw(t, deskOf(items), "/?list=all", asks);
  const rows = [...host.querySelectorAll("a.turnrow")].map((row) => decodeURIComponent(row.getAttribute("href")).replace("/?card=", ""));
  assert.deepEqual(rows, ["failed:1", "failed:2", "failed:3", "ask:11", "ask:12", "ask:14", "ask:15", "ask:16", "todo:13"]);
  await act(async () => history.push(`/?card=${encodeURIComponent(rows[5])}`));
  await wait(0);
  assert.equal(host.querySelector(".rbar .pos").textContent, "6 of 9", "the sixth row is the sixth turn");
  const next = host.querySelector('.rbar a[aria-label="Next turn (J)"]');
  assert.equal(decodeURIComponent(next.getAttribute("href")), `/?card=${rows[6]}`, "J opens the seventh row");
});

test("Seen holds the stopped task's mark for 5 s and moves on, its strip's Undo withdraws it, and a refused Seen says why", PRESSED, async (t) => {
  const { sent, answer } = serve(t, ["/api/ack"]);
  const failed = (id, what) => ({ kind: "failed", id, task: id, key: `ENG-${id}`, what, since: "2026-11-25T07:00:00Z", priority: "alarm", mark: `m${id}`, turn: you });
  const { host } = await draw(t, deskOf([failed(1, "Tests failed"), failed(2, "Disk full")]), "/?card=failed%3A1", [], true);
  await press(host.querySelector('.tdock [data-action="seen"]'));
  const [method, path, body] = sent.at(-1);
  assert.deepEqual([method, path, body.kind, body.id, body.mark, body.hold_ms], ["POST", "/api/ack", "failed", 1, "m1", 5000], "the press holds the mark the person saw");
  assert.match(body.call, /^[0-9a-f-]{36}$/);
  await answer("/api/ack", 200, { ok: "held" });
  await wait(0);
  assert.match(host.querySelector("#card-q").textContent, /Task ENG-2/, "the reader moved on; the turn stays in its band");
  const strip = host.querySelector(".dstrip [data-held]");
  assert.match(strip.textContent, /Seen Task ENG-1\. Applies in 5 s\./);
  await press(strip.querySelector(".btn"));
  await wait(0);
  assert.deepEqual(sent.at(-1).slice(0, 2), ["DELETE", `/api/ack/${body.call}`], "Undo withdraws the held Seen");
  assert.match(host.querySelector("#card-q").textContent, /Task ENG-1/, "Undo opens the turn again");
  await wait(650);
  await press(host.querySelector('.tdock [data-action="seen"]'));
  await answer("/api/ack", 422, { error: "it came back as a new alarm" });
  assert.match(host.querySelector(".tdock .acts-note").textContent, /Not marked seen: it came back as a new alarm\./, "the server's sentence under the dock");
  assert.match(host.querySelector("#card-q").textContent, /Task ENG-1/, "a refused Seen moves nothing");
});

test("Quiet 1 h stops every notification, End quiet takes it back, and a double tap ends nothing", PRESSED, async (t) => {
  const { sent } = serve(t);
  const desk = deskOf([todo(5, "Call the bank")]);
  const { host } = await draw(t, desk, "/?list=all");
  const quiet = () => host.querySelector('[data-action="quiet"]');
  assert.equal(quiet().textContent, "Quiet 1 h");
  await press(quiet());
  assert.deepEqual(sent.filter(([, path]) => path === "/api/quiet").map(([, , body]) => body), [{ for: "1h" }]);
  await act(async () => cache.setQueryData(keyOf("desk"), { ...desk, revision: 5, quiet_until: "2026-11-25T11:00:00Z" }));
  await wait(0);
  assert.equal(quiet().textContent, "End quiet");
  assert.match(host.querySelector(".qline").textContent, /^Quiet until .+\. No notification, nothing hidden\.$/);
  await press(quiet());
  assert.equal(sent.filter(([, path]) => path === "/api/quiet").length, 1, "a second tap lands on End quiet within 600 ms and sends nothing");
  await wait(650);
  await press(quiet());
  assert.deepEqual(sent.filter(([, path]) => path === "/api/quiet").map(([, , body]) => body).at(-1), { off: true });
});
