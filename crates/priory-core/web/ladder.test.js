import { test } from "node:test";
import assert from "node:assert/strict";
import { bookRung, ladderWords, runTime, taskRungs } from "./ladder.js";

const NOW = Date.parse("2026-12-28T12:00:00Z");
const at = (minute, second = 0) => new Date(Date.UTC(2026, 11, 28, 11, minute, second)).toISOString();
const WORKFLOW = { steps: [{ id: "plan", decides: "model" }, { id: "approve", decides: "human" }, { id: "implement", decides: "model" }, { id: "review", decides: "model" }, { id: "open-pr", decides: "code", kind: "irreversible" }] };
const run = (id, step, start, end, more = {}) => ({ id, step, started: at(start), ended: end == null ? null : at(end, 5), model: "claude-opus-5-5", tokens: { input: 18000, output: 942 }, ...more });
const shape = ({ rungs }) => rungs.map((rung) => `${rung.id}:${rung.state}:${rung.word}`);

test("a running task's rungs: done before it with their run's model, tokens and time, running at it, next after it, and a lock on the irreversible step", () => {
  const task = { state: "running", step: "implement", runs: [run(1, "plan", 0, 4), run(2, "implement", 10, null)] };
  const ladder = taskRungs(task, WORKFLOW, NOW);
  assert.deepEqual(shape(ladder), ["plan:done:Done", "approve:done:Done", "implement:running:Running", "review:next:Next", "open-pr:next:Next"]);
  assert.equal(ladder.at, 2);
  assert.deepEqual(ladder.rungs[0].facts, ["claude-opus-5-5", "19k tokens", "4m 05s"]);
  assert.deepEqual(ladder.rungs[2].facts, ["claude-opus-5-5", "19k tokens", "for 50 min"]);
  assert.equal(ladder.rungs[2].current, true);
  assert.deepEqual(ladder.rungs.map((rung) => rung.lock), [false, false, false, false, true]);
});

test("a step that ran three times says so, and gives its latest run's facts", () => {
  const task = { state: "running", step: "review", runs: [run(1, "plan", 0, 1), run(2, "implement", 2, 3), run(3, "implement", 4, 6), run(4, "implement", 7, 9, { tokens: { input: 5132 } }), run(5, "review", 10, null)] };
  assert.deepEqual(taskRungs(task, WORKFLOW, NOW).rungs[2].facts, ["3 runs", "claude-opus-5-5", "5.1k tokens", "2m 05s"]);
});

test("the step a task is at names a stop, a hold, the person's turn and a wait in its own word", () => {
  const word = (more) => taskRungs({ step: "implement", runs: [], ...more }, WORKFLOW, NOW).rungs[2];
  assert.deepEqual([word({ state: "blocked", turn: { party: "you" } })].map((rung) => [rung.state, rung.word]), [["stopped", "Stopped"]]);
  assert.equal(word({ state: "held", turn: { party: "you" } }).word, "Held");
  assert.equal(word({ state: "asleep", turn: { party: "you" } }).word, "Your turn");
  assert.equal(word({ state: "queued", turn: { party: "room" } }).word, "Queued");
  assert.equal(word({ state: "asleep", turn: { party: "world" } }).word, "Waiting");
  assert.equal(word({ state: "failed" }).word, "Failed");
});

test("a loop back: the later step that ran says it runs again, and the current step says where the task came back from", () => {
  const task = { state: "running", step: "implement", runs: [run(1, "plan", 0, 1), run(2, "implement", 2, 3), run(3, "review", 4, 6), run(4, "implement", 7, null)] };
  const { rungs } = taskRungs(task, WORKFLOW, NOW);
  assert.deepEqual(shape({ rungs }).slice(2, 4), ["implement:running:Running", "review:next:Runs again"]);
  assert.equal(rungs[2].note, "Back from review");
  assert.deepEqual(rungs[3].facts, ["claude-opus-5-5", "19k tokens", "2m 05s"]);
});

test("a step the task passed without a run is skipped, unless a person decides it", () => {
  const task = { state: "running", step: "review", runs: [run(1, "plan", 0, 1), run(2, "review", 2, null)] };
  assert.deepEqual(shape(taskRungs(task, WORKFLOW, NOW)).slice(0, 3), ["plan:done:Done", "approve:done:Done", "implement:skipped:Skipped"]);
});

test("a done task has no current rung, and fifteen steps draw fifteen rungs", () => {
  const fifteen = { steps: Array.from({ length: 15 }, (_, index) => ({ id: `step-${index + 1}` })) };
  const task = { state: "done", step: "done", runs: fifteen.steps.map((step, index) => run(index + 1, step.id, index, index)) };
  const ladder = taskRungs(task, fifteen, NOW);
  assert.equal(ladder.rungs.length, 15);
  assert.equal(ladder.rungs.filter((rung) => rung.current).length, 0);
  assert.equal(ladderWords(ladder.rungs).words, "All 15 steps done");
});

test("another machine's task with no workflow known draws only the step it is at, with no facts made up", () => {
  const ladder = taskRungs({ state: "running", step: "implement", runner: "laptop" }, null, NOW);
  assert.deepEqual(shape(ladder), ["implement:running:Running"]);
  assert.deepEqual(ladder.rungs[0].facts, []);
});

test("a runbook step's status is its rung's word, and its state follows the status", () => {
  assert.deepEqual(["merged", "ready to merge", "CI running", "waits on step 2", "lint failing", "to do", "dropped"].map((status) => bookRung(status).state), ["done", "yours", "running", "waiting", "stopped", "next", "dropped"]);
  assert.equal(bookRung("lint failing").word, "Lint failing");
});

test("the words say how many steps are done and what the first one left does", () => {
  const rungs = [{ state: "done" }, { state: "stopped" }, { state: "yours" }, { state: "next", counted: false }];
  assert.deepEqual(ladderWords(rungs), { done: 1, total: 3, words: "1 of 3 steps done, step 2 has stopped" });
  assert.equal(ladderWords([]).words, "0 of 0 steps done");
});

test("a run's time reads in minutes and seconds, and in hours past one", () => {
  assert.equal(runTime({ started: at(0), ended: at(7, 28) }, NOW), "7m 28s");
  assert.equal(runTime({ started: "2026-12-28T08:00:00Z", ended: "2026-12-28T09:05:00Z" }, NOW), "1h 05m");
});
