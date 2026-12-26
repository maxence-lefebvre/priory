import { test } from "node:test";
import assert from "node:assert/strict";
import { placed } from "./frame.js";
import { START, answered, filterCounts, findLocal, localItems, marked, rows, serverItem, slow, statusLine, typed } from "./search.js";

const LAYOUT = placed({ tabs: ["desk", "tasks", "workflow"].map((panel) => ({ panel })) });
const TASK = { kind: "task", task: 7, key: "linear:ENG-7", title: "Export invoices", state: "running", href: "/tasks/7", turn: { party: "agent", why: "implement, run 3" }, passage: [{ text: "renders the ", match: false }, { text: "invoice", match: true }, { text: " row", match: false }] };

test("an older reply never replaces a newer one, and a newer search keeps the last results until it answers", () => {
  const first = typed(START, "inv", true);
  const second = typed(first, "invoice", true);
  assert.equal(second.status, "asking");
  const late = answered(second, first.seq, { results: [TASK] });
  assert.equal(late, second, "the reply to inv arrived after invoice was asked");
  const done = answered(second, second.seq, { results: [TASK] });
  assert.deepEqual([done.status, done.answered, done.results.length], ["idle", "invoice", 1]);
  const third = typed(done, "invoices", true);
  assert.equal(third.results.length, 1, "what the person reads stays while the next search runs");
});

test("a slow search says so, a 503 keeps the last results, and a failure says why and keeps the text", () => {
  const done = answered(typed(START, "invoice", true), 1, { results: [TASK] });
  const asking = typed(done, "invoices", true);
  assert.equal(slow(asking, asking.seq - 1), asking, "only the newest search is slow");
  assert.equal(statusLine(slow(asking, asking.seq)), "Still searching tasks…");
  const busy = answered(asking, asking.seq, { status: 503 });
  assert.deepEqual([busy.results, busy.answered], [[TASK], "invoice"]);
  assert.equal(statusLine(busy), 'The server is busy. These tasks are for "invoice".');
  const failed = answered(asking, asking.seq, { status: 400, message: "/api/search answered 400" });
  assert.deepEqual([failed.q, failed.results], ["invoices", []]);
  assert.equal(statusLine(failed), "Could not search tasks: /api/search answered 400. Pages and commands still show.");
});

test("offline, the search asks nothing and finds only what this device holds", () => {
  const offline = typed(START, "appear", false);
  assert.equal(offline.status, "offline");
  assert.equal(statusLine(offline), "Offline: pages and commands only. Tasks and the rest need the server.");
  const found = rows([], findLocal(localItems({ layout: LAYOUT }), "appear"));
  assert.deepEqual(found.map((item) => [item.group, item.title]), [["Settings", "Appearance"], ["Do", 'Add a task: "appear"']]);
});

test("a match is marked from the passage's spans, and a local title by the words typed, in any case", () => {
  const item = serverItem(TASK, ["invoices"]);
  assert.deepEqual(item.passage, TASK.passage);
  assert.deepEqual(item.spans, [{ text: "Export ", match: false }, { text: "invoices", match: true }]);
  assert.deepEqual(marked("Add a task", ["TASK".toLowerCase(), "a"]).filter((span) => span.match).map((span) => span.text), ["A", "a", "task"]);
  assert.equal(serverItem({ ...TASK, passage: [] }, []).passage, null, "a task found by its key alone has no passage");
  assert.equal(serverItem({ ...TASK, passage: [{ text: "Export ", match: false }, { text: "invoices", match: true }] }, []).passage, null, "a passage of the title alone is the title");
});

test("the rows come by group, tasks first and commands last, and a filter keeps its party's tasks and the commands", () => {
  const desk = { items: [{ kind: "ask", id: 4, task: null, what: "Rotate the invoice signing key" }, { kind: "ask", id: 5, task: 9, what: "invoice plan" }, { kind: "memories", candidates: [{ name: "invoice-format", description: "How invoices look" }] }] };
  const journals = { journals: [{ trigger: "invoice-sweep", summary: "3 sent" }] };
  const reports = [{ task: 21, greeting: "Invoices shipped", date: "2026-12-24" }];
  const server = [serverItem(TASK, ["invoice"]), serverItem({ ...TASK, task: 8, href: "/tasks/8", turn: { party: "you", why: "waits on you" } }, ["invoice"]), serverItem({ kind: "workflow", title: "invoice", href: "/menu/workflows", id: "invoice" }, ["invoice"])];
  const local = findLocal(localItems({ layout: LAYOUT, desk, journals, reports }), "invoice");
  const all = rows(server, local);
  assert.deepEqual(all.map((item) => item.group), ["Tasks", "Tasks", "Workflows", "Asks with no task", "Memories", "Journals", "Reports", "Do"]);
  assert.deepEqual(all.filter((item) => item.first).map((item) => item.first), [{ name: "Tasks", count: 2 }, { name: "Workflows", count: 1 }, { name: "Asks with no task", count: 1 }, { name: "Memories", count: 1 }, { name: "Journals", count: 1 }, { name: "Reports", count: 1 }, { name: "Do", count: 1 }]);
  assert.deepEqual(all.slice(3, 7).map((item) => item.href), ["/asks/4", "/menu/memories", "/journals/invoice-sweep", "/history?report=21"]);
  assert.deepEqual(filterCounts(server), { all: 2, yours: 1, running: 1, ended: 0 });
  assert.deepEqual(rows(server, local, "yours").map((item) => [item.group, item.href ?? item.act]), [["Tasks", "/tasks/8"], ["Do", "add"]]);
});

test("with nothing typed the search offers the pages, the settings and the commands", () => {
  const found = findLocal(localItems({ layout: LAYOUT }), "  ");
  assert.deepEqual(found.map((item) => item.title), ["Desk", "Tasks", "Flows", "Runbooks", "Journals", "Workflows", "Memories", "Factory menu", "Appearance", "Notifications", "Add a task", "Keyboard shortcuts"]);
  assert.equal(found.find((item) => item.title === "Flows").href, "/menu/workflows");
});
