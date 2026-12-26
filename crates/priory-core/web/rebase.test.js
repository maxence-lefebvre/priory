import { test } from "node:test";
import assert from "node:assert/strict";
import { appendLine, namedPull, openPulls, rebaseLine } from "./rebase.js";

const PULL = { repo: "acme/shop", number: 212, base: "main", state: "open" };

test("the line names the pull request and its base, and leaves the method to the repository", () => {
  assert.equal(rebaseLine(PULL, "acme/shop"), "Update #212 to the latest main and resolve the conflicts. Rebase, or merge main if this repository forbids force-pushes. Then run the checks again.");
  assert.equal(rebaseLine({ ...PULL, repo: "other/lib", base: undefined }, "acme/shop"), "Update other/lib#212 to the latest base branch and resolve the conflicts. Rebase, or merge the base branch if this repository forbids force-pushes. Then run the checks again.");
});

test("the line goes after a draft on a line of its own, and a second tap adds nothing", () => {
  const line = rebaseLine(PULL, "acme/shop");
  assert.equal(appendLine("", line), line);
  assert.equal(appendLine("  ", line), line);
  assert.equal(appendLine("Keep the API.\n", line), `Keep the API.\n${line}`);
  assert.equal(appendLine(`Keep the API.\n${line}`, line), `Keep the API.\n${line}`);
});

test("only open pull requests get a line, from the stack, else the pinned one", () => {
  const merged = { ...PULL, number: 211, state: "merged" };
  assert.deepEqual(openPulls({ pull_requests: [merged, PULL], pull_request: merged }), [PULL]);
  assert.deepEqual(openPulls({ pull_request: PULL }), [PULL]);
  assert.deepEqual(openPulls({ pull_request: null }), []);
});

test("a say names the open pull request a done task reopens on, and #21 is not #212", () => {
  const pulls = [{ ...PULL, number: 21 }, PULL];
  assert.equal(namedPull("Update #212 to main.", pulls, "acme/shop"), "github:acme/shop#212");
  assert.equal(namedPull("Thanks", pulls, "acme/shop"), undefined);
});
