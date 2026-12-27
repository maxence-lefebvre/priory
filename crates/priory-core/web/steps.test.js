import { test } from "node:test";
import assert from "node:assert/strict";
import { leftOut, moved, rangeOf, windowOf } from "./steps.js";

const context = (old, at) => ({ kind: "context", old, new: at, text: `line ${at}` });
const add = (at) => ({ kind: "add", old: null, new: at, text: `added ${at}` });
const remove = (old) => ({ kind: "delete", old, new: null, text: `removed ${old}` });

test("a step's lines read as N or N-M, and nothing else", () => {
  assert.deepEqual(rangeOf("86-92"), { start: 86, end: 92 });
  assert.deepEqual(rangeOf("7"), { start: 7, end: 7 });
  for (const bad of [undefined, "", "0", "9-3", "1-", "a-b", "1e3"]) assert.equal(rangeOf(bad), null);
});

// A hunk of 20 lines: context 1 to 4, removed old 5, added 5 to 7, context 8 to 20.
const HUNK = { old_start: 1, old_lines: 18, new_start: 1, new_lines: 20, header: "fn send()", lines: [
  ...[1, 2, 3, 4].map((at) => context(at, at)),
  remove(5),
  add(5), add(6), add(7),
  ...Array.from({ length: 13 }, (_, i) => context(i + 6, i + 8)),
] };

test("a window keeps the step's lines and 3 around them, and counts the diff's lines it leaves out", () => {
  const window = windowOf([HUNK], { start: 12, end: 14 });
  assert.deepEqual(window.hunks[0].lines.map((line) => line.new), [9, 10, 11, 12, 13, 14, 15, 16, 17]);
  assert.deepEqual([window.above, window.below], [9, 3]);
  // The window's hunk names its own first lines, so the library numbers them as the file does.
  assert.deepEqual([window.hunks[0].old_start, window.hunks[0].new_start, window.hunks[0].old_lines, window.hunks[0].new_lines], [7, 9, 9, 9]);
});

test("a removed line sits where the new side's next line is, so a step on added lines shows it", () => {
  const window = windowOf([HUNK], { start: 5, end: 7 }, { around: 0 });
  assert.deepEqual(window.hunks[0].lines.map((line) => line.kind), ["delete", "add", "add", "add"]);
  assert.equal(window.above + window.below + 4, HUNK.lines.length);
});

test("a deleted file's step reads the old side, and a range outside every hunk shows nothing", () => {
  const gone = { old_start: 1, old_lines: 3, new_start: 0, new_lines: 0, header: "", lines: [remove(1), remove(2), remove(3)] };
  assert.deepEqual(windowOf([gone], { start: 2, end: 2 }, { side: "old", around: 0 }).hunks[0].lines.map((line) => line.old), [2]);
  assert.equal(windowOf([HUNK], { start: 400, end: 410 }), null);
});

// A push between the guide's commit and the screen's: 3 lines added before old line 10, and old
// line 30 replaced by two lines.
const PUSH = [
  { old_start: 10, old_lines: 0, new_start: 10, new_lines: 3, header: "", lines: [add(10), add(11), add(12)] },
  { old_start: 29, old_lines: 3, new_start: 32, new_lines: 4, header: "", lines: [context(29, 32), remove(30), add(33), add(34), context(31, 35)] },
];

test("a step's lines move with the lines a push added above them", () => {
  assert.deepEqual(moved(PUSH, { start: 15, end: 20 }), { start: 18, end: 23, changed: false, fresh: [] });
  assert.deepEqual(moved(PUSH, { start: 2, end: 5 }), { start: 2, end: 5, changed: false, fresh: [] });
});

test("a step whose lines a push changed says so and names the new lines in it", () => {
  assert.deepEqual(moved(PUSH, { start: 29, end: 31 }), { start: 32, end: 35, changed: true, fresh: [33, 34] });
  assert.deepEqual(moved(PUSH, { start: 8, end: 11 }), { start: 8, end: 14, changed: true, fresh: [10, 11, 12] });
});

test("a step whose every line a push removed, or that lies past the lines read, has no place", () => {
  assert.equal(moved(PUSH, { start: 30, end: 30 }), null);
  assert.equal(moved(PUSH, { start: 40, end: 42 }, { cut: true }), null);
  assert.deepEqual(moved(PUSH, { start: 40, end: 42 }), { start: 44, end: 46, changed: false, fresh: [] });
});

test("the changed lines no step's range holds are counted, from the first of them", () => {
  const hunks = [{ old_start: 1, old_lines: 2, new_start: 1, new_lines: 6, lines: [context(1, 1), add(2), add(3), remove(2), add(4), add(5), context(3, 6)] }];
  // Lines 2 to 3 are in the step; the removed line sits at new line 4, with the added 4 and 5.
  assert.deepEqual(leftOut(hunks, [{ start: 2, end: 3 }]), { count: 3, first: 4, read: 5 });
  assert.deepEqual(leftOut(hunks, [{ start: 2, end: 3 }, { start: 4, end: 9 }]), { count: 0, first: null, read: 5 });
  // A step on the whole file leaves nothing out.
  assert.deepEqual(leftOut(hunks, [null]), { count: 0, first: null, read: 0 });
});
