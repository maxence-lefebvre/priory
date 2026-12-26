import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";

// The data modules read the device's storage and the page as they load.
const sheet = { addEventListener() {}, open: false };
Object.assign(globalThis, {
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  document: { hidden: false, addEventListener() {}, getElementById: () => sheet, querySelector: () => null, querySelectorAll: () => [], documentElement: { dataset: {} } },
  addEventListener() {},
  location: { origin: "http://localhost" },
  matchMedia: () => ({ matches: false, addEventListener() {} }),
});
const { client, keyOf } = await import("../queries.js");
const { DeskList, DeskPage, DeskPreview, ACTIVE_MS, LEAVE_MS, activeLook, focusPast, markDone, noteClick, noteFocus, openNote, rowAct, watchLooks } = await import("./Desk.jsx");
const { cache: liveCache } = await import("../data.js");
const { Place } = await import("./place.js");
const { answers, leaveCard, pressOption } = await import("./Asks.jsx");

const LINKS = [{ pattern: String.raw`\B#(\d+)\b`, url: "https://github.com/{repo}/issues/$1" }];
const DESK = {
  revision: 4, counts: { asleep: 1, unrouted: 2 },
  items: [
    { kind: "ask", id: 3, task: 3, key: "ENG-3", what: "Which cluster?", since: "2026-11-25T10:00:00Z" },
    { kind: "blocked", id: 7, task: 7, key: "ENG-7", step: "implement", what: "Fix #12 first", since: "2026-11-25T09:00:00Z" },
    { kind: "batch", id: 2, key: "batch:2026-11-25-1", what: "Invoice exports: 2 of 4 merged", since: "2026-11-25T08:00:00Z" },
    { kind: "todo", id: 5, what: "Call <the> bank", since: "2026-11-25T08:00:00Z" },
  ],
  next: { kind: "ask", id: 3, task: 3, key: "ENG-3", why: "oldest ask", since: "2026-11-25T10:00:00Z" },
};
const ASKS = [{ id: 3, task: 3, key: "ENG-3", step: "implement", state: "open", revision: 2, since: "2026-11-25T10:00:00Z", question: "Which cluster?", options: ["a", "b"], recommendation: "a" }];
const QUEUE = { running: [], waiting: [], asleep: [], up_next: [{ kind: "queued", task: 8, key: "ENG-8", why: "first in the queue", at: "2026-11-25T10:00:00Z" }] };
const TASKS = [{ id: 7, key: "ENG-7", state: "blocked", repo: "acme/shop" }];

function draw(t, Part, { size = "wide", search = "", desk = DESK, asks = ASKS, queue = QUEUE } = {}) {
  const cache = client({ api: async () => ({}) });
  cache.setQueryData(keyOf("links"), LINKS);
  cache.setQueryData(keyOf("views"), { factory: "shop", views: { default: { layout: { tabs: [] } } } });
  cache.setQueryData(keyOf("desk"), desk);
  cache.setQueryData(keyOf("asks"), { asks, bands: [], older: { answered: 0, withdrawn: 0 } });
  cache.setQueryData(keyOf("queue"), queue);
  cache.setQueryData(keyOf("tasks"), { tasks: TASKS, older: 0 });
  t.after(() => cache.clear());
  const place = { size, href: `/${search}`, at: { here: "desk", ask: null }, trail: { list: "desk", listUrl: `/${search}` }, entry: {} };
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={place}><Part /></Place.Provider></QueryClientProvider>);
}

