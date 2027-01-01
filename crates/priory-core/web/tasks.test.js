import { test } from "node:test";
import assert from "node:assert/strict";
import { TASK_FACETS, filtered, hits, clockOf, ownerAway, remoteActs, remoteId, remoteNote, remoteSent, sayId, sentAt, keyParts, rowKey, runKey, searched, staleSeen, taskFacets, taskHref, taskLabel, taskViews, triageWords, workStep } from "./tasks.js";

// `/api/tasks` as the server sends it: in start order, ended tasks in it too.
const tasks = [
  { id: 3, key: "ENG-224", workflow: "implement", step: "implement", state: "blocked", lane: "search", band: "now", since: "2026-11-21T07:00:00Z" },
  { id: 12, key: "ENG-244", workflow: "implement", step: "review", state: "running", lane: "payments", band: "now", since: "2026-11-21T09:40:00Z" },
  { id: 5, key: "ENG-201", workflow: "implement", step: "done", state: "done", lane: "payments", band: "today", since: "2026-11-20T07:10:00Z", batch: 1 },
  { id: 6, key: "ENG-238", workflow: "plan-batch", step: "done", state: "done", lane: "payments", band: "later", since: "2026-11-21T06:00:00Z" },
  { id: 7, key: "ENG-239", workflow: "implement", step: "implement", state: "held", lane: "payments", band: "later", since: "2026-11-21T06:00:00Z", batch: 1 },
  { id: 10, key: "ENG-205", workflow: "implement", step: "implement", state: "failed", lane: null, band: "today", since: "2026-11-20T06:02:00Z" },
];
const ids = (list) => list.map((task) => task.id);

test("the views split the tasks into active, blocked and ended, each newest change first", () => {
  const views = taskViews(tasks);
  assert.deepEqual(ids(views.active), [12, 3, 7]);
  assert.deepEqual(ids(views.blocked), [3]);
  assert.deepEqual(ids(views.ended), [6, 5, 10]);
});

test("the facets filter by state, lane and workflow, and a task with no lane counts under none", () => {
  assert.deepEqual(TASK_FACETS.map(([key, label]) => [key, label]), [["state", "State"], ["lane", "Lane"], ["workflow", "Workflow"]]);
  assert.deepEqual(ids(filtered(tasks, new Map([["lane", "payments"]]))), [12, 5, 6, 7]);
  assert.deepEqual(ids(filtered(tasks, new Map([["lane", "none"]]))), [10]);
  assert.deepEqual(filtered([{ id: null, workflow: null }], new Map([["workflow", "none"]])).length, 1, "another runner's task may have no workflow");
  assert.deepEqual(ids(filtered(tasks, new Map([["workflow", "implement"], ["state", "done"]]))), [5]);
  assert.deepEqual(ids(filtered(tasks, new Map())), ids(tasks));
});

test("another runner's task shows in Active, under the state elsewhere", () => {
  const remote = { id: null, key: "ENG-250", workflow: "implement", step: null, state: null, lane: null, band: "now", since: "2026-11-21T08:00:00Z", runner: "a", hold: "kept", last_seen: "2026-11-21T09:48:00Z" };
  const all = [...tasks, remote];
  assert.deepEqual(taskViews(all).active.map((task) => task.key), ["ENG-244", "ENG-250", "ENG-224", "ENG-239"], "by when it changed, or was claimed");
  assert.deepEqual(filtered(all, new Map([["state", "elsewhere"]])), [remote]);
});

test("a feedback item's class reads in plain words", () => {
  assert.equal(triageWords("trivial"), "trivial");
  assert.equal(triageWords("nothing-to-do"), "nothing to do");
  assert.equal(triageWords("persons-call"), "your call");
});

