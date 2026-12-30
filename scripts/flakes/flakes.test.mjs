import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { CAP, codeSpan, excerpt, fence, findIssue, judge, marker, parseJunit, plan, summary, title } from "./flakes.mjs";

const escape = (value) => value.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

// The shape nextest writes: one <testsuite> per binary, one <testcase> per test.
function junit(cases) {
  const suites = new Map();
  for (const one of cases) suites.set(one.binary, [...(suites.get(one.binary) ?? []), one]);
  const body = [...suites]
    .map(([binary, tests]) => {
      const inner = tests
        .map(({ name, failed, out = "" }) => {
          const head = `<testcase name="${escape(name)}" classname="${escape(binary)}" timestamp="2026-12-30T00:30:00.000+00:00" time="1.2">`;
          if (!failed) return `${head}</testcase>`;
          return `${head}<failure type="test failure with exit code 101">thread panicked</failure><system-out>${escape(out)}</system-out><system-err></system-err></testcase>`;
        })
        .join("\n");
      return `<testsuite name="${escape(binary)}" tests="${tests.length}" disabled="0" errors="0" failures="0">\n${inner}\n</testsuite>`;
    })
    .join("\n");
  return `<?xml version="1.0" encoding="UTF-8"?>\n<testsuites name="nextest-run" tests="${cases.length}" failures="0" errors="0">\n${body}\n</testsuites>\n`;
}

const context = { repeats: 3, url: "https://github.com/o/r/actions/runs/7", sha: "abc123" };
const run = (slice, repeat, cases) => ({ slice, repeat, cases: parseJunit(junit(cases)) });

test("parseJunit reads each case's binary, name, verdict and output, and skips a retry's failure", () => {
  const xml = `${junit([
    { binary: "priory::serve", name: "diffs::a", failed: true, out: "left: 1 & right: <2>" },
    { binary: "priory::serve", name: "diffs::b" },
  ])}
<testsuites><testsuite name="priory-core"><testcase name="retried" classname="priory-core">
<flakyFailure type="test failure"><system-out>first try</system-out></flakyFailure></testcase>
<testcase name="timed_out" classname="priory-core"><failure type="test timeout"/></testcase>
<testcase name="crashed" classname="priory-core"><error type="test abort"><![CDATA[a <raw> & cdata]]></error></testcase>
<testcase name="ignored" classname="priory-core"><skipped/></testcase></testsuite></testsuites>`;
  const cases = parseJunit(xml);
  assert.deepEqual(
    cases.map(({ binary, name, failed }) => [binary, name, failed]),
    [
      ["priory::serve", "diffs::a", true],
      ["priory::serve", "diffs::b", false],
      ["priory-core", "retried", false],
      ["priory-core", "timed_out", true],
      ["priory-core", "crashed", true],
    ],
  );
  assert.match(cases[0].output, /left: 1 & right: <2>/);
  assert.equal(cases[4].output, "a <raw> & cdata");
});

test("a test that passed and failed is random, one that failed every repeat is broken", () => {
  const judged = judge(
    [1, 2, 3].map((repeat) =>
      run(1, repeat, [
        { binary: "priory::runtime", name: "claims::reopen", failed: repeat === 2, out: `try ${repeat}` },
        { binary: "priory::runtime", name: "done_gate::merge", failed: true },
        { binary: "priory::runtime", name: "steady" },
      ]),
    ),
    [1],
    3,
  );
  assert.deepEqual(judged.random.map((one) => [one.name, one.failed, one.passed]), [["claims::reopen", 1, 2]]);
  assert.match(judged.random[0].output, /try 2/);
  assert.deepEqual(judged.broken.map((one) => one.name), ["done_gate::merge"]);
  assert.deepEqual(judged.incomplete, []);
});

