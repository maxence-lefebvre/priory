import { test } from "node:test";
import assert from "node:assert/strict";
import { DWELL_MS, marker } from "./marking.js";

function start(t) {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const sent = [];
  const marks = marker({ timers: { set: setTimeout, clear: clearTimeout }, send: (task) => sent.push(task) });
  return { sent, marks, tick: (ms) => t.mock.timers.tick(ms) };
}

test("a report the person opened counts as read once it stayed on screen", (t) => {
  const { sent, marks, tick } = start(t);
  marks.open("7");
  tick(DWELL_MS - 1);
  assert.deepEqual(sent, []);
  tick(1);
  assert.deepEqual(sent, ["7"]);
  marks.open("7");
  tick(DWELL_MS);
  assert.deepEqual(sent, ["7"], "once");
});

test("reports that flash by under a held j stay unread, and the one it stops on is read", (t) => {
  const { sent, marks, tick } = start(t);
  for (const task of ["1", "2", "3", "4"]) {
    marks.open(task);
    tick(80);
  }
  tick(DWELL_MS);
  assert.deepEqual(sent, ["4"]);
});

test("a report in a hidden tab waits until the tab is shown, then stays on screen its time", (t) => {
  const { sent, marks, tick } = start(t);
  marks.shown(false);
  marks.open("5");
  tick(DWELL_MS * 5);
  assert.deepEqual(sent, []);
  marks.shown(true);
  tick(DWELL_MS / 2);
  marks.shown(false);
  tick(DWELL_MS);
  assert.deepEqual(sent, [], "hidden again before its time");
  marks.shown(true);
  tick(DWELL_MS);
  assert.deepEqual(sent, ["5"]);
});

test("a report the reader opened by itself waits for the person to act in it", (t) => {
  const { sent, marks, tick } = start(t);
  marks.open("9", { auto: true });
  tick(DWELL_MS * 5);
  assert.deepEqual(sent, []);
  marks.act();
  tick(DWELL_MS);
  assert.deepEqual(sent, ["9"]);
});

test("a report already read, or one left before its time, sends nothing", (t) => {
  const { sent, marks, tick } = start(t);
  marks.open("2", { read: true });
  tick(DWELL_MS);
  marks.open("3");
  tick(DWELL_MS / 2);
  marks.close();
  tick(DWELL_MS);
  assert.deepEqual(sent, []);
});
