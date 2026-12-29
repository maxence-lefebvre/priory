import { test } from "node:test";
import assert from "node:assert/strict";
import { aheadOf, authorOf, costWords, namesOf, outsideOf, scoreOf, startsOnOpen, stateOf, stationsOf, stepsOf, unshownOf } from "./guide.js";

const NONE = { state: "none", head: "a".repeat(40), reason: "no guide was asked for at this head" };
const opening = (more) => ({ read: NONE, lines: 612, auto: true, merged: false, ...more });

test("the guide starts as the review opens only when no guide was asked for at this head", () => {
  assert.equal(startsOnOpen(opening()), true);
  // A reload after Stop, or after a failure, reads the stopped guide: a start would run it again.
  for (const state of ["queued", "running", "ready", "failed", "stopped"]) assert.equal(startsOnOpen(opening({ read: { ...NONE, state, id: 3 } })), false, state);
  // A second tab reads the first tab's guide, queued, and starts nothing.
  assert.equal(startsOnOpen(opening({ read: { state: "queued", id: 3, head: NONE.head, stale: false } })), false);
  // After a push, the read is the older head's guide, marked stale: a tap writes a new one.
  assert.equal(startsOnOpen(opening({ read: { state: "ready", id: 3, head: "b".repeat(40), stale: true } })), false);
});

test("a small change, the device's setting off, a merged pull request or no pull request wait for a tap", () => {
  assert.equal(startsOnOpen(opening({ lines: 49 })), false);
  assert.equal(startsOnOpen(opening({ lines: 50 })), true);
  assert.equal(startsOnOpen(opening({ auto: false })), false);
  assert.equal(startsOnOpen(opening({ merged: true })), false);
  assert.equal(startsOnOpen(opening({ read: { state: "none", reason: "the task has no pull request" } })), false);
  assert.equal(startsOnOpen(opening({ read: undefined })), false);
});

test("the panel says what the read holds, and an older head's failure waits for a new guide", () => {
  assert.equal(stateOf(undefined), "loading");
  assert.equal(stateOf(NONE), "idle");
  assert.equal(stateOf({ state: "none", reason: "the task has no pull request" }), "none");
  assert.equal(stateOf({ state: "queued", reason: "waits behind guide 3" }), "waiting");
  assert.equal(stateOf({ state: "running" }), "writing");
  assert.equal(stateOf({ state: "ready", stale: true }), "ready");
  assert.equal(stateOf({ state: "failed", stale: false }), "failed");
  assert.equal(stateOf({ state: "stopped", stale: true }), "idle");
});

const file = (path) => ({ path, added: 3, deleted: 1 });

test("a step names its file as the guide does: hidden characters written out, and twins numbered", () => {
  const files = [file("web/admin\u202Etxt.ts"), file("a\u200Bb.rs"), file("a\\u{200b}b.rs"), file("lib.rs")];
  const named = namesOf(files);
  const steps = stepsOf({ steps: [
    { title: "The admin flag", file: "web/admin\\u{202e}txt.ts", lines: "1" },
    { title: "Two names", file: "a\\u{200b}b.rs (2)", lines: "2-3", more: [{ file: "lib.rs", lines: "4" }] },
    { title: "Gone", file: "nowhere.rs", lines: "x" },
  ] }, named);
  assert.equal(steps[0].file, files[0]);
  // Sorted by path, the text \u{200b} comes before the zero-width space, so the space's file is the second.
  assert.equal(steps[1].file, files[1]);
  assert.equal(steps[1].more[0].file, files[3]);
  assert.deepEqual([steps[2].file, steps[2].range], [null, null]);
});

test("a file no step names is outside the guide even when the server's list leaves it out", () => {
  const files = [file("a.rs"), file("b.rs"), file("c.rs"), file("d.rs")];
  const named = namesOf(files);
  const steps = stepsOf({ steps: [{ title: "A", file: "a.rs", lines: "1" }, { title: "B", file: "b.rs", lines: "1" }] }, named);
  // The server says the run did not read b.rs, though a step names it, and lists a name the page lacks.
  const outside = outsideOf({ outside: ["b.rs", "c.rs", "e\\u{7}.rs"] }, files, named, steps);
  assert.deepEqual(outside.files.map((one) => one.path), ["b.rs", "c.rs", "d.rs"]);
  assert.deepEqual(outside.names, ["e\\u{7}.rs"]);
  assert.deepEqual(stationsOf(steps, outside.files.length, 0), ["1", "2", "outside"]);
});

