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
const { TasksList, TasksPage, boxSync } = await import("./Tasks.jsx");
const { session } = await import("../session.js");
const { Place } = await import("./place.js");

const SINCE = "2026-11-25T10:00:00Z";
const task = (id, state, more = {}) => ({ id, key: `linear:ENG-${id}`, state, workflow: "build", step: "implement", lane: "web", band: "now", since: SINCE, ...more });
const TASKS = {
  revision: 7,
  older: 3,
  tasks: [
    task(1, "running", { title: "Ship <it>", stack: [{ state: "open" }, { state: "open" }] }),
    task(2, "blocked", { reason: "needs a key", batch: 4 }),
    task(3, "done"),
    { key: "linear:ENG-262", runner: "laptop", hold: "kept", workflow: "build", since: SINCE, last_seen: SINCE, generation: 2, title: "Remote work", submissions: [{ act: "cancel" }] },
  ],
};

function draw(t, Part, { href = "/tasks", size = "wide", data = {}, errors = {} } = {}) {
  const cache = client({ api: async () => ({}) });
  for (const [key, value] of Object.entries(data)) cache.setQueryData(JSON.parse(key), value);
  // Each error as the api answers it: what failed, and the path and status it names.
  for (const [key, [path, status]] of Object.entries(errors)) cache.getQueryCache().build(cache, { queryKey: JSON.parse(key) }).setState({ status: "error", error: Object.assign(new Error(`${path} answered ${status}`), { path, status }) });
  t.after(() => cache.clear());
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ href, size }}><Part /></Place.Provider></QueryClientProvider>);
}
const LIVE = JSON.stringify(["live-runs"]);
const K = (name, all) => JSON.stringify(keyOf(name, { all: { asks: false, tasks: Boolean(all), runs: Boolean(all) } }));

