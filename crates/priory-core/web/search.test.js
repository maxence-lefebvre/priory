import { test } from "node:test";
import assert from "node:assert/strict";
import { placed } from "./frame.js";
import { START, answered, filterCounts, findLocal, localItems, marked, pullAddress, reviewItems, rows, serverItem, slow, statusLine, typed, wordsOf } from "./search.js";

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

  const shown = answered(typed(START, "invoice", true), 1, { results: [{ kind: "task", title: "Export invoices" }] });
  assert.deepEqual(typed(shown, "invoice pdf", false).results, [], "tasks found online are not shown for a text the server never saw");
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
  assert.deepEqual(all.slice(3, 7).map((item) => item.href), ["/asks/4", "/menu/memories", "/journals/invoice-sweep", "/reports/21"]);
  assert.deepEqual(filterCounts(server), { all: 2, yours: 1, running: 1, ended: 0 });
  assert.deepEqual(rows(server, local, "yours").map((item) => [item.group, item.href ?? item.act]), [["Tasks", "/tasks/8"], ["Do", "add"]]);
});

test("with nothing typed the search offers the pages, the settings and the commands", () => {
  const found = findLocal(localItems({ layout: LAYOUT }), "  ");
  assert.deepEqual(found.map((item) => item.title), ["Desk", "Work", "Workflows", "Reports", "Runbooks", "Journals", "Memories", "Settings", "Appearance", "Factory", "Notifications", "Sign out", "Add a task", "Switch theme", "Keyboard shortcuts"]);
  assert.equal(found.find((item) => item.title === "Appearance").href, "/menu?group=appearance", "a setting opens its group of Settings");
  assert.equal(found.find((item) => item.title === "Workflows").href, "/menu/workflows", "the Workflows tab and Settings' Workflows are one page");
});

test("a page or setting is found by its old name, and says so", () => {
  const items = localItems({ layout: LAYOUT });
  const titled = (q) => findLocal(items, q).filter((item) => !item.act).map((item) => [item.title, item.meta]);
  assert.deepEqual(titled("settings"), [["Settings", undefined], ["Appearance", "Was Settings"], ["Notifications", "Was Settings"]]);
  assert.deepEqual(titled("set"), [["Settings", undefined], ["Appearance", "Was Settings"], ["Notifications", "Was Settings"]]);
  assert.deepEqual(titled("more"), [["Settings", "Was More"]]);
  assert.deepEqual(titled("factory menu"), [["Settings", "Was Factory menu"]]);
  assert.deepEqual(titled("inbox"), [["Unrouted events, in History", "Was Inbox"]]);
  assert.deepEqual(findLocal(items, "reports").filter((item) => !item.act).map((item) => [item.title, item.href]), [["Reports", "/reports"]], "Reports is a page again");
  assert.deepEqual(titled("costs"), [["Costs, in History", undefined]]);
  assert.deepEqual(titled("changed"), [["What changed, in History", undefined]]);
  assert.deepEqual(findLocal(items, "flows").filter((item) => !item.act).map((item) => [item.title, item.href]), [["Workflows", "/menu/workflows"]]);
  assert.deepEqual(findLocal(items, "inbox").filter((item) => !item.act).map((item) => item.href), ["/history?kind=unrouted"]);
});

test("a page whose name starts with the text comes before the tasks, and a task whose key does comes first of all", () => {
  const task = (id, title, party, key = `linear:ENG-${id}`) => serverItem({ kind: "task", task: id, key, title, state: "running", href: `/tasks/${id}`, turn: { party, why: "" }, passage: [] }, wordsOf("queue"));
  const local = findLocal(localItems({ layout: placed({ tabs: ["desk", "queue"].map((panel) => ({ panel })) }) }), "queue");
  const order = (server) => rows(server, local).map((item) => item.href ?? item.act);
  assert.deepEqual(order([task(1, "Drain the queue", "agent")]), ["/work", "/tasks/1", "add"]);
  assert.deepEqual(order([task(1, "Drain the queue", "agent"), task(2, "Queue keys", "nobody", "queue-keys")]), ["/tasks/2", "/tasks/1", "/work", "add"]);
});

