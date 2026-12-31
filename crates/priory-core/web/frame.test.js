import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { SHIPPED_LAYOUT, START, entryOf, navPanels, panelHref, partsIn, partsOf, placed, shellOf, step, where } from "./frame.js";

const tabs = (...panels) => ({ tabs: panels.map((panel) => ({ panel })) });
const layout = placed(tabs("desk", "asks", "tasks", "runs", "inbox"));
const shell = (href, size = "wide", list = "desk", node = layout) => shellOf(where(href), { size, list, layout: node });
const parts = (href, size = "wide", list = "desk", node = layout) => partsOf(where(href), shell(href, size, list, node), { size, layout: node });

test("an address leads to its page, and to the ask, task, batch or review it opens", () => {
  assert.deepEqual(where("/"), { here: "desk", ask: null, task: null, batch: null, menu: null, report: null, review: null, run: false });
  assert.equal(where("/reports/laptop%3A4?day=2026-12-29").report, "laptop:4");
  assert.equal(where("/reports").report, null);
  assert.equal(where("/?view=run").run, true);
  assert.equal(where("/work?view=run").run, false);
  assert.equal(where("/menu/journals/nightly%2Fsweep").menu, "journals");
  assert.deepEqual(where("/index.html?x=1").here, "desk");
  assert.equal(where("/asks/desk-1%3A42").ask, "desk-1:42");
  assert.equal(where("/tasks/7#terminal").task, 7);
  assert.equal(where("/tasks/abc").task, null);
  assert.equal(where("/batches/2").batch, "2");
  assert.equal(where("/batches/x").batch, null);
  assert.equal(where("/review/7?file=a.rs").review, 7);
  assert.equal(where("/review/x").review, null);
  assert.equal(where("/review/acme/shop.web/12?file=a.rs").review, "acme/shop.web/12", "a pull request no task holds");
  for (const href of ["/review/-acme/shop/12", "/review/acme/../12", "/review/acme/shop/0", "/review/acme/shop/12/x", "/review/7/x"]) assert.equal(where(href).review, null, href);
});

test("each page fills the shell with its own part, beside a drawer where the screen has one", () => {
  const list = (name) => ({ kind: "list", name });
  assert.deepEqual(parts("/"), { main: list("desk"), drawer: true });
  assert.deepEqual(parts("/", "medium"), { main: list("desk"), drawer: true });
  assert.deepEqual(parts("/", "compact"), { main: { kind: "page", name: "desk" }, drawer: false });
  for (const size of ["wide", "medium"]) assert.deepEqual(parts("/?view=run", size), { main: list("desk"), drawer: false }, "Quick run takes the Desk's width");
  assert.deepEqual(parts("/?view=run", "compact"), { main: { kind: "page", name: "desk" }, drawer: false });
  assert.deepEqual(parts("/work"), { main: list("work"), drawer: false });
  assert.deepEqual(parts("/work/runbooks/4"), { main: list("work"), drawer: false });
  assert.deepEqual(parts("/history?kind=unrouted"), { main: { kind: "page", name: "history" }, drawer: false });
  assert.deepEqual(parts("/tasks/7"), { main: { kind: "detail", name: "tasks", id: 7 }, drawer: false });
  assert.deepEqual(parts("/batches/2", "compact"), { main: { kind: "detail", name: "batches", id: "2" }, drawer: false });
  assert.deepEqual(parts("/asks/4"), { main: list("desk"), drawer: true }, "an ask opens in the drawer beside the Desk it came from");
  assert.deepEqual(parts("/asks/4", "compact"), { main: { kind: "detail", name: "asks", id: "4" }, drawer: false });
  assert.deepEqual(parts("/review/7"), { main: { kind: "detail", name: "review", id: 7 }, drawer: false }, "a review takes the screen, with no drawer");
  assert.deepEqual(parts("/review/7", "compact"), { main: { kind: "detail", name: "review", id: 7 }, drawer: false });
});

test("a view of several panels fills a wide screen, and one of them a smaller one", () => {
  const node = { columns: [{ panel: "desk" }, { tabs: [{ panel: "work" }, { panel: "history" }] }] };
  assert.deepEqual(parts("/", "wide", "desk", node), { main: node, drawer: true });
  assert.deepEqual(partsIn(node, "history").map((part) => part.name), ["desk", "history"]);
  assert.deepEqual(parts("/", "medium", "desk", node).main, { kind: "list", name: "desk" });
  assert.deepEqual(parts("/work", "wide", "desk", node).main, { kind: "list", name: "work" }, "a list whose rows open a page takes the whole width");
});

test("the shell fits the page and the screen", () => {
  assert.deepEqual(shell("/"), { grid: "wide", nav: "desk", panels: ["desk"] });
  assert.deepEqual(shell("/", "medium"), { grid: "medium", nav: "desk", panels: ["desk"] });
  assert.deepEqual(shell("/work"), { grid: "wide no-drawer", nav: "work", panels: ["work"] });
  assert.deepEqual(shell("/history"), { grid: "wide no-drawer", nav: "history", panels: [] });
  assert.deepEqual(shell("/tasks/7"), { grid: "wide no-drawer", nav: "work", panels: [] });
  assert.deepEqual(shell("/asks/4"), { grid: "wide", nav: "desk", panels: ["desk"] });
  assert.equal(shell("/nothing", "medium").grid, "medium no-drawer");
});

