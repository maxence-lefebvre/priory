import { test } from "node:test";
import assert from "node:assert/strict";
import { meterLabel, metersOf, readingAge, rowLine, sentencesOf, usedWords } from "./usage.js";

const NOW = Date.parse("2026-12-28T10:00:00Z");
const minutes = (count) => new Date(NOW + count * 60_000).toISOString();
const WEEKDAYS = { ceiling: 60, when: "mon-fri", applies: true };
const read = (...windows) => ({ accounts: [{ account: "default", api: false, windows }] });
const five = (more) => ({ window: "five_hour", used: 46, at: minutes(-2), resets_at: minutes(130), pace: 52, cap: null, state: "fresh", ...more });
const seven = (more) => ({ window: "seven_day", used: 40, at: minutes(-2), resets_at: minutes(3 * 24 * 60), pace: 45, cap: WEEKDAYS, state: "fresh", ...more });
const stateOf = (window) => metersOf(read(window)).windows[0];

test("a window is under, near, at, stale or none by its reading against the cap that applies now", () => {
  assert.deepEqual([stateOf(seven()).state, stateOf(seven()).word], ["under", null]);
  // Within 10 points of the cap, or ahead of an even spend.
  assert.deepEqual([stateOf(seven({ used: 54, pace: 60 })).state, stateOf(seven({ used: 54, pace: 60 })).word], ["near", "Near cap"]);
  assert.deepEqual([stateOf(five({ used: 71 })).state, stateOf(five({ used: 71 })).word], ["near", "Ahead of pace"]);
  assert.deepEqual([stateOf(seven({ used: 61 })).state, stateOf(seven({ used: 61 })).word], ["at", "At cap"]);
  assert.deepEqual([stateOf(seven({ state: "stale" })).state, stateOf(seven({ state: "stale" })).word], ["stale", "Stale"]);
  assert.deepEqual([stateOf(seven({ used: null, at: null, state: "none" })).state, stateOf(seven({ used: null, at: null, state: "none" })).word], ["none", "No reading"]);
  // A cap whose hours do not hold now draws no line and turns nothing near.
  const idle = stateOf(seven({ used: 58, pace: 60, cap: { ...WEEKDAYS, applies: false } }));
  assert.deepEqual([idle.cap, idle.state, idle.idle], [null, "under", true]);
  // With no pace nothing is ahead of it.
  assert.equal(stateOf(five({ used: 90, pace: null })).state, "under");
});

test("the top bar says the word of the window that holds runs first, and nothing without a reading or a cap", () => {
  assert.equal(metersOf(read(five({ used: 71 }), seven({ used: 61 }))).word, "At cap");
  assert.equal(metersOf(read(five({ used: 71 }), seven({ state: "stale" }))).word, "Stale");
  assert.equal(metersOf(read(five({ used: 71, state: "stale" }), seven({ used: 54, pace: 60 }))).word, "Near cap");
  // No reading under a cap that applies holds new runs, as a stale one does: it outranks Near cap.
  assert.equal(metersOf(read(five({ used: 71 }), seven({ used: null, at: null, state: "none" }))).word, "No reading");
  assert.equal(metersOf(read(seven({ used: null, at: null, state: "none" }), five({ used: 71 }))).word, "No reading");
  assert.equal(metersOf(read(five({ used: 71 }), seven({ used: null, at: null, state: "none", cap: null }))).word, "Ahead of pace");
  assert.equal(metersOf(read(five(), seven())).word, null);
  assert.equal(metersOf(undefined), null);
  assert.equal(metersOf({ accounts: [] }), null);
  assert.deepEqual(metersOf({ accounts: [{ account: "default", api: true, windows: [] }] }), { name: "Claude", api: true, windows: [], word: "api", at: null });
  // A stale reading takes the warning colour only while a cap holds runs.
  assert.deepEqual(metersOf(read(five({ state: "stale" }), seven({ state: "stale" }))).windows.map((window) => window.tone), ["old", "stale"]);
});

test("the Desk's row says when new runs wait", () => {
  assert.equal(rowLine(stateOf(seven({ used: 54, pace: 60 }))), "Near cap, new runs wait at 60%");
  assert.equal(rowLine(stateOf(seven({ used: 61 }))), "At cap, new runs wait");
  assert.equal(rowLine(stateOf(seven({ state: "stale" }))), "Stale, new runs wait for a fresh reading");
  assert.equal(rowLine(stateOf(five())), "Under");
});

test("the detail says how old, against an even spend, against the cap, and when it resets", () => {
  assert.deepEqual(sentencesOf(stateOf(five()), NOW), ["6 points behind an even spend.", "No cap holds this window.", "Resets in 2 h 10 min."]);
  assert.deepEqual(sentencesOf(stateOf(seven({ used: 54.5, pace: 50 })), NOW).slice(0, 2), ["4.5 points ahead of an even spend.", "5.5 points left before new runs wait at the cap of 60% (mon-fri)."]);
  assert.match(sentencesOf(stateOf(seven()), NOW).at(-1), /^Resets Thu \d\d:00\.$/);
  assert.equal(sentencesOf(stateOf(seven({ used: 61 })), NOW)[1], "New runs wait: the reading is at the cap of 60% (mon-fri).");
  assert.equal(sentencesOf(stateOf(seven({ state: "stale", at: minutes(-40) })), NOW)[0], "As of 40 min ago. New runs wait for a fresh reading.");
  assert.equal(sentencesOf(stateOf(five({ state: "stale", at: minutes(-75) })), NOW)[0], "As of 1 h 15 min ago.");
  assert.deepEqual(sentencesOf(stateOf(seven({ used: null, at: null, state: "none" })), NOW), ["Not reported yet: no run has read the 7-day window. New runs wait for a reading."]);
  assert.equal(sentencesOf(stateOf(seven({ cap: { ...WEEKDAYS, applies: false } })), NOW)[1], "Its cap of 60% (mon-fri) does not hold now.");
  // A reset that passed, or none, says nothing of it.
  assert.equal(sentencesOf(stateOf(five({ resets_at: minutes(-1) })), NOW).length, 2);
});

test("the meter's name says it whole, and a missing reading never reads as 0%", () => {
  assert.equal(meterLabel("Claude", stateOf(five({ used: 71 })), NOW), "Claude, 5-hour window, 71%, ahead of pace, resets in 2 h 10 min.");
  assert.match(meterLabel("Claude", stateOf(seven({ used: 54, pace: 60 })), NOW), /^Claude, 7-day window, 54%, cap 60%, near cap, resets Thursday \d\d:00\.$/);
  const none = stateOf(seven({ used: null, at: null, state: "none", resets_at: null }));
  assert.equal(meterLabel("Claude", none, NOW), "Claude, 7-day window, no reading, cap 60%.");
  assert.equal(usedWords(none), "none");
  assert.equal(readingAge(metersOf(read(five(), seven({ at: minutes(-9) }))), NOW), "as of 2 min ago");
  assert.equal(readingAge(metersOf(read(seven({ used: null, at: null, state: "none" }))), NOW), "no reading yet");
});
