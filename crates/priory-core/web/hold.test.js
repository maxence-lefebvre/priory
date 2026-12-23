import { test } from "node:test";
import assert from "node:assert/strict";
import { ActivationController } from "@dnd-kit/abstract";
import { HOLD, HoldThenMove } from "./hold.js";

// One press through dnd-kit's own controller, as its pointer sensor drives it. Returns the event
// that started the drag, or null.
function press(t, steps) {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let started = null;
  const controller = new ActivationController([new HoldThenMove()], (event) => (started = event));
  const listeners = new Map();
  const view = { addEventListener: (type, fn) => listeners.set(type, fn), removeEventListener: (type) => listeners.delete(type) };
  const touches = [];
  for (const [type, value, y = 0] of steps) {
    if (type === "wait") t.mock.timers.tick(value);
    else if (type === "touchmove") {
      const event = { cancelable: true, prevented: false, preventDefault() { this.prevented = true; } };
      listeners.get("touchmove")?.(event);
      touches.push(event.prevented);
    } else if (type === "up") controller.abort();
    else controller.onEvent({ type, clientX: value, clientY: y, view });
  }
  return { started, touches, listening: listeners.has("touchmove") };
}

test("a press held and released with no move starts no drag, so the click opens the abbot", (t) => {
  const { started, listening } = press(t, [["pointerdown", 0], ["wait", 300], ["pointermove", 2], ["up"]]);
  assert.equal(started, null);
  assert.equal(listening, false);
});

test("a press held 150 ms, then moved past 4 px, starts the drag on that move", (t) => {
  const { started } = press(t, [["pointerdown", 0], ["wait", HOLD], ["pointermove", 3], ["pointermove", 0, 6]]);
  assert.deepEqual([started?.clientX, started?.clientY], [0, 6]);
});

test("a move before the hold gives the press up, so a quick swipe scrolls and never lifts", (t) => {
  const { started, touches } = press(t, [["pointerdown", 0], ["pointermove", 0, 6], ["touchmove"], ["wait", 300], ["pointermove", 0, 40], ["touchmove"]]);
  assert.equal(started, null);
  assert.deepEqual(touches, [false, false]);
});

test("once armed, a touch's moves are kept from scrolling the rail", (t) => {
  const { touches } = press(t, [["pointerdown", 0], ["touchmove"], ["wait", HOLD], ["touchmove"], ["pointermove", 0, 9], ["touchmove"]]);
  assert.deepEqual(touches, [false, true, true]);
});
