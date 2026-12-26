import { test } from "node:test";
import assert from "node:assert/strict";
import { placed } from "./frame.js";
import { START, VIEW, answered, entered, findLocal, isEnter, itemKey, localItems, released, rows, selectedAt, serverItem, typed, viewed, wordsOf } from "./search.js";

const LAYOUT = placed({ tabs: ["desk", "tasks", "queue"].map((panel) => ({ panel })) });
const task = (id, title, party = "agent") => ({ kind: "task", task: id, key: `linear:ENG-${id}`, title, state: "running", href: `/tasks/${id}`, turn: { party, why: "" }, passage: [] });
const list = (state, text, desk) => rows(state.answered ? state.results.map((result) => serverItem(result, wordsOf(text))) : [], findLocal(localItems({ layout: LAYOUT, desk }), text));

test("Enter waits for the newest text's reply and opens its first row once it lands, not a row of the previous text", () => {
  const shown = answered(typed(START, "export", true), 1, { results: [task(5, "Export the orders")] });
  const asking = typed(shown, "ENG-281", true);
  let view = viewed(VIEW, { type: "type", text: "ENG-281" });
  const before = list(asking, "ENG-281");
  assert.equal(before[0].href, "/tasks/5", "the previous text's task still shows while the new one is asked");
  const enter = entered(view, asking, before);
  assert.deepEqual(enter, { hold: true });
  view = viewed(view, { type: "hold" });
  assert.equal(released(view, asking, before), null, "nothing opens while the reply is out");
  const landed = answered(asking, asking.seq, { results: [task(281, "Add the quota model")] });
  assert.equal(released(view, landed, list(landed, "ENG-281")).pick.href, "/tasks/281");
});

test("Enter on a cold search waits, and new text, Esc or a close drops a held Enter", () => {
  const asking = typed(START, "refund", true);
  const view = viewed(viewed(VIEW, { type: "type", text: "refund" }), { type: "hold" });
  assert.deepEqual(entered(viewed(VIEW, { type: "type", text: "refund" }), asking, list(asking, "refund")), { hold: true }, "a fast Enter does not open the Add sheet");
  for (const action of [{ type: "type", text: "refunds" }, { type: "close" }]) assert.equal(viewed(view, action).held, false);
});

test("Enter opens at once a row the person moved to, or a page whose name starts with the text", () => {
  const shown = answered(typed(START, "export", true), 1, { results: [task(5, "Export the orders"), task(6, "Export the refunds")] });
  const asking = typed(shown, "export r", true);
  const now = list(asking, "export r");
  let view = viewed(VIEW, { type: "type", text: "export r" });
  view = viewed(view, { type: "move", step: 1, list: now });
  assert.deepEqual(entered(view, asking, now), { pick: now[1] });
  const queue = typed(shown, "queue", true);
  const queued = list(queue, "queue");
  assert.equal(queued[0].href, "/queue");
  assert.deepEqual(entered(viewed(VIEW, { type: "type", text: "queue" }), queue, queued), { pick: queued[0] });
});

test("the selection follows its row when results land or the desk refreshes, and falls back to the first row once it is gone", () => {
  const desk = { items: [{ kind: "memories", candidates: [{ id: "c1", name: "release notes", description: "" }] }] };
  const asking = typed(START, "re", true);
  const before = list(asking, "re", desk);
  let view = viewed(VIEW, { type: "type", text: "re" });
  const memory = before.findIndex((item) => item.group === "Memories");
  for (let step = 0; step < memory; step += 1) view = viewed(view, { type: "move", step: 1, list: before });
  assert.equal(before[selectedAt(view, before)].group, "Memories");
  const landed = answered(asking, asking.seq, { results: [task(1, "Retry the refunds"), task(2, "Reindex")] });
  const after = list(landed, "re", desk);
  assert.equal(after[selectedAt(view, after)].group, "Memories", "the tasks landing above it do not move the selection");
  assert.equal(selectedAt(view, list(landed, "re", { items: [] })), 0);
});

test("the filter goes back to Everything when the text changes and when the search opens", () => {
  const ended = viewed(viewed(VIEW, { type: "type", text: "export" }), { type: "filter", filter: "ended" });
  assert.equal(ended.filter, "ended");
  assert.equal(viewed(ended, { type: "type", text: "queue" }).filter, "all");
  assert.equal(viewed(ended, { type: "open" }).filter, "all");
  assert.equal(viewed(ended, { type: "open" }).text, "export", "the text stays over a close and a reopen");
});

