import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";

// The data modules and the terminal pane read these as they load.
const element = { addEventListener() {}, open: false };
Object.assign(globalThis, {
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  document: { hidden: false, addEventListener() {}, getElementById: () => element, documentElement: { dataset: {} } },
  addEventListener() {},
});
const { acts, draft, pressTask, disarmTask } = await import("../acts.js");
const { client } = await import("../queries.js");
const { TaskBody, TaskHead, Terminal, taskTabs } = await import("./TaskPage.jsx");
const { answers } = await import("./Asks.jsx");

const TASK = { id: 7, revision: 281, key: "ENG-7", state: "blocked", lane: "web", band: "now", tldr: "Fix <b>it</b>", reason: "waits on #3", repo: "acme/shop", asks: [], runs: [], inbox: [] };

function draw(t, task, { asks = [], tasks = [] } = {}) {
  const cache = client({ api: async () => ({}) });
  cache.setQueryData(["links"], [{ pattern: "#(\\d+)", url: "https://github.com/{repo}/issues/$1" }]);
  t.after(() => cache.clear());
  return renderToStaticMarkup(<QueryClientProvider client={cache}><TaskBody task={{ ...TASK, ...task }} asks={asks} tasks={tasks} /></QueryClientProvider>);
}

function head(t, task, { open = 0, wide = true, lit = null } = {}) {
  const cache = client({ api: async () => ({}) });
  cache.setQueryData(["links"], [{ pattern: "#(\\d+)", url: "https://github.com/{repo}/issues/$1" }]);
  t.after(() => cache.clear());
  const full = { ...TASK, ...task };
  return renderToStaticMarkup(<QueryClientProvider client={cache}><TaskHead task={full} tabs={taskTabs(full, [], open, wide)} lit={lit} /></QueryClientProvider>);
}

const tabsOf = (html) => [...html.matchAll(/<a href="#([\w-]+)"[^>]*>(\w+)(?:<span class="num ([\w-]+)">([^<]+)<\/span>)?<\/a>/g)].map(([, key, label, tone, count]) => [key, label, count ?? null, tone ?? null]);

test("the pinned head holds the state, key and title, then a Task tab lit by default", (t) => {
  const html = head(t, {});
  assert.match(html, /^<div class="pinned taskhead"><div class="ask task"><p class="ctx"><span class="tile warn sm" role="img" aria-label="blocked">.*<span class="mono">ENG-7<\/span>/);
  assert.match(html, /<h1 class="question">Fix &lt;b&gt;it&lt;\/b&gt;<\/h1><\/div><nav class="jump" aria-label="Task sections"><a href="#task" aria-current="true">Task<\/a><\/nav>/);
});

test("a tab shows for each part the task holds, with its count", (t) => {
  const checks = [{ name: "test", conclusion: "success" }, { name: "lint", conclusion: "success" }, { name: "docs", conclusion: "skipped" }];
  const task = {
    asks: [{ id: 2, task: 7, state: "answered", title: "Go?", answer: "go", answerer: "person", at: "2026-11-25T10:00:00Z" }],
    pull_request: { number: 9, title: "Fix", branch: "b", base: "main", head_sha: "abc1234", state: "open", checks },
    inbox: [{ id: 1, type: "github.pr", subject: "opened", time: "2026-11-25T10:00:00Z" }, { id: 2, type: "github.pr", subject: "synced", time: "2026-11-25T11:00:00Z" }],
    runs: [{ id: 3, step: "plan", started: "2026-11-25T10:00:00Z" }],
  };
  const html = head(t, task, { open: 1, lit: "pr" });
  assert.deepEqual(tabsOf(html), [["task", "Task", null, null], ["asks", "Asks", "1", "t-wait"], ["pr", "PR", "2/2", "t-ok"], ["activity", "Activity", "4", "t-dim"], ["run-3", "Runs", "1", "t-dim"], ["terminal", "Terminal", null, null]]);
  assert.match(html, /<a href="#pr" aria-label="PR, 2 of 2 checks passed" aria-current="true">/);
  assert.match(html, /<a href="#task" aria-current="false">/);
  const failing = head(t, { ...task, pull_request: { ...task.pull_request, checks: [...checks, { name: "e2e", conclusion: "failure" }] } }, { open: 0 });
  assert.deepEqual(tabsOf(failing).slice(1, 3), [["asks", "Asks", null, null], ["pr", "PR", "2/3", "t-danger"]], "answered asks keep the tab with no count");
  assert.deepEqual(tabsOf(head(t, task, { wide: false })).map(([key]) => key), ["task", "asks", "pr", "activity", "run-3"], "a phone has no Terminal tab");
});

