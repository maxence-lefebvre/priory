import { test } from "node:test";
import assert from "node:assert/strict";
import { keepStyle, kindOf, layoutOf, linesOf, namedFile, nextOf, pushed, reviewOf, sectionsOf, styleOf, summaryOf, unfolded } from "./reading.js";
import { ownPull, reviewable, reviewHeld, reviewHref, reviewKeys } from "./review.js";
import { shortcut } from "./shortcuts.js";
import { hunks } from "./reads/review.js";

test("the address names the file and the line on its side, and reads back the same", () => {
  const href = reviewHref(7, { file: "crates/a b/lib.rs", line: 18, side: "old", place: "files" });
  assert.equal(href, "/review/7?file=crates%2Fa+b%2Flib.rs&line=old18&place=files");
  assert.deepEqual(reviewOf(href.slice(href.indexOf("?"))), { file: "crates/a b/lib.rs", line: 18, side: "old", place: "files" });
  assert.deepEqual(reviewOf("?line=0&place=elsewhere"), { file: null, line: null, side: "new", place: null });
  assert.equal(reviewHref(7), "/review/7");
  // Diff stays in the address: a phone with no place opens the description.
  assert.equal(reviewHref(7, { place: "diff" }), "/review/7?place=diff");
  assert.equal(reviewOf("?place=diff").place, "diff");
});

test("each kind of file says what it is", () => {
  const file = (fields) => ({ path: "a.rs", status: "modified", added: 1, deleted: 1, old_mode: "100644", new_mode: "100644", readable: true, binary: false, ...fields });
  assert.deepEqual(kindOf(file({ binary: true, added: null, deleted: null })), { tag: "binary", says: "A binary file: there are no lines to show.", mode: null });
  assert.equal(kindOf(file({}), { too_large: true, hunks: [] }).tag, "too large");
  assert.equal(kindOf(file({ status: "renamed", old_path: "b.rs", added: 0, deleted: 0, similarity: 100 })).says, "Renamed from b.rs, with no change.");
  assert.equal(kindOf(file({ status: "renamed", old_path: "b.rs", similarity: 92 })).tag, "renamed, 92% alike");
  assert.equal(kindOf(file({ status: "renamed", old_path: "b.rs", similarity: 92 })).short, "renamed", "the tree names the kind in one word");
  assert.equal(kindOf(file({ status: "deleted", added: 0, deleted: 3 })).tag, "deleted");
  assert.equal(kindOf(file({ added: 0, deleted: 0, new_mode: "100755" })).says, "Only its mode changed, from 100644 to 100755.");
  assert.equal(kindOf(file({ status: "added", added: 0, deleted: 0 })).says, "A new empty file.");
  assert.deepEqual(kindOf(file({ path: "Cargo.lock" })), { tag: "generated", says: null, hold: true, mode: null });
  assert.equal(kindOf(file({ readable: false })).tag, "unreadable name");
  assert.deepEqual(kindOf(file({})), { tag: null, says: null, mode: null });
});

test("a change of mode is said whenever both sides exist and their modes differ", () => {
  const file = (fields) => ({ path: "run.sh", status: "modified", added: 2, deleted: 1, old_mode: "100644", new_mode: "100755", readable: true, binary: false, ...fields });
  const edited = kindOf(file({}));
  assert.equal(edited.mode, "Its mode changed from file (100644) to executable file (100755).", "an edit plus chmod +x");
  assert.equal(edited.tag, "mode");
  const renamed = kindOf(file({ status: "renamed", old_path: "old.sh", similarity: 100, added: 0, deleted: 0 }));
  assert.equal(renamed.says, "Renamed from old.sh, with no change to its lines.", "never 'with no change' over a new mode");
  assert.equal(renamed.mode, "Its mode changed from file (100644) to executable file (100755).");
  assert.equal(kindOf(file({ status: "added", old_mode: "000000" })).mode, null, "a new file has no old mode");
  assert.equal(kindOf(file({ added: 0, deleted: 0 })).mode, null, "the sentence that replaces the lines says it once");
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

test("a read of a file's lines that is not ready fails with its reason, on the first page or a later one", async () => {
  const read = hunks(7, "a.rs", "b".repeat(40), "h".repeat(40)).meta.read;
  const answers = [{ state: "ready", hunks: [], next: 2000 }, { state: "busy", reason: "other diffs are being read: read it again in a second" }];
  const api = async () => answers.shift();
  assert.deepEqual(await read(api, null, 0), { state: "ready", hunks: [], next: 2000 });
  await assert.rejects(read(api, null, 2000), /other diffs are being read/);
});

test("the page's keys follow the setting that turns single keys off, and G then a letter stays the place's", () => {
  reviewKeys.press = () => {};
  const key = (name) => ({ key: name, target: { closest: () => null }, preventDefault() {} });
  assert.equal(reviewHeld(key("v")), true);
  assert.equal(reviewHeld(key("p")), true, "P opens the screenshots");
  assert.equal(reviewHeld(key("s")), false, "S is Say, which the review has not");
  assert.equal(reviewHeld(key("v"), false), false, "single-key shortcuts are off");
  assert.equal(reviewHeld(key("Escape"), false), true, "Esc is no character key");
  const went = [];
  const place = { at: {}, rows: [], onBody: true, go: (to) => went.push(to), add() {}, find() {}, help() {}, keys() {} };
  shortcut(key("g"), place);
  const a = key("a");
  assert.equal(reviewHeld(a), false, "the A after G is the place's");
  shortcut(a, place);
  assert.deepEqual(went, ["/history?kind=asks"]);
  assert.equal(reviewHeld(a), false, "the page's own listener, asking after the chord ended, agrees");
  assert.equal(reviewHeld(key("a")), true, "the next A is the page's");
  reviewKeys.press = null;
});

test("a task with no pull request of its own branch has no review, whatever other pull request it lists", () => {
  const other = { repo: "acme/shop", number: 215 };
  const task = { id: 1, diff: { state: "ready" }, pull_request: other, pull_requests: [other], own_pull_request: null };
  assert.equal(ownPull(task), null);
  assert.equal(reviewable(task), false);
  assert.equal(reviewable({ ...task, own_pull_request: { repo: "acme/shop", number: 212 } }), true);
});

test("a picked layout holds at any width; with none picked, split draws only while the diff has room", () => {
  const kept = new Map();
  const storage = { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value) };
  assert.equal(styleOf(storage), null);
  assert.equal(layoutOf(styleOf(storage), true), "split");
  assert.equal(layoutOf(styleOf(storage), false), "unified");
  keepStyle(storage, "split");
  assert.equal(layoutOf(styleOf(storage), false), "split");
  keepStyle(storage, "unified");
  assert.equal(layoutOf(styleOf(storage), true), "unified");
  kept.set("priory.review.style", "sideways");
  assert.equal(styleOf(storage), null);
  assert.equal(styleOf({ getItem: () => { throw new Error("denied"); } }), null);
});