test("the score counts each question's first try on this device, else the server's answer", () => {
  const quiz = { pass: 2, questions: [{ id: "1" }, { id: "2" }, { id: "3" }] };
  const answers = { 1: { option: 1, right: true }, 2: { option: 0, right: true }, 3: { option: 2, right: false } };
  assert.deepEqual(scoreOf(quiz, answers, { 1: false }), { right: 1, total: 3, pass: 2, passed: false });
  assert.deepEqual(scoreOf(quiz, answers, {}), { right: 2, total: 3, pass: 2, passed: true });
});

test("the page always says who wrote the guide", () => {
  assert.equal(authorOf({ source: "description" }), "From the pull request's description");
  assert.equal(authorOf({ source: "run", model: "haiku" }), "Written by a run of haiku");
  assert.equal(authorOf({ source: "run", model: null }), "Written by a model's run");
});

const step = (file, range) => ({ name: file.path, file, range, more: [] });
const page = (path, count) => ({ path, hunks: [{ old_start: 0, new_start: 1, lines: Array.from({ length: count }, (_, at) => ({ kind: "add", old: null, new: at + 1 })) }] });

test("a cut file a step shows counts its lines past the first page once, and not at all when it is already outside", () => {
  const big = { path: "big.rs", status: "modified", added: 2138, deleted: 0 };
  const steps = [step(big, { start: 1, end: 5 })];
  assert.deepEqual(unshownOf(steps, [page("big.rs", 51)], []), [{ file: big, count: 2133, first: 6, side: "new" }]);
  // The guide also lists the file outside: its 2,138 lines count there, so none counts here.
  assert.deepEqual(unshownOf(steps, [page("big.rs", 51)], [big]), []);
});

const HEADS = { a: "a".repeat(40), b: "b".repeat(40), c: "c".repeat(40) };
const guideAt = (head, current) => ({ head, current_head: current, stale: head !== current });

test("a guide is ahead of the screen when it is for a later push, and stays so after another push", () => {
  const { a, b, c } = HEADS;
  // The screen shows a; the guide is written for b, the pull request's head.
  const first = aheadOf(guideAt(b, b), a, null);
  assert.equal(first, true);
  // Push c makes the guide for b stale; the screen still shows a, so the guide is still ahead.
  assert.equal(aheadOf(guideAt(b, c), a, first), true);
  // Show c: the guide for b is behind it.
  assert.equal(aheadOf(guideAt(b, c), c, null), false);
});

test("a guide for an older push is behind the screen, also before the page saw which came first", () => {
  const { a, b, c } = HEADS;
  assert.equal(aheadOf(guideAt(a, b), b, null), false);
  assert.equal(aheadOf(guideAt(a, c), b, false), false);
  assert.equal(aheadOf(guideAt(a, c), b, null), false);
  assert.equal(aheadOf(guideAt(a, a), a, null), false);
});

test("a press names the run's model and where the five-hour window stands, and nothing it cannot read", () => {
  const window = (more) => ({ accounts: [{ account: "default", api: false, windows: [{ window: "five_hour", used: 41.4, state: "fresh", cap: null, ...more }] }] });
  assert.equal(costWords("haiku", null).run, "A guide is one run of haiku, about a minute and 32k tokens. Nothing starts until you press.");
  assert.equal(costWords("haiku", null).window, null);
  assert.equal(costWords("haiku", undefined).window, "Reading where the usage limits stand.");
  assert.equal(costWords("haiku", window()).window, "The five-hour usage window is at 41%.");
  assert.equal(costWords("haiku", window({ cap: { ceiling: 80, when: null, applies: true } })).window, "The five-hour usage window is at 41%; runs wait at 80%.");
  // A cap whose hours do not hold now holds no run.
  assert.equal(costWords("haiku", window({ cap: { ceiling: 80, when: "mon-fri 08:00-18:00 UTC", applies: false } })).window, "The five-hour usage window is at 41%.");
  assert.equal(costWords("haiku", window({ state: "stale" })).window, "The five-hour usage window is at 41%, in an older reading.");
  assert.equal(costWords("haiku", window({ used: null, state: "none" })).window, null);
  assert.equal(costWords("haiku", { accounts: [{ api: true, windows: [] }] }).window, "This account is billed by use: the run is paid by its tokens.");
});