test("the tasks found list the person's own first, then the other open ones, then the ended ones, each in the server's order", () => {
  const task = (id, party) => serverItem({ kind: "task", task: id, key: `linear:ENG-${id}`, title: `Task ${id}`, state: "running", href: `/tasks/${id}`, turn: { party, why: "" }, passage: [] }, wordsOf("task"));
  const found = [task(1, "nobody"), task(2, "agent"), task(3, "you"), task(4, "nobody"), task(5, "agent"), task(6, "you")];
  assert.deepEqual(rows(found, []).map((item) => item.href), ["/tasks/3", "/tasks/6", "/tasks/2", "/tasks/5", "/tasks/1", "/tasks/4"]);
});

test("a long text is cut by characters, as the server counts them, so an emoji is never cut in two", () => {
  const q = `${"a".repeat(199)}😀😀`;
  const asked = typed(START, q, true);
  assert.equal([...asked.q].length, 200);
  assert.equal(asked.q.at(-1), "\ude00");
  assert.doesNotThrow(() => encodeURIComponent(asked.q));
});

test("a page is found by the name the menu gives it too: Workflows finds the Workflows tab", () => {
  const found = findLocal(localItems({ layout: LAYOUT }), "workflows").filter((item) => !item.act);
  assert.deepEqual(found.map((item) => [item.title, item.href]), [["Workflows", "/menu/workflows"]]);
});

test("Add a task promises the text typed only when no draft waits in the Add sheet", () => {
  const add = (drafted) => findLocal([], "refund", { drafted }).find((item) => item.act === "add");
  assert.deepEqual([add(false).title, add(false).meta], ['Add a task: "refund"', undefined]);
  assert.deepEqual([add(true).title, add(true).meta], ["Add a task", "Your draft waits there"]);
});

test("a pasted address, owner/name#12 or #12 names a pull request, and any other text none", () => {
  const pr = (repo, number) => ({ repo, number });
  assert.deepEqual(pullAddress("https://github.com/acme/shop/pull/12"), pr("acme/shop", "12"));
  assert.deepEqual(pullAddress("  github.com/acme/shop.web/pull/12/files?w=1#diff "), pr("acme/shop.web", "12"));
  assert.deepEqual(pullAddress("http://www.github.com/Acme/Shop/pull/7"), pr("Acme/Shop", "7"));
  assert.deepEqual(pullAddress("acme/shop#12"), pr("acme/shop", "12"));
  assert.deepEqual(pullAddress("#12"), pr(null, "12"));
  for (const text of ["", "#0", "#012", "#12a", "acme/shop#", "acme#12", "-acme/shop#12", "acme/-shop#12", "acme/..#12", "acme/.#12", "a/b/c#12", "acme/shop#12 more",
    "https://github.com/acme/shop/issues/12", "https://evil.example/github.com/acme/shop/pull/12", "acme/shop#1234567890123456789", "acme/sh op#12", "ac.me/shop#12"]) {
    assert.equal(pullAddress(text), null, text);
  }
});

test("a review row needs no read: #12 gives one per named repository, and an unnamed one says so", () => {
  const titles = (q, repos) => reviewItems(q, repos).map((item) => [item.title, item.href]);
  assert.deepEqual(titles("acme/shop#12", null), [["Review acme/shop#12", "/review/acme/shop/12"]], "before the repositories are read");
  assert.deepEqual(titles("ACME/shop#12", ["Acme/Shop"]), [["Review Acme/Shop#12", "/review/Acme/Shop/12"]], "the factory's spelling");
  assert.deepEqual(titles("#12", ["acme/shop", "acme/api"]), [["Review acme/shop#12", "/review/acme/shop/12"], ["Review acme/api#12", "/review/acme/api/12"]]);
  assert.deepEqual(titles("#12", null), []);
  const [unknown] = reviewItems("other/thing#4", ["acme/shop"]);
  assert.equal(unknown.title, "Priory does not know other/thing");
  assert.equal(unknown.meta, "No factory names it, so Priory reads nothing of it.");
  assert.equal(unknown.href, "/review/other/thing/4", "the page says so too, from the server's refusal");
  assert.deepEqual(reviewItems("shop", ["acme/shop"]), []);
  const found = findLocal(localItems({ layout: LAYOUT }), "acme/shop#12", { repos: ["acme/shop"] });
  const doRows = found.filter((item) => item.group === "Do").map((item) => item.title);
  assert.deepEqual(doRows.slice(0, 2), ["Review acme/shop#12", 'Add a task: "acme/shop#12"'], "the review comes before Add");
});