test("a slice that lost a repeat judges only the tests that both passed and failed", () => {
  const runs = [
    run(1, 1, [{ binary: "b", name: "always", failed: true }, { binary: "b", name: "sometimes", failed: true }]),
    run(1, 2, [{ binary: "b", name: "always", failed: true }, { binary: "b", name: "sometimes" }]),
  ];
  const judged = judge(runs, [1, 2], 3);
  assert.deepEqual(judged.random.map((one) => one.name), ["sometimes"]);
  assert.deepEqual(judged.broken, []);
  assert.deepEqual(judged.unjudged.map((one) => one.name), ["always"]);
  assert.deepEqual(judged.incomplete, [{ slice: 1, repeats: 2 }, { slice: 2, repeats: 0 }]);
  assert.match(summary(judged, [], context), /Slice 2 wrote 0 of 3 repeats/);
});

test("the same test name in two binaries stays two tests with two markers", () => {
  const judged = judge(
    [1, 2].map((repeat) =>
      run(1, repeat, [
        { binary: "priory::serve", name: "views::reads", failed: repeat === 1 },
        { binary: "priory::runtime", name: "views::reads", failed: repeat === 2 },
      ]),
    ),
    [1],
    2,
  );
  assert.deepEqual(judged.random.map((one) => one.key), ["priory::runtime views::reads", "priory::serve views::reads"]);
  assert.notEqual(marker(judged.random[0].key), marker(judged.random[1].key));
  const actions = plan(judged, [], context);
  assert.equal(actions.length, 2);
  assert.ok(actions.every((action) => action.action === "create"));
});

test("an open issue with the test's marker gets a comment, never a second issue", () => {
  const judged = judge([1, 2, 3].map((repeat) => run(1, repeat, [{ binary: "b", name: "t", failed: repeat !== 3 }])), [1], 3);
  const key = judged.random[0].key;
  const issues = [
    { number: 9, title: title(judged.random[0]), body: `${marker(key)}\nlater copy` },
    { number: 4, title: "A test fails in every repeat: b t", body: `first\n${marker(key)}` },
    { number: 2, title: title(judged.random[0]), body: "The test t in b, with no marker" },
  ];
  assert.equal(findIssue(issues, key).number, 4);
  const [action, ...rest] = plan(judged, issues, context);
  assert.deepEqual(rest, []);
  assert.equal(action.action, "comment");
  assert.equal(action.issue, 4);
  assert.equal(action.title, "A test fails at random: b t");
  assert.match(action.body, /failed in 2 of 3 repeats/);
  const same = plan(judged, [{ ...issues[1], title: action.title }], context)[0];
  assert.equal(same.title, undefined);
});

test("a new issue holds the marker, says broken apart, and names the run", () => {
  const judged = judge([1, 2].map((repeat) => run(3, repeat, [{ binary: "priory-core", name: "sweep::x", failed: true, out: "boom" }])), [3], 2);
  const [action] = plan(judged, [], { ...context, repeats: 2 });
  assert.equal(action.title, "A test fails in every repeat: priory-core sweep::x");
  assert.ok(action.body.startsWith(marker("priory-core sweep::x")));
  assert.match(action.body, /broken, not random/);
  assert.match(action.body, /actions\/runs\/7/);
  assert.match(action.body, /slice 3 of 12/);
});