test("Tasks draws its views, facets and table rows as before React", (t) => {
  const html = draw(t, TasksList, { data: { [K("tasks")]: TASKS } });
  assert.match(html, /^<div class="list" role="region" aria-label="Tasks"><div class="lhead"><h1>Tasks<\/h1><\/div><nav class="views" aria-label="Saved views"><a href="\/tasks\?view=active" aria-current="true">Active<span class="num">3<\/span><\/a><a href="\/tasks\?view=running" aria-current="false">Running now<\/a><a href="\/tasks\?view=changed" aria-current="false">Changed<span class="num">0<\/span><\/a><a href="\/tasks\?view=blocked" aria-current="false">Blocked<span class="num">1<\/span><\/a><a href="\/tasks\?view=ended" aria-current="false">Ended<span class="num">4<\/span><\/a><label class="find"><svg[^>]*>.*?<\/svg><span class="sr">Search tasks<\/span><input type="search" data-search=""[^>]* placeholder="Search key, title, lane or step"[^>]*\/><kbd aria-hidden="true">\/<\/kbd><\/label><\/nav><div class="facets" aria-label="Facets"><details class="facet"><summary aria-label="Filter by state">State<svg/);
  assert.match(html, /<div class="scroll"><table class="tbl tasks"><thead><tr><th>State<\/th><th>Task<\/th><th>Title<\/th><th class="wf">Workflow and step<\/th><th class="runner">Runner<\/th><th class="lane">Lane<\/th><th class="band">Band<\/th><th class="r age" aria-sort="descending">Changed<span aria-hidden="true"> ↓<\/span><\/th><th class="go"><span class="sr">Open<\/span><\/th><\/tr><\/thead><tbody><tr data-href="\/tasks\/1"><td><span class="sti t-/);
  assert.match(html, /<td class="mono"><a href="\/tasks\/1" title="task 1">ENG-1<\/a><\/td><td class="q full"><span class="line"><span>Ship &lt;it&gt;<\/span><\/span><\/td><td class="wf">build <span class="t3 part">implement<\/span><\/td><td><\/td><td>web<\/td><td>now<\/td><td class="r"><time[^>]*>[^<]*<\/time><\/td><td class="go"><svg/);
  // A task with no title says so, never its key twice. Its batch tag follows the title, outside the text the ellipsis cuts.
  assert.match(html, /<td class="q full"><span class="line"><span class="t3">No title yet<\/span><a class="tag" href="\/batches\/4"><svg[^>]*>.*?<\/svg>batch 4<\/a><\/span><span class="why t-[a-z]+">needs a key<\/span><\/td>/);
  // A runner facet shows in a factory of several runners, and names no runner here.
  assert.match(html, /<summary aria-label="Filter by runner">Runner/);
  // Another runner's task opens its own page, and names its runner in the Runner column.
  assert.match(html, /<tr class="remote" data-href="\/tasks\/laptop:linear%3AENG-262"><td><span class="sti"><span class="tile [a-z]+ sm" role="img" aria-label="elsewhere">/);
  assert.match(html, /<td class="mono"><a href="\/tasks\/laptop:linear%3AENG-262" title="task on laptop">ENG-262<\/a><\/td>/);
  assert.match(html, /<span class="why"><span class="t-action">Sent to laptop: cancel<\/span><\/span><\/td><td class="wf">build<\/td><td>laptop<span class="t-warn"> last seen [^<]+<\/span><\/td>/);
  assert.match(html, /<td class="r"><time [^>]*>[^<]*<\/time><\/td><td class="go"><svg/);
  assert.ok(!html.includes("On runner") && !html.includes("remote-open"));
});

test("Running now lists each live run's task, step, agent, runner and age, and opens the task at the run", (t) => {
  const runs = { runs: [
    { run: 12, task: 1, key: "linear:ENG-1", step: "implement", agent: "coder", model: "claude-opus-5-5", started: SINCE },
    { run: 9, task: 2, key: "linear:ENG-2", step: "plan", agent: "planner", started: SINCE, ended: SINCE, end: "moved" },
  ] };
  const local = { ...TASKS, tasks: TASKS.tasks.map((one) => (one.id === 1 ? { ...one, runner: "desktop" } : one)) };
  const wide = draw(t, TasksList, { href: "/tasks?view=running", data: { [K("tasks")]: local, [LIVE]: runs } });
  assert.match(wide, /<a href="\/tasks\?view=active" aria-current="false">Active<span class="num">3<\/span><\/a><a href="\/tasks\?view=running" aria-current="true">Running now<span class="num">1<\/span><\/a>/);
  assert.match(wide, /<table class="tbl tasks running"><thead><tr><th>State<\/th><th>Task<\/th><th>Title<\/th><th>Step<\/th><th>Agent and model<\/th><th>Runner<\/th><th class="r">Age<\/th>/);
  assert.match(wide, /<tr data-href="\/tasks\/1#run-12"><td><span class="sti[^"]*">.*?running<\/span><\/td><td class="mono"><a href="\/tasks\/1#run-12" title="task 1, run 12">ENG-1<\/a><\/td><td class="q full"><span class="line"><span>Ship &lt;it&gt;<\/span><\/span><\/td><td class="wf">implement<\/td><td>coder <span class="t3">claude-opus-5-5<\/span><\/td><td>desktop<\/td><td class="r"><time/);
  assert.ok(!wide.includes("#run-9"), "an ended run is not running now");
  const phone = draw(t, TasksPage, { href: "/tasks?view=running&q=zzz", size: "compact", data: { [K("tasks")]: TASKS, [LIVE]: runs } });
  assert.match(phone, /<p class="empty">No task matches “zzz”\.<\/p>/);
  const one = draw(t, TasksPage, { href: "/tasks?view=running", size: "compact", data: { [K("tasks")]: TASKS, [LIVE]: runs } });
  assert.match(one, /<div class="row" data-href="\/tasks\/1#run-12">.*<span class="l3"><span>coder, claude-opus-5-5<\/span><span>run 12<\/span><\/span>/);
  assert.match(draw(t, TasksList, { href: "/tasks?view=running", data: { [K("tasks")]: TASKS, [LIVE]: { runs: [] } } }), /<p class="empty">No run is live\. A run shows here while an agent works on a step\.<\/p>/);
});

test("Running now lists another runner's live run with its task, linked by key, never /tasks/null", (t) => {
  const runs = { runs: [{ run: 4, task: null, runner: "laptop", key: "linear:ENG-262", step: "implement", agent: "coder", started: SINCE }] };
  const wide = draw(t, TasksList, { href: "/tasks?view=running", data: { [K("tasks")]: TASKS, [LIVE]: runs } });
  assert.match(wide, /Running now<span class="num">1<\/span>/);
  assert.match(wide, /<tr data-href="\/tasks\/laptop:linear%3AENG-262"><td>.*?<a href="\/tasks\/laptop:linear%3AENG-262" title="task on laptop, run 4">ENG-262<\/a><\/td><td class="q full"><span class="line"><span>Remote work<\/span>/);
  assert.match(wide, /<td>laptop<\/td>/);
  assert.ok(!wide.includes("/tasks/null"));
});

test("Tasks never reads the full runs listing, and a failed live read says so in Running now only", (t) => {
  const errors = { [LIVE]: ["/api/runs?live=1", 503] };
  const active = draw(t, TasksList, { data: { [K("tasks")]: TASKS }, errors });
  assert.match(active, /Running now<\/a>/, "the chip shows no count");
  assert.ok(!active.includes("pagestate"));
  assert.match(draw(t, TasksList, { href: "/tasks?view=running", data: { [K("tasks")]: TASKS }, errors }), /<h2>Could not load runs<\/h2>.*Details: GET \/api\/runs\?live=1, 503\./);
});

test("Tasks on a phone draws rows, a picked facet and its older rows", (t) => {
  const html = draw(t, TasksPage, { href: "/tasks?view=ended&state=done", size: "compact", data: { [K("tasks")]: TASKS } });
  assert.match(html, /^<div class="top"><h1>Tasks<\/h1><span class="sp"><\/span><\/div><div class="panel" role="region" aria-label="Tasks"><div class="scroll"><nav class="views"/);
  assert.match(html, /<a href="\/tasks\?view=ended&amp;state=done" aria-current="true">Ended<span class="num">1<\/span><\/a>/);
  assert.match(html, /<a class="facet" aria-current="true" href="\/tasks\?view=ended" aria-label="State: done. Clear">done<svg/);
  assert.match(html, /<div class="row" data-href="\/tasks\/3"><span class="tile [a-z]+ " role="img" aria-label="done">.*<span class="l1"><span class="aside" aria-hidden="true"><span class="age"><time [^>]*>[^<]+<\/time><\/span><\/span><span class="parts"><a class="mono" href="\/tasks\/3" title="task 3">ENG-3<\/a><span>build, implement<\/span><span>done<\/span><\/span>/);
  assert.match(html, /<span class="l3"><span>web<\/span><span>now<\/span><\/span><span class="chev"><svg/);
  assert.match(html, /<p class="empty" data-older="tasks">Loading older tasks…<\/p><\/div><\/div>$/);
});

test("a changed task has a dot and a bold title in both rows, and the Changed view says since when", (t) => {
  const changed = { ...TASKS, last_visit: "2026-11-24T08:05:00Z", tasks: TASKS.tasks.map((one) => ({ ...one, changed: one.id === 2 ? "2026-11-25T09:00:00Z" : one.id ? null : undefined })) };
  const wide = draw(t, TasksList, { href: "/tasks?view=changed", data: { [K("tasks")]: changed } });
  assert.match(wide, /<a href="\/tasks\?view=changed" aria-current="true">Changed<span class="num">1<\/span><\/a>/);
  assert.match(wide, /<p class="note runners">Changed since you looked at Nov 24, \d\d:05, newest change first\.<\/p><table/);
  assert.match(wide, /<tbody><tr class="changed" data-href="\/tasks\/2"><td><span class="sr">Changed\. <\/span><span class="sti/);
  assert.ok(!wide.includes('data-href="/tasks/1"'), "an unchanged task stays out of the view");
  const phone = draw(t, TasksPage, { size: "compact", data: { [K("tasks")]: changed } });
  assert.match(phone, /<div class="row changed" data-href="\/tasks\/2"><span class="sr">Changed\. <\/span><span class="tile [a-z]+ " role="img" aria-label="blocked">/);
  assert.match(phone, /<div class="row" data-href="\/tasks\/1">/);
});

test("Tasks list rows tag a stack, and a blocked task shows why", (t) => {
  const html = draw(t, TasksList, { size: "medium", data: { [K("tasks")]: TASKS } });
  assert.match(html, /<span>running<\/span><span class="tag">2 PRs<\/span><\/span><span class="sr">/);
  assert.match(html, /<span class="l3"><span class="t-[a-z]+">needs a key<\/span><a class="tag" href="\/batches\/4">/);
  assert.match(html, /<div class="row remote" data-href="\/tasks\/laptop:linear%3AENG-262"><span class="tile [a-z]+ " role="img" aria-label="elsewhere">/);
});

test("Tasks draws its title, then why its own read failed, and keeps its rows through a failed re-read", (t) => {
  assert.equal(draw(t, TasksList), '<div class="list" role="region" aria-label="Tasks"><div class="lhead"><h1>Tasks</h1></div><div class="scroll"></div></div>', "nothing for 300 ms under the title");
  assert.match(draw(t, TasksList, { errors: { [K("tasks")]: ["/api/tasks", 503] } }), /<div class="scroll"><div class="pagestate" role="alert"><svg[^]*?<\/svg><h2>Could not load tasks<\/h2><p>The daemon on this runner did not answer. Check that <code>priory serve<\/code> or the daemon runs, then retry.<\/p><div class="acts"><button type="button" class="btn primary">Retry<\/button><a class="btn secondary" href="\/">Open the Desk<\/a><\/div><p class="more">Details: GET \/api\/tasks, 503.<\/p><\/div><\/div><\/div>$/);
  t.after(() => session.set({ ...session.get(), failed: null }));
  session.set({ ...session.get(), failed: "/api/desk answered 503" });
  const phone = draw(t, TasksPage, { size: "compact" });
  assert.match(phone, /^<div class="top"><h1>Tasks<\/h1>.*<h2>Could not load tasks<\/h2><p>The connection to the daemon is lost. Check that/, "another listing's failure names this page, not the desk");
  assert.ok(!phone.includes("/api/desk"));
  assert.match(draw(t, TasksList, { data: { [K("tasks")]: TASKS } }), /ENG-262/);
});

const chipsOf = (html) => [...html.matchAll(/aria-current="(?:true|false)">(Active|Blocked|Ended)<span class="num">(\d+)<\/span>/g)].map(([, view, count]) => `${view} ${count}`);
const rowsOf = (html) => [...html.matchAll(/<tr (?:class="remote" )?data-(?:href|action)="([^"]+)"(?: data-task="([^"]+)")?/g)].map(([, href, task]) => task ?? href);

test("a search filters each view in its order, counts the loaded tasks only and marks what it found", (t) => {
  const all = draw(t, TasksList, { href: "/tasks?q=eng", data: { [K("tasks")]: TASKS } });
  assert.deepEqual(chipsOf(all), ["Active 3", "Blocked 1", "Ended 1"], "the 3 older tasks count only without a search");
  assert.deepEqual(rowsOf(all), ["/tasks/1", "/tasks/2", "/tasks/laptop:linear%3AENG-262"]);
  const blocked = draw(t, TasksList, { href: "/tasks?view=blocked&q=eng", data: { [K("tasks")]: TASKS } });
  assert.deepEqual(rowsOf(blocked), ["/tasks/2"]);
  const ended = draw(t, TasksList, { href: "/tasks?view=ended&q=eng", data: { [K("tasks")]: TASKS } });
  assert.deepEqual(rowsOf(ended), ["/tasks/3"]);
  assert.match(ended, /<tr class="grp" data-older="tasks"><td colSpan="9">Loading older tasks…<\/td><\/tr>/, "Ended still loads its older tasks to match them");

  const title = draw(t, TasksList, { href: "/tasks?q=wrk", data: { [K("tasks")]: TASKS } });
  assert.deepEqual(chipsOf(title), ["Active 1", "Blocked 0", "Ended 0"]);
  assert.match(title, /<td class="q full"><span class="line"><span>Remote <b class="hit">w<\/b>o<b class="hit">rk<\/b><\/span><\/span>/);
  const lane = draw(t, TasksPage, { href: "/tasks?q=wb", size: "compact", data: { [K("tasks")]: TASKS } });
  assert.match(lane, /<span class="l3"><span><b class="hit">w<\/b>e<b class="hit">b<\/b><\/span><span>now<\/span><\/span>/);
  assert.match(draw(t, TasksList, { href: "/tasks?q=ENG1", data: { [K("tasks")]: TASKS } }), /<a href="\/tasks\/1" title="task 1"><b class="hit">ENG<\/b>-<b class="hit">1<\/b><\/a>/);
});

test("a search that finds nothing says so in place of the view's empty text", (t) => {
  const html = draw(t, TasksList, { href: "/tasks?view=blocked&q=zzz", data: { [K("tasks")]: TASKS } });
  assert.match(html, /<p class="empty">No task matches “zzz”.<\/p>/);
  assert.ok(!html.includes("No blocked tasks"));
});

test("the search rides in the address with the facets, and every view and facet link keeps both", (t) => {
  const html = draw(t, TasksList, { href: "/tasks?view=active&state=running&q=ship", data: { [K("tasks")]: TASKS } });
  assert.match(html, /<input type="search" data-search=""[^>]* value="ship"\/><kbd aria-hidden="true">Esc<\/kbd>/);
  assert.deepEqual(chipsOf(html), ["Active 1", "Blocked 0", "Ended 0"]);
  assert.match(html, /<a href="\/tasks\?view=blocked&amp;state=running&amp;q=ship" aria-current="false">Blocked/);
  assert.match(html, /<a class="facet" aria-current="true" href="\/tasks\?view=active&amp;q=ship" aria-label="State: running. Clear">/);
  assert.match(html, /<a href="\/tasks\?view=active&amp;state=running&amp;lane=web&amp;q=ship">web<span class="num">/);
  assert.match(html, /<span><b class="hit">Ship<\/b> &lt;it&gt;<\/span>/);
  // A link the panel drew opens the same rows again.
  const blocked = html.match(/href="(\/tasks\?view=blocked[^"]*)"/)[1].replaceAll("&amp;", "&");
  assert.deepEqual(rowsOf(draw(t, TasksList, { href: blocked, data: { [K("tasks")]: TASKS } })), []);
  const back = html.match(/href="(\/tasks\?view=active&amp;state=running&amp;lane=web[^"]*)"/)[1].replaceAll("&amp;", "&");
  assert.deepEqual(rowsOf(draw(t, TasksList, { href: back, data: { [K("tasks")]: TASKS } })), ["/tasks/1"]);
});

