// Draws the places that answer an ask with React's client renderer, and presses them as a person
// does: Z takes back this tab's last held answer, and every option follows one tap rule.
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
// The answer sheet opens in the page's own dialog.
const dialog = document.body.appendChild(Object.assign(document.createElement("dialog"), { open: false, showModal() { this.open = true; }, close() { this.open = false; } }));
dialog.id = "answer";
const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClientProvider } = await import("@tanstack/react-query");
const { cache } = await import("../data.js");
const { keyOf } = await import("../queries.js");
const { Place } = await import("./place.js");
const { DeskPage, deskKey } = await import("./Desk.jsx");
const { AskDock, AskPage, answers, asksKey } = await import("./Asks.jsx");
const { taskKey } = await import("./TaskPage.jsx");
const { history } = await import("../router.js");
const { useAsks } = await import("../hooks/useData.js");
const { shortcut } = await import("../shortcuts.js");
globalThis.window = document.defaultView;

const you = { party: "you", why: "a turn" };
const askItem = (id) => ({ kind: "ask", id, task: id, key: `ENG-${id}`, step: "implement", what: `Q${id}`, question: `Q${id}`, since: "2026-11-25T09:00:00Z", priority: "ask", turn: you });
const ask = (id, extra = {}) => ({ id, task: id, key: `ENG-${id}`, step: "implement", state: "open", revision: 1, since: "2026-11-25T09:00:00Z", question: `Q${id}`, options: [`a${id}`, `b${id}`], recommendation: `a${id}`, ...extra });
const PRESSED = { timeout: 20_000 };
const wait = (ms) => act(() => new Promise((resolve) => setTimeout(resolve, ms)));
const press = (node) => act(async () => node.click());
const key = (handler, name) => act(async () => { handler({ key: name, repeat: false, target: document.body, preventDefault() {} }); });
const reply = (status, body = {}) => ({ ok: status >= 200 && status < 300, status, headers: { get: () => null }, json: async () => body });
const listed = (id) => cache.getQueryData(keyOf("asks")).asks.find((each) => each.id === id);
// A task's dock for ask `id`, as the task page draws it from the listing.
const Docked = ({ id }) => {
  const found = useAsks().data?.asks.find((each) => each.id === id);
  return found ? <AskDock ask={found} /> : null;
};

// A daemon of the page's writes: an answer with hold_ms is held 5 s, a DELETE withdraws it, any
// other answer applies. A write whose path starts with one in `late` waits for the test's reply.
function serve(t, late = []) {
  const sent = [];
  const waiting = new Map();
  const fetched = globalThis.fetch;
  globalThis.fetch = (path, init = {}) => {
    if (!init.method) return new Promise(() => {});
    const body = JSON.parse(init.body ?? "null");
    sent.push([init.method, path, body]);
    const before = listed(Number(path.split("/")[3]));
    const out = init.method === "DELETE" ? { ok: "withdrawn", ask: { ...before, pending: null } }
      : body?.hold_ms ? { ok: "held", ask: { ...before, pending: { call: body.call, answer: body.option, by: "serve", due: new Date(Date.now() + body.hold_ms).toISOString(), left_ms: body.hold_ms } } }
        : { ok: "answered", ask: { ...before, state: "answered", answer: body?.option } };
    if (!late.some((prefix) => path.startsWith(prefix))) return Promise.resolve(reply(200, out));
    return new Promise((resolve) => waiting.set(path, (status, answer) => resolve(reply(status, answer))));
  };
  t.after(() => { globalThis.fetch = fetched; });
  const writes = (method) => sent.filter((one) => one[0] === method && one[1].startsWith("/api/asks/"));
  return { sent, writes, answer: (path, status, body) => act(async () => { waiting.get(path)(status, body); await new Promise((resolve) => setTimeout(resolve, 0)); }) };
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
  // New options take no tap for 600 ms.
  await wait(650);
  return host;
}

// Answers each ask's first option on its Desk card, in the order given.
async function answerOnDesk(t, ids, late) {
  const server = serve(t, late);
  const host = await draw(t, () => <DeskPage />, `/?card=ask%3A${ids[0]}`, [3, 8, 12].map((id) => ask(id)));
  for (const [at, id] of ids.entries()) {
    if (at) {
      await act(async () => history.push(`/?card=ask%3A${id}`));
      await wait(650);
    }
    await press(host.querySelector('.card .card-opts [data-answer="0"]'));
    await wait(0);
  }
  const calls = new Map(server.writes("POST").map(([, path, body]) => [path.split("/")[3], body.call]));
  return { host, ...server, calls };
}

