import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";

// The data modules these pages import read the device's storage and the page as they load.
const sheet = { addEventListener() {}, open: false };
Object.assign(globalThis, {
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  document: { hidden: false, addEventListener() {}, getElementById: () => sheet, documentElement: { dataset: {} } },
  addEventListener() {},
  matchMedia: () => ({ matches: false, addEventListener() {} }),
});
const { client, keyOf } = await import("../queries.js");
const { QueueList, QueuePage, closed, moving } = await import("./Queue.jsx");
const { Place } = await import("./place.js");

const SINCE = "2026-11-25T10:00:00Z";
const task = (id, state, more = {}) => ({ id, key: `linear:ENG-${id}`, state, workflow: "build", step: "implement", lane: "web", band: "now", since: SINCE, ...more });

function draw(t, Part, { href = "/tasks", size = "wide", data = {}, errors = {} } = {}) {
  const cache = client({ api: async () => ({}) });
  for (const [key, value] of Object.entries(data)) cache.setQueryData(JSON.parse(key), value);
  // Each error as the api answers it: what failed, and the path and status it names.
  for (const [key, [path, status]] of Object.entries(errors)) cache.getQueryCache().build(cache, { queryKey: JSON.parse(key) }).setState({ status: "error", error: Object.assign(new Error(`${path} answered ${status}`), { path, status }) });
  t.after(() => cache.clear());
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ href, size }}><Part /></Place.Provider></QueryClientProvider>);
}
const K = (name, all) => JSON.stringify(keyOf(name, { all: { asks: false, tasks: Boolean(all), runs: Boolean(all) } }));

const QUEUE = {
  revision: 9,
  bands: ["now", "later"],
  waiting: [
    task(5, "queued", { band_position: 1, title: "First" }),
    task(6, "queued", { band_position: 2, title: "Second" }),
    task(7, "held", { reason: "" }),
  ],
  ended: [task(8, "done", { ended: SINCE })],
  up_next: [{ kind: "queued", task: 5, key: "linear:ENG-5", why: "first in the queue", at: SINCE }],
  lanes: [{ lane: "web", running: 2, cap: 2, max_running: 2, window: null, max_running_outside: null }],
};
const RUNNING = [
  { run: 31, task: 3, key: "linear:ENG-3", title: "Fix the flaky checkout test", band: "today", step: "build", agent: "claude", runner: "desk", started: SINCE },
  { run: 32, task: 4, key: "linear:ENG-4", title: null, band: "later", step: "plan", agent: "claude", runner: null, started: SINCE },
];
// One chevron in either state: app.css turns it down while its section is open.
const head = (name, label, count, open = true) => `<section class="qsec" id="queue-${name}"><h2 class="qhead"><button type="button" aria-expanded="${open}" aria-controls="queue-${name}-body"><svg[^>]*><path d="m9 18 6-6-6-6"></path></svg>${label}<span class="num">${count}</span></button>`;

