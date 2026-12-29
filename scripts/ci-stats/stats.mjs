// Numbers of the path from a pull request to the default branch, from GitHub's runs, jobs and pulls.
// Every function here is pure: baseline.mjs fetches the inputs.

const minutes = (from, to) => (Date.parse(to) - Date.parse(from)) / 60000;

// Linear interpolation between the two nearest ranks.
function quantile(values, share) {
  if (!values.length) return null;
  const sorted = [...values].sort((a, b) => a - b);
  const spot = share * (sorted.length - 1);
  const low = Math.floor(spot);
  const high = Math.min(low + 1, sorted.length - 1);
  return sorted[low] + (sorted[high] - sorted[low]) * (spot - low);
}

const round = (value, digits) => (value === null ? null : Number(value.toFixed(digits)));

function spread(values, digits = 1) {
  const sum = values.reduce((total, value) => total + value, 0);
  return {
    n: values.length,
    median: round(quantile(values, 0.5), digits),
    p90: round(quantile(values, 0.9), digits),
    mean: values.length ? round(sum / values.length, digits) : null,
  };
}

const share = (part, whole) => ({ n: part, of: whole, percent: whole ? round((100 * part) / whole, 1) : null });

const inWindow = (at, window) => at && Date.parse(window.start) <= Date.parse(at) && Date.parse(at) < Date.parse(window.end);

const ran = (job) => job.started_at && job.completed_at && job.conclusion !== "skipped";

// The first attempt's own verdict: a later rerun replaces the run's conclusion, not its jobs.
function firstVerdict(jobs) {
  if (!jobs.length) return null;
  const conclusions = new Set(jobs.map((job) => job.conclusion));
  if (conclusions.has("failure") || conclusions.has("timed_out")) return "failure";
  if (conclusions.has("cancelled") || conclusions.has(null)) return null;
  return "success";
}

function ci(runs, jobsOf, window) {
  const inside = runs.filter((run) => inWindow(run.created_at, window));
  const wall = { pull_request: [], push: [], all: [] };
  const queue = [];
  const slowestJobWait = [];
  const jobMinutes = [];
  let shardMinutes = 0;
  let allMinutes = 0;
  let greenAfterFailure = 0;
  for (const run of inside) {
    const attempts = jobsOf(run.id) ?? [];
    const verdict = firstVerdict(attempts.filter((job) => (job.run_attempt ?? 1) === 1 && job.conclusion !== "skipped"));
    if (verdict === "failure" && run.run_attempt > 1 && run.conclusion === "success") greenAfterFailure += 1;
    const jobs = attempts.filter(ran);
    if (!jobs.length) continue;
    const spent = jobs.map((job) => Math.max(0, minutes(job.started_at, job.completed_at)));
    jobMinutes.push(spent.reduce((total, value) => total + value, 0));
    allMinutes += jobMinutes.at(-1);
    shardMinutes += spent.filter((_, index) => /^test \(\d+\)$/.test(jobs[index].name)).reduce((a, b) => a + b, 0);
    const first = jobs.filter((job) => (job.run_attempt ?? 1) === 1);
    if (!first.length || !verdict) continue;
    const done = first.map((job) => job.completed_at).sort().at(-1);
    const started = first.map((job) => job.started_at).sort()[0];
    for (const kind of ["all", run.event]) wall[kind]?.push(minutes(run.created_at, done));
    queue.push(Math.max(0, minutes(run.created_at, started)));
    slowestJobWait.push(Math.max(...first.map((job) => Math.max(0, minutes(job.created_at ?? run.created_at, job.started_at)))));
  }
  const reruns = inside.filter((run) => run.run_attempt > 1);
  return {
    runs: inside.length,
    runs_by_event: count(inside.map((run) => run.event)),
    conclusions: count(inside.map((run) => run.conclusion ?? run.status)),
    wall_minutes_first_attempt: Object.fromEntries(Object.entries(wall).map(([kind, values]) => [kind, spread(values)])),
    queue_minutes: spread(queue, 2),
    slowest_job_wait_minutes: spread(slowestJobWait, 2),
    job_minutes_per_run: spread(jobMinutes),
    test_shard_share_of_job_minutes: share(Math.round(shardMinutes), Math.round(allMinutes)),
    runs_with_attempt_over_1: share(reruns.length, inside.length),
    green_only_after_rerun: share(greenAfterFailure, inside.length),
  };
}

function count(values) {
  const counts = {};
  for (const value of values) counts[value] = (counts[value] ?? 0) + 1;
  return counts;
}

// A run belongs to a pull request when it ran on its head branch while the pull request was open.
function pullRequests(runs, pulls, window) {
  const merged = pulls.filter((pull) => inWindow(pull.merged_at, window));
  const byBranch = new Map();
  for (const run of runs.filter((run) => run.event === "pull_request")) {
    byBranch.set(run.head_branch, [...(byBranch.get(run.head_branch) ?? []), run]);
  }
  const runsPerMerge = merged.map(
    (pull) =>
      (byBranch.get(pull.head.ref) ?? []).filter((run) => pull.created_at <= run.created_at && run.created_at <= pull.merged_at)
        .length,
  );
  return {
    merged: merged.length,
    pull_request_runs_per_merge: spread(runsPerMerge, 2),
    open_to_merge_minutes: spread(merged.map((pull) => minutes(pull.created_at, pull.merged_at))),
  };
}

// commits: the default branch's first-parent history, as { sha, at, subject, body }.
function reverts(commits, window) {
  return commits
    .filter((commit) => inWindow(commit.at, window) && /^Revert\b/.test(commit.subject))
    .map((commit) => {
      const named = /This reverts commit ([0-9a-f]{7,40})/.exec(commit.body ?? "")?.[1];
      const target = named && commits.find((other) => other.sha.startsWith(named));
      return { sha: commit.sha, reverted: target?.sha ?? null, minutes_on_branch: target ? round(minutes(target.at, commit.at), 0) : null };
    });
}

export function summarize({ runs, jobsOf, pulls, commits, window }) {
  const found = reverts(commits, window);
  return {
    window,
    ci: ci(runs, jobsOf, window),
    pull_requests: pullRequests(runs, pulls, window),
    reverts: { count: found.length, each: found },
  };
}