const spoken = (host) => [...host.querySelectorAll("[role=status]")].map((line) => line.textContent).join(" ");
const undone = (writes) => writes("DELETE").map(([, path]) => path.split("/")[3]);
const marked = (host) => [...host.querySelectorAll(".sent")].filter((strip) => strip.querySelector('[aria-keyshortcuts="Z"]')).map((strip) => strip.getAttribute("data-ask"));

for (const order of [[3, 8], [8, 3]]) {
  test(`Z takes back the answer given last, ${order.join(" then ")}, and a second Z the one before`, PRESSED, async (t) => {
    const { host, writes, calls } = await answerOnDesk(t, order);
    assert.deepEqual(marked(host), [String(order[1])], "only the last answer's Undo shows Z");
    await key(deskKey, "z");
    await wait(0);
    assert.deepEqual(undone(writes), [String(order[1])]);
    assert.equal(writes("DELETE")[0][1], `/api/asks/${order[1]}/answer/${calls.get(String(order[1]))}`);
    assert.match(spoken(host), new RegExp(`Took back a${order[1]} to “Q${order[1]}”\\.`));
    assert.deepEqual(marked(host), [String(order[0])], "Z moves to the one before");
    await key(deskKey, "z");
    await wait(0);
    assert.deepEqual(undone(writes), order.toReversed().map(String));
  });
}

test("Z brings the card back with the focus on the option it took back, as a press of Undo does", PRESSED, async (t) => {
  const { host } = await answerOnDesk(t, [3]);
  assert.equal(document.activeElement, host.querySelector("#card-q"), "the answer moved the focus to the next card's title");
  await key(deskKey, "z");
  await wait(50);
  assert.equal(history.location.search, "?card=ask%3A3");
  assert.equal(document.activeElement, host.querySelector('.card .card-opts [data-answer="0"]'), "the focus is on a3, not the page");
});

test("three held answers: Z, Z and Z take them back newest first, and a fourth Z takes nothing", PRESSED, async (t) => {
  const { writes } = await answerOnDesk(t, [12, 3, 8]);
  for (let at = 0; at < 4; at += 1) {
    await key(deskKey, "z");
    await wait(0);
  }
  assert.deepEqual(undone(writes), ["8", "3", "12"]);
});

test("a hold that ends between Z and its request says the answer went, and takes back no other", PRESSED, async (t) => {
  const { host, writes, answer } = await answerOnDesk(t, [3, 8], ["/api/asks/8/answer/"]);
  await key(deskKey, "z");
  const [[, path]] = writes("DELETE");
  await answer(path, 409, { error: "applied", ask: { ...ask(8), state: "answered", answer: "a8" } });
  await wait(0);
  assert.deepEqual(undone(writes), ["8"]);
  assert.equal(answers.get().notices.get(8), "Too late to undo: a8 was sent.");
  assert.deepEqual(marked(host), ["3"], "the next Z takes back 3, which is still held");
});

test("an answer another tab, a phone or autopilot holds is never what Z presses, and keeps its own Undo", PRESSED, async (t) => {
  const { writes } = serve(t);
  const theirs = { call: "c-elsewhere", answer: "b8", by: "auto", due: new Date(Date.now() + 5000).toISOString(), left_ms: 5000 };
  const host = await draw(t, () => <DeskPage />, "/?card=ask%3A3", [ask(3), ask(8, { pending: theirs })]);
  assert.deepEqual(marked(host), []);
  await key(deskKey, "z");
  assert.deepEqual(writes("DELETE"), [], "no answer of this tab is held");
  await press(host.querySelector('.card .card-opts [data-answer="0"]'));
  await wait(0);
  await key(deskKey, "z");
  await key(deskKey, "z");
  assert.deepEqual(undone(writes), ["3"]);
  await press(host.querySelector('.sent[data-ask="8"] .btn'));
  assert.equal(writes("DELETE")[1][1], "/api/asks/8/answer/c-elsewhere");
});