const remote = (key, runner, more = {}) => ({ key, runner, hold: "kept", workflow: "build", lane: "web", since: SINCE, last_seen: new Date().toISOString(), generation: 1, title: null, submissions: [], ...more });

test("a schedule task shows its schedule's title, its key in whole parts, and a step equal to its workflow once", (t) => {
  const key = "schedule:mutation-cleanup@2026-12-25T01:00:00Z";
  const tasks = [task(60, "queued", { key, workflow: "mutation-cleanup", step: "mutation-cleanup", title: "Mutation cleanup, 25 Dec 02:00" })];
  const wide = draw(t, TasksList, { data: { [K("tasks")]: { ...TASKS, tasks } } });
  const parts = '<span class="part">schedule:</span><span class="part">mutation-cleanup@</span><span class="part">2026-12-25T</span><span class="part">01:00:00Z</span>';
  assert.ok(wide.includes(`<td class="mono"><a href="/tasks/60" title="task 60">${parts}</a></td><td class="q full"><span class="line"><span>Mutation cleanup, 25 Dec 02:00</span></span></td><td class="wf">mutation-cleanup</td>`), wide);
  const phone = draw(t, TasksPage, { size: "compact", data: { [K("tasks")]: { ...TASKS, tasks } } });
  assert.ok(phone.includes(`<a class="mono" href="/tasks/60" title="task 60">${parts}</a>`), phone);
  // A search marks its letters inside each part.
  const found = draw(t, TasksList, { href: "/tasks?q=sched", data: { [K("tasks")]: { ...TASKS, tasks } } });
  assert.ok(found.includes('<span class="part"><b class="hit">sched</b>ule:</span><span class="part">mutation-cleanup@</span>'), found);
});

