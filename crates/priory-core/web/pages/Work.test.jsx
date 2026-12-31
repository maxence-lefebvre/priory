import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";

// The data modules this page imports read the device's storage and the page as they load.
const sheet = { addEventListener() {}, open: false };
Object.assign(globalThis, {
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  document: { hidden: false, addEventListener() {}, getElementById: () => sheet, documentElement: { dataset: {} } },
  addEventListener() {},
  matchMedia: () => ({ matches: false, addEventListener() {} }),
});
const { client, keyOf } = await import("../queries.js");
const { Work, boxSync, menuPending, moveTask, moving, placed } = await import("./Work.jsx");
const { Place } = await import("./place.js");

const SINCE = "2026-11-25T10:00:00Z";
const ago = (minutes) => new Date(Date.now() - minutes * 60000).toISOString();
const task = (id, state, more = {}) => ({ id, key: `linear:ENG-${id}`, state, workflow: "build", step: "implement", stage: "build", lane: "web", runner: "workstation", since: SINCE, updated_at: SINCE, ...more });
const TASKS = {
  revision: 9,
  tasks: [
    task(1, "running", { title: "Ship the invoices", turn: { party: "agent", why: "implement, run 12, 40 min" } }),
    task(5, "queued", { title: "First", band: "now", position: 1, turn: { party: "room", why: "queue position 1" } }),
    task(6, "queued", { title: "Second", band: "now", position: 2, turn: { party: "room", why: "queue position 2" } }),
    task(7, "held", { title: "Kept back", reason: "until the release", turn: { party: "you", why: "held: until the release" } }),
    task(8, "asleep", { title: "Waits on CI", waits: [{ id: 3, kind: "checks", resource: "github:acme/shop#9", until: null, task: null }], turn: { party: "world", why: "waits on CI of acme/shop#9", on: { kind: "wait", id: 3, task: null } } }),
    task(9, "done", { title: "Ended", turn: { party: "nobody", why: "done" } }),
    { key: "linear:ENG-264", runner: "desktop", hold: "kept", generation: 2, state: "waiting", workflow: "build", step: "implement", since: SINCE, last_seen: ago(42), title: "Reindex the catalog", turn: { party: "you", why: "desktop was last seen 42 min ago" } },
  ],
};
const QUEUE = { revision: 9, runner: "workstation", bands: ["now", "later"], waiting: [], ended: [task(9, "done")], up_next: [{ kind: "queued", task: 5, key: "linear:ENG-5", why: "first in the queue", at: SINCE }], lanes: [], unheard: [] };
const RUNS = { runs: [{ run: 12, task: 1, key: "linear:ENG-1", step: "implement", started: ago(40), usual_ms: 6 * 60000, tail: { line: "cargo test: 41 passed" } }] };
const K = (name) => JSON.stringify(keyOf(name, { all: { asks: false, tasks: false, runs: false } }));
const DATA = { [K("tasks")]: TASKS, [K("queue")]: QUEUE, [JSON.stringify(["live-runs"])]: RUNS };

function draw(t, { href = "/work?view=turn", size = "wide", data = DATA, errors = {} } = {}) {
  const cache = client({ api: async () => ({}) });
  for (const [key, value] of Object.entries(data)) cache.setQueryData(JSON.parse(key), value);
  for (const [key, [path, status]] of Object.entries(errors)) cache.getQueryCache().build(cache, { queryKey: JSON.parse(key) }).setState({ status: "error", error: Object.assign(new Error(`${path} answered ${status}`), { path, status }) });
  t.after(() => cache.clear());
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ href, size }}><Work /></Place.Provider></QueryClientProvider>);
}
const order = (html, ...parts) => {
  const at = parts.map((part) => html.indexOf(part));
  assert.ok(at.every((each) => each >= 0), `missing ${parts[at.indexOf(-1)]}`);
  assert.deepEqual([...at].sort((a, b) => a - b), at, `out of order: ${parts.join(", ")}`);
};

test("Work draws every active task once, under whose turn it is, in the drawing's order", (t) => {
  const html = draw(t);
  order(html, 'id="work-agents"', "With agents", "Ship the invoices", 'id="work-room"', "Waiting for room", "First", "Second", "Up next", 'id="work-world"', "For CI", 'id="work-you"', "Kept back", "Reindex the catalog");
  assert.equal(html.split("Ship the invoices").length, 2, "once");
  assert.doesNotMatch(html, /<span class="ti">Ended<\/span>/, "an ended task goes to History");
  assert.match(html, /<a href="\/history\?kind=ended">1 task ended in the last day<\/a>/);
  assert.match(html, /6 active, 1 quiet too long/);
  assert.doesNotMatch(html, /state=done/, "the facets count the active tasks only");
});