test("in a factory of several runners a Runner facet filters by runner and marks this runner (here)", () => {
  assert.deepEqual(taskFacets(tasks), TASK_FACETS, "one runner: no Runner facet");
  const here = tasks.map((task) => ({ ...task, runner: "b", hold: "kept" }));
  const remote = { id: null, key: "ENG-250", workflow: "implement", step: null, state: null, lane: null, band: "now", since: "2026-11-21T08:00:00Z", runner: "a", hold: "kept", last_seen: null };
  const all = [...here, remote];
  const facets = taskFacets(all);
  assert.deepEqual(facets.map(([key, label]) => [key, label]), [["state", "State"], ["lane", "Lane"], ["workflow", "Workflow"], ["runner", "Runner"]]);
  const [, , , , named] = facets[3];
  assert.equal(named("b"), "b (here)");
  assert.equal(named("a"), "a");
  assert.deepEqual(filtered(all, new Map([["runner", "a"]]), facets), [remote]);
  assert.equal(filtered(all, new Map([["runner", "b"]]), facets).length, tasks.length);
});

test("another runner's task offers the actions its hold allows, sent to its key and generation", () => {
  const remote = { id: null, key: "github:acme/shop#42", runner: "a", hold: "kept", generation: 2, submissions: [] };
  assert.deepEqual(remoteActs(remote), ["resume", "cancel", "release"]);
  assert.deepEqual(remoteActs({ ...remote, hold: "waiting" }), ["cancel"], "no run yet: nothing to resume, release or say to");
  assert.deepEqual(remoteActs({ ...remote, state: "running" }), ["cancel", "release"], "its runner refuses to resume a task that is not blocked");
  assert.deepEqual(remoteActs({ ...remote, state: "blocked" }), ["resume", "cancel", "release"]);
  assert.deepEqual(remoteActs(tasks[0]), [], "a task of this runner acts on its page");
  assert.equal(remoteId(remote), "a:github%3Aacme%2Fshop%2342", "its id in /api/tasks/{id}/{act}");
  assert.deepEqual(remoteActs({ ...remote, hold: "ended", state: "done" }), [], "an ended task takes no action");
});

test("a row of another runner's task opens its page by runner and key, and keys apart from this runner's", () => {
  assert.equal(taskHref(7, "linear:ENG-7"), "/tasks/7");
  assert.equal(taskHref(null, "github:acme/shop#42", "a"), "/tasks/a:github%3Aacme%2Fshop%2342");
  assert.equal(taskHref(null, "github:acme/shop#42"), "/work?q=acme%2Fshop%2342", "a request no runner took yet");
  assert.equal(rowKey({ id: 7, key: "linear:ENG-7" }), 7);
  assert.equal(rowKey({ id: null, key: "linear:ENG-7", runner: "a" }), "a:linear%3AENG-7");
  assert.equal(runKey({ run: 12, task: 7 }), 12);
  assert.equal(runKey({ run: 12, task: null, runner: "a" }), "a:12", "run 12 of runner a is not this runner's run 12");
});

test("another runner's task says what became of the newest action sent to it", () => {
  const sent = { submission: "s1", act: "resume", generation: 2, text: null, step: null, sent: "2026-11-21T09:00:00Z", outcome: null, why: null, applied: null };
  const remote = { id: null, key: "ENG-250", runner: "a", hold: "kept", generation: 2, submissions: [sent] };
  assert.deepEqual(remoteSent(remote), { text: "On its way to a: resume", tone: "action" });
  assert.deepEqual(remoteSent({ ...remote, submissions: [sent, { ...sent, act: "say", text: "Use the staging token" }] }), { text: "On its way to a: say “Use the staging token”", tone: "action" });
  assert.deepEqual(remoteSent({ ...remote, submissions: [{ ...sent, outcome: "refused", why: "task 2 is running, not blocked" }] }), { text: "a refused resume: task 2 is running, not blocked", tone: "warn" });
  assert.deepEqual(remoteSent({ ...remote, submissions: [{ ...sent, act: "release", outcome: "applied" }] }), { text: "a applied release", tone: "quiet" });
  assert.equal(remoteSent({ ...remote, submissions: [] }), null);
  assert.equal(remoteSent({ ...tasks[0], runner: "b", submissions: [sent] }), null, "this runner's own task shows its state instead");
});

