import { test } from "node:test";
import assert from "node:assert/strict";
import { summarize } from "./stats.mjs";

const window = { start: "2026-01-05T00:00:00.000Z", end: "2026-01-06T00:00:00.000Z" };
const at = (minute) => new Date(Date.parse(window.start) + minute * 60000).toISOString().replace(".000", "");

function job(name, attempt, from, to, conclusion = "success") {
  return { name, run_attempt: attempt, created_at: at(from), started_at: at(from + 1), completed_at: at(to), conclusion };
}

const runs = [
  // Failed, then went green on a rerun of its failed shard.
  { id: 1, event: "pull_request", head_branch: "a", created_at: at(0), run_attempt: 2, conclusion: "success" },
  // Cancelled, then green on a rerun: not a pass that needed a rerun.
  { id: 2, event: "push", head_branch: "main", created_at: at(100), run_attempt: 2, conclusion: "success" },
  { id: 3, event: "pull_request", head_branch: "a", created_at: at(200), run_attempt: 1, conclusion: "success" },
  // On the window's end: left out.
  { id: 4, event: "pull_request", head_branch: "a", created_at: at(24 * 60), run_attempt: 1, conclusion: "success" },
];
const jobs = {
  1: [job("build", 1, 0, 4), job("test (1)", 1, 4, 10, "failure"), job("test (1)", 2, 30, 36)],
  2: [job("build", 1, 100, 103, "cancelled"), job("build", 2, 110, 113)],
  3: [job("build", 1, 200, 204), job("test (1)", 1, 204, 212), job("docs", 1, 200, 200, "skipped")],
};
const pulls = [
  { head: { ref: "a" }, created_at: at(-5), merged_at: at(230) },
  { head: { ref: "b" }, created_at: at(-90), merged_at: at(-60) },
];
const commits = [
  { sha: "bbbb2222", at: at(300), subject: 'Revert "Add a"', body: "This reverts commit aaaa1111." },
  { sha: "aaaa1111", at: at(240), subject: "Add a", body: "" },
];

const out = summarize({ runs, jobsOf: (id) => jobs[id], pulls, commits, window });

test("a rerun's first attempt keeps its own verdict time, and its job-minutes count every attempt", () => {
  assert.deepEqual(out.ci.wall_minutes_first_attempt.pull_request, { n: 2, median: 11, p90: 11.8, mean: 11 });
  assert.deepEqual(out.ci.job_minutes_per_run, { n: 3, median: 10, p90: 12.4, mean: 9 });
  assert.deepEqual(out.ci.runs_with_attempt_over_1, { n: 2, of: 3, percent: 66.7 });
  assert.deepEqual(out.ci.green_only_after_rerun, { n: 1, of: 3, percent: 33.3 });
});

test("a cancelled first attempt has no verdict, so it leaves the wall time and the queue", () => {
  assert.equal(out.ci.wall_minutes_first_attempt.push.n, 0);
  assert.equal(out.ci.queue_minutes.n, 2);
  assert.equal(out.ci.runs, 3);
});

test("a pull request counts the runs of its branch while it was open, and only merges in the window count", () => {
  assert.equal(out.pull_requests.merged, 1);
  assert.equal(out.pull_requests.pull_request_runs_per_merge.median, 2);
  assert.equal(out.pull_requests.open_to_merge_minutes.median, 235);
});

test("a revert names the commit it reverted and how long that commit stayed", () => {
  assert.deepEqual(out.reverts.each, [{ sha: "bbbb2222", reverted: "aaaa1111", minutes_on_branch: 60 }]);
});