test("a run quiet past its step's usual time shows both spans, and its last line", (t) => {
  const html = draw(t);
  assert.match(html, /<p class="wtail">cargo test: 41 passed<\/p><p class="quiet"><b>No output for 40 min.<\/b> This step usually takes 6 min.<\/p>/);
  assert.match(html, /With agents<\/h2><span class="count">1, 1 quiet too long<\/span>|1, 1 quiet too long/);
});

test("the queue keeps its bands, places and Move menus, and each row drags by pointer and by keys", (t) => {
  const html = draw(t);
  assert.match(html, /<div class="sec">Band now<span>2<\/span><\/div><div role="list" aria-label="Band now"><div role="listitem" class="drag" data-task-id="5" data-band="now" data-index="0" data-below="6" aria-keyshortcuts="Alt\+ArrowUp Alt\+ArrowDown">/);
  assert.match(html, /<span class="num">#2<\/span>.*?<button type="button"[^>]* aria-haspopup="menu" aria-expanded="false" id="move-6" data-move="6" aria-label="Move ENG-6" class="btn secondary move"><svg/, "Move is an icon named for its task");
  assert.match(html, /Waiting for room<span class="count">2<\/span><\/h2>/, "its head stays on one line; the key bar says it drags");
  assert.match(html, /<kbd>↓<\/kbd>reorder, or drag<\/span>/);
});

test("a row's sentence leaves its group's words to a screen reader, and the meta line has the parts Work's CSS keeps", (t) => {
  const html = draw(t);
  assert.match(html, /<p class="turn"><span class="party">Waits for room:<\/span> queue position 2<\/p>/, "the words stay in the markup, for the CSS to hide by turn");
  assert.match(html, /<span class="meta"><span class="num">#2<\/span><a href="\/tasks\/6"[^>]*>.*?<\/a><span class="ws"><span>build, <\/span><span>implement<\/span><\/span><span class="xs">queued<\/span><span class="fit"><\/span><span class="xs">web<\/span><span class="xs">now<\/span><span class="rn">workstation<\/span><\/span>/);
  assert.match(html, /<div class="wboard">/, "two machines: the runner shows");
  assert.match(draw(t, { href: "/work" }), /<div class="wboard one onfloor">/, "on the floor the band names it");
});

test("the world's tasks fold by kind: a date first in its row, a strip per pull request, and every kind open while a search narrows the list", (t) => {
  const world = (id, title, more) => task(id, more.state ?? "held", { title, turn: { party: "world", why: "held", on: { kind: "hold", id, task: null } }, ...more });
  const merge = (id, number) => ({ conditions: [{ id, kind: "merge", until: null, task: null, resource: `github:acme/shop#${number}`, met: null, met_as: null }] });
  const extra = [
    world(30, "Soon", { conditions: [{ id: 30, kind: "time", until: "2027-01-02T09:00:00Z", task: null, resource: null, met: null, met_as: null }], reason: "held: waits for acme/shop#1 to merge" }),
    world(31, "Cart", merge(31, 212)),
    world(32, "Prices", merge(32, 212)),
    world(33, "Docs", merge(33, 88)),
  ];
  const data = { ...DATA, [K("tasks")]: { ...TASKS, tasks: [...TASKS.tasks, ...extra] } };
  const html = draw(t, { data });
  order(html, 'id="work-world"', "For a date", "For a pull request", "acme/shop#212", "2 wait on it", "Cart", "Prices", "acme/shop#88", "Docs", "For CI", 'id="work-you"');
  assert.match(html, /<details class="wkind"><summary>.*?For a date<\/span><span class="wkc">1<\/span><span class="wkh">[^<]+<\/span><\/summary><\/details>/, "a date starts shut, its hint in its head and no row drawn");
  assert.doesNotMatch(html, /<span class="ti">Soon<\/span>/, "its reason names a merge, but its condition is a date");
  assert.match(html, /<a class="mono" href="https:\/\/github.com\/acme\/shop\/pull\/212"/);
  const searched = draw(t, { href: "/work?view=turn&q=o", data });
  assert.match(searched, /<span class="meta"><time dateTime="2027-01-02T09:00:00Z"[^>]*>[^<]+<\/time><a href="\/tasks\/30"/, "a search opens every kind, and a dated row starts with its date");
  assert.doesNotMatch(searched, /class="wkh"/, "an open kind needs no hint");
});

test("what waits on the person shows 3 rows and the count of the rest, and links the Desk", (t) => {
  const yours = Array.from({ length: 6 }, (_, at) => task(20 + at, "held", { title: `Yours ${at}`, turn: { party: "you", why: "held" } }));
  const html = draw(t, { data: { ...DATA, [K("tasks")]: { ...TASKS, tasks: [...TASKS.tasks, ...yours] } } });
  order(html, 'id="work-you"', "Kept back", "Reindex the catalog", "Yours 0", "5 more wait on you", "Open the Desk");
  assert.doesNotMatch(html, /Yours 1/);
});

test("a move the server refuses puts the row back and says why under it", async (t) => {
  const posted = [];
  globalThis.fetch = async (path, init) => {
    posted.push([path, JSON.parse(init.body)]);
    return { status: 409, json: async () => ({ error: "the queue changed" }) };
  };
  t.after(() => {
    delete globalThis.fetch;
    moving.set({ busy: null, notices: new Map(), open: null, pending: null });
  });
  const pending = { id: 6, band: "now", index: 0, revision: 9 };
  const move = moveTask({ id: 6, key: "ENG-6" }, { revision: 9, before: 5 }, pending);
  assert.deepEqual(moving.get().pending, pending, "drawn where it went while the server answers");
  await move;
  assert.deepEqual(posted, [["/api/tasks/6/move", { revision: 9, before: 5 }]]);
  assert.equal(moving.get().pending, null, "back where it was");
  assert.match(moving.get().notices.get(6), /^The state changed since this page loaded/);
  const html = draw(t);
  order(html, 'data-task-id="5"', 'data-task-id="6"', "The state changed since this page loaded");
});

test("a pending move draws the row at its new place until the server's next read", () => {
  const rows = (ids) => ids.map((id) => ({ task: { id } }));
  const groups = [{ band: "now", rows: rows([5, 6]) }, { band: "later", rows: rows([7]) }];
  const ids = (list) => list.map((group) => [group.band, group.rows.map((row) => row.task.id)]);
  assert.deepEqual(ids(placed(groups, { id: 6, band: "now", index: 0 })), [["now", [6, 5]], ["later", [7]]]);
  assert.deepEqual(ids(placed(groups, { id: 5, band: "later", index: 1 })), [["now", [6]], ["later", [7, 5]]]);
  assert.equal(placed(groups, null), groups);
});

test("a move by menu draws at once where it goes, and each queued row's Behind line follows the new order", () => {
  const queued = (id, why) => ({ id, key: `ENG-${id}`, band: "now", turn: { party: "room", why } });
  const bands = [{ band: "now", tasks: [queued(1, "starts when a runner has room"), queued(2, "behind ENG-1"), queued(3, "behind ENG-2")] }, { band: "later", tasks: [{ ...queued(4, "behind ENG-3, band now"), band: "later" }] }];
  const groups = bands.map((band) => ({ band: band.band, rows: band.tasks.map((task) => ({ task })) }));
  const words = (list) => list.flatMap((group) => group.rows.map((row) => `${row.task.id} ${row.task.turn.why}`));
  const down = menuPending(bands[0].tasks[1], { revision: 9, after: 3 }, { bands, revision: 9 });
  assert.deepEqual(down, { id: 2, band: "now", index: 2, revision: 9 });
  assert.deepEqual(words(placed(groups, down)), ["1 starts when a runner has room", "3 behind ENG-1", "2 behind ENG-3", "4 behind ENG-2, band now"]);
  const top = menuPending(bands[0].tasks[2], { revision: 9, top: true }, { bands, revision: 9 });
  assert.deepEqual(words(placed(groups, top)), ["3 starts when a runner has room", "1 behind ENG-3", "2 behind ENG-1", "4 behind ENG-2, band now"]);
  const later = menuPending(bands[0].tasks[0], { revision: 9, band: "later" }, { bands, revision: 9 });
  assert.deepEqual(later, { id: 1, band: "later", index: 1, revision: 9 });
  assert.deepEqual(words(placed(groups, later)), ["2 starts when a runner has room", "3 behind ENG-2", "4 behind ENG-3, band now", "1 behind ENG-4"]);
});

const REMOTE = "desktop:linear%3AENG-264";
const withTask = (id, value) => ({ ...DATA, [JSON.stringify(["task", id])]: value });

test("another machine's task shows no live line, diff or screenshot in the reader", (t) => {
  const html = draw(t, { href: `/work?task=${encodeURIComponent(REMOTE)}`, data: withTask(REMOTE, TASKS.tasks.at(-1)) });
  const pane = html.slice(html.indexOf('class="wpane"'));
  assert.match(pane, /Reindex the catalog.*Open the task.*>Cancel task<.*>Release</, "a kept task keeps Release");
  assert.doesNotMatch(pane, />Resume</, "its runner resumes only a blocked task");
  assert.doesNotMatch(pane, /class="wtail"|class="diff"|screenshot|class="term/);
});

test("a held task's reader keeps its turn, which names its reason and conditions, and Cancel, and no terminal", (t) => {
  const held = { ...TASKS.tasks[3], revision: 4, runs: [{ id: 3, tmux: "priory-7" }] };
  const html = draw(t, { href: "/work?task=7", data: withTask(7, held) });
  const pane = html.slice(html.indexOf('class="wpane"'));
  assert.match(pane, /held: until the release/);
  assert.match(pane, /id="pane-act-7-cancel"/);
  assert.match(pane, /aria-label="Close the task"/);
  assert.doesNotMatch(pane, /id="terminal"/, "the terminal is on the task's page");
});

test("a held task keeps its reason By turn", (t) => {
  assert.match(draw(t), /<span class="ti">Kept back<\/span>.*?held: until the release/);
});

test("a phone draws the groups one under the other, and opens a row's page", (t) => {
  const html = draw(t, { size: "compact" });
  assert.match(html, /^<div class="flat"><div class="top"><h1>Work<\/h1>.*?<\/div><div class="work">/, "its top bar leads, as each phone page's does, so a stale strip sits under it");
  assert.doesNotMatch(html, /class="wpane"|class="keybar"/);
  assert.match(html, /<div class="row trow" data-href="\/tasks\/5"/);
  assert.doesNotMatch(html, /data-pane=/);
});

test("a wide screen opens a row in the reader, and a key bar shows the keys; with no pick, no reader", (t) => {
  const html = draw(t, { href: "/work?view=turn&task=5" });
  assert.match(html, /data-href="\/tasks\/5" data-pane="5" aria-current="true"/);
  assert.match(html, /class="keybar"/);
  assert.doesNotMatch(draw(t), /class="wpane"/);
});

test("a search or a filter that leaves nothing says so, and a failed read says what failed", (t) => {
  assert.match(draw(t, { href: "/work?q=zzz" }), /No active task matches “zzz”\./);
  assert.match(draw(t, { data: { [K("tasks")]: { revision: 1, tasks: [] } } }), /No active task\. Add one with \+, or run priory add\./);
  assert.match(draw(t, { href: "/work", data: { [K("tasks")]: { revision: 1, tasks: [] }, [K("queue")]: QUEUE } }), /<h2 id="work-machine-workstation-h">.*?Nothing runs here, and nothing waits on you\./, "the floor of an idle factory still draws this machine");
  assert.match(draw(t, { data: {}, errors: { [K("tasks")]: ["/api/tasks", 500] } }), /<h2>Could not load tasks<\/h2><p>The server answered 500\./);
});

test("the search box follows Back and Forward while focused, and keeps the letters being typed", () => {
  const heard = new EventTarget();
  const sync = boxSync(heard);
  const box = { value: "alpha" };
  box.value = "be";
  sync.typed();
  sync.show(box, "b", true);
  assert.equal(box.value, "be", "the address arrives a draw behind the letters");
  box.value = "beta";
  sync.typed();
  heard.dispatchEvent(new Event("popstate"));
  sync.show(box, "alpha", true);
  assert.equal(box.value, "alpha", "Back with the box focused: the address wins");
  box.value = "alphab";
  sync.typed();
  sync.show(box, "alpha", true);
  assert.equal(box.value, "alphab");
  sync.show(box, "gamma", false);
  assert.equal(box.value, "gamma", "unfocused, the box shows the address");
  sync.stop();
  heard.dispatchEvent(new Event("popstate"));
  sync.show(box, "delta", true);
  assert.equal(box.value, "gamma", "a stopped sync hears no history move");
});

test("a queued task keeps its place, its Move and its own sentence when its turn is not the room's", (t) => {
  const asked = task(6, "queued", { title: "Second", band: "now", position: 2, turn: { party: "you", why: "ask 3: Which region?" } });
  const html = draw(t, { data: { ...DATA, [K("tasks")]: { ...TASKS, tasks: TASKS.tasks.map((each) => (each.id === 6 ? asked : each)) } } });
  order(html, 'id="work-room"', "First", "Second", 'id="work-world"');
  assert.match(html, /<span class="num">#2<\/span>.*?data-move="6"/, "it keeps its place and Move");
  assert.equal(html.split(">Second<").length, 2, "it shows once");
  assert.match(html, /Waiting for room<span class="count">2<\/span>/, "the count matches the rows");
  assert.match(html, /data-task-id="6".*?<svg class="mk you".*?<p class="turn"><span class="party">Waits on you:<\/span> ask 3: Which region\?<\/p>/, "its own mark and whole sentence");
});

test("a reason that holds the whole queue shows once in its head", (t) => {
  const paused = (each) => (each.state === "queued" ? { ...each, turn: { party: "you", why: "the factory is paused" } } : each);
  const html = draw(t, { data: { ...DATA, [K("tasks")]: { ...TASKS, tasks: TASKS.tasks.map(paused) } } });
  assert.match(html, /Waiting for room<span class="count">2<\/span><\/h2><div class="scroll"><div class="whold"><p class="turn"><span class="party">Waits on you:<\/span> the factory is paused<\/p><\/div>/);
  assert.equal(html.split('<div role="listitem" class="drag"').length, 3, "each queued task still shows once");
});

test("a done task's pane keeps Say while its pull request is open, so Rebase fills a draft the person sees", (t) => {
  const pull = { repo: "acme/shop", number: 212, url: "https://github.com/acme/shop/pull/212", base: "main", state: "open", checks: [], conflict: { base: "main", head: "abc", woken: null } };
  const done = { ...TASKS.tasks[5], revision: 4, repo: "acme/shop", pull_request: pull, pull_requests: [pull] };
  const pane = (task) => { const html = draw(t, { href: "/work?task=9", data: withTask(9, task) }); return html.slice(html.indexOf('class="wpane"')); };
  const open = pane(done);
  assert.match(open, /Rebase and resolve conflicts/);
  assert.match(open, /id="say"/, "the draft has a field");
  assert.doesNotMatch(pane({ ...done, pull_request: { ...pull, state: "merged" }, pull_requests: [{ ...pull, state: "merged" }] }), /id="say"/, "a done task with no open pull request has none");
});

test("Work opens on the floor: a band per machine, the stage columns as headings, and the rest folded", (t) => {
  const html = draw(t, { href: "/work" });
  order(html, 'id="work-machine-workstation"', "Queued and waiting", 'Plan<span class="fn">0', 'Build<span class="fn">2', "Kept back", "Ship the invoices", 'id="work-machine-desktop"', "No stage", "desktop runs a release that sends no stage.", "Reindex the catalog");
  assert.match(html, /<a class="fcard agent" href="\/tasks\/1" data-key="1" data-pane="1">/, "one link, so one stop, that opens the reader");
  assert.doesNotMatch(html, />First</, "a queued task folds, and draws only once opened");
  assert.match(html, /aria-checked="true"[^>]*><svg[^]*?<\/svg>Floor</, "the view control names each view beside its icon");
});

test("older addresses land: By machine on the floor, By lane and a group By turn", (t) => {
  assert.match(draw(t, { href: "/work?view=machine" }), /class="floor"/);
  assert.match(draw(t, { href: "/work?view=lane" }), /id="work-agents"/);
  assert.match(draw(t, { href: "/work?group=room" }), /id="work-room"/);
});

test("a phone shows one machine at a time, with a switch that counts each one's stops", (t) => {
  const stopped = task(3, "blocked", { title: "Stopped here", stage: "build", turn: { party: "you", why: "tests failed" } });
  const html = draw(t, { href: "/work?machine=desktop", size: "compact", data: { ...DATA, [K("tasks")]: { ...TASKS, tasks: [...TASKS.tasks, stopped] } } });
  assert.match(html, /<nav class="fswitch" aria-label="Machines"><a href="[^"]*machine=workstation">workstation<span class="fn stop">1<\/span><\/a><a href="[^"]*machine=desktop" aria-current="page">desktop<\/a><\/nav>/);
  assert.doesNotMatch(html, /id="work-machine-workstation"/);
  assert.match(html, /<a class="fcard yours" href="\/tasks\/desktop:linear%3AENG-264" data-key="desktop:linear%3AENG-264">/, "a phone opens the task's page, not a reader");
  assert.match(html, /<details class="ffold wfind"><summary class="iconbtn" aria-label="Filter tasks"><svg class="ico s20" viewBox="0 0 24 24" aria-hidden="true"><path d="M2 5h20"><\/path>/, "the search and the filters wait behind one filter button, not a second search icon");
  assert.match(html, /<header class="titlebar whead"><div class="tbrow"><p class="meta">[^]*?<\/p><div class="seg wviews"/, "a phone's title bar leaves the title to the top bar");
  assert.match(draw(t, { href: "/work?q=perf", size: "compact" }), /<details class="ffold wfind" open="">.*aria-label="Filter tasks"><svg[^]*?<\/svg><span class="num">1<\/span>/, "a search opens it and counts");
});
