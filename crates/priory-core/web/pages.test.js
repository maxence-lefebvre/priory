import { test } from "node:test";
import assert from "node:assert/strict";
import { backTo, pageTitle, taskRead, visitDue } from "./pages.js";

test("a detail page's back link names the list the person came from", () => {
  assert.deepEqual(backTo("/"), ["/", "Desk"]);
  assert.deepEqual(backTo("/?view=queue"), ["/?view=queue", "Desk"]);
  assert.deepEqual(backTo("/work?group=world"), ["/work?group=world", "Work"]);
  assert.deepEqual(backTo("/history?kind=ended"), ["/history?kind=ended", "History"]);
  assert.deepEqual(backTo("/index.html"), ["/index.html", "Desk"]);
});

test("a detail page opened first goes back to Work", () => {
  assert.deepEqual(backTo(null), ["/work", "Work"]);
  assert.deepEqual(backTo("/more"), ["/work", "Work"]);
});

test("each page has its own title, a task by its key", () => {
  const data = { tasks: [{ id: 7, key: "ENG-224" }, { id: 9, key: "linear:ENG-245" }], asks: [{ id: 3 }] };
  assert.equal(pageTitle("/", data), "Desk · Priory");
  assert.equal(pageTitle("/index.html", data), "Desk · Priory");
  assert.equal(pageTitle("/work?view=lane", data), "Work · Priory");
  assert.equal(pageTitle("/work/runbooks/4", data), "Runbooks · Priory");
  assert.equal(pageTitle("/review/acme/shop/12?file=a.rs", data), "Review of acme/shop#12 · Priory");
  assert.equal(pageTitle("/workflow", data), "Workflows · Priory");
  assert.equal(pageTitle("/tasks/7", data), "ENG-224 · Priory");
  assert.equal(pageTitle("/tasks/9", data), "ENG-245 · Priory");
  assert.equal(pageTitle("/tasks/8", data), "Task 8 · Priory");
  assert.equal(pageTitle("/asks/3", data), "Ask #3 · Priory");
  assert.equal(pageTitle("/batches/2", data), "Batch 2 · Priory");
  assert.equal(pageTitle("/batches/2", { ...data, batch: { id: 2, key: "ENG-9", title: "Invoice exports" } }), "Invoice exports · Priory", "a batch's tab says its heading");
  assert.equal(pageTitle("/batches/2", { ...data, batch: { id: 2, key: "linear:ENG-9", title: "" } }), "ENG-9 · Priory");
  assert.equal(pageTitle("/menu", data), "Settings · Priory");
  assert.equal(pageTitle("/menu/memories", data), "Memory candidates · Priory");
  assert.equal(pageTitle("/menu/appearance", data), "Appearance · Priory");
  assert.equal(pageTitle("/menu/notifications", data), "Notifications · Priory");
  assert.equal(pageTitle("/menu/workflows", data), "Workflows · Priory");
  for (const path of ["/menu/toString", "/menu/constructor", "/menu/__proto__"]) assert.equal(pageTitle(path, data), "Page not found · Priory", path);
  assert.equal(pageTitle("/menu/journals", data), "Journals · Priory");
  assert.equal(pageTitle("/menu/journals/nightly", data), "Journal of nightly · Priory");
  assert.equal(pageTitle("/terminals", data), "Page not found · Priory");
});

test("a title names the page the address renders", () => {
  const data = { tasks: [] };
  assert.equal(pageTitle("/tasks/nope", data), "Page not found · Priory");
  assert.equal(pageTitle("/batches/nope", data), "Page not found · Priory");
  assert.equal(pageTitle("/menu/other", data), "Page not found · Priory");
});

test("a refresh keeps the open ask's task drawn while it is read again, and the new body replaces it", () => {
  const first = taskRead(null, 16);
  assert.deepEqual(first, { task: { id: 16, body: null, error: null, stale: false }, read: true });
  const body = { id: 16, brief: "Brief", inbox: [], trace: [] };
  const kept = { ...first.task, body };
  assert.deepEqual(taskRead(kept, 16), { task: kept, read: false }, "an unchanged snapshot reads nothing");
  // A refresh with a changed snapshot marks the read stale.
  const again = taskRead({ ...kept, stale: true }, 16);
  assert.equal(again.read, true);
  assert.equal(again.task.body, body, "the drawer keeps its Brief, Inbox and Trace until the new body lands");
  assert.equal(again.task.stale, false, "the next repaint reads nothing more");
});

test("a task page keeps its body, so its Say box stays drawn through a refresh", () => {
  const body = { id: 2269, key: "ENG-2269", state: "asleep" };
  const { task } = taskRead({ id: 2269, body, stale: true, error: null }, 2269);
  assert.ok(task.body, "the page never falls back to Loading task while it re-reads");
});

test("another ask or task page starts empty", () => {
  const { task, read } = taskRead({ id: 16, body: { id: 16 }, stale: false }, 17);
  assert.equal(read, true);
  assert.equal(task.body, null);
});

test("an ask's title survives an address that does not decode", () => {
  assert.equal(pageTitle("/asks/%E0%A4%A", { tasks: [] }), "Ask #%E0%A4%A · Priory");
});

test("a task page records its visit once a read from after it opened lands on a shown tab", () => {
  const since = 1000;
  assert.equal(visitDue(since, 400, true), false, "a read from the cache, older than the page");
  assert.equal(visitDue(since, 0, true), false, "no read yet");
  assert.equal(visitDue(since, 1200, false), false, "a hidden tab waits until it is shown");
  assert.equal(visitDue(since, 1200, true), true, "a fresh read on a shown tab");
});