test("Z typed into a field types a letter and takes nothing back", PRESSED, async (t) => {
  const { host, writes } = await answerOnDesk(t, [3]);
  const field = host.appendChild(document.createElement("textarea"));
  const typed = (target) => act(async () => shortcut({ key: "z", target, repeat: false, preventDefault() {} }, { at: {}, rows: [], onBody: true, go() {}, add() {}, find: () => false, help() {}, keys: deskKey }));
  await typed(field);
  assert.deepEqual(writes("DELETE"), []);
  await typed(document.body);
  assert.deepEqual(undone(writes), ["3"], "on the page, Z takes it back");
});

test("Z on an ask's page and on a task's page takes back that page's held answer", PRESSED, async (t) => {
  const { writes } = serve(t);
  const host = await draw(t, () => <AskPage id="3" />, "/asks/3", [ask(3)], { here: "asks" });
  await press(host.querySelector('.opts [data-answer="1"]'));
  await wait(0);
  assert.equal(history.location.pathname, "/asks/3", "a held answer stays on its page, with its Undo");
  await key(asksKey, "z");
  await wait(0);
  assert.deepEqual(undone(writes), ["3"]);
  assert.match(host.textContent, /Took back b3 to “Q3”\./);
  await act(async () => history.push("/tasks/8"));
  const dock = host.appendChild(document.createElement("div"));
  const root = createRoot(dock);
  cache.setQueryData(keyOf("asks"), { ...cache.getQueryData(keyOf("asks")), asks: [listed(3), ask(8)] });
  await act(async () => root.render(<QueryClientProvider client={cache}><Docked id={8} /></QueryClientProvider>));
  t.after(() => act(async () => root.unmount()));
  await wait(650);
  await press(dock.querySelector('.card-opts [data-answer="0"]'));
  await wait(0);
  await key(taskKey, "z");
  assert.deepEqual(undone(writes), ["3", "8"]);
});

// Every place that draws an ask's options, and how to reach its option `index`.
const DRAWERS = [
  ["the Desk's card", () => <DeskPage />, (id) => `/?card=ask%3A${id}`, "desk", "compact", (host, index) => host.querySelector(`.card .card-opts [data-answer="${index}"]`)],
  ["a task's dock", (id) => <Docked id={id} />, () => "/tasks/1", "tasks", "compact", (host, index) => host.querySelector(`.card-opts [data-answer="${index}"]`)],
  ["an ask's page", (id) => <AskPage id={String(id)} />, (id) => `/asks/${id}`, "asks", "wide", (host, index) => host.querySelector(`.opts [data-answer="${index}"]`)],
  ["the phone's answer bar", (id) => <AskPage id={String(id)} />, (id) => `/asks/${id}`, "asks", "compact", (host) => host.querySelector("#bar-answer")],
  ["the answer sheet", (id) => <AskPage id={String(id)} />, (id) => `/asks/${id}`, "asks", "compact", (host, index) => dialog.querySelector(`.opts [data-answer="${index}"]`), async (host) => {
    await press([...host.querySelectorAll(".abar button")].find((button) => /options/.test(button.textContent)));
    await wait(650);
  }],
];

test("every place that draws options sends a holdable answer on one tap with the hold, and any other on two taps without it", { timeout: 60_000 }, async (t) => {
  for (const [name, part, href, here, size, option, open] of DRAWERS) {
    for (const [kind, extra, taps, hold] of [["holdable", {}, 1, 5000], ["irreversible", { risk: ["irreversible"] }, 2, undefined]]) {
      await t.test(`${name}, ${kind}`, async (each) => {
        const { writes } = serve(each);
        const asks = [ask(5, extra)];
        const host = await draw(each, () => part(5), href(5), asks, { here, size });
        await open?.(host);
        await press(option(host, 0));
        assert.deepEqual(writes("POST").length, taps === 1 ? 1 : 0, "the first tap");
        if (taps === 2) {
          // A second tap within 250 ms is a double tap's, which confirms nothing.
          await wait(300);
          await press(option(host, 0));
          assert.equal(writes("POST").length, 1, "the second tap");
        }
        assert.equal(writes("POST")[0][2].hold_ms, hold);
        await wait(0);
        assert.equal(Boolean(host.querySelector(".sent .btn") ?? dialog.querySelector(".sent .btn")), taps === 1, "a held answer shows its Undo");
        dialog.close();
        dialog.textContent = "";
      });
    }
  }
});