test("an away runner's task says once that it applies an act when back, and its clocks stop at what it last sent", () => {
  const now = Date.parse("2026-12-28T12:00:00Z");
  const age = () => "2 h";
  const sent = { submission: "s1", act: "resume", generation: 2, text: null, step: null, sent: "2026-12-28T11:59:00Z", outcome: null, why: null, applied: null };
  const online = { id: null, key: "ENG-250", runner: "a", last_seen: "2026-12-28T11:59:30Z", posted: "2026-12-28T11:58:00Z", submissions: [] };
  const away = { ...online, last_seen: "2026-12-28T10:00:00Z", posted: "2026-12-28T09:58:00Z", detail: { read: "2026-12-28T09:59:00Z" } };
  assert.equal(ownerAway(online, now), false);
  assert.equal(ownerAway(away, now), true);
  assert.equal(ownerAway({ ...online, last_seen: null }, now), true, "a runner never seen alive is not online");
  assert.equal(ownerAway({ id: 3, key: "ENG-1" }, now), false, "this runner's own task");
  assert.equal(sentAt(away), "2026-12-28T09:59:00Z", "the detail's read is newer than the post");
  assert.equal(clockOf(online, now), now);
  assert.equal(clockOf(away, now), Date.parse("2026-12-28T09:59:00Z"));
  assert.equal(remoteNote(online, age, now), null, "an online runner's page says nothing until an act is sent");
  assert.deepEqual(remoteNote({ ...online, submissions: [sent] }, age, now), { text: "On its way to a: resume", tone: "action" });
  assert.deepEqual(remoteNote({ ...away, submissions: [sent] }, age, now), { text: "a has been away for 2 h. It applies this when it is back", tone: "quiet" });
});

test("an away runner's page says it applies an act when back only while that act is on its way", () => {
  const now = Date.parse("2026-12-28T12:00:00Z");
  const age = () => "2 h";
  const sent = { submission: "s1", act: "cancel", generation: 2, sent: "2026-12-28T09:59:00Z", outcome: null, why: null };
  const away = { id: null, key: "ENG-250", runner: "laptop", last_seen: "2026-12-28T10:00:00Z", posted: "2026-12-28T09:58:00Z", submissions: [] };
  assert.equal(remoteNote(away, age, now), null, "no act, no note");
  const refused = { ...away, submissions: [{ ...sent, outcome: "refused", why: "task 2 is running, not blocked" }] };
  assert.deepEqual(remoteNote(refused, age, now), remoteSent(refused));
  assert.doesNotMatch(remoteNote(refused, age, now).text, /when it is back/);
  const applied = { ...away, submissions: [{ ...sent, outcome: "applied" }] };
  assert.deepEqual(remoteNote(applied, age, now), remoteSent(applied));
});

test("a task is named by its key without its source", () => {
  assert.equal(taskLabel("linear:ENG-245"), "ENG-245");
  assert.equal(taskLabel("github:acme/shop#190"), "acme/shop#190");
  assert.equal(taskLabel("ENG-224"), "ENG-224");
  assert.equal(taskLabel("cli:PRI-55"), "PRI-55");
  assert.equal(taskLabel("batch:2026-11-21-1"), "batch:2026-11-21-1");
  assert.equal(taskLabel(null), "");
});

test("a key draws its name in full ink, and its scheme, team and date quieter", () => {
  const quiet = (key) => keyParts(key).map(({ text, quiet }) => (quiet ? `(${text})` : text)).join("|");
  assert.equal(quiet("linear:ENG-224"), "(ENG-)|224", "the source goes, the team is quiet");
  assert.equal(quiet("schedule:mutation-cleanup@2026-12-25T01:00:00Z"), "(schedule:)|mutation-cleanup|(@2026-12-25T01:00:00Z)");
  assert.equal(quiet("batch:2026-11-21-1"), "(batch:)|2026-11-21-1");
  assert.equal(quiet("cli:OSS-screens-1-look"), "OSS-screens-1-look", "a name with words is all name");
  assert.equal(quiet("github:acme/shop#190"), "(acme/shop#)|190");
  assert.equal(quiet(""), "");
});

