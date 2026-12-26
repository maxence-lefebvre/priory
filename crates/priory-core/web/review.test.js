import { test } from "node:test";
import assert from "node:assert/strict";
import { kindOf, linesOf, namedFile, nextOf, pushed, reviewOf, sectionsOf, summaryOf, unfolded } from "./reading.js";
import { reviewHref } from "./review.js";

test("the address names the file and the line on its side, and reads back the same", () => {
  const href = reviewHref(7, { file: "crates/a b/lib.rs", line: 18, side: "old", place: "files" });
  assert.equal(href, "/review/7?file=crates%2Fa+b%2Flib.rs&line=old18&place=files");
  assert.deepEqual(reviewOf(href.slice(href.indexOf("?"))), { file: "crates/a b/lib.rs", line: 18, side: "old", place: "files" });
  assert.deepEqual(reviewOf("?line=0&place=elsewhere"), { file: null, line: null, side: "new", place: null });
  assert.equal(reviewHref(7), "/review/7");
});

test("each kind of file says what it is", () => {
  const file = (fields) => ({ path: "a.rs", status: "modified", added: 1, deleted: 1, old_mode: "100644", new_mode: "100644", readable: true, binary: false, ...fields });
  assert.deepEqual(kindOf(file({ binary: true, added: null, deleted: null })), { tag: "binary", says: "A binary file: there are no lines to show." });
  assert.equal(kindOf(file({}), { too_large: true, hunks: [] }).tag, "too large");
  assert.equal(kindOf(file({ status: "renamed", old_path: "b.rs", added: 0, deleted: 0, similarity: 100 })).says, "Renamed from b.rs, with no change.");
  assert.equal(kindOf(file({ status: "renamed", old_path: "b.rs", similarity: 92 })).tag, "renamed, 92% alike");
  assert.equal(kindOf(file({ status: "renamed", old_path: "b.rs", similarity: 92 })).short, "renamed", "the tree names the kind in one word");
  assert.equal(kindOf(file({ status: "deleted", added: 0, deleted: 3 })).tag, "deleted");
  assert.equal(kindOf(file({ added: 0, deleted: 0, new_mode: "100755" })).says, "Only its mode changed, from 100644 to 100755.");
  assert.equal(kindOf(file({ status: "added", added: 0, deleted: 0 })).says, "A new empty file.");
  assert.deepEqual(kindOf(file({ path: "Cargo.lock" })), { tag: "generated", says: null, hold: true });
  assert.equal(kindOf(file({ readable: false })).tag, "unreadable name");
  assert.deepEqual(kindOf(file({})), { tag: null, says: null });
});

test("next and previous follow the tree's order and stop at its ends", () => {
  const order = ["a", "b", "c"];
  assert.equal(nextOf(order, "a"), "b");
  assert.equal(nextOf(order, "a", -1), null);
  assert.equal(nextOf(order, "c"), null);
  assert.equal(nextOf(order, null), "a");
});

test("the description's sections are its top headings outside code, and GitHub's folds draw open", () => {
  const body = "Intro\n\n## Summary\nText\n```md\n## Not a section\n```\n### Detail\n## Flow\n<details>\n<summary>More details</summary>\n\n## Decisions\n- one\n</details>\n";
  assert.deepEqual(sectionsOf(body).map((section) => section.title), ["Summary", "Flow", "Decisions"]);
  assert.deepEqual(unfolded(body).map((part) => [part.fold, part.text.trim().split("\n")[0]]), [
    [null, "Intro"],
    ["More details", "## Decisions"],
  ]);
  // GitHub's own template writes the fold and its summary on one line.
  assert.deepEqual(unfolded("Intro\n<details><summary>The log</summary>\n\nok\n</details>").map((part) => part.fold), [null, "The log"]);
  assert.deepEqual(sectionsOf("no heading"), []);
  // The summary is the author's text before the first heading, else the first section.
  assert.equal(summaryOf(body), "Intro");
  assert.equal(summaryOf(body.replace("Intro\n", "")), "\n## Summary\nText\n```md\n## Not a section\n```\n### Detail");
  assert.equal(summaryOf("one section"), "one section");
});

test("a file the description names opens by its path or the one path that ends with it", () => {
  const order = ["crates/mailer/src/retry.rs", "crates/mailer/tests/retry.rs", "web/queue.rs"];
  assert.equal(namedFile(order, "queue.rs"), "web/queue.rs");
  assert.equal(namedFile(order, "./crates/mailer/src/retry.rs"), "crates/mailer/src/retry.rs");
  assert.equal(namedFile(order, "retry.rs"), null, "two files end with it");
  assert.equal(namedFile(order, "cargo test"), null);
});

test("a push in the middle shows only once the task's head moved from the one on screen", () => {
  const shown = { base: "b1", head: "h1" };
  assert.equal(pushed({ diff: { state: "ready", base: "b1", head: "h1" } }, shown), null);
  assert.deepEqual(pushed({ diff: { state: "ready", base: "b1", head: "h2" } }, shown), { base: "b1", head: "h2" });
  assert.equal(pushed({ diff: { state: "busy" } }, shown), null, "a busy read is no push");
  assert.equal(pushed({ diff: { state: "ready", base: "b1", head: "h2" } }, null), null);
});

test("the keyboard walks a file's lines in the unified order, a removed line on its old side", () => {
  const hunks = [{ lines: [{ kind: "context", old: 4, new: 4, text: "a" }, { kind: "delete", old: 5, new: null, text: "b" }, { kind: "add", old: null, new: 5, text: "c" }] }];
  assert.deepEqual(linesOf(hunks).map(({ line, side }) => `${side}${line}`), ["new4", "old5", "new5"]);
});
