import { test } from "node:test";
import assert from "node:assert/strict";
import { countWords, fitDelta, githubWords, linesWords, outgoing, rangeOf, screensOf, sendBody, shownAt } from "./reviewdrafts.js";

const HUNKS = [
  { lines: [
    { kind: "context", old: 10, new: 10, text: "pub mod queue;" },
    { kind: "delete", old: 11, new: null, text: "pub mod send;" },
    { kind: "add", old: null, new: 11, text: "pub mod retry;" },
    { kind: "add", old: null, new: 12, text: "pub mod send;" },
    { kind: "context", old: 12, new: 13, text: "pub mod worker;" },
  ] },
  { lines: [{ kind: "add", old: null, new: 40, text: "fn later() {}" }] },
];

test("a range on one side takes its lines and their text", () => {
  assert.deepEqual(rangeOf(HUNKS, { start: 11, end: 13, side: "additions" }), { side: "RIGHT", first: 11, last: 13, quote: "pub mod retry;\npub mod send;\npub mod worker;" });
});

test("a range picked upwards reads the same", () => {
  assert.deepEqual(rangeOf(HUNKS, { start: 13, end: 11, side: "additions" }), rangeOf(HUNKS, { start: 11, end: 13, side: "additions" }));
});

test("a range across both sides takes the bottom end's side, and skips the other side's lines", () => {
  assert.deepEqual(rangeOf(HUNKS, { start: 11, side: "deletions", end: 12, endSide: "additions" }), { side: "RIGHT", first: 11, last: 12, quote: "pub mod retry;\npub mod send;" });
  assert.deepEqual(rangeOf(HUNKS, { start: 10, end: 11, side: "deletions" }), { side: "LEFT", first: 10, last: 11, quote: "pub mod queue;\npub mod send;" });
});

test("a range across hunks keeps to the hunk of its bottom line, as GitHub takes a comment", () => {
  assert.deepEqual(rangeOf(HUNKS, { start: 12, end: 40, side: "additions" }), { side: "RIGHT", first: 40, last: 40, quote: "fn later() {}" });
});

test("a line the diff does not hold names no range", () => {
  assert.equal(rangeOf(HUNKS, { start: 99, end: 99, side: "additions" }), null);
  assert.equal(rangeOf(HUNKS, { start: 40, end: 40, side: "deletions" }), null);
});

test("lines read as words", () => {
  assert.equal(linesWords({ side: "RIGHT", first: 10, last: 10 }), "line 10");
  assert.equal(linesWords({ side: "LEFT", first: 21, last: 23 }), "old lines 21 to 23");
});

const draft = (more) => ({ id: 1, kind: "line", head: "aaa1111", path: "a.rs", side: "RIGHT", first: 10, last: 12, quote: "x", ...more });

test("a draft the read placed on the diff on screen sits on the lines it names, and says when a push moved it", () => {
  assert.deepEqual(shownAt(draft({ place: { state: "same", first: 10, last: 12 } }), "aaa1111", "aaa1111"), { lines: { side: "RIGHT", first: 10, last: 12 }, moved: false });
  assert.deepEqual(shownAt(draft({ head: "old0000", place: { state: "moved", first: 14, last: 16 } }), "aaa1111", "aaa1111"), { lines: { side: "RIGHT", first: 14, last: 16 }, moved: true });
});

test("a draft whose lines a push took away, or the diff hides, sits beside the lines and never on others", () => {
  assert.deepEqual(shownAt(draft({ head: "old0000", place: { state: "older", first: null, last: null } }), "aaa1111", "aaa1111"), { aside: "older" });
  assert.deepEqual(shownAt(draft({ place: { state: "outside", first: null, last: null } }), "aaa1111", "aaa1111"), { aside: "outside" });
});

test("while the screen shows an older diff than the read placed on, only drafts written on the screen's commit sit on lines", () => {
  const placed = { state: "moved", first: 30, last: 32 };
  assert.deepEqual(shownAt(draft({ place: placed }), "aaa1111", "bbb2222"), { lines: { side: "RIGHT", first: 10, last: 12 }, moved: false });
  assert.deepEqual(shownAt(draft({ head: "bbb2222", place: placed }), "aaa1111", "bbb2222"), { aside: "other" });
  assert.deepEqual(shownAt(draft({ head: "ccc3333", place: null }), "aaa1111", "aaa1111"), { aside: "other" });
});

test("a screenshot shows with the one it replaces as its before, and that one never shows alone", () => {
  const task = { results: [
    { attachments: [{ id: 3, kind: "image", caption: "order page" }, { id: 4, kind: "video" }] },
    { attachments: [{ id: 7, kind: "image", caption: "order page", before: 3 }, { id: 8, kind: "image", caption: "settings", before: 99 }] },
  ] };
  assert.deepEqual(screensOf(task).map((one) => [one.after.id, one.before?.id ?? null]), [[7, 3], [8, 99]]);
});

test("a send carries the drafts shown, the summary when written, the answer and the hold", () => {
  const drafts = [draft({ id: 4 }), { id: 5, kind: "shot" }];
  assert.deepEqual(sendBody({ call: "c", head: "h", drafts, summary: "  ", answer: null, hold: 5000 }), { call: "c", head: "h", drafts: [4, 5], hold_ms: 5000 });
  assert.deepEqual(sendBody({ call: "c", head: "h", drafts: [], summary: "Looks good ", answer: { ask: 9, revision: 1, option: "Merge" }, hold: null }), { call: "c", head: "h", drafts: [], summary: "Looks good", answer: { ask: 9, revision: 1, option: "Merge" } });
  assert.equal(countWords(outgoing(drafts)), "1 comment and 1 note");
  assert.equal(countWords(outgoing([])), "no comment");
});

test("the box and the lines over it fit the room left above a phone's keyboard", () => {
  // Both fit: the least scroll that shows the box's bottom.
  assert.equal(fitDelta({ top: 400, bottom: 560, above: 60, viewTop: 50, viewBottom: 500 }), 60);
  // Already in view: no scroll.
  assert.equal(fitDelta({ top: 200, bottom: 300, above: 60, viewTop: 50, viewBottom: 500 }), 0);
  // Lines hidden above: scroll up to them.
  assert.equal(fitDelta({ top: 80, bottom: 240, above: 60, viewTop: 50, viewBottom: 500 }), -30);
  // Too little room for both: the box's bottom wins.
  assert.equal(fitDelta({ top: 300, bottom: 460, above: 400, viewTop: 50, viewBottom: 300 }), 160);
});

test("a copy GitHub refused says why, under which login, and how often it was tried", () => {
  const words = githubWords({ state: "failed", why: "403, the token cannot write", login: "sam", tries: 3 }, 3);
  assert.equal(words.text, "GitHub refused the review as sam: 403, the token cannot write. Tried 3 times.");
});
