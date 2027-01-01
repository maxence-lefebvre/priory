import { test } from "node:test";
import assert from "node:assert/strict";
import { foldThread, foldWords, queuedPrompts, targetOf, threadOf } from "./activity.js";

const at = (minute) => new Date(Date.UTC(2026, 11, 4, 10, minute)).toISOString();
const event = (id, minute) => ({ id, type: "github.check_run.completed", subject: "acme/shop#212", time: at(minute), outcome: "routed", task: 7 });
const run = (id, minute) => ({ id, step: "implement", started: at(minute) });
const ask = (id, minute, fields) => ({ id, task: 7, state: "answered", question: `Ask ${id}?`, answer: "yes", answered_by: "serve", answered_at: at(minute), ...fields });

const result = (run, minute, fields) => ({ run, step: "implement", outcome: "done", summary: "Done.", created: at(minute), ...fields });

test("the thread merges results, runs, answered asks and inbox events, oldest first", () => {
  const task = {
    id: 7,
    asks: [ask(1, 30), ask(2, 50, { state: "open" }), ask(3, 10, { task: 8 })],
    inbox: [event("e1", 5), event("e2", 40)],
    runs: [run(101, 20), run(102, 45)],
    results: [result(101, 25)],
  };
  assert.deepEqual(threadOf(task).map((row) => row.key), ["event e1", "run 101", "result 101 implement", "ask 1", "event e2", "run 102"]);
  assert.deepEqual(threadOf(task).map((row) => row.id), ["event-e1", "run-101", "result-101", "ask-1", "event-e2", "run-102"]);
  assert.deepEqual(threadOf({ id: 7 }), [], "a bare task has an empty thread");
});

test("a code step joins the thread only once it stored a JSON object", () => {
  const step = (id, minute, result) => ({ id, step: "probe", action: "run", status: "found", created: at(minute), result });
  const task = { id: 7, runs: [run(101, 20)], steps: [step(1, 10, { outcome: "found" }), step(2, 30, null), step(3, 40, ["found"])] };
  assert.deepEqual(threadOf(task).map((row) => row.key), ["step 1", "run 101"]);
  assert.equal(threadOf(task)[0].id, "step-1");
  assert.equal(foldWords(threadOf(task)), "1 run, 1 code step");
});

test("a step Priory passed on an earlier approval joins the thread at its time", () => {
  const carried = { step: "approve-plan", target: "implement", ask_id: "desk:893", at: at(26), line: "Plan approved in ask 893 on 26 Dec, unchanged" };
  const task = { id: 7, runs: [run(101, 20), run(102, 30)], results: [result(101, 25, { step: "plan" })], plan_carried: [carried] };
  assert.deepEqual(threadOf(task).map((row) => row.key), ["run 101", "result 101 plan", "carried 0", "run 102"]);
  assert.deepEqual(threadOf(task)[2], { kind: "carried", key: "carried 0", id: "carried-0", time: at(26), item: carried });
  assert.equal(foldWords(threadOf(task).slice(2, 3)), "1 carried approval");
});

const keys = (parts) => parts.map((part) => (part.kind === "fold" ? `fold ${part.rows.length}` : part.key));
const NONE = new Set();

test("a finished stretch folds what led to its result, and the open stretch after the last result stays", () => {
  const task = { id: 7, runs: [run(1, 1), run(2, 10)], inbox: [event("e1", 2), event("e2", 3), event("e3", 11)], results: [result(1, 5)] };
  const parts = foldThread(threadOf(task), NONE, null);
  assert.deepEqual(keys(parts), ["fold 3", "result 1 implement", "run 2", "event e3"]);
  assert.equal(foldWords(parts[0].rows), "1 run, 2 events");
  const short = { id: 7, runs: [run(1, 1)], inbox: [event("e1", 2)], results: [result(1, 5)] };
  assert.deepEqual(keys(foldThread(threadOf(short), NONE, null)), ["run 1", "event e1", "result 1 implement"], "two rows before a result do not fold");
});

test("a fold a person opened, or one that holds the entry a link names, stays open", () => {
  const task = { id: 7, runs: [run(1, 1)], inbox: [event("e1", 2), event("e2", 3)], results: [result(1, 5)] };
  const rows = threadOf(task);
  const [fold] = foldThread(rows, NONE, null);
  assert.deepEqual(keys(foldThread(rows, new Set(fold.rows.map((row) => row.key)), null)), ["run 1", "event e1", "event e2", "result 1 implement"]);
  assert.deepEqual(keys(foldThread(rows, NONE, "event-e2")), ["run 1", "event e1", "event e2", "result 1 implement"]);
});

test("an inbox event's entry takes its seq as its id, as the task's API numbers it", () => {
  const [row] = threadOf({ id: 7, inbox: [{ seq: 41, type: "github.pr", subject: "opened", time: at(1) }] });
  assert.deepEqual([row.id, row.key], ["event-41", "event 41"]);
});

test("a result that arrives keeps open the stretch the page drew open, and a withdrawn ask is a row", () => {
  const before = { id: 7, runs: [run(1, 1)], inbox: [event("e1", 2), event("e2", 3)], asks: [{ id: 4, task: 7, state: "withdrawn", title: "Go?", withdrawn_at: at(4) }] };
  const drawn = new Set(foldThread(threadOf(before), NONE, null).map((part) => part.key));
  assert.ok(drawn.has("ask 4"), "the withdrawn ask has its row");
  const after = { ...before, results: [result(1, 5)] };
  assert.equal(foldThread(threadOf(after), NONE, null)[0].kind, "fold", "a stretch the page never drew folds");
  assert.deepEqual(keys(foldThread(threadOf(after), drawn, null)), ["run 1", "event e1", "event e2", "ask 4", "result 1 implement"], "one it drew stays open");
});