test("two rows never share a key: two memories of one name, and an old page name beside the page it moved to", () => {
  const desk = { items: [{ kind: "memories", candidates: [{ id: "c1", name: "deploys", description: "" }, { id: "c2", name: "deploys", description: "" }] }] };
  const items = localItems({ layout: placed({ tabs: ["desk", "history"].map((panel) => ({ panel })) }), desk, journals: { journals: [{ trigger: "deploys" }] }, reports: [{ task: 1, greeting: "deploys" }] });
  const keys = items.map(itemKey);
  assert.equal(new Set(keys).size, keys.length, keys.join(", "));
  const found = rows([serverItem(task(1, "deploys"), ["deploys"]), serverItem({ ...task(2, "deploys"), href: "/tasks/2" }, ["deploys"])], findLocal(items, "deploys")).map(itemKey);
  assert.equal(new Set(found).size, found.length);
});

test("Enter that ends an input method's composition opens nothing", () => {
  assert.equal(isEnter({ key: "Enter" }), true);
  assert.equal(isEnter({ key: "Enter", isComposing: true }), false);
  assert.equal(isEnter({ key: "Enter", keyCode: 229 }), false);
  assert.equal(isEnter({ key: "a" }), false);
});

test("after a 503, Enter opens no task of the previous text, unless the person moved to it, and a held Enter drops", () => {
  const shown = answered(typed(START, "export", true), 1, { results: [task(5, "Export the orders")] });
  const asking = typed(shown, "ENG-281", true);
  const busy = answered(asking, asking.seq, { status: 503 });
  const now = list(busy, "ENG-281");
  assert.equal(now[0].href, "/tasks/5", "the kept task of export still shows");
  const view = viewed(VIEW, { type: "type", text: "ENG-281" });
  assert.equal(entered(view, busy, now), null);
  assert.deepEqual(released(viewed(view, { type: "hold" }), busy, now), { drop: true, note: null }, "the busy line stays");
  assert.deepEqual(entered(viewed(view, { type: "move", step: 0, list: now }), busy, now), { pick: now[0] });
});

test("a held Enter never opens Add: after an empty reply, a 500, a lost connection or a cold 503 it drops and says why", () => {
  const asking = typed(START, "refund", true);
  const held = viewed(viewed(VIEW, { type: "type", text: "refund" }), { type: "hold" });
  const empty = answered(asking, asking.seq, { results: [] });
  assert.deepEqual(released(held, empty, list(empty, "refund")), { drop: true, note: "Nothing found to open. Press Enter again to add it as a task." });
  for (const reply of [{ status: 500, message: "the server answered 500" }, { status: 0, message: "the connection dropped" }, { status: 503 }]) {
    const settled = answered(asking, asking.seq, reply);
    assert.deepEqual(released(held, settled, list(settled, "refund")), { drop: true, note: null }, JSON.stringify(reply));
  }
  const fresh = viewed(VIEW, { type: "type", text: "refund" });
  assert.equal(entered(fresh, empty, list(empty, "refund")).pick.act, "add", "once settled, a new Enter on the Add row it shows opens it");
  const offline = typed(START, "refund", false);
  assert.equal(entered(fresh, offline, list(offline, "refund")).pick.act, "add", "offline the Add row shows at once, so Enter may open it");
});

test("Enter opens the row the pointer selected, not the page the text names, and waits for it while a reply is out", () => {
  const settled = answered(typed(START, "queue", true), 1, { results: [task(9, "Drain the queue")] });
  const now = list(settled, "queue");
  assert.equal(now[0].href, "/queue", "the Queue page ranks first");
  const pointed = viewed(viewed(VIEW, { type: "type", text: "queue" }), { type: "point", key: itemKey(now.find((item) => item.href === "/tasks/9")) });
  assert.equal(entered(pointed, settled, now).pick.href, "/tasks/9");
  const asking = typed(settled, "queue", true);
  const out = list(asking, "queue");
  assert.deepEqual(entered(pointed, asking, out), { hold: true });
  const landed = answered(asking, asking.seq, { results: [task(9, "Drain the queue")] });
  assert.equal(released(viewed(pointed, { type: "hold" }), landed, list(landed, "queue")).pick.href, "/tasks/9");
});
