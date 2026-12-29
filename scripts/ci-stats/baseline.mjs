// Prints the path from a pull request to the default branch over full UTC days, read through `gh api`.
//   node scripts/ci-stats/baseline.mjs --repo OWNER/NAME [--workflow ci.yml] [--end YYYY-MM-DD]
//     [--days 7] [--branch main] [--git DIR] [--cache DIR] [--json FILE]
// --end is the first day left out, today in UTC by default. --git names a clone whose origin/BRANCH
// gives the reverts. --cache keeps each response whose runs or jobs ended a day before, so a second
// run makes few calls, and a rerun started within that day is still seen.
import { execFile, execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { parseArgs, promisify } from "node:util";
import { summarize } from "./stats.mjs";

const run = promisify(execFile);
const DAY = 86400000;
// A pull request merged early in the window may have run CI this long before it.
const LOOKBACK_DAYS = 14;

const { values: options } = parseArgs({
  options: {
    repo: { type: "string" },
    workflow: { type: "string", default: "ci.yml" },
    end: { type: "string", default: new Date().toISOString().slice(0, 10) },
    days: { type: "string", default: "7" },
    branch: { type: "string", default: "main" },
    git: { type: "string" },
    cache: { type: "string" },
    json: { type: "string" },
  },
});
if (!options.repo) {
  console.error("usage: baseline.mjs --repo OWNER/NAME [--workflow ci.yml] [--end YYYY-MM-DD] [--days 7]");
  process.exit(2);
}

let calls = 0;

async function gh(path) {
  for (let attempt = 1; ; attempt += 1) {
    calls += 1;
    try {
      return (await run("gh", ["api", `repos/${options.repo}/${path}`], { maxBuffer: 1 << 28 })).stdout;
    } catch (error) {
      // GitHub answers a busy moment with a 502 or 503.
      if (attempt === 4 || !/HTTP 5\d\d/.test(error.stderr ?? "")) throw error;
      await new Promise((resolve) => setTimeout(resolve, 5000 * attempt));
    }
  }
}

async function get(path, { keep }) {
  const name = `${options.repo}/${path}`.replace(/[^A-Za-z0-9._=-]+/g, "_");
  const file = options.cache && join(options.cache, `${name}.json`);
  if (file && existsSync(file)) return JSON.parse(readFileSync(file, "utf8"));
  const stdout = await gh(path);
  const value = JSON.parse(stdout);
  if (file && keep(value)) {
    mkdirSync(options.cache, { recursive: true });
    writeFileSync(`${file}.tmp`, stdout);
    renameSync(`${file}.tmp`, file);
  }
  return value;
}

async function pages(path, key, keep = () => true) {
  const items = [];
  for (let page = 1; ; page += 1) {
    const value = await get(`${path}${path.includes("?") ? "&" : "?"}per_page=100&page=${page}`, {
      keep: (body) => keep(key ? body[key] : body),
    });
    const batch = key ? value[key] : value;
    items.push(...batch);
    if (batch.length < 100) return items;
  }
}

const finished = (items) =>
  items.every((item) => item.status === "completed" && Date.now() - Date.parse(item.updated_at ?? item.completed_at) > DAY);

// The search behind `created` returns at most 1,000 runs, so ask one day at a time.
async function runs(from, to) {
  const all = [];
  for (let day = from; day < to; day += DAY) {
    const date = new Date(day).toISOString().slice(0, 10);
    all.push(...(await pages(`actions/workflows/${options.workflow}/runs?created=${date}`, "workflow_runs", finished)));
  }
  return all;
}

async function inPool(items, size, work) {
  const queue = [...items];
  await Promise.all(Array.from({ length: size }, async () => {
    while (queue.length) await work(queue.shift());
  }));
}

// Closed pull requests by last update, newest first, until one was last updated before the window.
async function mergedPulls(start) {
  const pulls = [];
  for (let page = 1; ; page += 1) {
    const batch = await get(`pulls?state=closed&sort=updated&direction=desc&per_page=100&page=${page}`, { keep: () => false });
    pulls.push(...batch.filter((pull) => pull.merged_at));
    if (batch.length < 100 || Date.parse(batch.at(-1).updated_at) < start) return pulls;
  }
}

function commits(since) {
  if (!options.git) return [];
  const log = execFileSync(
    "git",
    ["-C", options.git, "log", "--first-parent", `--since=${since}`, "--format=%H%x02%cI%x02%s%x02%b%x01", `origin/${options.branch}`],
    { encoding: "utf8", maxBuffer: 1 << 28 },
  );
  return log
    .split("\x01")
    .filter((row) => row.trim())
    .map((row) => {
      const [sha, at, subject, body] = row.replace(/^\n/, "").split("\x02");
      return { sha, at: new Date(at).toISOString(), subject, body };
    });
}

const end = Date.parse(`${options.end}T00:00:00Z`);
const start = end - Number(options.days) * DAY;
const window = { start: new Date(start).toISOString(), end: new Date(end).toISOString() };
const all = await runs(start - LOOKBACK_DAYS * DAY, end);
const inside = all.filter((one) => start <= Date.parse(one.created_at));
const jobs = new Map();
await inPool(inside, 6, async (one) => {
  jobs.set(one.id, await pages(`actions/runs/${one.id}/jobs?filter=all`, "jobs", finished));
});
const out = summarize({
  runs: all,
  jobsOf: (id) => jobs.get(id),
  pulls: await mergedPulls(start),
  commits: commits(new Date(start - LOOKBACK_DAYS * DAY).toISOString()),
  window,
});
out.api_calls = calls;
if (options.json) writeFileSync(options.json, `${JSON.stringify(out, null, 1)}\n`);

const { ci, pull_requests: pr } = out;
const line = (label, value) => console.log(`${label.padEnd(52)} ${value}`);
const range = (s) => `${s.median} / ${s.p90} (n ${s.n})`;
const percent = (s) => `${s.percent}% (${s.n} of ${s.of})`;
console.log(`${options.repo} ${options.workflow}, ${window.start.slice(0, 10)} to ${window.end.slice(0, 10)} UTC, end left out`);
line("CI runs", `${ci.runs} ${JSON.stringify(ci.runs_by_event)} ${JSON.stringify(ci.conclusions)}`);
for (const [kind, values] of Object.entries(ci.wall_minutes_first_attempt)) line(`wall min, first attempt, ${kind}: median / p90`, range(values));
line("queue min, created to first job: median / p90", range(ci.queue_minutes));
line("slowest job wait in a run, min: median / p90", range(ci.slowest_job_wait_minutes));
line("job-minutes per run, every attempt: median / p90", `${range(ci.job_minutes_per_run)}, mean ${ci.job_minutes_per_run.mean}`);
line("test shards' share of job-minutes", percent(ci.test_shard_share_of_job_minutes));
line("runs with run_attempt over 1", percent(ci.runs_with_attempt_over_1));
line("runs green only after a rerun", percent(ci.green_only_after_rerun));
line("merged pull requests", pr.merged);
line("pull request runs per merge: median / p90", `${range(pr.pull_request_runs_per_merge)}, mean ${pr.pull_request_runs_per_merge.mean}`);
line("open to merge min: median / p90", range(pr.open_to_merge_minutes));
line(`reverts on ${options.branch}`, options.git ? out.reverts.count : "unknown: no --git clone");
line("REST calls", calls);