test("one more event never unfolds the stretch: drawn rows stay out of the fold, which keeps its key as it grows", () => {
  const inbox = Array.from({ length: 60 }, (_, index) => event(`e${index}`, index));
  const first = foldThread(threadOf({ id: 7, inbox }), NONE, null);
  assert.deepEqual(keys(first), ["fold 57", "event e57", "event e58", "event e59"]);
  const drawn = new Set(first.filter((part) => part.kind !== "fold").map((part) => part.key));
  const more = foldThread(threadOf({ id: 7, inbox: [...inbox, event("e60", 61)] }), drawn, null);
  assert.deepEqual(keys(more), ["fold 57", "event e57", "event e58", "event e59", "event e60"], "4 event rows, not 62");
  assert.equal(more[0].key, first[0].key, "the fold keeps its identity");
});

test("a result that lands on a stretch with a fold keeps the fold and the drawn rows, and a fold the person opened stays open", () => {
  const inbox = Array.from({ length: 8 }, (_, index) => event(`e${index}`, index));
  const before = foldThread(threadOf({ id: 7, inbox }), NONE, null);
  const drawn = new Set(before.filter((part) => part.kind !== "fold").map((part) => part.key));
  const after = threadOf({ id: 7, inbox, results: [result(1, 20)] });
  assert.deepEqual(keys(foldThread(after, drawn, null)), ["fold 5", "event e5", "event e6", "event e7", "result 1 implement"]);
  const opened = new Set([...drawn, ...before[0].rows.map((row) => row.key)]);
  assert.equal(foldThread(after, opened, null).filter((part) => part.kind === "fold").length, 0, "an opened fold stays open");
});

test("in the open stretch, more than 5 events in a row fold behind their newest 3, and a run ends the row", () => {
  const inbox = Array.from({ length: 8 }, (_, index) => event(`e${index}`, 10 + index));
  assert.deepEqual(keys(foldThread(threadOf({ id: 7, inbox, runs: [run(1, 5)] }), NONE, null)), ["run 1", "fold 5", "event e5", "event e6", "event e7"]);
  assert.deepEqual(keys(foldThread(threadOf({ id: 7, inbox: inbox.slice(0, 5) }), NONE, null)), ["event e0", "event e1", "event e2", "event e3", "event e4"], "5 in a row do not fold");
});

test("an old section's anchor lands on its first entry, and #asks on the open ask, else the newest answered one", () => {
  const task = { id: 7, runs: [run(1, 1)], inbox: [event("e1", 2)], results: [result(1, 5, { links: [{ title: "a", url: "https://a.com" }] })], asks: [ask(4, 6), ask(5, 7)] };
  const rows = threadOf(task);
  assert.deepEqual(["steps", "links", "inbox", "trace", "plan"].map((id) => targetOf(id, rows, [])), ["result-1", "result-1", "event-e1", "run-1", "plan"]);
  assert.equal(targetOf("asks", rows, []), "ask-5");
  assert.equal(targetOf("asks", rows, [{ id: 9 }]), "ask-9");
  assert.equal(targetOf("steps", [], []), "steps", "with no result the anchor stays as it is");
});

test("a 2,000 entry thread folds to a few dozen rows in well under a frame's CPU time", async () => {
  const { cpu } = await import("./fixtures/cpu.js");
  const task = { id: 7, runs: [], inbox: [], results: [] };
  for (let step = 0; step < 100; step += 1) {
    task.runs.push(run(step, step * 20));
    for (let n = 0; n < 18; n += 1) task.inbox.push(event(`e${step}-${n}`, step * 20 + 1));
    task.results.push(result(step, step * 20 + 19));
  }
  const parts = foldThread(threadOf(task), NONE, null);
  assert.equal(task.runs.length + task.inbox.length + task.results.length, 2000);
  assert.equal(parts.length, 200, "each finished step shows one fold and its result");
  assert.ok((await cpu(() => foldThread(threadOf(task), NONE, null), 5)) < 16);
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

test("a say sent during a turn waits for the agent's next call, and once read joins the thread at its time", () => {
  const task = {
    id: 7,
    runs: [run(101, 20)],
    prompts: [{ id: 9, state: "queued", created: at(30), said: "A person says: Use the cache.", text: "A person says: Use the cache." }],
    heard: [
      { prompt: 8, said: "A person says: Read the note.", state: "read", created: at(24), shown: at(25), read: at(25) },
      { prompt: 9, said: "A person says: Use the cache.", state: "waiting", created: at(30), shown: null, read: null },
    ],
  };
  assert.equal(queuedPrompts(task)[0].note, "waiting for the agent: its next tool call shows it");
  assert.deepEqual(threadOf(task).map((row) => row.key), ["run 101", "heard 8"]);
  assert.equal(threadOf(task)[1].time, at(25));
});

test("a task with no waiting prompt lists none", () => {
  assert.deepEqual(queuedPrompts({ prompts: [] }), []);
  assert.deepEqual(queuedPrompts({ id: 7 }), [], "a listing from before the field had none");
  assert.deepEqual(queuedPrompts({ prompts: { id: 1 } }), [], "another runner's detail of the wrong shape");
});

test("a prompt its runner withheld says so in place of its words", () => {
  const [row] = queuedPrompts({ prompts: [{ id: 2, state: "held", said: null, text: null, withheld: "it may hold a secret" }] });
  assert.equal(row.words, "A prompt kept on its runner: it may hold a secret");
});
