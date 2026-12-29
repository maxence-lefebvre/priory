// Reads the Flakes workflow's JUnit files and keeps one open issue labelled `flaky-test` per test
// that failed, through gh with no shell. Needs GH_TOKEN and GITHUB_REPOSITORY unless --dry-run.
//   node scripts/flakes/report.mjs --dir DIR --repeats N --slices 1,2,...,12 [--dry-run]
// DIR holds slice-<slice>/repeat-<n>.xml, one file per repeat that ended.
import { execFileSync } from "node:child_process";
import { appendFileSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { LABEL, judge, parseJunit, plan, summary } from "./flakes.mjs";

const { values: options } = parseArgs({
  options: {
    dir: { type: "string" },
    repeats: { type: "string" },
    slices: { type: "string" },
    "dry-run": { type: "boolean", default: false },
  },
});
const repeats = Number(options.repeats);
const slices = (options.slices ?? "").split(",").map(Number);
if (!options.dir || !Number.isInteger(repeats) || repeats < 1 || !slices.every((slice) => Number.isInteger(slice) && slice > 0)) {
  console.error("usage: report.mjs --dir DIR --repeats N --slices 1,2,...,12 [--dry-run]");
  process.exit(2);
}

const runs = [];
for (const slice of slices) {
  const folder = join(options.dir, `slice-${slice}`);
  if (!existsSync(folder)) continue;
  for (const file of readdirSync(folder)) {
    const repeat = file.match(/^repeat-(\d+)\.xml$/)?.[1];
    if (repeat) runs.push({ slice, repeat: Number(repeat), cases: parseJunit(readFileSync(join(folder, file), "utf8")) });
  }
}

const repo = process.env.GITHUB_REPOSITORY ?? "";
const context = {
  repeats,
  url: `${process.env.GITHUB_SERVER_URL ?? "https://github.com"}/${repo}/actions/runs/${process.env.GITHUB_RUN_ID ?? "0"}`,
  sha: (process.env.GITHUB_SHA ?? "unknown").slice(0, 12),
};
const gh = (...args) => execFileSync("gh", [...args, "--repo", repo], { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });

const judged = judge(runs, slices, repeats);
const failing = judged.broken.length + judged.random.length;
let issues = [];
if (failing && !options["dry-run"]) {
  gh("label", "create", LABEL, "--color", "fbca04", "--description", "A test the nightly Flakes workflow saw fail", "--force");
  issues = JSON.parse(gh("issue", "list", "--label", LABEL, "--state", "open", "--limit", "1000", "--json", "number,title,body"));
}
const actions = plan(judged, issues, context);

const scratch = mkdtempSync(join(tmpdir(), "flakes-"));
try {
  for (const [index, step] of actions.entries()) {
    if (options["dry-run"]) {
      console.log(`would ${step.action}${step.issue ? ` #${step.issue}` : ""}: ${step.title ?? ""}`);
      continue;
    }
    const file = join(scratch, `body-${index}.md`);
    writeFileSync(file, step.body);
    if (step.action === "create") {
      gh("issue", "create", "--label", LABEL, "--title", step.title, "--body-file", file);
    } else {
      gh("issue", "comment", String(step.issue), "--body-file", file);
      if (step.title) gh("issue", "edit", String(step.issue), "--title", step.title);
    }
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}

const text = summary(judged, actions, context);
console.log(text);
if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${text}\n`);
