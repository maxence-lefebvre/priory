import { test } from "node:test";
import assert from "node:assert/strict";
import { activityOf, foldActivity, queuedPrompts } from "./activity.js";

const at = (minute) => `2026-12-04T10:${String(minute).padStart(2, "0")}:00Z`;
const event = (id, minute) => ({ id, type: "github.check_run.completed", subject: "acme/shop#212", time: at(minute), outcome: "routed", task: 7 });
const run = (id, minute) => ({ id, step: "implement", started: at(minute) });
const ask = (id, minute, fields) => ({ id, task: 7, state: "answered", question: `Ask ${id}?`, answer: "yes", answered_by: "serve", answered_at: at(minute), ...fields });

test("the timeline merges answered asks, inbox events and runs, newest first", () => {
  const task = {
    id: 7,
    asks: [ask(1, 30), ask(2, 50, { state: "open" }), ask(3, 10, { task: 8 })],
    inbox: [event("e1", 5), event("e2", 40)],
    runs: [run(101, 20), run(102, 45)],
  };
  assert.deepEqual(activityOf(task).map((row) => row.key), ["run 102", "event e2", "ask 1", "run 101", "event e1"]);
  assert.deepEqual(activityOf(task).map((row) => row.kind), ["run", "event", "ask", "run", "event"]);
  assert.deepEqual(activityOf({ id: 7 }), [], "a bare task has no activity");
});

test("every inbox event the task holds is on the timeline, past the old cap of 20", () => {
  const inbox = Array.from({ length: 25 }, (_, index) => event(`e${index}`, index));
  assert.equal(activityOf({ id: 7, inbox }).length, 25);
});

const keys = (parts) => parts.map((part) => (part.kind === "fold" ? `fold ${part.rows.length}` : part.key));

test("more than 5 events in a row fold behind their newest 3", () => {
  const inbox = Array.from({ length: 8 }, (_, index) => event(`e${index}`, index));
  assert.deepEqual(keys(foldActivity(activityOf({ id: 7, inbox }))), ["event e7", "event e6", "event e5", "fold 5"]);
  const five = inbox.slice(0, 5);
  assert.deepEqual(keys(foldActivity(activityOf({ id: 7, inbox: five }))), ["event e4", "event e3", "event e2", "event e1", "event e0"], "5 in a row do not fold");
});

test("an answered ask never folds and splits a stretch of events", () => {
  const inbox = [...Array.from({ length: 6 }, (_, index) => event(`a${index}`, 40 + index)), ...Array.from({ length: 3 }, (_, index) => event(`b${index}`, index))];
  const parts = foldActivity(activityOf({ id: 7, inbox, asks: [ask(1, 20)] }));
  assert.deepEqual(keys(parts), ["event a5", "event a4", "event a3", "fold 3", "ask 1", "event b2", "event b1", "event b0"]);
  assert.deepEqual(parts[3].rows.map((row) => row.key), ["event a2", "event a1", "event a0"]);
});

test("a run never folds, a failed older one included: it ends a stretch of events", () => {
  const inbox = Array.from({ length: 8 }, (_, index) => event(`e${index}`, 10 + index));
  const runs = [{ ...run(1, 5), ended: at(8), end: "failed" }, run(2, 20)];
  const parts = foldActivity(activityOf({ id: 7, inbox, runs }));
  assert.deepEqual(keys(parts), ["run 2", "event e7", "event e6", "event e5", "fold 5", "run 1"]);
  assert.ok(parts[4].rows.every((row) => row.kind === "event"), "the fold holds events only");
});

test("the Say box lists the queued and held prompts oldest first, a say in the person's own words", () => {
  const task = {
    prompts: [
      { id: 4, state: "queued", created: at(1), said: "Use the cache.", text: "Use the cache.\nEnd this step by calling the result tool." },
      { id: 6, state: "held", created: at(3), said: null, text: "\nRead the plan again.\nSecond line." },
      { id: 7, state: "confirmed", created: at(4), said: null, text: "Already typed." },
    ],
  };
  assert.deepEqual(queuedPrompts(task), [
    { id: 4, tile: "queued", words: "Use the cache.", note: "queued: typed once the agent is idle", created: at(1) },
    { id: 6, tile: "asleep", words: "Read the plan again.", note: "held for the next run", created: at(3) },
  ]);
});

test("a task with no waiting prompt lists none", () => {
  assert.deepEqual(queuedPrompts({ prompts: [] }), []);
  assert.deepEqual(queuedPrompts({ id: 7 }), [], "a listing from before the field had none");
});
