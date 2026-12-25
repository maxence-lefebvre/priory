import { test } from "node:test";
import assert from "node:assert/strict";
import { checkState, checkSum, checkWord, prStack, stateWords } from "./stack.js";

const pull = (number, branch, base, state) => ({ pull_request: `github:acme/app#${number}`, number, branch, base, state });
const latest = { number: 59, checks: [{ name: "test", conclusion: "success" }, { name: "clippy", conclusion: "success" }] };

test("a stack of three reads 3 PRs and lists bottom first, with the lowest open one next to merge and the latest one's checks", () => {
  const stack = [pull(57, "a", "main", "merged"), pull(58, "b", "a", "open"), pull(59, "c", "b", "open")];

  assert.deepEqual(prStack(stack, latest), {
    label: "3 PRs",
    entries: [
      { number: 57, url: "https://github.com/acme/app/pull/57", branch: "a", base: "main", state: "merged", next: false, checks: null },
      { number: 58, url: "https://github.com/acme/app/pull/58", branch: "b", base: "a", state: "open", next: true, checks: null },
      { number: 59, url: "https://github.com/acme/app/pull/59", branch: "c", base: "b", state: "open", next: false, checks: "2 checks pass" },
    ],
  });
});

test("one pull request or none keeps the single PR look: no label and no stack list", () => {
  assert.deepEqual(prStack([pull(59, "c", "main", "open")], latest), { label: null, entries: [] });
  assert.deepEqual(prStack([], null), { label: null, entries: [] });
  assert.deepEqual(prStack(undefined), { label: null, entries: [] });
});

test("a skipped or neutral check does not count as failing", () => {
  const stack = [pull(58, "b", "main", "open"), pull(59, "c", "b", "open")];
  const checks = [{ name: "test", conclusion: "success" }, { name: "docs", conclusion: "skipped" }, { name: "lint", conclusion: "neutral" }];
  assert.equal(prStack(stack, { number: 59, checks }).entries[1].checks, "3 checks pass");
  assert.equal(prStack(stack, { number: 59, checks: [...checks, { name: "e2e", conclusion: "timed_out" }] }).entries[1].checks, "1 of 4 checks failing");
  assert.equal(prStack(stack, { number: 59, checks: [...checks, { name: "e2e", conclusion: null }] }).entries[1].checks, "1 of 4 checks running");
  assert.equal(prStack(stack, { number: 59, checks: [{ name: "e2e", conclusion: null }, { name: "lint", conclusion: "failure" }] }).entries[1].checks, "1 of 2 checks failing");
});

test("a check draws as passed, running, skipped or failed, never failed while unfinished", () => {
  assert.equal(checkState("success"), "passed");
  assert.equal(checkState(null), "running");
  assert.equal(checkState(""), "running");
  assert.equal(checkState("skipped"), "skipped");
  assert.equal(checkState("neutral"), "skipped");
  assert.equal(checkState("failure"), "failed");
  assert.equal(checkState("timed_out"), "failed");
});

test("review and check states read in plain words", () => {
  assert.equal(stateWords("changes_requested"), "changes requested");
  assert.equal(stateWords("success"), "passed");
  assert.equal(stateWords("timed_out"), "timed out");
  assert.equal(stateWords("approved"), "approved");
  assert.equal(stateWords(null), "");
});

test("one passing check reads in the singular", () => {
  const stack = [pull(57, "a", "main", "open"), pull(58, "b", "a", "open")];

  assert.equal(prStack(stack, { number: 58, checks: [{ name: "test", conclusion: "success" }] }).entries[1].checks, "1 check passes");
});

const run = (name, conclusion) => ({ name, conclusion });

test("checkSum heads with the failing count, keeps the failing and running checks open and folds the rest", () => {
  const checks = [run("e2e", "skipped"), run("lint", "success"), run("test", "success"), run("typecheck", "timed_out"), run("build", null)];

  assert.deepEqual(checkSum(checks), {
    state: "failed",
    head: "1 check failing",
    rest: "1 running, 2 passed, 1 skipped",
    open: [run("typecheck", "timed_out"), run("build", null)],
    folded: [run("lint", "success"), run("test", "success"), run("e2e", "skipped")],
    show: "2 passed and 1 skipped",
    note: null,
  });
});