test("hostile names and output stay inside their code span and fence, and reach gh only as argv", () => {
  const name = "x`$(touch pwned)`'\"; -->\n## Heading";
  const out = "```\n@everyone\n\x1b[31mred\x1b[0m\x07\n````";
  const judged = judge([1, 2].map((repeat) => run(1, repeat, [{ binary: "b", name, failed: repeat === 1, out }])), [1], 2);
  const [action] = plan(judged, [], context);
  assert.ok(!action.title.includes("\n"));
  assert.ok(action.body.includes(codeSpan(name)));
  assert.equal(codeSpan("a`b``c"), "``` a`b``c ```");
  assert.ok(fence(out).startsWith("`````text\n"));
  assert.ok(!excerpt(out).includes("\x1b") && !excerpt(out).includes("\x07"));
  assert.equal(action.body.split(marker(judged.random[0].key)).length, 2);

  // The report passes each title and body to a stub gh as arguments and files, with no shell.
  const dir = mkdtempSync(join(tmpdir(), "flakes-test-"));
  try {
    mkdirSync(join(dir, "junit", "slice-1"), { recursive: true });
    for (const repeat of [1, 2]) {
      writeFileSync(join(dir, "junit", "slice-1", `repeat-${repeat}.xml`), junit([{ binary: "b", name, failed: repeat === 1, out }]));
    }
    const log = join(dir, "argv.jsonl");
    const stub = join(dir, "gh");
    writeFileSync(
      stub,
      `#!/usr/bin/env node
const fs = require("node:fs");
const args = process.argv.slice(2);
const at = args.indexOf("--body-file");
fs.appendFileSync(${JSON.stringify(log)}, JSON.stringify({ args, body: at < 0 ? null : fs.readFileSync(args[at + 1], "utf8") }) + "\\n");
if (args[0] === "issue" && args[1] === "list") process.stdout.write("[]");
`,
      { mode: 0o755 },
    );
    execFileSync(process.execPath, [fileURLToPath(new URL("report.mjs", import.meta.url)), "--dir", join(dir, "junit"), "--repeats", "2", "--slices", "1"], {
      cwd: dir,
      env: { ...process.env, PATH: `${dir}:${process.env.PATH}`, GITHUB_REPOSITORY: "o/r", GITHUB_SERVER_URL: "https://github.com", GITHUB_RUN_ID: "7", GITHUB_SHA: "abc123", GITHUB_STEP_SUMMARY: "" },
      stdio: "pipe",
    });
    const calls = readFileSync(log, "utf8").trim().split("\n").map((line) => JSON.parse(line));
    assert.deepEqual(calls.map((call) => call.args.slice(0, 2)), [["label", "create"], ["issue", "list"], ["issue", "create"]]);
    const create = calls[2];
    assert.equal(create.args[create.args.indexOf("--title") + 1], action.title);
    assert.equal(create.body, action.body);
    assert.ok(!existsSync(join(dir, "pwned")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// `count` tests in one slice: the first `broken` fail both repeats, the rest fail one.
function night(count, broken) {
  const names = Array.from({ length: count }, (_, index) => `t${String(index).padStart(2, "0")}`);
  const cases = (repeat) => names.map((name, index) => ({ binary: "b", name, failed: index < broken || repeat === 1 }));
  return judge([run(1, 1, cases(1)), run(1, 2, cases(2))], [1], 2);
}

test("20 failing tests, broken and random together, still get one issue each", () => {
  const judged = night(CAP, 5);
  const actions = plan(judged, [], context);
  assert.equal(actions.length, 20);
  assert.ok(actions.every((action) => action.action === "create" && !action.capped));
  assert.doesNotMatch(summary(judged, actions, context), /cap/);
});

test("21 failing tests open one issue for the run, with the counts and the first 20 names", () => {
  const judged = night(CAP + 1, 5);
  const [action, ...rest] = plan(judged, [], context);
  assert.deepEqual(rest, []);
  assert.equal(action.action, "create");
  assert.equal(action.title, "21 tests failed in one Flakes run");
  assert.ok(action.body.startsWith(marker("run https://github.com/o/r/actions/runs/7")));
  assert.match(action.body, /21 tests failed .*: 5 broken, 16 random/);
  assert.equal((action.body.match(/^- /gm) ?? []).length, 20);
  assert.match(action.body, /` t19 `: random/);
  assert.doesNotMatch(action.body, /t20/);
  assert.match(summary(judged, [action], context), /21 tests failed, more than the cap of 20: no issue per test, one for this run in a new issue/);

  // A rerun of the same run's report finds that issue by its marker and comments on it.
  const issues = [{ number: 12, title: action.title, body: action.body }, { number: 3, title: "x", body: marker("b t00") }];
  const [again, ...none] = plan(judged, issues, context);
  assert.deepEqual(none, []);
  assert.equal(again.action, "comment");
  assert.equal(again.issue, 12);
  assert.match(summary(judged, [again], context), /in #12/);
});
