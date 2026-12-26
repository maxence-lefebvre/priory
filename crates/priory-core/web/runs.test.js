import { test } from "node:test";
import assert from "node:assert/strict";
import { linkedRun, runHref, tokenText } from "./runs.js";

// `/api/runs` as the server sends it: newest first.
const runs = [
  { run: 31, task: 12, key: "ENG-244", step: "review", agent: "reviewer", started: "2026-11-21T09:40:00Z", ended: null, end: null, outcome: null, model: null, tokens: null },
  { run: 30, task: 12, key: "ENG-244", step: "implement", agent: "coder", started: "2026-11-21T08:40:00Z", ended: "2026-11-21T09:22:00Z", end: "moved", outcome: "done", model: "claude-sonnet-5-5", tokens: { input: 300000, output: 12000, cache_read: 0, cache_write: 0 } },
  { run: 29, task: 3, key: "ENG-224", step: "implement", agent: "coder", started: "2026-11-21T06:00:00Z", ended: "2026-11-21T06:26:00Z", end: "blocked", outcome: "blocked", model: "claude-opus-5-5", tokens: null },
  { run: 25, task: 10, key: "ENG-205", step: "implement", agent: null, started: "2026-11-20T05:54:00Z", ended: "2026-11-20T06:02:00Z", end: null, outcome: null, model: null, tokens: null },
];
test("a run's tokens add up its four counts in thousands or millions, and none shows blank", () => {
  assert.equal(tokenText(runs[1].tokens), "312k");
  assert.equal(tokenText({ input: 1200, output: 300, cache_read: 0, cache_write: 0 }), "1.5k");
  assert.equal(tokenText({ input: 640, output: 0 }), "640");
  assert.equal(tokenText({ input: 1_100_000, output: 150_000, cache_read: 2_000_000, cache_write: 0 }), "3.3M");
  assert.equal(tokenText(null), "");
});

test("a run opens its task's page at the run, and /runs/<id> names it", () => {
  assert.equal(runHref(runs[1]), "/tasks/12#run-30");
  // Another runner's run opens that task's page here, by its runner and key.
  assert.equal(runHref({ run: 4, task: null, runner: "laptop", key: "linear:ENG-262" }), "/tasks/laptop:linear%3AENG-262");
  assert.deepEqual(["/runs/30", "/runs/30?view=live", "/runs", "/runs/x", "/tasks/30"].map(linkedRun), [30, 30, null, null, null]);
});