test("a wide Desk draws a table whose keys link their task or batch, and each action again in its fold", (t) => {
  const html = draw(t, DeskList);
  assert.match(html, /^<div class="list" role="region" aria-label="Desk"><div class="lhead"><h1 tabindex="-1">Desk<\/h1><span class="cnt"><span class="n num">1<\/span><span class="w">ask needs you<span>/);
  assert.match(html, /<tr data-href="\/asks\/3" aria-current="false">/);
  assert.match(html, /<td class="mono">ENG-3<span class="third part">implement<\/span><\/td><td class="wf">implement<\/td>/, "a step again under its key, for when its column folds");
  assert.match(html, /<td class="mono"><a href="\/tasks\/7" title="task 7">ENG-7<\/a><span class="third part">implement<\/span><\/td><td class="wf">implement<\/td>/);
  assert.match(html, /<td class="mono"><a href="\/batches\/2"><span class="part">batch:<\/span><span class="part">2026-11-25-1<\/span><\/a><\/td><td class="wf"><\/td>/);
  assert.match(html, /<span>Fix <a class="autolink" href="https:\/\/github.com\/acme\/shop\/issues\/12" rel="noopener noreferrer" target="_blank">#12<\/a> first<\/span>/, "a row's text links in its task's repository");
  assert.match(html, /<div class="fifth"><span class="task-acts"><button type="button" id="fold-act-7-resume"/);
  assert.match(html, /<td class="recw"><span class="task-acts"><button type="button" id="act-7-resume"/);
  assert.match(html, /id="fold-todo-row-5"/);
  assert.match(html, /Call &lt;the&gt; bank/, "a to-do's text stays escaped");
  assert.match(html, /<a href="\/tasks\/8" title="task 8"><span class="mono">ENG-8<\/span> first in the queue<\/a>/);
  assert.match(html, /<a class="row one calm" href="\/history\?kind=unrouted">/);
});

test("on a diocese, Needs me lists its ask, then its notes with Read, before Up next, and counts both", (t) => {
  const ask = { kind: "ask", id: "a:1", task: null, key: "github:acme/shop#1", runner: "a", what: "Ship it?", since: "2026-11-25T10:00:00Z" };
  const notes = [9, 10].map((id) => ({ kind: "report", id, task: null, what: `notify: task cli:x on a: note ${id}`, since: "2026-11-25T07:00:00Z" }));
  const asks = [{ id: "a:1", key: "github:acme/shop#1", runner: "a", step: "approve", state: "open", revision: 1, since: "2026-11-25T10:00:00Z", question: "Ship it?", options: ["yes", "no"] }];
  const html = draw(t, DeskPage, { size: "compact", desk: { ...DESK, items: [ask, ...notes], next: null }, asks });
  assert.match(html, /Needs me<span[^>]*>3<\/span>/, "the tab counts the ask and the two notes");
  const at = (text) => html.indexOf(text);
  assert.ok(at(">Asks<") < at(">Notes<") && at(">Notes<") < at(">Up next<"), "Notes sit right after Asks, before Up next");
  assert.equal(html.match(/>Notes</g).length, 1, "no second section further down");
  assert.equal(html.match(/>Read</g).length, 2, "each note has Read");
  assert.doesNotMatch(html, /Since you looked/);
});

test("a phone Desk lists each note as its title on one line, and an open note shows its paragraphs with Read", (t) => {
  const text = "PR 7 passed every check.\n\nIt waits for a review.\n\nNo answer is needed.";
  const note = { kind: "report", id: 9, task: 9, key: "ENG-9", what: `notify: PR 7 is green: ${text}`, since: "2026-11-25T07:00:00Z", note: { title: "PR 7 is green", text, source: "notify", key: null, runner: null } };
  const older = { kind: "report", id: 10, what: "backup: done", since: "2026-11-25T07:00:00Z" };
  const desk = { ...DESK, items: [note, older] };
  const html = draw(t, DeskPage, { size: "compact", desk });
  assert.match(html, /<div class="sec">Notes<span>2<\/span><\/div>/);
  assert.match(html, /<span class="l2"><button type="button" class="note-open" aria-haspopup="dialog">PR 7 is green<\/button><\/span>/);
  assert.match(html, /<button type="button" class="note-open" aria-haspopup="dialog">backup: done<\/button>/, "a report with no note shows its line");
  assert.doesNotMatch(html, /waits for a review|More</, "the row holds the title only");
  assert.match(html, /<dialog class="sheet note-sheet" aria-labelledby="note-title"><\/dialog>/, "the modal stays empty until a note opens");

  openNote(note, null);
  const open = draw(t, DeskPage, { size: "compact", desk });
  const sheet = open.slice(open.indexOf("<dialog"), open.indexOf("</dialog>"));
  assert.match(sheet, /<h2 id="note-title">PR 7 is green<\/h2>/);
  assert.deepEqual([...sheet.matchAll(/<p>(.*?)<\/p>/g)].map((match) => match[1]), ["PR 7 passed every check.", "It waits for a review.", "No answer is needed."]);
  assert.match(sheet, /<a class="btn secondary" href="\/tasks\/9">Open task<\/a>.*<button type="button" id="note-row-report-9" class="btn secondary act" aria-disabled="false">Read<\/button>/);
  openNote({ id: null }, null);
});

// An element as far as noteClick reads it: its tag, its class, and its parent.
const element = (tag, className, parent = null) => ({ tag, className, parent, closest(selector) {
  const tags = selector.split(", ");
  for (let at = this; at; at = at.parent) if (tags.includes(at.tag)) return at;
  return null;
}, querySelector: () => null });
const NOTE = { kind: "report", id: 9, task: 9, key: "ENG-9", what: "notify: PR 7 is green: It waits.", since: "2026-11-25T07:00:00Z", note: { title: "PR 7 is green", text: "It waits.", source: "notify", key: null, runner: null } };
const opens = (t, size) => draw(t, DeskPage, { size, desk: { ...DESK, items: [NOTE] } }).includes('<h2 id="note-title">PR 7 is green</h2>');

test("a click on a note row's title, age or empty space opens the note, and one on Read or its key does not", (t) => {
  for (const size of ["compact", "wide"]) {
    const row = element(size === "wide" ? "tr" : "div", "row note-row");
    const title = element("button", "note-open", element("span", "l2", row));
    row.querySelector = (selector) => (selector === ".note-open" ? title : null);
    const age = element("span", "age", element("span", "l1", row));
    const read = element("button", "btn secondary act", element("span", "task-acts", row));
    const key = element("a", "mono", element("span", "l1", row));
    for (const [what, target] of [["title", title], ["age", age], ["empty space", row]]) {
      noteClick(NOTE)({ target, currentTarget: row });
      assert.ok(opens(t, size), `a click on the ${what} opens the note (${size})`);
      openNote({ id: null }, null);
    }
    for (const [what, target] of [["Read", read], ["key", key]]) {
      noteClick(NOTE)({ target, currentTarget: row });
      assert.equal(opens(t, size), false, `a click on ${what} leaves the note closed (${size})`);
    }
  }
  const phone = draw(t, DeskPage, { size: "compact", desk: { ...DESK, items: [NOTE] } });
  assert.match(phone, /<div class="row note-row"><span class="tile/, "the phone row is the clickable row");
  const wide = draw(t, DeskList, { desk: { ...DESK, items: [NOTE] } });
  assert.match(wide, /<tr class="note-row"><td>/, "the wide row takes the note row's pointer and pressed state too");
});

test("a click that ends a text selection in a note row opens nothing", (t) => {
  const selection = globalThis.getSelection;
  t.after(() => { globalThis.getSelection = selection; openNote({ id: null }, null); });
  const row = element("div", "row note-row");
  const title = element("button", "note-open", element("span", "l2", row));
  row.querySelector = (selector) => (selector === ".note-open" ? title : null);
  globalThis.getSelection = () => ({ isCollapsed: false });
  noteClick(NOTE)({ target: title, currentTarget: row });
  assert.equal(opens(t, "compact"), false, "a selection made by dragging over the title opens nothing");
  globalThis.getSelection = () => ({ isCollapsed: true });
  noteClick(NOTE)({ target: title, currentTarget: row });
  assert.ok(opens(t, "compact"), "a plain click still opens the note");
});

test("Read in an open note reads Reading while it runs, closes the note once it succeeds, and keeps it open with the error when it fails", async (t) => {
  const desk = { ...DESK, items: [NOTE] };
  const sheet = () => { const html = draw(t, DeskPage, { size: "compact", desk }); return html.slice(html.indexOf("<dialog"), html.indexOf("</dialog>")); };
  const fetched = globalThis.fetch;
  t.after(() => { globalThis.fetch = fetched; openNote({ id: null }, null); });
  let answer;
  globalThis.fetch = () => new Promise((resolve) => { answer = resolve; });
  const reply = (status, body) => answer({ status, json: async () => body });

  // The note stays on the desk after the read, as on a view-only machine, whose read goes through the log.
  openNote(NOTE, null);
  let read = rowAct(NOTE, 4);
  // Its row folds away as the person presses (data-left), and comes back once the read fails.
  assert.match(sheet(), /<button type="button" id="note-row-report-9" class="btn secondary act" aria-disabled="true" aria-busy="true" data-left="">Reading…<\/button>/);
  reply(500, { error: "the log refused it" });
  await read;
  assert.match(sheet(), /<h2 id="note-title">PR 7 is green<\/h2>/, "a failed read keeps the note open");
  assert.match(sheet(), /<p class="note acts-note" role="status">Could not read it: the log refused it\.<\/p>/);
  assert.match(sheet(), /aria-disabled="false">Read<\/button>/);

  read = rowAct(NOTE, 4);
  reply(200, { read: "9 read" });
  await read;
  assert.equal(sheet(), '<dialog class="sheet note-sheet" aria-labelledby="note-title">', "a read that succeeds closes the note while its row is still listed");
});

// Answers each POST in the order the test calls `reply`, by its path.
function serve(t) {
  const fetched = globalThis.fetch;
  const waiting = new Map();
  t.after(() => { globalThis.fetch = fetched; liveCache.removeQueries({ queryKey: ["desk"] }); });
  globalThis.fetch = (path) => new Promise((resolve) => { waiting.set(path, resolve); });
  return (path, status, body = {}) => waiting.get(path)({ status, json: async () => body });
}
const TODO = DESK.items[3];
const leftOf = (html, id) => new RegExp(`id="${id}"[^>]*data-left=""`).test(html);

test("a read row stays folded while a later read still lists it, and leaves once a read drops it", async (t) => {
  const reply = serve(t);
  const desk = { ...DESK, items: [NOTE] };
  liveCache.setQueryData(["desk"], desk);
  const read = rowAct(NOTE, 4);
  reply("/api/inbox/9/read", 200, { read: "9 read" });
  await read;
  // As on a view-only machine, whose read goes through the log and drops the row a tick later.
  assert.ok(leftOf(draw(t, DeskList, { desk }), "row-report-9"), "the row stays folded while the desk lists it");
  liveCache.setQueryData(["desk"], { ...desk });
  assert.ok(leftOf(draw(t, DeskList, { desk }), "row-report-9"), "a read that still lists it keeps it folded");
  liveCache.setQueryData(["desk"], { ...desk, items: [] });
  assert.equal(leftOf(draw(t, DeskList, { desk }), "row-report-9"), false, "a read without it ends the fold");
});

test("a read row that a read still lists after 10 s unfolds again with a notice", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const reply = serve(t);
  const desk = { ...DESK, items: [NOTE] };
  liveCache.setQueryData(["desk"], desk);
  const read = rowAct(NOTE, 4);
  reply("/api/inbox/9/read", 200, { read: "9 read" });
  await read;
  t.mock.timers.tick(LEAVE_MS - 1);
  assert.ok(leftOf(draw(t, DeskList, { desk }), "row-report-9"));
  t.mock.timers.tick(1);
  const html = draw(t, DeskList, { desk });
  assert.equal(leftOf(html, "row-report-9"), false, "the row comes back");
  assert.match(html, /<p class="note acts-note" role="status">The desk still lists it\. Refresh, or try again\.<\/p>/);
  assert.match(html, /id="row-report-9" class="btn secondary act" aria-disabled="false">Read</, "and takes a press again");
});

test("a leaving row takes no press: its action is disabled and a click on the row opens nothing", async (t) => {
  const reply = serve(t);
  const desk = { ...DESK, items: [NOTE] };
  liveCache.setQueryData(["desk"], desk);
  const read = rowAct(NOTE, 4);
  reply("/api/inbox/9/read", 200, { read: "9 read" });
  await read;
  assert.match(draw(t, DeskList, { desk }), /id="row-report-9" class="btn secondary act" aria-disabled="true" data-left="">Read</);
  const row = element("tr", "note-row");
  const title = element("button", "note-open", row);
  row.querySelector = (selector) => (selector === ".note-open" ? title : selector === "[data-left]" ? {} : null);
  noteClick(NOTE)({ target: title, currentTarget: row });
  assert.equal(opens(t, "wide"), false, "the faded row does not reopen its note");
  liveCache.setQueryData(["desk"], { ...desk, items: [] });
});

test("a Read and a Done pressed together each keep their row folded until its own read drops it", async (t) => {
  const reply = serve(t);
  const desk = { ...DESK, items: [NOTE, TODO] };
  liveCache.setQueryData(["desk"], desk);
  const read = rowAct(NOTE, 4);
  const done = markDone(TODO.id);
  reply("/api/todos/5/done", 200);
  await done;
  let html = draw(t, DeskList, { desk });
  assert.deepEqual([leftOf(html, "row-report-9"), leftOf(html, "todo-row-5")], [true, true], "the first to finish keeps both folded");
  const inert = (html) => [...html.matchAll(/<(div|tr) [^>]*?inert=""[^>]*>/g)].length;
  assert.equal(inert(html), 2, "and out of the Tab order");
  reply("/api/inbox/9/read", 200, { read: "9 read" });
  await read;
  liveCache.setQueryData(["desk"], { ...desk, items: [NOTE] });
  html = draw(t, DeskList, { desk });
  assert.deepEqual([leftOf(html, "row-report-9"), leftOf(html, "todo-row-5")], [true, false], "a read without the to-do ends its fold only");
  assert.equal(inert(html), 1, "and gives the to-do back to the Tab order");
  liveCache.setQueryData(["desk"], { ...desk, items: [] });
});

// Rows as focusPast sees them: a name for a row with a control, `left` for one that holds [data-left],
// `link` for a row that is itself a link.
const fakeRows = (...specs) => {
  const parent = { children: [] };
  parent.children = specs.map((spec) => {
    const { name = spec, left = false, link = false } = spec && typeof spec === "object" ? spec : {};
    const row = { parentElement: parent, name: link ? name : undefined, matches: () => link };
    row.querySelector = (selector) => (selector === "[data-left]" ? (left ? {} : null) : name && !link ? { name } : null);
    return row;
  });
  return parent.children;
};

test("before a row folds, the focus moves to the next row's control, else the previous row's, else the heading", () => {
  const heading = { name: "Desk" };
  const rows = fakeRows;
  const [group, first, second, third] = rows(null, "note 1", "note 2", "note 3");
  assert.deepEqual(focusPast(second, heading), { name: "note 3" }, "the next row");
  assert.deepEqual(focusPast(third, heading), { name: "note 2" }, "the last row hands it to the one before");
  assert.deepEqual(focusPast(first, heading), { name: "note 2" });
  assert.equal(group.querySelector(), null, "a group heading row has no control");
  const [only] = rows("note 1");
  assert.equal(focusPast(only, heading), heading, "the only row hands it to the Desk heading");
  assert.equal(focusPast(null, heading), null, "focus outside a row stays");
});

test("the focus passes over a row that is leaving too, and lands on a row that is itself a link", () => {
  const heading = { name: "Desk" };
  const [first, leaving, last] = fakeRows("note 1", { name: "note 2", left: true }, "note 3");
  assert.deepEqual(focusPast(first, heading), { name: "note 3" }, "a leaving row is no place for the focus");
  assert.deepEqual(focusPast(last, heading), { name: "note 1" });
  assert.equal(focusPast(leaving, heading).name, "note 3", "the leaving row itself still hands the focus on");
  const [todo, task] = fakeRows("Done", { name: "task 7", link: true });
  assert.equal(focusPast(todo, heading), task, "a task row that is a link takes the focus itself");
});

test("a closed note gives the focus back to its row, else to the note now in its place, else to the Desk heading", () => {
  const opener = { isConnected: true }, gone = { isConnected: false }, heading = { name: "Desk" };
  const rows = [{ name: "note 1" }, { name: "note 3" }];
  assert.equal(noteFocus(opener, 1, rows, heading), opener, "Close or Esc returns to the row that opened it");
  assert.equal(noteFocus(gone, 1, rows, heading), rows[1], "Read moves to the note after the one read");
  assert.equal(noteFocus(gone, 2, rows, heading), rows[1], "Read of the last note moves to the note before it");
  assert.equal(noteFocus(gone, 0, [], heading), heading, "Read of the only note moves to the Desk heading");
});

test("a wide Desk's table breaks a long key into parts that wrap whole, with its step under it for when its column folds", (t) => {
  const ask = { ...ASKS[0], key: "schedule:mutation-cleanup@2026-12-25T01:00:00Z", step: "approve-implementation" };
  const html = draw(t, DeskList, { asks: [ask] });
  assert.match(html, /<table class="tbl asks">/);
  assert.match(html, /<td class="mono"><span class="part">schedule:<\/span><span class="part">mutation-cleanup@<\/span><span class="part">2026-12-25T<\/span><span class="part">01:00:00Z<\/span><span class="third part">approve-implementation<\/span><\/td><td class="wf">approve-implementation<\/td>/);
});

test("the Desk's Queue and Asleep views draw the shared task row, with its turn, and a step equal to its workflow once", (t) => {
  const task = { id: 60, key: "schedule:bonjour@2026-12-25T06:00:00Z", workflow: "bonjour", step: "bonjour", state: "queued", since: "2026-11-25T10:00:00Z", turn: { party: "room", why: "queue position 2" } };
  const html = draw(t, DeskList, { search: "?view=queue", queue: { ...QUEUE, waiting: [task] } });
  assert.ok(html.includes('<div class="row trow" data-href="/tasks/60"><svg class="mk room"'), html);
  assert.ok(html.includes('<span class="quiet">@2026-12-25T06:00:00Z</span></span></a><span class="ws"><span>bonjour</span></span><span class="xs">queued</span><span class="fit"></span></span><p class="turn"><span class="party">Waits for room:</span> queue position 2</p></div>'), html);
  assert.ok(!html.includes("bonjour, bonjour"));
  const asleep = { ...task, state: "asleep", turn: { party: "world", why: "waits on CI of acme/shop#12" } };
  const sleeping = draw(t, DeskList, { search: "?view=asleep", queue: { ...QUEUE, waiting: [], asleep: [asleep] } });
  assert.ok(sleeping.includes('<p class="turn"><span class="party">Waits on the world:</span> waits on CI of acme/shop#12</p>'), sleeping);
});

test("a wide Desk lists each report its count names as a row of its table", (t) => {
  const report = { kind: "report", id: 9, key: "schedule:weekly", what: "Weekly report", since: "2026-11-25T07:00:00Z" };
  const html = draw(t, DeskList, { desk: { ...DESK, items: [DESK.items[0], report] } });
  assert.match(html, /Also 1 note\./);
  assert.match(html, /<tr class="grp"><td colSpan="6">Notes<span>1<\/span><\/td><\/tr><tr class="note-row"><td>.*report.*<\/td><td class="mono"><span class="mono"><span class="part">schedule:<\/span><span class="part">weekly<\/span><\/span><\/td>/);
  assert.equal(html.match(/Weekly report/g).length, 1, "the report shows once, in the table");
});

test("a phone's Desk lists its rows and ends with the Answer capsule beside Add", (t) => {
  const html = draw(t, DeskPage, { size: "compact" });
  assert.match(html, /^<div class="flat"><div class="top"><span class="fac">shop<\/span><\/div><div class="panel" role="region" aria-label="Desk"><h1 class="sr" tabindex="-1">Desk<\/h1><div class="scroll desk-end">/);
  assert.match(html, /<div class="sec">Asks<span>oldest first<\/span><\/div><a class="row " href="\/asks\/3" aria-current="false">/);
  assert.match(html, /<a class="mono" href="\/tasks\/7" title="task 7">ENG-7<\/a>/);
  assert.match(html, /<a class="capsule " href="\/asks\/3"><svg[^>]*>.*<\/svg>Answer 1 ask<\/a><button type="button" class="fab" data-action="add-open"/);
});

test("a saved view draws its own rows, and a preview has no capsule", (t) => {
  assert.match(draw(t, DeskList, { search: "?view=running" }), /<p class="empty">No run is live\. Runs show here while an agent works\.<\/p>/);
  const preview = draw(t, DeskPreview);
  assert.match(preview, /^<div><div class="top">/);
  assert.doesNotMatch(preview, /capsule/);
});

test("a Desk with autopilot on draws its banner above the others, with Turn off", (t) => {
  const autopilot = { window: 4, since: "2026-11-25T22:00:00Z", until: "2026-11-26T08:00:00Z", level: "high", lanes: [], answered: 3, left: 1 };
  const html = draw(t, DeskPage, { size: "phone", desk: { ...DESK, autopilot, paused: "paused since 2026-11-25T09:00:00Z: deploy" } });
  assert.match(html, /<div class="banner pilot" role="status"><svg[^>]*>.*?<\/svg><div><span>Autopilot is on until \d\d:\d\d \(high, every lane\)\. It answered 3 and left 1\.<\/span><br\/><button type="button" id="autopilot-off" class="btn secondary" aria-disabled="false">Turn off<\/button><\/div><\/div><div class="banner" role="status">/);
  assert.doesNotMatch(draw(t, DeskPage, { size: "phone" }), /autopilot-off/, "no banner while autopilot is off");
});

const nextOf = (html) => html.match(/<section class="next" aria-label="The next thing">.*?<\/section>/)?.[0] ?? null;

test("the next card draws an ask's options, each armed by its first press, and a link to answer with a note", (t) => {
  const card = nextOf(draw(t, DeskPage, { size: "compact" }));
  assert.match(card, /<div class="opts card-opts" role="group" aria-label="Options"><button type="button" class="opt rec-opt  " data-option="0" data-answer="0"><span>a<small>Recommended<\/small><\/span><\/button><button type="button" class="opt   " data-option="1" data-answer="1"><span>b<\/span><\/button><\/div>/);
  assert.match(card, /<a class="ghost" href="\/asks\/3">Answer with a note…<\/a><\/section>$/);
  assert.doesNotMatch(card, /Answer…<\/a>/, "the options replace Answer…");
  t.after(() => answers.set({ ...answers.get(), armed: null }));
  answers.set({ ...answers.get(), armed: { id: 3, revision: 2, text: "b", at: 0 } });
  assert.match(nextOf(draw(t, DeskPage, { size: "compact" })), /<button type="button" class="opt   armed" data-option="1" data-answer="1"><span><small>Tap again to send<\/small>Confirm: b<small>Cancels in 4 s<\/small><\/span><svg class="drain"/);
});

test("the next card keeps Answer… for a command ask, a plan ask or more than 4 options, and draws nothing with no next", (t) => {
  const answerOnly = '<a class="btn primary" href="/asks/3">Answer…</a></section>';
  for (const fields of [{ command: { argv: ["make", "deploy"], runs: ["a"] } }, { approves_plan: true }, { options: ["a", "b", "c", "d", "e"] }]) {
    const card = nextOf(draw(t, DeskPage, { size: "compact", asks: [{ ...ASKS[0], ...fields }] }));
    assert.ok(card.endsWith(answerOnly), JSON.stringify(fields));
    assert.doesNotMatch(card, /card-opts/);
  }
  const html = draw(t, DeskPage, { size: "compact", desk: { ...DESK, items: [], next: null }, asks: [] });
  assert.equal(nextOf(html), null);
  assert.doesNotMatch(html, /card-opts/, "no open ask draws no option list");
});

const settle = () => new Promise((resolve) => setImmediate(resolve));

test("a second press on the card's armed option sends it, and a stale revision says so on the card", async (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"], now: 1_000_000 });
  const sent = [];
  globalThis.fetch = async (path, init) => {
    sent.push([path, JSON.parse(init.body)]);
    return { status: 409, json: async () => ({ error: "stale revision", ask: { ...ASKS[0], revision: 3 } }) };
  };
  t.after(() => {
    delete globalThis.fetch;
    answers.set({ ...answers.get(), armed: null, pending: null, notices: new Map() });
  });
  pressOption(ASKS[0], 1, false);
  assert.equal(answers.get().armed.text, "b", "the first press arms");
  assert.equal(sent.length, 0, "the first press sends nothing");
  t.mock.timers.tick(100);
  pressOption(ASKS[0], 1, false);
  assert.equal(sent.length, 0, "a second press within 250 ms sends nothing");
  t.mock.timers.tick(400);
  pressOption(ASKS[0], 1, false);
  await settle();
  await settle();
  assert.equal(sent.length, 1);
  const [path, body] = sent[0];
  assert.equal(path, "/api/asks/3/answer");
  assert.deepEqual({ option: body.option, revision: body.revision }, { option: "b", revision: 2 });
  assert.equal(answers.get().armed, null, "sending disarms");
  assert.match(nextOf(draw(t, DeskPage, { size: "compact" })), /<p class="warnline" role="status">The question changed\. Read revision 3 and answer again\.<\/p><a class="ghost" href="\/asks\/3">/);
});

test("the card's option disarms after 4 s, and leaving the card disarms its ask but not another's", (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"], now: 2_000_000 });
  t.after(() => answers.set({ ...answers.get(), armed: null }));
  pressOption(ASKS[0], 0, false);
  t.mock.timers.tick(4000);
  assert.equal(answers.get().armed, null, "the arm lapses after 4 s");
  pressOption(ASKS[0], 0, false);
  leaveCard(9);
  assert.equal(answers.get().armed?.id, 3, "leaving another ask's card keeps this arm");
  leaveCard(3);
  assert.equal(answers.get().armed, null, "leaving the card disarms, so opening the ask finds nothing armed");
  pressOption(ASKS[0], 0, true);
  assert.equal(answers.get().armed, null, "an option that is off does not arm");
});

test("a look has a person behind it when the Desk just came into view or an input came in the last 5 minutes", () => {
  const now = 10 * ACTIVE_MS;
  assert.equal(activeLook(true, -Infinity, now), true);
  assert.equal(activeLook(false, now - ACTIVE_MS + 1, now), true);
  assert.equal(activeLook(false, now - ACTIVE_MS, now), false, "a Desk left on a second screen all night");
  assert.equal(activeLook(false, -Infinity, now), false);
});

test("Up next counts as a look at the desk on screen in a visible page, and after each desk read while it stays there", (t) => {
  let observed = null;
  const listeners = new Map();
  globalThis.IntersectionObserver = class {
    constructor(callback) { observed = callback; }
    observe() {}
    disconnect() { observed = null; }
  };
  const page = { visibilityState: "visible", addEventListener: (name, listener) => listeners.set(name, listener), removeEventListener: (name) => listeners.delete(name) };
  const kept = globalThis.document;
  globalThis.document = { ...kept, ...page };
  t.after(() => {
    globalThis.document = kept;
    delete globalThis.IntersectionObserver;
  });
  let looks = 0;
  const shown = [];
  const read = () => liveCache.setQueryData(keyOf("desk"), { ...DESK, revision: DESK.revision + looks + 10 });
  const stop = watchLooks({}, (cameIntoView) => { looks += 1; shown.push(cameIntoView); });

  read();
  assert.equal(looks, 0, "a read before Up next is on screen counts no look");
  observed([{ isIntersecting: true }]);
  assert.equal(looks, 1);
  read();
  assert.equal(looks, 2, "a read while Up next is on screen counts a look");
  globalThis.document.visibilityState = "hidden";
  listeners.get("visibilitychange")();
  read();
  assert.equal(looks, 2, "a hidden page counts no look");
  globalThis.document.visibilityState = "visible";
  listeners.get("visibilitychange")();
  assert.equal(looks, 3);
  observed([{ isIntersecting: false }]);
  read();
  assert.equal(looks, 3, "Up next off screen counts no look");
  assert.deepEqual(shown, [true, false, true], "coming into view is a person's look; a read alone is not");
  assert.ok(listeners.has("pointerdown") && listeners.has("keydown"), "it notes inputs for the next look");

  stop();
  assert.equal(listeners.size, 0);
  assert.equal(observed, null);
});

test("a chain of planned holds draws one folded line that counts for nothing, wide and on the phone", (t) => {
  const held = (task) => ({ kind: "held", id: task, task, key: `ENG-${task}`, step: "implement", what: `held: why, until task ${task - 1} ends`, since: "2026-11-25T08:00:00Z", planned: "ENG-1" });
  const desk = {
    ...DESK, items: [...DESK.items, held(2), held(3)],
    planned: [{ root: "ENG-1", task: 1, line: "2 tasks wait on ENG-1", since: "2026-11-25T08:00:00Z", tasks: [2, 3] }],
  };
  const wide = draw(t, DeskList, { desk });
  assert.match(wide, /<tr class="planned"><td><span class="sti t-hold">.*?planned<\/span><\/td><td class="mono"><a href="\/tasks\/1" title="task 1">ENG-1<\/a><\/td>/);
  assert.match(wide, /<span>2 tasks wait on ENG-1\. None needs you yet\.<\/span>/);
  assert.match(wide, /<td class="recw"><span class="task-acts"><button type="button" id="planned-ENG-1" class="btn secondary act" aria-expanded="false">Show 2 tasks<\/button>/);
  assert.match(wide, /Also waiting<span>1<\/span>/, "the batch alone counts");
  assert.doesNotMatch(wide, /until task 1 ends/, "the folded held rows stay closed");
  const phone = draw(t, DeskList, { desk, size: "compact" });
  assert.match(phone, /<button type="button" class="row one calm planned" aria-expanded="false"><span class="tile hold " role="img" aria-label="planned">.*?<\/span><span>2 tasks wait on ENG-1<\/span><span class="num">2<\/span>/);
  assert.doesNotMatch(phone, /until task 1 ends/);
});