test("the navigation marks the page's entry", () => {
  const nav = (href, size) => shell(href, size).nav;
  assert.deepEqual(["wide", "medium", "compact"].map((size) => nav("/menu/appearance", size)), ["menu", "menu", "menu"]);
  assert.equal(nav("/menu/workflows"), "menu");
  assert.deepEqual(["wide", "compact"].map((size) => shell("/menu/workflows", size, "desk", SHIPPED_LAYOUT).nav), ["workflow", "workflow"], "a view file's Flows tab stays current");
  assert.equal(nav("/batches/2"), "work");
  assert.equal(nav("/tasks/7", "compact"), "work", "a task's thread is one of Work's");
  assert.equal(nav("/asks/4", "compact"), null, "an open ask takes the phone's whole screen");
});

test("a list becomes the one a detail goes back to, and a detail leaves it", () => {
  const list = step(START, "/?list=quick", {});
  assert.deepEqual(list, { list: "desk", listUrl: "/?list=quick", from: "/?list=quick" });
  assert.equal(step(list, "/tasks/3", {}), list);
  assert.deepEqual(step(list, "/work?view=machine", {}), { ...list, from: "/work?view=machine" });
  assert.deepEqual(entryOf(list, "/asks/4"), { list: "desk", listUrl: "/?list=quick" });
  assert.deepEqual(entryOf(list, "/tasks/3"), { from: "/?list=quick" });
  assert.deepEqual(entryOf(list, "/runs"), {});
});

test("an ask opened from History goes back to History at its filter, and draws beside the list before it", () => {
  const desk = step(START, "/", {});
  const history = step(desk, "/history?kind=answered", {});
  assert.deepEqual([history.list, history.listUrl], ["desk", "/history?kind=answered"]);
  const ask = step(history, "/asks/4", entryOf(history, "/asks/4"));
  assert.deepEqual([ask.list, ask.listUrl], ["desk", "/history?kind=answered"]);
  assert.deepEqual(shellOf(where("/asks/4"), { size: "wide", list: ask.list, layout: SHIPPED_LAYOUT }).panels, ["desk"], "the ask keeps its drawer");
});

test("an address that does not decode leads to its page as it is written", () => {
  assert.equal(where("/asks/%E0%A4%A").ask, "%E0%A4%A");
  assert.equal(where("/asks/100%").ask, "100%");
});

test("the frame's layout before the views are read is the view Priory ships, with the places that took its retired panels", () => {
  const shipped = readFileSync(new URL("../../priory-factory/views/default.toml", import.meta.url), "utf8");
  assert.deepEqual(SHIPPED_LAYOUT, placed({ tabs: [...shipped.matchAll(/\{ panel = "(\w+)" \}/g)].map(([, panel]) => ({ panel })) }));
  assert.deepEqual(SHIPPED_LAYOUT.tabs.map(({ panel }) => panel), ["desk", "work", "history", "reports", "workflow"]);
});

test("a view file's retired panels draw the place that took them, once in the tree", () => {
  assert.deepEqual(placed({ columns: [{ panel: "queue" }, { rows: [{ panel: "runs" }, { panel: "desk" }] }] }), { columns: [{ panel: "work" }, { rows: [{ panel: "desk" }] }] }, "one Work, so its ids stay one each");
  assert.deepEqual(placed({ columns: [{ panel: "tasks" }, { rows: [{ panel: "runs" }] }, { panel: "desk" }] }), { columns: [{ panel: "work" }, { panel: "desk" }] }, "a node left empty goes too");
  assert.deepEqual(placed({ columns: [{ panel: "desk" }, { tabs: [{ panel: "costs" }, { panel: "reports" }, { panel: "queue" }] }] }), { columns: [{ panel: "desk" }, { tabs: [{ panel: "history" }, { panel: "reports" }, { panel: "work" }] }] }, "Reports is a place of its own again");
  assert.deepEqual(navPanels(placed({ tabs: [{ panel: "inbox" }, { panel: "desk" }, { panel: "runs" }, { panel: "tasks" }, { panel: "terminal" }] })), ["history", "desk", "work"]);
  assert.deepEqual(navPanels(placed({ tabs: [{ panel: "asks" }, { panel: "desk" }] })), ["desk"], "a view file's Asks panel draws the Desk, once");
});

test("a view file whose only retired panel is inbox opens History on Unrouted, as its Inbox page did", () => {
  const inbox = placed({ tabs: [{ panel: "desk" }, { panel: "inbox" }] });
  assert.deepEqual(inbox.tabs[1], { panel: "history", opens: "unrouted" });
  assert.equal(panelHref("history", inbox), "/history?kind=unrouted");
  assert.equal(panelHref("history", SHIPPED_LAYOUT), "/history", "the view Priory ships names Costs too: the feed");
  assert.equal(panelHref("history", placed({ tabs: [{ panel: "inbox" }, { panel: "reports" }] })), "/history?kind=unrouted", "Reports is no History panel");
  assert.equal(panelHref("desk", inbox), "/");
});

test("the top bar's places rules stay under .wtop, so the review page's own .places keeps its width", () => {
  const css = readFileSync(new URL("./app.css", import.meta.url), "utf8");
  const loose = [...css.matchAll(/([^{}]+)\{/g)].flatMap(([, selector]) => selector.split(","))
    .map((part) => part.trim()).filter((part) => /(^|\s)\.places\b/.test(part) && !/\.wtop \.places\b/.test(part));
  assert.deepEqual(loose, []);
});
