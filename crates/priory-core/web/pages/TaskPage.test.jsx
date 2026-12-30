import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";

// The data modules and the terminal pane read these as they load.
const element = { addEventListener() {}, open: false };
Object.assign(globalThis, {
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  document: { hidden: false, addEventListener() {}, getElementById: () => element, querySelector: () => null, documentElement: { dataset: {} } },
  addEventListener() {},
});
const { acts, draft, pressTask, disarmTask } = await import("../acts.js");
const { threadOf } = await import("../activity.js");
const { client, keyOf } = await import("../queries.js");
const { Thread } = await import("../components/Thread.jsx");
const { Dock, Steer, TaskHead, TaskMore, TaskPage, Terminal, detailNote, openOf, screenNote, turnWords } = await import("./TaskPage.jsx");
const { Place } = await import("./place.js");
const { answers, CardOptions, pressOption, undo } = await import("./Asks.jsx");
const { heldUntil } = await import("../asks.js");
const { Rebase } = await import("../components/Rebase.jsx");

const TASK = { id: 7, revision: 281, key: "ENG-7", workflow: "build", step: "implement", state: "blocked", lane: "web", band: "now", tldr: "Fix <b>it</b>", reason: "waits on #3", repo: "acme/shop", asks: [], runs: [], inbox: [] };
const at = (minute) => new Date(Date.UTC(2026, 10, 25, 10, minute)).toISOString();

function render(t, node, flows, task = null) {
  const cache = client({ api: async () => ({}) });
  cache.setQueryData(["links"], [{ pattern: "#(\\d+)", url: "https://github.com/{repo}/issues/$1" }]);
  if (flows) cache.setQueryData(["flows"], flows);
  if (task) cache.setQueryData(["task", task.id], task);
  t.after(() => cache.clear());
  return renderToStaticMarkup(<QueryClientProvider client={cache}>{node}</QueryClientProvider>);
}

// The thread and its dock, as the page draws them under the head.
function draw(t, task, { asks = [], target = null } = {}) {
  const full = { ...TASK, ...task };
  const open = openOf(asks, full);
  return render(t, <><Thread task={full} tasks={[]} rows={threadOf(full)} open={open} target={target} terminal={<Terminal task={full} />} /><Steer task={full} agent="builder" face={0} /><Dock open={open} target={target} /></>, null, full);
}

const head = (t, task, flows) => render(t, <TaskHead task={{ ...TASK, ...task }} />, flows);
// Steer, with Say and the task's actions, then the dock that answers the open ask.
const dock = (html) => html.match(/<section class="steer".*$/)?.[0] ?? "";

test("the head holds the state, key and title, then whose turn it is in the part that stays in view, and no tabs", (t) => {
  const html = head(t, { turn: { party: "you", why: "which cluster?" } });
  assert.match(html, /^<div class="ask task" id="task"><p class="ctx"><span class="tile warn sm" role="img" aria-label="blocked">.*<span class="mono">ENG-7<\/span>/);
  assert.match(html, /<h1 class="question">Fix &lt;b&gt;it&lt;\/b&gt;<\/h1><\/div><div class="tstick"><div class="tturn"><svg class="mk stopped"[^>]*aria-label="Stopped">.*<\/svg><p class="turn"><span class="party">Stopped:<\/span> which cluster\?<\/p><\/div>/);
  assert.match(html, /<p class="reason">waits on <a class="autolink"/, "a reason the turn does not already say stays");
  assert.doesNotMatch(head(t, { turn: { party: "world", why: "waits on #3" } }), /class="reason"/);
  assert.doesNotMatch(html, /class="jump"/);
});

test("a stopped task has one name and one age in Work's reader head and on its page", (t) => {
  const since = new Date(Date.now() - 3 * 3600_000).toISOString();
  const stopped = { turn: { party: "you", why: "the tests need the staging cluster", since }, since: new Date(Date.now() - 9 * 3600_000).toISOString() };
  const reader = head(t, stopped);
  const page = whole(t, stopped);
  for (const html of [reader, page]) {
    assert.match(html, /<span>Stopped<\/span><time[^>]*>3 h<\/time>/, "the state line names it Stopped, with the time since it stopped");
    assert.doesNotMatch(html, /Waits on you|<span>blocked<\/span>/);
  }
  assert.match(reader, /<span class="party">Stopped:<\/span> the tests need the staging cluster/);
});

test("a title taken from the request's first line drops its Markdown heading marks", (t) => {
  const html = head(t, { tldr: null, brief: { request: "# A red check on a replaced head stops the task\n\nMore words." } });
  assert.match(html, /<h1 class="question">A red check on a replaced head stops the task<\/h1>/);
});