test("checkSum reads every check passed when none failed or runs, with nothing open", () => {
  const sum = checkSum([run("lint", "success"), run("test", "success")]);

  assert.deepEqual([sum.state, sum.head, sum.rest, sum.open, sum.show], ["passed", "2 checks passed", "", [], "2 passed"]);
});

test("checkSum reads skipped when every check was skipped or neutral", () => {
  const sum = checkSum([run("e2e", "skipped"), run("docs", "neutral")]);

  assert.deepEqual([sum.state, sum.head, sum.rest, sum.open.length, sum.show], ["skipped", "2 checks skipped", "", 0, "2 skipped"]);
});

test("checkSum heads with the running count when none failed", () => {
  const sum = checkSum([run("test", null), run("lint", "success")]);

  assert.deepEqual([sum.state, sum.head, sum.rest, sum.open, sum.show], ["running", "1 check running", "1 passed", [run("test", null)], "1 passed"]);
});

test("checkSum reads one check in the singular and no checks as nothing to draw", () => {
  assert.equal(checkSum([run("test", "failure")]).head, "1 check failing");
  assert.deepEqual(checkSum([run("test", "failure")]).folded, []);
  assert.equal(checkSum([]), null);
  assert.equal(checkSum(undefined), null);
});

test("checkState reads a cancelled check as one to rerun, apart from failing ones", () => {
  assert.equal(checkState("cancelled"), "rerun");
  assert.equal(checkState("failure"), "failed");
});

test("checkSum heads with the cancelled count and notes a rerun when no check failed", () => {
  const cancelled = (name) => ({ ...run(name, "cancelled"), explained: true });
  const checks = [run("lint", "success"), cancelled("test (4)"), cancelled("check")];
  const sum = checkSum(checks);

  assert.deepEqual([sum.state, sum.head, sum.rest, sum.open], ["rerun", "2 checks cancelled", "1 passed", [cancelled("test (4)"), cancelled("check")]]);
  assert.equal(sum.note, "Cancelled, and no run replaced them: rerun them on this head. No code failed.");
  assert.equal(checkSum([cancelled("check")]).note, "Cancelled, and no run replaced it: rerun it on this head. No code failed.");
});

test("checkSum notes cancelled checks only once every check ended", () => {
  const checks = [{ ...run("test (4)", "cancelled"), explained: true }, run("lint", "success")];

  assert.equal(checkSum(checks, false).note, null);
  assert.equal(checkSum(checks, null).note, null);
  assert.match(checkSum(checks, true).note, /^Cancelled, and no run replaced it/);
});

test("checkSum never says no code failed of a cancel GitHub gave no reason for", () => {
  const note = checkSum([run("test (4)", "cancelled"), { ...run("check", "cancelled"), explained: true }]).note;

  assert.equal(note, "Cancelled, and GitHub did not say why: read their logs first, as a job that runs out of time is cancelled too.");
});

test("a check that ran out of time draws as failing and reads timed out", () => {
  const sum = checkSum([run("test (4)", "timed_out"), run("lint", "success")]);

  assert.deepEqual([sum.state, sum.head, sum.note], ["failed", "1 check failing", null]);
  assert.equal(checkWord(run("test (4)", "timed_out")), "timed out");
  assert.equal(checkWord(run("test (4)", "cancelled")), "cancelled");
});

test("checkSum keeps a real failure first beside cancelled checks, with no rerun note", () => {
  const sum = checkSum([run("test (2)", "failure"), run("test (5)", "cancelled"), run("lint", "success")]);

  assert.deepEqual([sum.state, sum.head, sum.rest, sum.note], ["failed", "1 check failing", "1 cancelled, 1 passed", null]);
});

test("prStack reads cancelled checks when none failed", () => {
  const stack = [pull(58, "a", "main", "open"), pull(59, "b", "a", "open")];
  const checks = [run("lint", "success"), run("test", "cancelled")];

  assert.equal(prStack(stack, { number: 59, checks }).entries[1].checks, "1 of 2 checks cancelled");
});