test("another runner's task with no title says so, never its key twice", (t) => {
  const html = draw(t, TasksList, { data: { [K("tasks")]: { ...TASKS, tasks: [remote("cli:ENG-2110", "desktop")] } } });
  assert.match(html, /<td class="mono"><a href="\/tasks\/desktop:cli%3AENG-2110" title="task on desktop">ENG-2110<\/a><\/td><td class="q full"><span class="line"><span class="t3">No title yet<\/span><\/span>/);
  assert.ok(!html.includes(">ENG-2110</span>"), html);
});

test("the Runner column names each row's runner, and when it was last seen only once that runner is quiet", (t) => {
  const quiet = new Date(Date.now() - 2 * 3600000).toISOString();
  const tasks = [task(1, "running", { runner: "laptop" }), remote("cli:A-1", "desktop", { title: "One" }), remote("cli:B-1", "server", { title: "Two", last_seen: quiet })];
  const wide = draw(t, TasksList, { data: { [K("tasks")]: { revision: 1, older: 0, tasks } } });
  assert.match(wide, /<th class="runner">Runner<\/th>/);
  assert.match(wide, /<td>laptop<\/td>/, "this runner's own row");
  assert.match(wide, /<td>desktop<\/td>/, "a runner seen just now");
  assert.match(wide, /<td>server<span class="t-warn"> last seen 2 h ago<\/span><\/td>/);
  assert.ok(!wide.includes("note runners") && !wide.includes("On runner"));
  const phone = draw(t, TasksPage, { size: "compact", data: { [K("tasks")]: { revision: 1, older: 0, tasks } } });
  assert.match(phone, /<span class="l2 r">One<\/span><span class="l3"><span>desktop<\/span><span>web<\/span><\/span>/);
  const local = draw(t, TasksList, { data: { [K("tasks")]: { revision: 1, older: 0, tasks: [task(1, "running")] } } });
  assert.ok(!local.includes(">Runner</th>"), "a factory of one runner has no Runner column");
});

test("the search box follows Back and Forward while focused, and keeps the letters being typed", () => {
  const heard = new EventTarget();
  const sync = boxSync(heard);
  const box = { value: "alpha" };
  // Typing: the address arrives a draw behind the box, which keeps its newer letters.
  box.value = "be";
  sync.typed();
  sync.show(box, "b", true);
  assert.equal(box.value, "be");
  // Back with the box focused: the address wins.
  box.value = "beta";
  sync.typed();
  heard.dispatchEvent(new Event("popstate"));
  sync.show(box, "alpha", true);
  assert.equal(box.value, "alpha");
  // One history move sets the box once: the next letters are the person's again.
  box.value = "alphab";
  sync.typed();
  sync.show(box, "alpha", true);
  assert.equal(box.value, "alphab");
  // Unfocused, the box always shows the address.
  sync.show(box, "gamma", false);
  assert.equal(box.value, "gamma");
  sync.stop();
  heard.dispatchEvent(new Event("popstate"));
  sync.show(box, "delta", true);
  assert.equal(box.value, "gamma", "a stopped sync hears no history move");
});
