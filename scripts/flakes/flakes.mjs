// Judges the Flakes workflow's repeats from nextest's JUnit files, and plans one issue per test.
// Every function here is pure: report.mjs reads the files and calls gh.
import { createHash } from "node:crypto";

export const LABEL = "flaky-test";
const OUTPUT_LINES = 60;
const OUTPUT_CHARS = 20000;
const TITLE_CHARS = 200;

const ENTITIES = { lt: "<", gt: ">", amp: "&", quot: '"', apos: "'" };

const entities = (part) =>
  part.replace(/&(#x[0-9a-f]+|#[0-9]+|lt|gt|amp|quot|apos);/gi, (_, name) => {
    if (name[0] !== "#") return ENTITIES[name.toLowerCase()];
    const code = name[1].toLowerCase() === "x" ? parseInt(name.slice(2), 16) : parseInt(name.slice(1), 10);
    return code <= 0x10ffff ? String.fromCodePoint(code) : "";
  });

// XML text to plain text: entities outside CDATA sections, CDATA as it stands.
const unescape = (text) =>
  text
    .split(/(<!\[CDATA\[[\s\S]*?\]\]>)/)
    .map((part) => (part.startsWith("<![CDATA[") ? part.slice(9, -3) : entities(part)))
    .join("");

function attributes(head) {
  const found = {};
  for (const [, key, value] of head.matchAll(/([\w:.-]+)\s*=\s*"([^"]*)"/g)) found[key] = unescape(value);
  return found;
}

function text(body, tag) {
  const found = body.match(new RegExp(`<${tag}\\b[^>]*?(?:/>|>([\\s\\S]*?)</${tag}>)`));
  return found ? unescape(found[1] ?? "") : null;
}

// Each test case of one nextest JUnit file: its binary, its name, whether it failed and its output.
// A failure a retry passed is in a <flakyFailure> or <rerunFailure>, which do not count.
export function parseJunit(xml) {
  const cases = [];
  for (const [, head, body = ""] of xml.matchAll(/<testcase\b([^>]*?)(?:\/>|>([\s\S]*?)<\/testcase>)/g)) {
    const { name, classname } = attributes(head);
    if (!name || !classname) continue;
    const own = body.replace(/<(flaky|rerun)(Failure|Error)\b[\s\S]*?(?:<\/\1\2>|\/>)/g, "");
    const failure = text(own, "failure") ?? text(own, "error");
    const skipped = /<skipped\b/.test(own);
    if (skipped && failure === null) continue;
    const output = [failure, text(own, "system-out"), text(own, "system-err")].filter((part) => part);
    cases.push({ binary: classname, name, failed: failure !== null, output: output.join("\n") });
  }
  return cases;
}

export const testKey = (test) => `${test.binary} ${test.name}`;

export const marker = (key) => `<!-- ${LABEL}:${createHash("sha256").update(key).digest("hex").slice(0, 16)} -->`;

// Judges each test across its slice's repeats. `runs` holds one entry per JUnit file:
// { slice, repeat, cases }. A test with a pass and a failure fails at random. A test that failed in
// every one of `repeats` repeats is broken. A test of a slice that lost a repeat is judged only
// when it both passed and failed, since its missing repeats could hold either.
export function judge(runs, slices, repeats) {
  const bySlice = new Map(slices.map((slice) => [slice, new Set()]));
  const tests = new Map();
  for (const run of runs) {
    bySlice.get(run.slice)?.add(run.repeat);
    for (const one of run.cases) {
      const key = testKey(one);
      const test = tests.get(key) ?? { key, binary: one.binary, name: one.name, slice: run.slice, passed: 0, failed: 0, output: "" };
      if (one.failed) {
        test.failed += 1;
        if (!test.output) test.output = one.output;
      } else {
        test.passed += 1;
      }
      tests.set(key, test);
    }
  }
  const incomplete = [...bySlice].filter(([, seen]) => seen.size < repeats).map(([slice, seen]) => ({ slice, repeats: seen.size }));
  const lacking = new Set(incomplete.map((entry) => entry.slice));
  const random = [];
  const broken = [];
  const unjudged = [];
  for (const test of [...tests.values()].sort((a, b) => a.key.localeCompare(b.key))) {
    if (!test.failed) continue;
    if (test.passed) random.push({ ...test, kind: "random" });
    else if (!lacking.has(test.slice) && test.failed >= repeats) broken.push({ ...test, kind: "broken" });
    else unjudged.push(test);
  }
  return { random, broken, unjudged, incomplete };
}