test("a row names the step alone when it is the workflow's own name", () => {
  assert.equal(workStep({ workflow: "implement", step: "implement" }), "implement");
  assert.equal(workStep({ workflow: "implement", step: "approve-pr" }), "implement, approve-pr");
  assert.equal(workStep({ workflow: "implement", step: null }), "implement");
  assert.equal(workStep({ workflow: null, step: null }), "");
});

test("a query finds its letters in order, in any case, a whole word first, else the first of each", () => {
  assert.deepEqual(hits("fndci", "FND/ci"), [0, 1, 2, 4, 5]);
  assert.deepEqual(hits("mcp", "Notify the team when an MCP connector"), [24, 25, 26]);
  assert.deepEqual(hits("ENG 2", "linear:eng-224"), [7, 8, 9, 11]);
  assert.equal(hits("cif", "FND/ci"), null);
  assert.equal(hits("a", null), null);
  assert.deepEqual(hits("", "anything"), []);
});

test("a search keeps each view's order and matches key, title, lane, workflow or step", () => {
  const titled = tasks.map((task) => ({ ...task, title: task.id === 12 ? "Refund a card twice" : null, tldr: task.id === 7 ? "Pay by link" : null }));
  const in_ = (query) => Object.fromEntries(Object.entries(taskViews(searched(titled, query))).map(([view, list]) => [view, ids(list)]));
  assert.deepEqual(in_("pymnts"), { active: [12, 7], blocked: [], ended: [6, 5] }, "lane");
  assert.deepEqual(in_("eng23"), { active: [7], blocked: [], ended: [6] }, "key without its source");
  assert.deepEqual(in_("RFND"), { active: [12], blocked: [], ended: [] }, "title");
  assert.deepEqual(in_("paylink"), { active: [7], blocked: [], ended: [] }, "a local task matches the TL;DR it shows");
  assert.deepEqual(in_("plnbtch"), { active: [], blocked: [], ended: [6] }, "workflow");
  assert.deepEqual(in_("revw"), { active: [12], blocked: [], ended: [] }, "step");
  assert.deepEqual(in_("zzz"), { active: [], blocked: [], ended: [] });
  assert.equal(searched(titled, ""), titled);
});

test("a Runner cell says when another runner was last seen only once it is quiet over 10 minutes", () => {
  const now = Date.parse("2026-12-02T12:00:00Z");
  const ago = (iso) => (iso === "2026-12-02T11:49:00Z" ? "11 min ago" : "?");
  const remote = (last_seen) => ({ id: null, key: "a", runner: "desktop", hold: "kept", last_seen });
  assert.equal(staleSeen(remote("2026-12-02T11:59:30Z"), ago, now), null, "seen just now");
  assert.equal(staleSeen(remote("2026-12-02T11:50:00Z"), ago, now), null, "seen 10 minutes ago");
  assert.equal(staleSeen(remote("2026-12-02T11:49:00Z"), ago, now), "last seen 11 min ago");
  assert.equal(staleSeen(remote(null), ago, now), "never seen alive");
  assert.equal(staleSeen({ ...tasks[0], runner: "desktop" }, ago, now), null, "this runner's own task");
});

test("a task draws Say unless it ended or its runner refuses every say there, and another runner's only while kept", () => {
  const refused = "task 3 is at step open-pr, which no agent runs";
  assert.equal(sayId({ id: 3, state: "blocked" }), 3);
  assert.equal(sayId({ id: 3, state: "blocked", say_refusal: refused }), null);
  assert.equal(sayId({ id: 3, state: "failed" }), null);
  assert.equal(sayId({ id: 3, state: "done", pull_request: { state: "open" } }), 3);
  assert.equal(sayId({ id: null, runner: "laptop", key: "cli:a", hold: "kept", state: "blocked" }), "laptop:cli%3Aa");
  assert.equal(sayId({ id: null, runner: "laptop", key: "cli:a", hold: "kept", state: "blocked", say_refusal: refused }), null);
  assert.equal(sayId({ id: null, runner: "laptop", key: "cli:a", hold: "waiting", state: "queued" }), null);
});