test("the head pins the pull request with its checks, and the stage rail draws the workflow's steps with a lock on each irreversible one", (t) => {
  const checks = [{ name: "test", conclusion: "success" }, { name: "lint", conclusion: "failure" }, { name: "docs", conclusion: "skipped" }];
  const pull_request = { repo: "acme/shop", number: 212, url: "https://github.com/acme/shop/pull/212", state: "open", checks };
  const flows = { workflows: [{ name: "build", start: "plan", steps: [{ id: "plan", kind: "ask" }, { id: "implement", kind: "reversible" }, { id: "merge", kind: "irreversible" }] }] };
  const html = head(t, { pull_request, turn: { party: "agent", why: "implement, run 3" } }, flows);
  assert.match(html, /<a class="prpin t-danger" href="https:\/\/github.com\/acme\/shop\/pull\/212" rel="noopener noreferrer" target="_blank">.*<span><span class="mono">acme\/shop#212<\/span> open, 1 check failing, 1 passed, 1 skipped<\/span>/);
  assert.match(html, /<ol class="stage" aria-label="Steps of build"><li class="did"><span>plan<\/span><\/li><li class="cur agent" aria-current="step"><span>implement<\/span><\/li><li><svg class="ico s13"[^>]*aria-label="irreversible">.*?<\/svg><span>merge<\/span><\/li><\/ol>/);
  assert.doesNotMatch(head(t, {}), /class="stage"|class="prpin"/, "no flows read and no pull request draw neither");
  assert.equal([...head(t, { state: "done", step: null }, flows).matchAll(/<li class="did">/g)].length, 3, "a finished task did every step");
  assert.doesNotMatch(head(t, { step: null }, flows), /class="stage"/, "a task at no known step, as another runner posts it, draws no rail");
});

test("the thread reads oldest first: the request, each run, result and the plan after its result, answers and events, then the pull request and the open ask", (t) => {
  const task = {
    brief: { request: "Do **this** <script>" },
    plan: { step: "plan", run: 3, summary: "The plan" },
    runs: [{ id: 3, step: "plan", agent: "planner", model: "claude-opus-5-5", started: at(1), ended: at(5), end: "moved", outcome: "planned" }],
    results: [{ run: 3, step: "plan", outcome: "planned", summary: "Measured it.\n\nThen planned.", created: at(5), links: [{ title: "Review", url: "https://a.com" }] }],
    asks: [{ id: 5, task: 7, state: "answered", title: "Approve the plan?", answer: "approved", answered_by: "serve", answered_at: at(8) }],
    inbox: [{ id: 1, type: "github.pr", subject: "opened", time: at(10), outcome: "kept", task: 7 }],
    scores: [{ run: "3", scorer: "brief", verdict: "pass", reason: "clear" }],
    pull_request: { number: 9, title: "Fix", branch: "b", base: "main", head_sha: "abc1234", state: "open", checks: [] },
  };
  const asks = [{ id: 6, task: 7, key: "ENG-7", state: "open", revision: 1, since: at(12), title: "Merge it?", options: ["yes", "no"] }];
  const html = draw(t, task, { asks });
  const ids = [...html.matchAll(/<li id="([\w-]+)" class="e/g)].map(([, id]) => id);
  assert.deepEqual(ids, ["brief", "run-3", "result-3", "plan", "ask-5", "event-1", "pr", "ask-6"]);
  assert.match(html, /Do <strong>this<\/strong> &lt;script&gt;/, "agent text stays escaped");
  assert.match(html, /<span>plan, run 3, planner, claude-opus-5-5, 4 min, planned<\/span>/);
  assert.match(html, /<ol class="scores" aria-label="Scores of run 3">/);
  assert.match(html, /<li id="result-3" class="e result">.*<p>Measured it\.<\/p><\/div>.*Review/, "a result shows its first paragraph and its links");
  assert.doesNotMatch(html, /Then planned/);
  assert.match(html, /<li id="ask-5" class="e me">.*<span>Answered by a person<\/span>.*<span class="ans">approved<\/span>/);
  assert.match(html, /<li id="ask-6" class="e sect">.*What the agent asks.*<p class="aq">Merge it\?<\/p>.*<a class="ghost" href="\/asks\/6">Open ask 6: its history, a note, snooze or dismiss<\/a>/);
  assert.doesNotMatch(html.replace(/<section class="steer".*$/, ""), /<section/, "the thread draws entries, not sections");
});

test("a finished stretch folds to one line that says what it holds, and the entry a link names opens its fold", (t) => {
  const task = {
    runs: [{ id: 3, step: "plan", started: at(1), ended: at(6), end: "moved" }, { id: 4, step: "implement", started: at(20), ended: null }],
    inbox: [1, 2, 3].map((id) => ({ id, type: "github.check_run.completed", subject: `check ${id}`, time: at(1 + id) })),
    results: [{ run: 3, step: "plan", outcome: "planned", summary: "Planned.", created: at(6) }],
  };
  const html = draw(t, task);
  assert.match(html, /<li class="e fold"><button type="button" class="ghost">.*Show 1 run, 3 events<\/button><\/li><li id="result-3"/);
  assert.doesNotMatch(html, /check 2/);
  assert.match(html, /<li id="run-4" class="e run">/, "the open stretch stays");
  assert.match(draw(t, task, { target: "event-2" }), /check 2/);
});

test("an answered ask says who answered, and an auto answer says why and how to change course", (t) => {
  const asks = [
    { id: 5, task: 7, state: "answered", title: "plan: approve?", answer: "film a way to reproduce first", redirected: true, answered_by: "serve", answered_at: at(1) },
    { id: 6, task: 7, state: "answered", title: "Retry how?", answer: "1, 5 and 30 minutes", answered_by: "autopilot", answered_at: at(2), confidence: "high", rationale: "the brief says so", autopilot_why: "it matched", recommendation: "1, 5 and 30 minutes" },
  ];
  const html = draw(t, { asks });
  assert.match(html, /<p class="said">Redirected <span class="ans">film a way to reproduce first<\/span><\/p>/);
  assert.match(html, /<li id="ask-6" class="e auto">.*aria-label="Autopilot answered for you".*<b>high<\/b> confidence, the agent&#x27;s own\..*<dt>Why<\/dt><dd>the brief says so<\/dd><dt>Autopilot<\/dt><dd>it matched<\/dd>.*Until the agent gets it, priory answer replaces it\./);
});

test("a run's context lines say each gauge warning, compaction and resume in plain text", (t) => {
  const html = draw(t, {
    runs: [{ id: 3, step: "implement", started: at(0), ended: at(5), end: "moved" }],
    context: [
      { run: "3", kind: "resumed", line: "Resumed from a summary of the session", time: at(0) },
      { run: "3", kind: "warned", percent: 86, time: at(1) },
      { run: "3", kind: "resumed", line: "Resumed the full session", time: at(1) },
      { run: "3", kind: "compacted", before: 871204, after: 61530, time: at(2) },
      { run: "3", kind: "compacted", before: 905000, timed_out: 1, time: at(4) },
      { run: "9", kind: "warned", percent: 99, time: at(4) },
    ],
  });
  assert.deepEqual([...html.matchAll(/<li><span(?: class="t-warn")?>([^<]+)<\/span>/g)].map(([, line]) => line), [
    "Resumed from a summary of the session",
    "Context at 86%: told the agent to finish its step",
    "Resumed the full session",
    "Compacted from 871k to 62k tokens",
    "Compaction of 905k tokens timed out after 5 min: held prompts sent anyway",
  ]);
});

test("the request's Issue, a long brief and an acceptance criterion read as before, inside the thread", (t) => {
  const brief = { title: "Fix the <i>login</i>", description: "Steps\n<script>x</script>", url: "https://linear.app/acme/issue/ENG-7", issue_state: { name: "In Review", at: at(0) }, request: `${"word ".repeat(300)}END` };
  const html = draw(t, { brief, progress: { goal: "Ship", acceptanceCriteria: [{ id: "C1", description: "Retries **3** times", required: true }] } });
  assert.match(html, /<li id="issue" class="e sect"><p class="who">.*<span>Issue<\/span><span class="meta">In Review<\/span><\/p><p class="text">In <b>In Review<\/b> since <time/);
  assert.match(html, /&lt;script&gt;x&lt;\/script&gt;.*Open the issue<\/a>/);
  assert.match(html, /<details class="whole"><summary>Show the whole brief<\/summary>/);
  assert.equal(html.match(/END/g).length, 1);
  assert.match(html, /<span class="mono">C1<\/span><span><span class="mdl">Retries <strong>3<\/strong> times<\/span><\/span>/);
  assert.match(head(t, { brief }), /<\/h1><p class="issuetitle">Fix the &lt;i&gt;login&lt;\/i&gt;<\/p>/);
});

test("the pull request's entry links its number and its title's links, and keeps the head as text", (t) => {
  const pr = { repo: "other/lib", number: 9, title: "Fix #12 <b>", branch: "b", base: "main", head_sha: "abc1234def", state: "open", checks: [] };
  const html = draw(t, { pull_request: pr });
  assert.match(html, /<li id="pr" class="e sect"><p class="who"><svg[^>]*>.*?<\/svg><span><span><a class="autolink" href="https:\/\/github\.com\/other\/lib\/pull\/9" rel="noopener noreferrer" target="_blank">#9<\/a> Fix <a class="autolink" href="https:\/\/github\.com\/other\/lib\/issues\/12"/);
  assert.match(html, /<p class="meta">b into main, head <span class="mono">abc1234<\/span>, open<\/p>/);
});

test("Steer holds Say with its draft and the task's visible acts, Cancel waits behind the back bar's More, and an ended task has no Say", (t) => {
  t.after(() => draft(7, ""));
  draft(7, "a </textarea> draft");
  const html = dock(draw(t, {}));
  assert.match(html, /<textarea id="say" name="text" rows="1" placeholder="Say to the agent">a &lt;\/textarea&gt; draft<\/textarea>/);
  assert.deepEqual([...html.matchAll(/id="act-7-(\w+)"/g)].map(([, act]) => act), ["resume"], "Resume stays a button; Cancel is in More");
  const more = (task) => render(t, <TaskMore task={{ ...TASK, ...task }} />);
  assert.match(more({}), /<button[^>]*aria-label="More" class="ghost iconbtn tbmore">/);
  assert.match(more({ state: "running" }), /aria-label="More"/);
  assert.equal(more({ state: "done" }), "", "a done task has nothing behind More");
  assert.equal(more({ state: "failed" }), "", "Revive stays a button");
  assert.doesNotMatch(dock(draw(t, { state: "done" })), /id="say"/);
});

const PULL = { repo: "acme/shop", number: 212, url: "https://github.com/acme/shop/pull/212", base: "main", state: "open", checks: [], conflict: null };
const CONFLICT = { base: "main", head_sha: "a1", since: at(0), woken: false };
const page = (t, task) => head(t, task) + draw(t, task);
const rebases = (html) => [...html.matchAll(/class="btn secondary act rebase">([^<]*)</g)].map(([, label]) => label);

test("an open pull request that conflicts says so beside its pin with the button, and without a conflict the button is a quiet act of the dock", (t) => {
  const conflicted = { ...PULL, conflict: CONFLICT };
  const html = head(t, { pull_request: conflicted, pull_requests: [conflicted] });
  assert.match(html, /<\/a><p class="conflict"><svg[^>]*>.*?<\/svg><span>Conflicts with main<\/span><button type="button" class="btn secondary act rebase">Rebase and resolve conflicts<\/button><\/p>/);
  assert.deepEqual(rebases(dock(draw(t, { pull_request: conflicted, pull_requests: [conflicted] }))), [], "the head offers it, so the dock does not");
  const calm = dock(draw(t, { pull_request: PULL, pull_requests: [PULL] }));
  assert.match(calm, /<span class="task-acts"><button type="button" class="btn secondary act rebase">Rebase and resolve conflicts<\/button><\/span>/);
  assert.doesNotMatch(head(t, { pull_request: PULL, pull_requests: [PULL] }), /class="conflict"/);
});

test("a conflict the daemon woke the agent for says so instead of the button, which stays a quiet act; a merged pull request has none", (t) => {
  const woken = { ...PULL, conflict: { ...CONFLICT, woken: true } };
  const task = { pull_request: woken, pull_requests: [woken] };
  assert.match(head(t, task), /<span>Conflicts with main. The agent was woken to resolve it.<\/span><\/p>/);
  assert.deepEqual(rebases(head(t, task)), []);
  assert.deepEqual(rebases(dock(draw(t, task))), ["Rebase and resolve conflicts"]);
  const merged = { ...PULL, state: "merged" };
  assert.deepEqual(rebases(page(t, { pull_request: merged, pull_requests: [merged] })), []);
});

test("with several open pull requests each has its own button, named, where it conflicts or in the dock", (t) => {
  const other = { ...PULL, number: 213, base: "priory/1", conflict: { ...CONFLICT, base: "priory/1" } };
  const task = { pull_request: other, pull_requests: [other, PULL] };
  assert.match(head(t, task), /<span>#213 conflicts with priory\/1<\/span><button type="button" class="btn secondary act rebase">Rebase #213 and resolve conflicts</);
  assert.deepEqual(rebases(dock(draw(t, task))), ["Rebase #212 and resolve conflicts"]);
});

test("a done task keeps Say while a pull request is open, so a say reopens it, and has neither once it merged", (t) => {
  assert.match(dock(draw(t, { state: "done", pull_request: PULL, pull_requests: [PULL] })), /id="say".*Rebase and resolve conflicts/);
  const merged = { ...PULL, state: "merged" };
  assert.doesNotMatch(dock(draw(t, { state: "done", pull_request: merged, pull_requests: [merged] })), /id="say"|rebase/);
  assert.deepEqual(rebases(dock(draw(t, { state: "failed", pull_request: PULL }))), [], "no Say, no button");
});

test("on a blocked task the button sends the line with resume, keeps the draft, and a second tap in flight sends nothing", async (t) => {
  const sent = [];
  let answer;
  globalThis.fetch = (path, init) => {
    sent.push([path, JSON.parse(init.body)]);
    return new Promise((resolve) => { answer = resolve; });
  };
  t.after(() => {
    draft(7, "");
    delete globalThis.fetch;
  });
  draft(7, "Keep the API.");
  const press = () => Rebase.type({ id: 7, pull: PULL, repo: "acme/shop", blocked: true }).props.onClick();
  const first = press();
  press();
  answer({ status: 200, json: async () => ({ ok: "task 7 is ready" }) });
  await first;
  const line = "Update #212 to the latest main and resolve the conflicts. Rebase, or merge main if this repository forbids force-pushes. Then run the checks again.";
  assert.deepEqual(sent, [["/api/tasks/7/say", { text: line, resume: true }]]);
  assert.equal(acts.get().drafts.get(7), "Keep the API.");
  assert.match(dock(draw(t, { pull_request: PULL, pull_requests: [PULL] })), /Rebase and resolve conflicts/, "a blocked task shows the button");
});

test("the button puts the line after the draft, focuses Say and sends nothing, and a second tap adds nothing", (t) => {
  const focused = [];
  Object.assign(element, { focus: () => focused.push("focus"), setSelectionRange: (start) => focused.push(start) });
  globalThis.requestAnimationFrame = (run) => run();
  globalThis.fetch = () => assert.fail("the button sends nothing");
  t.after(() => {
    draft(7, "");
    delete element.focus;
    delete globalThis.fetch;
  });
  draft(7, "Keep the API.");
  const press = () => Rebase.type({ id: 7, pull: PULL, repo: "acme/shop" }).props.onClick();
  press();
  press();
  const line = "Update #212 to the latest main and resolve the conflicts. Rebase, or merge main if this repository forbids force-pushes. Then run the checks again.";
  assert.equal(acts.get().drafts.get(7), `Keep the API.\n${line}`);
  assert.deepEqual(focused, ["focus", 14 + line.length, "focus", 14 + line.length]);
});

test("an armed Cancel stays out of Steer, and an action in flight disables the acts there", (t) => {
  t.after(() => {
    disarmTask();
    acts.set({ ...acts.get(), busy: null });
  });
  pressTask(7, "cancel", { revision: 281 });
  assert.doesNotMatch(dock(draw(t, {})), /act-7-cancel/, "an armed Cancel confirms in More, not under Say");
  acts.set({ ...acts.get(), busy: 7 });
  assert.equal(dock(draw(t, {})).match(/class="btn secondary act[^"]*" aria-disabled="true"/g).length, 1);
});

const OPEN = { id: 4, task: 7, key: "ENG-7", state: "open", revision: 1, since: at(0), question: "Which cluster?", options: ["staging", "prod"], recommendation: "staging", risk: [] };

test("the dock answers the open ask, as the Desk's does: one tap for an answer it can undo, two for an irreversible one", (t) => {
  const html = dock(draw(t, {}, { asks: [{ ...OPEN, confidence: "high" }] }));
  assert.doesNotMatch(dock(draw(t, {}, { asks: [OPEN] })), / filled"/, "with no confidence stated, the recommended option is marked, not filled");
  assert.doesNotMatch(dock(draw(t, {}, { asks: [{ ...OPEN, confidence: "low" }] })), / filled"/, "nor at low confidence");
  assert.match(html, /<div class="opts card-opts fit" role="group" aria-label="Options for Which cluster\?" data-ask="4"><button type="button" class="opt rec-opt   filled" data-option="0" data-answer="0"><span class="star"><svg[^>]*>.*?<\/svg><\/span><span>staging<span class="sr"> Recommended<\/span><\/span><kbd>1<\/kbd><\/button><button type="button" class="opt   " data-option="1" data-answer="1"><span>prod<\/span><kbd>2<\/kbd><\/button><\/div>/);
  assert.match(dock(draw(t, {}, { asks: [{ ...OPEN, risk: ["irreversible"] }] })), /<span>staging<span class="sr"> Recommended<\/span><small>Tap twice<\/small><\/span>.*<span>prod<small>Tap twice<\/small><\/span>/);
  assert.match(dock(draw(t, {}, { asks: [{ ...OPEN, review: true }] })), /<span>prod<small>Tap twice<\/small>/);
});

test("the dock answers every ask with options, as the Desk's card does, and Answer… is left for an ask with none", (t) => {
  const options = (count) => Array.from({ length: count }, (_, at) => `option ${at + 1}`);
  const plan = { ask: 4, revision: 1, files: [{ from: "plan.md", path: ".priory/plan.md", text: "# Plan\n\nShip it." }] };
  const kinds = {
    command: [{ ...OPEN, command: { argv: ["make", "deploy"], runs: ["prod"] } }, {}],
    plan: [{ ...OPEN, approves_plan: true }, { plan_file: plan }],
    "batch go": [{ ...OPEN, key: "batch:2026-12-26-1" }, {}],
    "5 options": [{ ...OPEN, options: options(5), recommendation: "option 1" }, {}],
  };
  for (const [kind, [ask, task]] of Object.entries(kinds)) {
    const html = dock(draw(t, task, { asks: [ask] }));
    assert.match(html, /<div class="opts card-opts[^"]*" role="group" aria-label="Options for Which cluster\?" data-ask="4">/, kind);
    assert.doesNotMatch(html, /Answer: /, kind);
  }
  assert.equal(dock(draw(t, {}, { asks: [{ ...OPEN, options: options(5) }] })).match(/class="opt /g).length, 5, "all 5 options show");
  assert.match(dock(draw(t, {}, { asks: [{ ...OPEN, approves_plan: true }] })), /<p class="note"><svg[^>]*>.*?<\/svg><span>Reading the plan of revision 1 before you answer\.<\/span><\/p>/, "a plan not yet read locks the options");
  assert.match(dock(draw(t, {}, { asks: [{ ...OPEN, key: "batch:2026-12-26-1" }] })), /Reading the plan of revision 1/, "so does a batch's plan");
  assert.match(dock(draw(t, {}, { asks: [{ ...OPEN, options: [] }] })), /<a class="btn primary" href="\/asks\/4">Answer: Which cluster\?<\/a>/);
});

test("the thread's open ask shows the plan its asker attached after what the agent asks, with its comment hint", (t) => {
  const plan_file = { ask: 4, revision: 1, step: null, run: null, files: [{ path: "/w/7/docs/plan.md", text: "# Plan\n\n- Retry twice.", truncated: false }], comments: [] };
  const html = draw(t, {}, { asks: [{ ...OPEN, approves_plan: true, plan_file }] });
  assert.match(html, /id="ask-4".*What the agent asks.*<\/li><li id="plan" class="e sect">.*plan\.md.*Retry twice\./);
  assert.match(html, /Tap a block to comment/, "the plan of this revision takes comments");
  const wrapped = { ...plan_file, files: [{ ...plan_file.files[0], text: "Retry twice, then\nstop and ask." }] };
  assert.match(draw(t, {}, { asks: [{ ...OPEN, approves_plan: true, plan_file: wrapped }] }), /<p>Retry twice, then stop and ask\.<\/p>/, "its paragraph's lines flow");
});

test("the thread's open ask shows the plan its asker attached after what the agent asks, with its comment hint", (t) => {
  const plan_file = { ask: 4, revision: 1, step: null, run: null, files: [{ path: "/w/7/docs/plan.md", text: "# Plan\n\n- Retry twice.", truncated: false }], comments: [] };
  const html = draw(t, {}, { asks: [{ ...OPEN, approves_plan: true, plan_file }] });
  assert.match(html, /id="ask-4".*What the agent asks.*<\/li><li id="plan" class="e sect">.*plan\.md.*Retry twice\./);
  assert.match(html, /Tap a block to comment/, "the plan of this revision takes comments");
});

const settle = () => new Promise((resolve) => setImmediate(resolve));

function stub(t, replies) {
  const sent = [];
  globalThis.fetch = async (path, init) => {
    const body = init.body === undefined ? undefined : JSON.parse(init.body);
    sent.push([init.method, path, body]);
    const [status, reply] = replies.shift();
    return { status, json: async () => (typeof reply === "function" ? reply(body) : reply) };
  };
  t.after(() => {
    delete globalThis.fetch;
    answers.set({ ...answers.get(), armed: null, pending: null, notices: new Map() });
  });
  return sent;
}

test("one tap sends an answer it can undo with a 5 s hold, and a refused hold arms it for a second tap that sends with no hold", async (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"], now: 1_000_000 });
  const held = (body) => ({ ok: "held", ask: { ...OPEN, pending: { call: body.call, answer: body.option, by: "serve", due: new Date(1_005_000).toISOString() } } });
  const sent = stub(t, [[200, held]]);
  pressOption(OPEN, 1, false);
  await settle();
  await settle();
  assert.equal(sent.length, 1, "the first tap sends");
  const [method, path, body] = sent[0];
  assert.deepEqual([method, path, body.option, body.revision, body.hold_ms], ["POST", "/api/asks/4/answer", "prod", 1, 5000]);
  assert.match(body.call, /^[0-9a-f-]{36}$/);

  const refused = stub(t, [[422, { error: "ask 5 cannot be held" }], [200, { ok: "answered" }]]);
  const five = { ...OPEN, id: 5 };
  pressOption(five, 0, false);
  await settle();
  await settle();
  assert.equal(answers.get().armed.text, "staging", "the refused hold arms the option");
  assert.equal(answers.get().notices.get(5), "This answer cannot be undone. Tap it again to send it.");
  t.mock.timers.tick(400);
  pressOption(five, 0, false);
  await settle();
  assert.deepEqual(refused.map(([, , sentBody]) => sentBody.hold_ms), [5000, undefined], "the second tap sends with no hold");
});

test("a held answer shows on every tab from the ask's pending, counts down, and Undo withdraws it with its call", async (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"], now: 1_000_000 });
  const pending = { call: "8a3c1f6e-0000-4000-8000-000000000001", answer: "prod", by: "cli", due: new Date(1_003_200).toISOString() };
  const html = dock(draw(t, {}, { asks: [{ ...OPEN, pending }] }));
  assert.match(html, /<p class="sr" role="status">Answered prod\. Undo before it sends\.<\/p><div class="sent" data-ask="4" data-call="8a3c1f6e-0000-4000-8000-000000000001"><span><b>Answered<\/b> prod\. <span aria-hidden="true">Sends in 4 s\.<\/span><\/span><button type="button" class="btn"><svg class="drain"[^>]*>.*style="animation-delay:-1800ms;animation-duration:5000ms".*<\/svg>Undo<\/button><\/div>/, "a tab that did not send it, or a reload, draws it from the server's deadline, under a live region");
  assert.doesNotMatch(dock(html), /data-answer|Answer with a note/, "a held answer leaves nothing else to answer with");
  assert.doesNotMatch(html, /card-opts/, "the options wait while it holds");
  const sent = stub(t, [[200, { ok: "withdrawn", ask: OPEN }], [409, { error: "applied", ask: { ...OPEN, state: "answered", answer: "prod", answered_at: new Date(1_000_000).toISOString() } }]]);
  await undo({ ...OPEN, pending });
  assert.deepEqual(sent[0].slice(0, 2), ["DELETE", `/api/asks/4/answer/${pending.call}`]);
  await undo({ ...OPEN, pending });
  assert.equal(answers.get().notices.get(4), "Too late to undo: prod was sent.", "an Undo too late has its own words");
  t.mock.timers.tick(3200);
  assert.match(dock(draw(t, {}, { asks: [{ ...OPEN, pending }] })), /<span aria-hidden="true">Sending…<\/span><\/span><button type="button" class="btn">.*Undo<\/button><\/div>/, "past its deadline Undo stays until the server says the answer applied");
  assert.match(dock(draw(t, {}, { asks: [OPEN] })), /<p class="sr" role="status"><\/p><div class="optrow"><div class="opts card-opts fit"/, "the live region stays mounted once the answer goes");
});

test("a device clock running fast counts the time the server says is left from when the read arrived, and keeps Undo", (t) => {
  // The server held it with 3.2 s left; this device's clock runs a minute past the deadline.
  t.mock.timers.enable({ apis: ["Date", "setTimeout"], now: 1_063_200 });
  const pending = { call: "8a3c1f6e-0000-4000-8000-0000000000fa", answer: "prod", by: "serve", due: new Date(1_003_200).toISOString(), left_ms: 3200 };
  const read = heldUntil({ asks: [{ ...OPEN, pending }] }, Date.now()).asks;
  assert.match(dock(draw(t, {}, { asks: read })), /Sends in 4 s\..*Undo<\/button>/);
  t.mock.timers.tick(10_000);
  assert.match(dock(draw(t, {}, { asks: read })), /Sending…<\/span><\/span><button type="button" class="btn">.*Undo<\/button>/, "a later draw of the same read counts from the read, not from the draw");
});

test("an Undo forgets its call id, so the same option's next tap is a new answer", async (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"], now: 1_000_000 });
  const ask = { ...OPEN, id: 8 };
  const sent = stub(t, [[0, {}], [200, {}], [200, {}], [200, {}], [200, {}], [200, {}]]);
  globalThis.fetch = ((first) => async (path, init) => (sent.length ? first(path, init) : Promise.reject(new Error("dropped")).finally(() => sent.push([init.method, path, JSON.parse(init.body)]))))(globalThis.fetch);
  pressOption(ask, 1, false);
  await settle();
  await settle();
  const call = sent[0][2].call;
  await undo({ ...ask, pending: { call, answer: "prod", by: "serve", due: new Date(1_005_000).toISOString() } });
  pressOption(ask, 1, false);
  await settle();
  const again = sent.filter(([method, path]) => method === "POST" && path === "/api/asks/8/answer");
  assert.equal(again.length, 2);
  assert.notEqual(again[1][2].call, call, "a new call id, which the daemon stores as a new answer");
});

test("a 409 for an ask whose answer is held says an answer is on its way, and every place that offers its options shows the strip", async (t) => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"], now: 1_000_000 });
  const pending = { call: "8a3c1f6e-0000-4000-8000-0000000000fb", answer: "prod", by: "serve", due: new Date(1_004_000).toISOString(), left_ms: 4000 };
  stub(t, [[409, { error: "held", ask: { ...OPEN, id: 9, pending } }], [200, {}], [200, {}], [200, {}]]);
  pressOption({ ...OPEN, id: 9 }, 0, false);
  await settle();
  await settle();
  assert.equal(answers.get().notices.get(9), "An answer is on its way: prod.");
  const card = render(t, <CardOptions ask={{ ...OPEN, id: 9, pending }} />);
  assert.match(card, /<div class="sent" data-ask="9" data-call="[^"]+"><span><b>Answered<\/b> prod\. .*Undo<\/button><\/div>/, "the Desk's card shows the held answer with Undo");
  assert.doesNotMatch(card, /data-answer/, "and no live options");
});

test("with two open asks the dock answers the one the address names, names it, and says how many others wait and how to reach them", (t) => {
  const older = { ...OPEN, id: 3, since: at(0), question: "Which region?", options: ["eu", "us"], recommendation: "eu" };
  const newer = { ...OPEN, id: 990, since: at(5) };
  const named = dock(draw(t, {}, { asks: [older, newer], target: "ask-990" }));
  assert.match(named, /<div class="tdock" tabindex="-1"><p class="dfor"><span>Answering <b>Which cluster\?<\/b><\/span><a href="#ask-3">1 more waits: show the next<\/a><\/p>/);
  assert.match(named, /aria-label="Options for Which cluster\?" data-ask="990"><button[^>]*data-answer="0">(?:<span class="star">.*?<\/span>)?<span>staging/, "the options are the named ask's");
  assert.match(dock(draw(t, {}, { asks: [older, newer] })), /Answering <b>Which region\?<\/b>.*aria-label="Options for Which region\?"/, "with no name, the oldest");
  const later = new Date(Date.now() + 3_600_000).toISOString();
  assert.match(dock(draw(t, {}, { asks: [{ ...older, snoozed_until: later }, newer] })), /Answering <b>Which cluster\?<\/b>/, "the oldest not snoozed");
  const pending = { call: "8a3c1f6e-0000-4000-8000-0000000000fc", answer: "prod", by: "serve", due: new Date(Date.now() + 4000).toISOString(), left_ms: 4000 };
  const held = dock(draw(t, {}, { asks: [older, { ...newer, pending }] }));
  assert.match(held, /Answering <b>Which cluster\?<\/b>.*<b>Answered<\/b> prod to <q>Which cluster\?<\/q>\. /, "a held answer keeps its strip, which names its ask, until the hold ends");
  assert.doesNotMatch(dock(draw(t, {}, { asks: [OPEN] })), /class="dfor"/, "one open ask needs no name");
});

test("a withdrawn ask has an entry with its reason, a lead's answer takes the auto mark, an unknown author reads Answered, and each answer links its ask", (t) => {
  const asks = [
    { id: 11, task: 7, state: "answered", title: "Ship it?", answer: "yes", answered_by: "agent:lead", answered_at: at(1) },
    { id: 12, task: 7, state: "answered", title: "Retry?", answer: "no", answered_by: null, answered_at: at(2) },
    { id: 13, task: 7, state: "withdrawn", title: "Deploy now?", withdrawn_why: "the step moved on", withdrawn_at: at(3) },
  ];
  const html = draw(t, { asks });
  assert.match(html, /<li id="ask-11" class="e auto"><p class="who"><svg class="mk auto"[^>]*aria-label="Answered by agent:lead">.*<p class="aq"><a href="\/asks\/11">Ship it\?<\/a><\/p>/);
  assert.match(html, /<li id="ask-12" class="e me"><p class="who"><svg class="mk you"[^>]*aria-label="Answered">.*<span>Answered<\/span>/);
  assert.match(html, /<li id="ask-13" class="e ev"><p class="who"><span class="tile[^"]*"[^>]*aria-label="withdrawn">.*?<\/span><span>Ask withdrawn<\/span><time[^>]*>[^<]*<\/time><\/p><p class="aq"><a href="\/asks\/13">Deploy now\?<\/a><\/p><p class="said">the step moved on<\/p><\/li>/);
});

test("an Undo too late says so on the answered entry, since its options left the dock", (t) => {
  const asks = [{ id: 14, task: 7, state: "answered", title: "Ship it?", answer: "yes", answered_by: "serve", answered_at: at(1) }];
  answers.set({ ...answers.get(), notices: new Map([[14, "Too late to undo: yes was sent."]]) });
  t.after(() => answers.set({ ...answers.get(), notices: new Map() }));
  assert.match(draw(t, { asks }), /<li id="ask-14" class="e me">.*<p class="warnline" role="status">Too late to undo: yes was sent\.<\/p>.*<\/li>/);
});

test("an open ask's entry says its age, its lead, what the agent does next and its risk, as its page does", (t) => {
  const ask = { ...OPEN, routed_to: "lead", next_action: "Deploys to the cluster.", risk_estimate: { line: "Risky twice in the last month" } };
  const html = draw(t, {}, { asks: [ask] });
  assert.match(html, /<li id="ask-4" class="e sect">.*<p class="ctx"><span>asked <time[^>]*>[^<]*<\/time><\/span><span class="tag routed">with lead<\/span><\/p><p class="aq">Which cluster\?<\/p>/);
  assert.match(html, /<span>Risky twice in the last month<\/span>/);
  assert.match(html, /<p class="routednote">.*lead is answering\. You can still answer first/);
  assert.match(html, /<b>Next\.<\/b> Deploys to the cluster\./);
});

function terminal(t, task) {
  return render(t, <Terminal task={{ ...TASK, ...task }} />);
}

test("an ended task says it has no live terminal and when its last run ended", (t) => {
  const runs = [{ id: 3, step: "plan", started: at(0), ended: at(5), end: "exited" }];
  assert.match(terminal(t, { state: "done", runs }), /<section class="sect" id="terminal">.*<p class="note">No live terminal: the task is done and its last run, run 3, ended <time[^>]*>[^<]*<\/time>\.<\/p>/);
  assert.equal(terminal(t, { state: "done", runs: [] }), "", "a task that never ran has no terminal section");
});

const REMOTE = { id: null, revision: undefined, key: "linear:ENG-262", runner: "laptop", last_seen: new Date().toISOString(), hold: "kept", generation: 2, state: "blocked", reason: null, posted: at(0), submissions: [], runs: [{ id: 31, step: "build", started: at(0), ended: null }] };

test("another runner's task says its machine, acts through the log, answers its posted ask there with two taps, and draws no terminal pane", (t) => {
  const asks = [{ ...OPEN, id: "laptop:4", task: null, submissions: [], runner: "laptop" }];
  const html = draw(t, { ...REMOTE, asks });
  assert.match(head(t, REMOTE), /<span>Stopped<\/span>(<time[^>]*>[^<]*<\/time>)?<span>on laptop<\/span>/);
  assert.match(head(t, REMOTE), /<p class="note"><span>As laptop sent it, <time[^>]*>[^<]*<\/time>\.<\/span><\/p>/);
  assert.match(head(t, { ...REMOTE, dropped: { results: 3 } }), /\. Its older results, asks and steps are only on its runner\.<\/span><\/p>/);
  assert.deepEqual([...html.matchAll(/id="act-laptop:linear%3AENG-262-(\w+)"/g)].map(([, act]) => act), ["resume"], "Cancel and Release wait behind More");
  assert.doesNotMatch(html, /acts-note/, "an online runner's page says nothing under its acts until one is sent");
  assert.match(dock(html), /<span>prod<small>Tap twice<\/small><\/span>/, "its runner applies its answers, so none is held");
  assert.match(html, /<li id="terminal" class="e sect">.*Reading the screen from laptop…/);
  assert.match(draw(t, { ...REMOTE, dropped: { links: 2 } }), /<span>2 more links are only on laptop\.<\/span>/);
  assert.doesNotMatch(html, /act-7-/);
});

test("a task its runner refuses every say to draws neither Say nor a rebase button, and keeps Resume where it was", (t) => {
  const refused = { state: "blocked", step: "open-pr", pull_request: PULL, pull_requests: [PULL], say_refusal: "task 7 is at step open-pr, which no agent runs" };
  const html = page(t, refused);
  assert.doesNotMatch(html, /id="say"|rebase|href="#say"/);
  assert.deepEqual([...dock(html).matchAll(/id="act-7-(\w+)"/g)].map(([, act]) => act), ["resume"]);
  const remote = draw(t, { ...REMOTE, ...refused, id: null });
  assert.doesNotMatch(remote, /id="say"|rebase/);
  assert.deepEqual([...remote.matchAll(/id="act-laptop:linear%3AENG-262-(\w+)"/g)].map(([, act]) => act), ["resume"]);
  assert.match(draw(t, REMOTE), /id="say"/, "an older runner says nothing, and its task keeps Say");
});

test("an away runner's task says what it was and when once, with no live state, and the acts wait under Say", (t) => {
  const before = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
  const away = { ...REMOTE, state: "running", last_seen: before(120), posted: before(125) };
  const top = head(t, away);
  assert.match(top, /aria-label="elsewhere".*<span class="was">was running, 2 h ago<\/span>/);
  assert.doesNotMatch(top, /aria-label="running"/, "no live dot");
  assert.equal(top.match(/As laptop sent it/g).length, 1);
  assert.doesNotMatch(draw(t, away), /acts-note/, "no act sent, no note");
  const pending = { submission: "s1", act: "resume", generation: 2, sent: before(121), outcome: null, why: null };
  const html = draw(t, { ...away, submissions: [pending] });
  assert.match(html, /<p class="note acts-note" role="status">.*<span class="">laptop has been away for 2 h\. It applies this when it is back\.<\/span><\/p>/);
  assert.match(html, /<span class="meta"><span class="was">was running, 2 h ago<\/span><\/span>/, "the terminal says it too");
});

test("a detail another runner does not share says so once with the key that turns it on", () => {
  const off = { ...REMOTE, detail: { state: "off" } };
  assert.equal(renderToStaticMarkup(<>{detailNote(off)}</>), "laptop keeps this task&#x27;s prompts, scores and costs. They show here once both machines run a release that sends them and set <code>[log] task_details = true</code>.");
  assert.deepEqual(detailNote({ ...REMOTE, detail: { state: "older" } }), detailNote(off), "an older release reads the same");
  assert.equal(detailNote({ ...REMOTE, detail: { state: "kept", read: at(0) } }), null);
  assert.equal(detailNote({ ...REMOTE, detail: { state: "fetching" } }), "Reading the prompts, scores and costs from laptop…");
  assert.equal(detailNote({ ...REMOTE, detail: { state: "kept", reason: "laptop holds no task of key ENG-262" } }), "laptop sent no prompts, scores or costs: laptop holds no task of key ENG-262.");
  const late = renderToStaticMarkup(<>{detailNote({ ...REMOTE, posted: at(30), detail: { state: "kept", read: at(0) } })}</>);
  assert.match(late, /^Its prompts and costs are as laptop read them, <time[^>]*>[^<]*<\/time>\.$/, "a detail older than the post says its own age");
});

test("another runner's terminal says why it shows no screen, in each case's own words", () => {
  const words = (read, away = false, error = null) => renderToStaticMarkup(<>{screenNote(REMOTE, away, read, error)}</>);
  assert.equal(screenNote(REMOTE, false, { status: 200, body: { lines: [] } }), null);
  assert.match(words({ status: 404, body: { unshared: true } }), /set <code>\[log\] task_screens = true<\/code>/);
  assert.equal(words({ status: 404, body: { error: "run 31 ended on laptop" } }), "No screen here: run 31 ended on laptop.");
  assert.equal(words({ status: 404, body: { error: "[serve] terminal = \"off\" on this machine serves no screen" } }), "No screen here: [serve] terminal = &quot;off&quot; on this machine serves no screen.");
  const reason = "a secret on this screen stays visible after redaction, so it is not shown";
  assert.equal(words({ status: 503, body: { error: reason, refused: true } }), `laptop sends no screen now: ${reason}.`);
  assert.equal(words({ status: 503, body: { fetching: true } }), "Reading the screen from laptop…");
  assert.equal(words({ status: 503, body: {} }, true), "Its screen shows here when laptop is back.");
  assert.equal(words(null, false, new Error("offline")), "Could not read the screen from laptop: offline.");
  assert.equal(words({ status: 503, body: { error: "the log is unreachable. Nothing was sent: try again" } }), "Could not read the screen from laptop: the log is unreachable. Nothing was sent: try again.");
});

test("another runner's task takes its open asks from the asks listing too, when its post names none", () => {
  const posted = { ...OPEN, id: "laptop:4", task: 2, key: REMOTE.key, submissions: [], runner: "laptop" };
  const other = { ...posted, id: "laptop:5", key: "linear:ENG-300" };
  const elsewhere = { ...posted, id: "desktop:4", runner: "desktop" };
  assert.deepEqual(openOf([posted, other, elsewhere], { ...REMOTE, asks: null }).map((ask) => ask.id), ["laptop:4"]);
  assert.deepEqual(openOf([posted], { ...REMOTE, asks: [posted] }).map((ask) => ask.id), ["laptop:4"], "an ask both name shows once");
  assert.deepEqual(openOf([{ ...posted, state: "answered" }], { ...REMOTE, asks: null }), []);
});

test("the thread says each thing once: a live run's minutes with no age beside them, and an ask's question when its title only lacks the question mark", (t) => {
  const live = draw(t, { runs: [{ id: 4, step: "implement", started: at(0) }] });
  assert.match(live, /<li id="run-4" class="e run"><p class="who">.*<span>implement, run 4, live for \d+ min<\/span><\/p><\/li>/);
  assert.doesNotMatch(live, /<li id="run-4"[^]*?<time/, "a live run's age is its minutes");
  const ended = draw(t, { runs: [{ id: 3, step: "plan", started: at(0), ended: at(5), end: "moved" }] });
  assert.match(ended, /<li id="run-3" class="e run">.*<time/, "an ended run keeps when it started");
  const html = draw(t, {}, { asks: [{ ...OPEN, title: "Deploy to staging", question: "Deploy to staging?", text: null }] });
  assert.equal(html.match(/>Deploy to staging/g).length, 1, "the heading alone says it; the options label names it for a screen reader");
});

// Give moved here from Work's machines: a silent machine's task goes to a machine that answers.
function giving(t, queue, seen = 42, hold = "kept") {
  const remote = { key: "ENG-264", runner: "desktop", hold, state: "waiting", workflow: "build", step: "implement", last_seen: new Date(Date.now() - seen * 60000).toISOString(), turn: { party: "you", why: "desktop was last seen 42 min ago" } };
  const cache = client({ api: async () => ({}) });
  const all = { all: { asks: false, tasks: false, runs: false } };
  cache.setQueryData(keyOf("tasks", all), { revision: 1, tasks: [{ ...TASK, runner: "workstation" }, { key: "ENG-8", runner: "laptop", state: "running", last_seen: new Date().toISOString() }, remote] });
  cache.setQueryData(keyOf("queue", all), queue);
  t.after(() => cache.clear());
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Steer task={remote} agent={null} face={0} /></QueryClientProvider>);
}

test("another runner's task on a silent machine offers Give to each machine that answers, with the CLI's warning and no force", (t) => {
  const html = giving(t, { runner: "workstation", unheard: [] });
  assert.match(html, />Give to workstation<\/button>.*>Give to laptop<\/button>/);
  assert.match(html, /desktop may still run ENG-264\. A give starts it over from its request, and it runs on both until desktop reads the claim\./);
  assert.doesNotMatch(html, /Give to desktop|force/);
  assert.doesNotMatch(giving(t, { runner: "viewer", view_only: true, unheard: [] }), /Give to viewer/, "a view-only machine runs nothing, and the server refuses a give to it");
  assert.doesNotMatch(giving(t, { runner: "workstation", unheard: [] }, 2), /Give to/, "a machine that answers keeps its task");
  assert.doesNotMatch(giving(t, { runner: "workstation", unheard: [] }, 42, "ended"), /Give to/, "an ended task has nothing to give");
});

// The whole page as a wide screen draws it: the back bar, the head, Steer, the ladder, the thread, and the terminal and About beside them.
function whole(t, task, size = "wide") {
  const flows = { workflows: [{ name: "build", steps: [{ id: "plan", agent: "scout", decides: "model" }, { id: "implement", agent: "builder", decides: "model" }, { id: "open-pr", decides: "code", kind: "irreversible" }] }] };
  const cache = client({ api: async () => ({}) });
  cache.setQueryData(["links"], []);
  cache.setQueryData(["flows"], flows);
  cache.setQueryData(keyOf("asks"), { asks: [] });
  cache.setQueryData(["task", 7], { ...TASK, ...task });
  t.after(() => cache.clear());
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ entry: {}, href: "/tasks/7", size }}><TaskPage id={7} /></Place.Provider></QueryClientProvider>);
}

test("the page draws a back bar, the agent's words under its face and name, Steer, the workflow as a ladder, and About beside the thread", (t) => {
  const runs = [{ id: 1, step: "plan", agent: "scout", model: "claude-opus-5-5", started: at(0), ended: at(4), end: "moved", tokens: { input: 5000 } }, { id: 2, step: "implement", agent: "builder", model: "claude-opus-5-5", started: at(5), ended: null, tokens: null }];
  const html = whole(t, { state: "running", turn: { party: "agent", why: "implement, run 2" }, runs, spent_usd: 1.5, doing: { text: "I'm reading `src/app.rs`.", source: "message", time: new Date().toISOString() } });
  assert.match(html, /<header class="titlebar titlebarback"><div class="tbrow"><a class="tback" href="\/work">.*Work<\/a><span class="tkey mono">ENG-7<\/span><button[^>]*aria-label="More"[^>]*>.*<\/button><\/div><\/header>/);
  assert.match(html, /<h1 class="ttitle">Fix &lt;b&gt;it&lt;\/b&gt;<\/h1>/);
  assert.match(html, /<p class="by"><svg class="pface".*<b>builder<\/b><span>Agent · implement<\/span><\/p><p class="tsaid agent"><span class="sr">builder says: <\/span>I&#x27;m reading <code>src\/app.rs<\/code>\.<\/p>/, "the agent's own words sit under its face and name");
  assert.match(html, /<label class="saylabel" for="say">Steer builder · read on its next turn<\/label>/);
  assert.match(html, /<ol class="ladder" aria-label="Steps of build"><li class="rung" data-state="done">.*plan.*Done.*claude-opus-5-5<\/span> · <span>5k tokens<\/span> · <span>4m 00s.*<li class="rung" data-state="running" aria-current="step">.*implement.*Running.*<li class="rung" data-state="next">.*open-pr.*aria-label="irreversible".*Next/);
  assert.match(html, /<span class="mono">build<\/span>: 1 of 3 steps done, step 2 is running/);
  assert.match(html, /<aside class="tside" aria-label="Terminal and facts">.*<h2 id="task-about">About this task<\/h2><dl class="about"><div><dt>Machine<\/dt><dd>This machine<\/dd><\/div><div><dt>Lane<\/dt><dd>web, now<\/dd><\/div><div><dt>Workflow<\/dt><dd>build, at implement<\/dd><\/div><div><dt>Started<\/dt><dd><time[^>]*>on Nov 25, \d\d:\d\d<\/time><\/dd><\/div>.*<dt>Spent<\/dt><dd>\$1\.50 so far<\/dd>/);
  assert.match(html, /<h2 id="task-happened">What happened<\/h2><ol class="th"/);
  assert.doesNotMatch(html, /class="tdock"/, "with no open ask, no dock");
  assert.match(html, /<p class="ctx"><span class="tile[^>]*><i class="dot"><\/i><\/span><span>running<\/span><span class="mono">ENG-7<\/span><span>web<\/span><\/p>/, "the state line says the state once, and the running agent's turn adds nothing");
  assert.doesNotMatch(html, /class="tturn"|An agent works/);
});

test("the state line takes what the turn adds once: a hold's or a wait's reason, never the running agent's step, an ask the page shows, or a bare done", () => {
  assert.equal(turnWords({ state: "running", turn: { party: "agent", why: "implement, run 2, 4 min" } }), null);
  assert.equal(turnWords({ state: "asleep", turn: { party: "you", why: "Which cluster?", on: { kind: "ask", id: 4 } } }, { id: 4 }), null);
  assert.equal(turnWords({ state: "held", turn: { party: "world", why: "until 10:00" } }), "until 10:00");
  assert.equal(turnWords({ state: "done", turn: { party: "nobody", why: "done" } }), null);
  assert.equal(turnWords({ state: "done", turn: { party: "nobody", why: "done, merged #12" } }), "merged #12");
  assert.equal(turnWords({ state: "queued", reason: "waits on #3", turn: { party: "world", why: "waits on #3" } }), null, "the reason line says it already");
});

test("a task waiting on the person shows the ask under the agent's face: its title, its text, the agent's pick and the trade-off, and the thread does not repeat it", (t) => {
  const ask = { ...OPEN, text: "Prod has the **real** traffic.", rationale: "staging is safe", tradeoff: "Staging lags prod by a day." };
  const cache = client({ api: async () => ({}) });
  cache.setQueryData(["links"], []);
  cache.setQueryData(["flows"], { workflows: [{ name: "build", steps: [{ id: "implement", agent: "builder", decides: "model" }] }] });
  cache.setQueryData(keyOf("asks"), { asks: [ask] });
  cache.setQueryData(["task", 7], { ...TASK, state: "asleep", turn: { party: "you", why: "Which cluster?", on: { kind: "ask", id: 4 } } });
  t.after(() => cache.clear());
  const html = renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ entry: {}, href: "/tasks/7", size: "compact" }}><TaskPage id={7} /></Place.Provider></QueryClientProvider>);
  assert.match(html, /<section class="steer" aria-label="The agent"><div class="task-ask" id="ask-4"><div id="card-why">.*<section class="sect said" id="why"><p class="by">.*<b>builder<\/b>.*<\/p><h2 class="tq">Which cluster\?<\/h2><p class="says">I recommend <b>staging<\/b>\. staging is safe<\/p>.*Prod has the <strong>real<\/strong> traffic\..*<b>Trade-off\.<\/b> Staging lags prod by a day\./);
  assert.doesNotMatch(html, /class="tsaid/, "the ask stands in for the agent's last words");
  assert.doesNotMatch(html, /<li id="ask-4"/, "the thread does not draw the ask a second time");
  assert.match(html, /class="tdock"/, "the dock answers it");
  assert.match(html, /<span>asleep<\/span><span class="mono">ENG-7/, "the state line does not repeat the question");
});

test("on a phone the terminal and About follow the ladder, before the thread, under the phone's own back bar", (t) => {
  const html = whole(t, { state: "running", runs: [{ id: 2, step: "implement", started: new Date(Date.now() - 2 * 3600_000).toISOString(), ended: null }] }, "compact");
  assert.match(html, /<div class="top"><a class="back" href="\/work">.*<\/a><span class="sp"><\/span><button[^>]*aria-label="More" class="ghost iconbtn tbmore">/, "More sits in the phone's back bar");
  assert.match(html, /<dt>Started<\/dt><dd><time[^>]*>2 h ago<\/time>/, "an age reads as how long ago");
  assert.match(html, /<section class="tladder".*<section class="tabout".*<section class="thappened"/);
  assert.doesNotMatch(html, /class="tside"/);
});

test("another machine's task with no workflow this machine knows draws the step it is at, and says the rest stays on its runner", (t) => {
  const html = whole(t, { id: undefined, key: "ENG-9", runner: "laptop", last_seen: new Date().toISOString(), hold: "kept", workflow: "triage", step: "inspect", state: "running", runs: undefined });
  assert.match(html, /<ol class="ladder" aria-label="Steps of triage"><li class="rung" data-state="running" aria-current="step">.*inspect.*Running/);
  assert.match(html, /laptop keeps each run&#x27;s model, tokens and time\./);
  assert.doesNotMatch(html, /<dt>Spent<\/dt>/);
});