// A Markdown code span that holds `value` whole, whatever backticks it carries.
export function codeSpan(value) {
  const flat = String(value).replace(/[\r\n]+/g, " ");
  const longest = Math.max(0, ...[...flat.matchAll(/`+/g)].map((run) => run[0].length));
  const ticks = "`".repeat(longest + 1);
  return `${ticks} ${flat} ${ticks}`;
}

// A fenced block that no line of `value` can close.
export function fence(value) {
  const longest = Math.max(0, ...[...value.matchAll(/`+/g)].map((run) => run[0].length));
  const ticks = "`".repeat(Math.max(3, longest + 1));
  return `${ticks}text\n${value}\n${ticks}`;
}

// The failure's last lines, without colour codes or control characters other than tabs.
export function excerpt(output) {
  const clean = output.replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, "").replace(/[\x00-\x08\x0b-\x1f\x7f]/g, "");
  const lines = clean.split("\n");
  let tail = lines.slice(-OUTPUT_LINES).join("\n");
  if (tail.length > OUTPUT_CHARS) tail = tail.slice(-OUTPUT_CHARS);
  return lines.length > OUTPUT_LINES || clean.length > tail.length ? `[cut to its end]\n${tail}` : tail;
}

const plain = (value) => String(value).replace(/[\x00-\x1f\x7f]+/g, " ");

export function title(test) {
  const what = test.kind === "broken" ? "fails in every repeat" : "fails at random";
  const full = `A test ${what}: ${plain(test.binary)} ${plain(test.name)}`;
  return full.length > TITLE_CHARS ? `${full.slice(0, TITLE_CHARS - 3)}...` : full;
}

function verdict(test, repeats) {
  return test.kind === "broken"
    ? `It failed in all ${test.failed} of ${repeats} repeats, so it is broken, not random: fix it before it reaches a pull request.`
    : `It failed in ${test.failed} of ${test.failed + test.passed} repeats.`;
}

function tonight(test, context) {
  return [
    `${verdict(test, context.repeats)} Run ${context.url} on commit \`${context.sha}\`, slice ${test.slice} of 12.`,
    "",
    "The first failure's output:",
    "",
    fence(excerpt(test.output)),
  ].join("\n");
}

function body(test, context) {
  return [
    marker(test.key),
    `The Flakes workflow ran ${codeSpan(test.name)} in ${codeSpan(test.binary)} on \`main\`.`,
    "",
    tonight(test, context),
    "",
    "Replay it:",
    "",
    fence(`cargo nextest run --workspace --profile ci -E ${shellQuote(`binary_id(${test.binary}) & test(=${test.name})`)}`),
    "",
    "Each later night that it fails adds a comment here. Close this issue once it is fixed.",
  ].join("\n");
}

const shellQuote = (value) => `'${String(value).replace(/'/g, "'\\''")}'`;

// The open issue whose body holds the test's marker, the oldest if several do.
export function findIssue(issues, key) {
  const mark = marker(key);
  return issues.filter((issue) => (issue.body ?? "").includes(mark)).sort((a, b) => a.number - b.number)[0] ?? null;
}

// Past this many failing tests in one night, main is broken: one issue for the run, none per test.
export const CAP = 20;

const runKey = (context) => `run ${context.url}`;

function overCap(failing, issues, context) {
  const key = runKey(context);
  const broken = failing.filter((test) => test.kind === "broken").length;
  const names = failing.slice(0, CAP).map((test) => `- ${codeSpan(test.binary)} ${codeSpan(test.name)}: ${test.kind}, failed ${test.failed} of ${test.failed + test.passed}`);
  const counts = [
    `${failing.length} tests failed in run ${context.url} on commit \`${context.sha}\`, more than the cap of ${CAP}: ${broken} broken, ${failing.length - broken} random.`,
    "So this run opened no issue per test. Fix main first; the next night under the cap files each test.",
    "",
    `The first ${CAP}:`,
    "",
    ...names,
  ].join("\n");
  const found = findIssue(issues, key);
  if (found) return [{ action: "comment", key, issue: found.number, body: counts, capped: failing.length }];
  return [{ action: "create", key, title: `${failing.length} tests failed in one Flakes run`, body: `${marker(key)}\n${counts}`, capped: failing.length }];
}

// What to write for each failing test: a comment on its open issue, else a new issue. Over the
// cap, one issue for the run instead. `context` holds { repeats, url, sha }.
export function plan(judged, issues, context) {
  const failing = [...judged.broken, ...judged.random];
  if (failing.length > CAP) return overCap(failing, issues, context);
  const actions = [];
  for (const test of [...judged.broken, ...judged.random]) {
    const found = findIssue(issues, test.key);
    if (!found) {
      actions.push({ action: "create", key: test.key, title: title(test), body: body(test, context) });
      continue;
    }
    const next = { action: "comment", key: test.key, issue: found.number, body: tonight(test, context) };
    if (found.title !== title(test)) next.title = title(test);
    actions.push(next);
  }
  return actions;
}

// The run summary, in Markdown.
export function summary(judged, actions, context) {
  const lines = [`## Flakes: ${context.repeats} repeats of each slice`, ""];
  const capped = actions.find((action) => action.capped);
  if (capped) {
    const where = capped.action === "create" ? "a new issue" : `#${capped.issue}`;
    lines.push(`${capped.capped} tests failed, more than the cap of ${CAP}: no issue per test, one for this run in ${where}.`, "");
  }
  const row = (test) => {
    const done = actions.find((action) => action.key === test.key);
    const where = !done ? "" : done.action === "create" ? " (new issue)" : ` (#${done.issue})`;
    return `- ${codeSpan(test.binary)} ${codeSpan(test.name)}: failed ${test.failed} of ${test.failed + test.passed}${where}`;
  };
  if (judged.broken.length) lines.push("Broken, failed in every repeat:", "", ...judged.broken.map(row), "");
  if (judged.random.length) lines.push("Fails at random:", "", ...judged.random.map(row), "");
  if (judged.unjudged.length) lines.push("Failed only in a slice that lost a repeat, not judged:", "", ...judged.unjudged.map(row), "");
  for (const { slice, repeats } of judged.incomplete) lines.push(`- Slice ${slice} wrote ${repeats} of ${context.repeats} repeats.`);
  if (lines.length === 2) lines.push("No test failed.");
  return lines.join("\n");
}