test("the Queue draws its sections in order, with Up next, lane caps, bands and Move menus as before", (t) => {
  const html = draw(t, QueueList, { href: "/queue", data: { [K("queue")]: QUEUE } });
  assert.match(html, new RegExp(`<div class="scroll">${head("running", "Running", 0)}</h2>.*${head("waiting", "Waiting", 2)}</h2>.*${head("up_next", "Up next", 1)}<span>next 3 runs</span></h2>.*${head("held", "Held", 1)}</h2>.*${head("ended", "Last day", 1, false)}</h2><div id="queue-ended-body" hidden=""></div></section></div></div>$`));
  assert.match(html, /<div id="queue-up_next-body"><div class="strip"><ol><li><time [^>]*>now, when a runner has room<\/time><a href="\/tasks\/5" title="task 5"><span class="mono">ENG-5<\/span> first in the queue<\/a><\/li><\/ol><\/div>/);
  assert.match(html, /<div class="sec">Lane caps<span>runs per lane on this runner<\/span><\/div><ul class="strip caps"><li><span class="mono">web<\/span><span class="t-warn">2 of 2 running<\/span><span class="cap">max_running 2<\/span><\/li><\/ul>/);
  assert.match(html, /<table class="tbl q"><thead><tr><th class="r">#<\/th><th>State<\/th><th>Task<\/th><th>Title and why it waits<\/th><th><span class="sr">Move<\/span><\/th><\/tr><\/thead><tbody><tr class="grp"><td colSpan="5">Band now<span>2<\/span><\/td><\/tr><tr data-href="\/tasks\/5"><td class="r">#1<\/td>/);
  assert.match(html, /<td class="q full"><span>Second<\/span><span class="why t3">Waits behind linear:ENG-5 in band now.<\/span><\/td><td class="act"><details class="move" data-move="6"><summary id="move-6" class="btn secondary" aria-label="Move ENG-6">Move<svg/);
  assert.match(html, /<div class="pick"><button type="button" id="move-6-0" data-action="move" data-task="6" data-option="0">To the top<\/button><button type="button" id="move-6-1" data-action="move" data-task="6" data-option="1">Up one<\/button><button type="button" id="move-6-2" data-action="move" data-task="6" data-option="2">To band later<\/button><\/div><\/details>/);
});

test("Running lists each live run with its band, step, runner and age, opening its task's runs", (t) => {
  const queue = { ...QUEUE, running: RUNNING };
  const wide = draw(t, QueueList, { href: "/queue", data: { [K("queue")]: queue } });
  assert.match(wide, new RegExp(`${head("running", "Running", 2)}</h2><div id="queue-running-body"><table class="tbl qrun"><thead><tr><th><span class="sr">State</span></th><th>Task</th><th>Title</th><th>Band</th><th>Step</th><th>Runner</th><th class="r">Running for</th></tr></thead>`));
  assert.match(wide, /<tr data-href="\/tasks\/3#run-31"><td><span class="tile [^"]*" role="img" aria-label="running">.*?<\/span><\/td><td class="mono"><a href="\/tasks\/3#run-31" title="run 31">ENG-3<\/a><\/td><td>Fix the flaky checkout test<\/td><td>today<\/td><td class="wf">build<\/td><td class="mono">desk<\/td><td class="r"><time dateTime="2026-11-25T10:00:00Z"/);
  assert.match(wide, /<td>later<\/td><td class="wf">plan<\/td><td class="mono"><\/td>/);
  const phone = draw(t, QueuePage, { href: "/queue", size: "compact", data: { [K("queue")]: queue } });
  assert.match(phone, /<div class="row" data-href="\/tasks\/3#run-31"><span class="tile [^"]*" role="img" aria-label="running">.*?<span class="l1"><span class="aside" aria-hidden="true"><span class="age"><time [^>]*>[^<]+<\/time><\/span><\/span><span class="parts"><a class="mono" href="\/tasks\/3#run-31" title="run 31">ENG-3<\/a><span>build<\/span><span>band today<\/span><\/span><span class="sr"><span class="age"><time [^>]*>[^<]+<\/time><\/span><\/span><\/span><span class="l2 r">Fix the flaky checkout test<\/span><span class="l3">on desk<\/span><\/div>/);
  assert.match(phone, /title="run 32">ENG-4<\/a><span>plan<\/span><span>band later<\/span><\/span><span class="sr"><span class="age"><time [^>]*>[^<]+<\/time><\/span><\/span><\/span><span class="l2 r"><\/span><\/div>/);
});

test("the Queue's tables break a long key into parts that wrap whole", (t) => {
  const long = { key: "schedule:mutation-cleanup@2026-12-25T01:00:00Z", step: "mutation-cleanup" };
  const queue = { ...QUEUE, running: [{ ...RUNNING[0], ...long }], waiting: QUEUE.waiting.map((task, at) => (at ? task : { ...task, ...long })) };
  const wide = draw(t, QueueList, { href: "/queue", data: { [K("queue")]: queue } });
  assert.match(wide, /title="run 31"><span class="part">schedule:<\/span><span class="part">mutation-cleanup@<\/span><span class="part">2026-12-25T<\/span><span class="part">01:00:00Z<\/span><\/a><\/td><td>Fix the flaky checkout test<\/td><td>today<\/td><td class="wf">mutation-cleanup<\/td>/);
  assert.match(wide, /<td class="mono"><a href="\/tasks\/\d+" title="task \d+"><span class="part">schedule:<\/span><span class="part">mutation-cleanup@<\/span><span class="part">2026-12-25T<\/span><span class="part">01:00:00Z<\/span><\/a><\/td><td class="q full">/);
});

test("another runner's live run opens its task's page there, and a run id two runners share draws twice", (t) => {
  const theirs = (runner) => ({ run: 31, task: null, key: "linear:ENG-9", title: "Ship the docs", band: null, step: "build", agent: "claude", runner, started: SINCE });
  const queue = { ...QUEUE, view_only: true, unheard: [], running: [theirs("laptop"), theirs("server")] };
  const wide = draw(t, QueueList, { href: "/queue", data: { [K("queue")]: queue } });
  assert.match(wide, new RegExp(`${head("running", "Running", 2)}</h2>`));
  assert.match(wide, /<tr data-href="\/tasks\/laptop:linear%3AENG-9"><td>.*?<\/td><td class="mono"><a href="\/tasks\/laptop:linear%3AENG-9" title="run 31 on laptop">ENG-9<\/a><\/td><td>Ship the docs<\/td><td><\/td><td class="wf">build<\/td><td class="mono">laptop<\/td>/);
  assert.match(wide, /title="run 31 on server">ENG-9<\/a><\/td><td>Ship the docs<\/td><td><\/td><td class="wf">build<\/td><td class="mono">server<\/td>/);
});

test("an empty Running speaks for the runners it hears from, and an empty Waiting counts the held and asleep tasks", (t) => {
  const none = { ...QUEUE, waiting: [], up_next: [], lanes: [], ended: [], running: [] };
  const viewing = draw(t, QueueList, { href: "/queue", data: { [K("queue")]: { ...none, view_only: true, unheard: ["laptop"] } } });
  assert.match(viewing, /<div id="queue-running-body"><p class="empty">No task runs on any runner now. This machine has not heard from laptop lately, so it may still run tasks.<\/p>/);
  const parked = draw(t, QueueList, { href: "/queue", data: { [K("queue")]: { ...none, waiting: [task(7, "held")], asleep: [task(9, "asleep")] } } });
  assert.match(parked, /<div id="queue-running-body"><p class="empty">No task runs on this runner now. 2 tasks wait for a person or a condition: 1 held, 1 asleep.<\/p>/);
  assert.match(parked, /<div id="queue-waiting-body"><p class="empty">No task waits for room. 2 tasks wait for a person or a condition: 1 held, 1 asleep.<\/p><\/div>/);
});

test("each empty section says what it waits for, and the factory reads idle only when nothing runs or waits", (t) => {
  const empty = { ...QUEUE, waiting: [], up_next: [], lanes: [], ended: [] };
  const busy = draw(t, QueueList, { href: "/queue", data: { [K("queue")]: { ...empty, running: RUNNING } } });
  assert.match(busy, /<div id="queue-waiting-body"><p class="empty">Nothing waits. A new task starts as soon as a runner has room.<\/p><\/div>/);
  assert.match(busy, /<div id="queue-up_next-body"><p class="empty">Nothing is queued or scheduled to run next.<\/p><\/div>/);
  const idle = draw(t, QueueList, { href: "/queue", data: { [K("queue")]: empty } });
  const midStep = draw(t, QueueList, { href: "/queue", data: { [K("queue")]: { ...empty, busy: { running: 1, blocked: 0 } } } });
  assert.match(midStep, /<div id="queue-running-body"><p class="empty">No agent runs on this runner now, but the factory is not idle: 1 running at a step with no agent, 0 blocked.<\/p>/);
  assert.match(idle, /<div id="queue-running-body"><p class="empty">The factory is idle: no task runs or waits. Add a task, or wait for the next schedule below.<\/p><\/div>/);
  assert.match(draw(t, QueueList, { href: "/queue", data: { [K("queue")]: QUEUE } }), /<div id="queue-running-body"><p class="empty">No task runs on this runner now. The first waiting task starts when a runner has room.<\/p>/);
  assert.match(idle, /<div id="queue-held-body"><p class="empty">No task is held. A task waits here while a person or a condition holds it.<\/p><\/div>/);
});

test("a closed section keeps its header and count, and a link to a section opens it", (t) => {
  t.after(() => closed.set(new Set(["ended"])));
  closed.set(new Set(["running", "waiting"]));
  const html = draw(t, QueueList, { href: "/queue", data: { [K("queue")]: { ...QUEUE, running: RUNNING } } });
  assert.match(html, new RegExp(`${head("running", "Running", 2, false)}</h2><div id="queue-running-body" hidden=""></div></section>${head("waiting", "Waiting", 2, false)}</h2><div id="queue-waiting-body" hidden=""></div>`));
  assert.match(html, new RegExp(`${head("ended", "Last day", 1)}</h2><div id="queue-ended-body"><div class="row" data-href="/tasks/8">`));
  assert.match(draw(t, QueueList, { href: "/queue?view=waiting", data: { [K("queue")]: QUEUE } }), new RegExp(head("waiting", "Waiting", 2)));
});

test("an open Move menu stays open, and its refusal shows under its row", (t) => {
  t.after(() => moving.set({ busy: null, notices: new Map(), open: null }));
  moving.set({ busy: 5, notices: new Map([[5, "Not moved: the queue changed."]]), open: 5 });
  const html = draw(t, QueuePage, { href: "/queue", size: "compact", data: { [K("queue")]: QUEUE } });
  assert.match(html, /<div class="row qrow" data-href="\/tasks\/5">.*<span class="l1"><span class="aside" aria-hidden="true"><span class="age"><time [^>]*>[^<]+<\/time><\/span><\/span><span class="parts"><span class="num">#1<\/span><a class="mono" href="\/tasks\/5" title="task 5">ENG-5<\/a><span>queued<\/span><\/span>/);
  assert.match(html, /<span class="l3 wrap">Waits for its turn: first in band now.<\/span><details class="move" data-move="5" open="">/);
  assert.match(html, /id="move-5-0" data-action="move" data-task="5" data-option="0" aria-disabled="true">Down one/);
  assert.match(html, /<\/details><p class="note warn" role="status"><svg[^>]*>.*?<\/svg><span>Not moved: the queue changed.<\/span><\/p><\/div>/);
  assert.match(html, /<div class="sec">Band now<span>2<\/span><\/div><div class="row qrow"/);
});

test("the Queue's Held and Last day sections draw task rows, with stacks from the tasks listing", (t) => {
  const tasks = { tasks: [task(7, "held", { stack: [{ state: "open" }, { state: "merged" }] })] };
  const held = draw(t, QueueList, { href: "/queue?view=held", size: "medium", data: { [K("queue")]: QUEUE, [K("tasks")]: tasks } });
  assert.match(held, /<div class="row" data-href="\/tasks\/7">.*<span>held<\/span><span class="tag">2 PRs<\/span>.*<span class="l3"><span class="t-[a-z]+">held<\/span><\/span>/);
  assert.match(draw(t, QueueList, { href: "/queue?view=ended", data: { [K("queue")]: { ...QUEUE, ended: [] } } }), /<div id="queue-ended-body"><p class="empty">No task ended in the last day.<\/p><\/div><\/section><\/div><\/div>$/);
  assert.match(draw(t, QueueList, { errors: { [K("queue")]: ["/api/queue", 500] } }), /<div class="scroll"><div class="pagestate" role="alert"><svg[^]*?<\/svg><h2>Could not load the queue<\/h2><p>The server answered 500. Check that <code>priory serve<\/code> or the daemon runs, then retry.<\/p><div class="acts"><button type="button" class="btn primary">Retry<\/button><a class="btn secondary" href="\/">Open the Desk<\/a><\/div><p class="more">Details: GET \/api\/queue, 500.<\/p><\/div><\/div><\/div>$/);
});