test("a bare task has the Task tab only, and every tab lands on a part the page draws", (t) => {
  assert.deepEqual(tabsOf(head(t, {}, { wide: false })).map(([key]) => key), ["task"]);
  const task = {
    pull_request: { number: 9, title: "Fix", branch: "b", base: "main", head_sha: "abc1234", state: "open", checks: [] },
    inbox: [{ id: 1, type: "github.pr", subject: "opened", time: "2026-11-25T10:00:00Z" }],
    runs: [{ id: 3, step: "plan", started: "2026-11-25T10:00:00Z", ended: "2026-11-25T10:05:00Z", end: "moved" }],
  };
  const asks = [{ id: 4, task: 7, state: "open", title: "Merge?", since: "2026-11-25T10:00:00Z" }];
  const tabs = tabsOf(head(t, task, { open: 1, wide: false }));
  assert.deepEqual(tabs.map(([key, , count]) => [key, count]), [["task", null], ["asks", "1"], ["pr", null], ["activity", "2"], ["run-3", "1"]], "a PR with no check has no count");
  const body = draw(t, task, { asks });
  for (const [key] of tabs) assert.match(body, new RegExp(`id="${key}"`));
  assert.match(body, /<li id="run-3"><span class="tile/, "Runs lands on the newest run in the timeline");
  const answered = draw(t, { ...task, asks: [{ id: 5, task: 7, state: "answered", title: "Go?", answer: "go", answered_by: "serve", answered_at: "2026-11-25T10:01:00Z" }] });
  assert.match(answered, /<li id="asks" class="arow">/, "with no open ask, Asks lands on the newest answered ask");
});

test("a task's reason and actions", (t) => {
  const html = draw(t, {});
  assert.match(html, /^<div class="ask task" id="task"><p class="text t-warn">waits on <a class="autolink" href="https:\/\/github.com\/acme\/shop\/issues\/3"/);
  assert.deepEqual([...html.matchAll(/id="act-7-(\w+)"/g)].map(([, act]) => act), ["resume", "cancel"]);
});

test("the Say box shows the task's draft, and an ended task has none", (t) => {
  t.after(() => draft(7, ""));
  draft(7, "a </textarea> draft");
  assert.match(draw(t, {}), /<textarea id="say" name="text" rows="2" placeholder="Say to the agent">a &lt;\/textarea&gt; draft<\/textarea>/);
  assert.ok(!draw(t, { state: "done" }).includes("say"));
});

test("an armed Cancel asks for a second tap, and shows its countdown", (t) => {
  t.after(disarmTask);
  pressTask(7, "cancel", { revision: 281 });
  assert.match(draw(t, {}), /<button type="button" id="act-7-cancel" class="btn secondary act armed" aria-disabled="false"><span><small>Tap again to cancel<\/small>Cancel<\/span><svg class="drain" viewBox="0 0 24 24" aria-hidden="true"><circle class="track" cx="12" cy="12" r="9"><\/circle><circle cx="12" cy="12" r="9" pathLength="100" style="animation-delay:-\d+ms"><\/circle><\/svg><\/button>/);
});

test("an action in flight disables them all", (t) => {
  t.after(() => acts.set({ ...acts.get(), busy: null }));
  acts.set({ ...acts.get(), busy: 7 });
  assert.equal(draw(t, {}).match(/aria-disabled="true"/g).length, 3);
});

test("each section shows when the task holds it, agent text escaped", (t) => {
  const html = draw(t, {
    brief: { request: "Do **this** <script>", result: { step: "plan", run: 3, summary: "Planned" } },
    progress: { goal: "Ship", criteria: [], latestChange: "None", nextAction: "Go" },
    plan: { step: "plan", run: 3, summary: "The plan" },
    triage: [{ item: "https://github.com/acme/shop/pull/1", class: "trivial" }],
    inbox: [{ id: 1, type: "github.pr", subject: "opened", time: "2026-11-25T10:00:00Z", outcome: "kept", task: 7 }],
    runs: [{ id: 3, step: "plan", agent: "planner", model: "claude-opus-5-5", started: "2026-11-25T10:00:00Z", ended: "2026-11-25T10:05:00Z", end: "moved", outcome: "planned" }],
    scores: [{ run: "3", scorer: "brief", verdict: "pass", reason: "clear" }],
  });
  assert.deepEqual([...html.matchAll(/<section class="sect" id="(\w+)"/g)].map(([, id]) => id), ["brief", "progress", "plan", "pr", "activity"]);
  assert.match(html, /Do <strong>this<\/strong> &lt;script&gt;/);
  assert.match(html, /<li id="run-3"><span class="tile[^>]*>.*?<b>plan<\/b>, run <span class="mono">3<\/span>, planner, claude-opus-5-5, 5 min, planned/, "a run says its agent and model, under its own anchor");
  assert.match(html, /<ol class="scores" aria-label="Scores of run 3">/);
  assert.match(html, />acme\/shop\/pull\/1<\/a>/);
});

test("an acceptance criterion of one paragraph shows its marks on its line, and a longer one shows as written", (t) => {
  const acceptanceCriteria = [{ id: "C1", description: "Retries **3** times for ENG-3", required: true }, { id: "C2", description: "Keep the API.\n\nDo NOT delete rows.", required: true }];
  const html = draw(t, { progress: { goal: "Ship", acceptanceCriteria } });
  assert.match(html, /<span class="mono">C1<\/span><span><span class="mdl">Retries <strong>3<\/strong> times for ENG-3<\/span><\/span>/);
  assert.match(html, /<span class="mono">C2<\/span><span><span class="mdl">Keep the API\.<br\/><br\/>Do NOT delete rows\.<\/span><\/span>/);
});

test("the Activity timeline draws every answered ask, event and run, newest first, and folds a long stretch", (t) => {
  const at = (minute) => `2026-11-25T10:${String(minute).padStart(2, "0")}:00Z`;
  const inbox = Array.from({ length: 24 }, (_, index) => ({ id: index, type: "github.check_run.completed", subject: `check ${index}`, time: at(index * 2) }));
  const task = {
    inbox,
    runs: [{ id: 3, step: "plan", started: at(1), ended: at(3), end: "moved" }, { id: 4, step: "implement", started: at(41), ended: at(45), end: "moved" }],
    asks: [{ id: 5, task: 7, state: "answered", title: "Pick the retry schedule", answer: "1, 5 and 30 minutes", answered_by: "serve", answered_at: at(33) }],
  };
  const html = draw(t, task);
  assert.match(html, /<section class="sect" id="activity"><div class="sh">.*Activity<span class="meta">newest first<\/span><\/div><ol class="hist activity"/);
  assert.match(html, /<button type="button" class="ghost">.*13 older events<\/button>/);
  const drawn = [...html.matchAll(/check (\d+)/g)].map(([, index]) => Number(index));
  assert.deepEqual(drawn, [23, 22, 21, 20, 19, 18, 17, 16, 15, 14, 0], "3 events, a run, 4 events, the ask, 3 of 16 events, the older run, then the last event");
  assert.deepEqual([...html.matchAll(/<li id="(run-\d+)">/g)].map(([, id]) => id), ["run-4", "run-3"], "every run has its anchor, which /runs/<id> opens");
  assert.ok(html.indexOf("check 21") < html.indexOf("<b>implement</b>") && html.indexOf("<b>implement</b>") < html.indexOf("check 20"), "the newest run sits at its time");
  assert.ok(html.indexOf("check 17") < html.indexOf("Pick the retry schedule") && html.indexOf("Pick the retry schedule") < html.indexOf("check 16"), "the answered ask sits at its time");
  assert.ok(!html.includes('id="answered-head"') && !html.includes('id="inbox"') && !html.includes('id="trace"'), "the three lists are gone");
});

test("a plan approval a person answered with an instruction reads as redirected by them", (t) => {
  const asks = [
    { id: 5, task: 7, state: "answered", title: "plan: approve the plan graded green?", answer: "film a way to reproduce first", redirected: true, answered_by: "serve", answered_at: "2026-11-25T10:01:00Z" },
    { id: 6, task: 7, state: "answered", title: "plan: approve the plan graded green?", answer: "approved", redirected: false, answered_by: "serve", answered_at: "2026-11-25T10:09:00Z" },
  ];
  const html = draw(t, { asks });
  assert.match(html, /<p class="said">Redirected <b>film a way to reproduce first<\/b> by a person<\/p>/);
  assert.match(html, /<p class="said">Answered <b>approved<\/b> by a person<\/p>/);
});

test("a run's context lines say each gauge warning and compaction in plain text", (t) => {
  const html = draw(t, {
    runs: [{ id: 3, step: "implement", started: "2026-11-25T10:00:00Z", ended: "2026-11-25T10:05:00Z", end: "moved" }],
    context: [
      { run: "3", kind: "warned", percent: 86, time: "2026-11-25T10:01:00Z" },
      { run: "3", kind: "compacted", before: 871204, after: 61530, time: "2026-11-25T10:02:00Z" },
      { run: "3", kind: "compacted", before: 905000, timed_out: 1, time: "2026-11-25T10:04:00Z" },
      { run: "9", kind: "warned", percent: 99, time: "2026-11-25T10:04:00Z" },
    ],
  });
  assert.match(html, /<ol class="scores context" aria-label="Context of run 3">/);
  assert.deepEqual([...html.matchAll(/<li><span(?: class="t-warn")?>([^<]+)<\/span>/g)].map(([, line]) => line), [
    "Context at 86%: told the agent to finish its step",
    "Compacted from 871k to 62k tokens",
    "Compaction of 905k tokens timed out after 5 min: held prompts sent anyway",
  ]);
  assert.match(html, /<span class="t-warn">Compaction of 905k/);
});

test("a bare task draws no section", (t) => {
  assert.ok(!draw(t, {}).includes("<section"));
});

test("a task body with no revision keeps its actions off", (t) => {
  assert.equal(draw(t, { revision: undefined }).match(/class="btn secondary act " aria-disabled="true"/g).length, 2);
});

test("a task from an issue shows the issue's title under its heading, and an Issue tab only with a description", (t) => {
  const brief = { title: "Fix the <i>login</i>", description: "Steps\n<script>x</script>", url: "https://linear.app/acme/issue/ENG-7" };
  const full = head(t, { brief });
  const bare = head(t, { brief: { title: brief.title } });
  const body = draw(t, { brief });

  assert.match(full, /<\/h1><p class="issuetitle">Fix the &lt;i&gt;login&lt;\/i&gt;<\/p><\/div>/);
  assert.match(full, /<a href="#task" aria-current="true">Task<\/a><a href="#issue" aria-current="false">Issue<\/a><\/nav>/);
  assert.match(bare, /<p class="issuetitle">/);
  assert.doesNotMatch(bare, /href="#issue"/);
  assert.match(body, /<section class="sect" id="issue">.*&lt;script&gt;x&lt;\/script&gt;.*<a href="https:\/\/linear.app\/acme\/issue\/ENG-7" rel="noopener noreferrer" target="_blank">.*Open the issue<\/a>/);
  assert.doesNotMatch(body, /<script/);
});

const OPEN = { id: 4, task: 7, key: "ENG-7", state: "open", revision: 1, since: "2026-11-25T10:00:00Z", question: "Which cluster?", options: ["staging", "prod"], recommendation: "staging" };
const askRows = (html) => html.match(/<ul class="taskasks" id="asks" aria-label="Open asks">.*?<\/ul>/)?.[0] ?? null;

test("an open ask's row draws its options, armed by a first press, and a link to answer with a note", (t) => {
  const rows = askRows(draw(t, {}, { asks: [OPEN] }));
  assert.match(rows, /^<ul class="taskasks" id="asks" aria-label="Open asks"><li class="with-opts">.*Which cluster\?.*<div class="row-opts"><div class="opts card-opts" role="group" aria-label="Options for Which cluster\?"><button type="button" class="opt rec-opt  " data-option="0" data-answer="0"><span>staging<small>Recommended<\/small><\/span><\/button><button type="button" class="opt   " data-option="1" data-answer="1"><span>prod<\/span><\/button><\/div><a class="ghost" href="\/asks\/4">Answer with a note…<\/a><\/div><\/li><\/ul>$/);
  t.after(() => answers.set({ ...answers.get(), armed: null }));
  answers.set({ ...answers.get(), armed: { id: 4, revision: 1, text: "prod", at: 0 } });
  assert.match(askRows(draw(t, {}, { asks: [OPEN] })), /class="opt   armed" data-option="1" data-answer="1"><span><small>Tap again to send<\/small>Confirm: prod/);
});

test("an open ask's row keeps Answer… for a command or more than 4 options, and a task with no open ask draws no rows", (t) => {
  const command = { ...OPEN, command: { argv: ["make", "deploy"], runs: ["prod"] } };
  const many = { ...OPEN, id: 5, since: "2026-11-25T11:00:00Z", options: ["a", "b", "c", "d", "e"] };
  const rows = askRows(draw(t, {}, { asks: [command, many] }));
  assert.equal([...rows.matchAll(/<a class="btn primary" href="\/asks\/(\d)">Answer…<\/a>/g)].map(([, id]) => id).join(), "4,5");
  assert.doesNotMatch(rows, /card-opts/);
  assert.equal(askRows(draw(t, {}, { asks: [{ ...OPEN, state: "answered" }] })), null);
});

function terminal(t, task) {
  const cache = client({ api: async () => ({}) });
  t.after(() => cache.clear());
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Terminal task={{ ...TASK, ...task }} /></QueryClientProvider>);
}

test("a Linear task's Issue section names its state, and a Steps section lists each result oldest first", (t) => {
  const brief = { issue_state: { name: "In Review", at: "2026-11-25T10:00:00Z" } };
  const results = [
    { run: 3, step: "plan", outcome: "passed", summary: "Measured it.\nThen planned.", created: "2026-11-25T10:00:00Z" },
    { run: 5, step: "build", outcome: "failed", summary: "Tests <b>failed</b>.", created: "2026-11-25T11:00:00Z" },
  ];
  const body = draw(t, { brief, results });
  assert.match(body, /<section class="sect" id="issue"><div class="sh">.*Issue<span class="meta">In Review<\/span><\/div><p class="text">In <b>In Review<\/b> since <time/);
  assert.match(body, /<section class="sect" id="steps">.*<li><span class="tile ok sm"[^>]*>.*?<\/span><span><b>plan<\/b> passed<span class="meta">Measured it\.<\/span><\/span><time[^>]*>[^<]*<\/time><\/li><li><span class="tile danger sm"[^>]*>.*?<\/span><span><b>build<\/b> failed<span class="meta">Tests &lt;b&gt;failed&lt;\/b&gt;\.<\/span>/);
  assert.deepEqual(tabsOf(head(t, { brief })).map(([key]) => key), ["task", "issue"], "a state alone gives the Issue tab");
});

test("a long brief shows its start, and the whole of it behind Show the whole brief", (t) => {
  const request = `${"word ".repeat(300)}END`;
  const body = draw(t, { brief: { request } });
  assert.match(body, /<details class="whole"><summary>Show the whole brief<\/summary>.*END.*<\/details>/);
  assert.equal(body.match(/END/g).length, 1, "the start is cut before the end");
});

test("an ended task says it has no live terminal and when its last run ended", (t) => {
  const runs = [{ id: 3, step: "plan", started: "2026-11-25T10:00:00Z", ended: "2026-11-25T10:05:00Z", end: "exited" }];
  assert.match(terminal(t, { state: "done", runs }), /<section class="sect" id="terminal">.*<p class="note">No live terminal: the task is done and its last run, run 3, ended <time[^>]*>[^<]*<\/time>\.<\/p>/);
  assert.equal(terminal(t, { state: "done", runs: [] }), "", "a task that never ran has no terminal section");
});

const REMOTE = { id: null, revision: undefined, key: "linear:ENG-262", runner: "laptop", hold: "kept", generation: 2, state: "blocked", reason: null, posted: "2026-11-25T10:00:00Z", submissions: [], runs: [{ id: 31, step: "build", started: "2026-11-25T10:00:00Z", ended: null }] };

test("another runner's task page acts through the log, answers its posted open asks there, and says where its terminal is", (t) => {
  const asks = [{ ...OPEN, id: "laptop:4", task: null }];
  const body = draw(t, { ...REMOTE, asks });
  assert.match(body, /<p class="note">As laptop last posted it, <time/);
  assert.deepEqual([...body.matchAll(/id="act-laptop:linear%3AENG-262-(\w+)"/g)].map(([, act]) => act), ["resume", "cancel", "release"]);
  assert.match(body, /<span>This task runs on laptop\. An action goes there through the log, and laptop applies it when it reads it\.<\/span>/);
  assert.match(askRows(body), /Which cluster\?/, "its open ask comes from its post");
  assert.doesNotMatch(body, /act-7-/);
  assert.match(terminal(t, REMOTE), /<section class="sect" id="terminal">.*This terminal runs on laptop\. Its screen is not on the log, so this machine cannot show it\./);
  assert.deepEqual(tabsOf(head(t, REMOTE)).map(([key]) => key), ["task", "activity", "run-31", "terminal"]);
  assert.match(head(t, REMOTE), /<span>blocked<\/span><span>on laptop<\/span>/);
});

test("another runner's task page says when its post dropped older results, asks or steps", (t) => {
  assert.match(draw(t, { ...REMOTE, dropped: { results: 3 } }), /<p class="note">As laptop last posted it, <time[^>]*>[^<]*<\/time>\. Its older results, asks and steps are only on its runner\.<\/p>/);
  assert.match(draw(t, REMOTE), /<p class="note">As laptop last posted it, <time[^>]*>[^<]*<\/time>\.<\/p>/);
});

test("the Links tab shows whenever the Links section does, also when only the runner's post dropped links", (t) => {
  const tab = (task) => taskTabs({ ...TASK, ...task }, [], 0, true).find(([key]) => key === "links");
  assert.equal(tab({}), undefined);
  assert.deepEqual(tab({ results: [{ run: 1, step: "build", links: [{ title: "a", url: "https://a.com" }] }] }).slice(0, 3), ["links", "Links", 1]);
  const dropped = { id: null, runner: "laptop", dropped: { links: 2 } };
  assert.deepEqual(tab(dropped).slice(0, 3), ["links", "Links", null]);
  assert.match(draw(t, dropped), /id="links"/);
});

test("the PR heading links the number to the pull request in its own repository, and the title's links beside it", (t) => {
  const pr = { repo: "other/lib", number: 9, title: "Fix #12 <b>", branch: "b", base: "main", head_sha: "abc1234def", state: "open", checks: [] };
  const html = draw(t, { pull_request: pr });
  const heading = html.match(/<section class="sect" id="pr"><div class="sh">(.*?)<span class="meta">/)[1];
  assert.match(heading, /<\/svg><span><a class="autolink" href="https:\/\/github\.com\/other\/lib\/pull\/9" rel="noopener noreferrer" target="_blank">#9<\/a> Fix <a class="autolink" href="https:\/\/github\.com\/other\/lib\/issues\/12" rel="noopener noreferrer" target="_blank">#12<\/a> &lt;b&gt;<\/span>$/);
  assert.match(html, /<p class="meta">b into main, head <span class="mono">abc1234<\/span>, open<\/p>/, "the head stays text");
  const bare = draw(t, { pull_request: { ...pr, repo: null, title: "Fix #12" } }).match(/id="pr"><div class="sh">(.*?)<span class="meta">/)[1];
  assert.match(bare, /<\/svg><span>#9 Fix #12<\/span>$/, "with no repository, nothing links");
});
