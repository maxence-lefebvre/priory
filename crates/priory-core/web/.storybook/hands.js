// A story's hands. Under `web:stories` they go through Chromium as a person's do: a tap lands at
// the point the element held when the finger went down, so a control that moves loses it. In
// Storybook's own page they fall back to storybook/test's userEvent.
import { userEvent } from "storybook/test";
import { timers } from "../times.js";

const chromium = () => globalThis.priorySeat;

/** The middle of `element` as it is now, a point to tap later. */
export function middle(element) {
  const box = element.getBoundingClientRect();
  return { x: box.left + box.width / 2, y: box.top + box.height / 2 };
}

/** Taps `target`, an element or a point, whatever is there when the finger lands. */
export async function tap(target) {
  const { x, y } = target instanceof Element ? middle(target) : target;
  if (chromium()) return chromium().tap(x, y, innerWidth);
  return userEvent.click(document.elementFromPoint(x, y));
}

/** Presses the mouse button at `point` and keeps it down. */
export const pressAt = ({ x, y }) => (chromium() ? chromium().mouseDown(x, y, innerWidth) : userEvent.pointer({ keys: "[MouseLeft>]", coords: { clientX: x, clientY: y } }));

/** Moves the pressed mouse to `point` in steps, as a hand does. */
export const moveTo = ({ x, y }) => (chromium() ? chromium().mouseMove(x, y, innerWidth) : userEvent.pointer({ coords: { clientX: x, clientY: y } }));

/** Lets go of the mouse button. */
export const letGo = () => (chromium() ? chromium().mouseUp() : userEvent.pointer({ keys: "[/MouseLeft]" }));

/** Presses `key` and keeps it down: a second call repeats, as a held key does. */
export const holdKey = (key) => (chromium() ? chromium().keyDown(key) : userEvent.keyboard(`{${key}>}`));

export const releaseKey = (key) => (chromium() ? chromium().keyUp(key) : userEvent.keyboard(`{/${key}}`));

/** Presses `key` once, so the browser does what the key does, such as scroll for PageDown. */
export const pressKey = (key) => (chromium() ? chromium().press(key) : userEvent.keyboard(`{${key}}`));

/** Turns the mouse wheel by `deltaY` over `element`'s middle. */
export const wheelOver = (element, deltaY) => {
  const { x, y } = middle(element);
  return chromium()?.wheel(x, y, innerWidth, deltaY);
};

/** Clicks the mouse at `element`'s middle as it is now. */
export const clickAt = (element) => {
  const { x, y } = middle(element);
  return chromium() ? chromium().click(x, y, innerWidth) : userEvent.click(element);
};

/** A finger swipes `distance` px up from `element`'s middle in `ms` and lifts, so the page flings on. */
export const fling = (element, distance, ms) => {
  const { x, y } = middle(element);
  return chromium()?.fling(x, y, innerWidth, distance, ms);
};

/** A finger swipes `distance` px sideways from `element`'s middle, left when negative, and lifts. */
export const swipe = (element, distance) => {
  const { x, y } = middle(element);
  return chromium()?.swipe(x, y, innerWidth, distance);
};

/**
 * Taps `target` `after` ms from now while the page's thread stays busy for `busy` ms, as a slow
 * phone does: the finger lands then, and the page handles the tap once it is free. Resolves once
 * the page has handled its click, with every update the click made drawn.
 */
export async function tapWhileBusy(target, { after, busy }) {
  const { x, y } = target instanceof Element ? middle(target) : target;
  // Heard first, even by a click a guard stops, and resolved in the task after its whole dispatch.
  const clicked = new Promise((handled) => addEventListener("click", () => setTimeout(handled), { once: true, capture: true }));
  if (chromium()) await chromium().tapLater(x, y, innerWidth, after);
  const end = performance.now() + busy;
  while (performance.now() < end);
  if (!chromium()) await userEvent.click(document.elementFromPoint(x, y));
  await clicked;
}

const realNow = Date.now;
const realTimers = { ...timers };
let ahead = 0;
// The page's waits while a story holds them, each with the clock time it ends at.
let held = null;

/**
 * Holds the page's own waits (`timers` in times.js), so each ends only when `later` moves the
 * clock past it, however slow the machine.
 */
export function holdTimers() {
  held = new Map();
  let last = 0;
  timers.set = (run, ms) => {
    last += 1;
    held.set(last, { run, due: Date.now() + ms });
    return last;
  };
  timers.clear = (id) => held.delete(id);
}

/** How many of the page's waits are held, not yet ended. */
export const waitsHeld = () => held?.size ?? 0;

/**
 * Moves the page's clock `ms` ahead, for the product's own timers, such as the options' guard, and
 * ends each held wait that is then due, in the order they end. It first waits a frame, so what is
 * on the page has drawn and the options' guard has started.
 */
export async function later(ms) {
  await new Promise(requestAnimationFrame);
  ahead = Date.now() - realNow() + ms;
  Date.now = () => realNow() + ahead;
  for (;;) {
    const due = [...(held ?? [])].filter(([, wait]) => wait.due <= Date.now()).sort(([, a], [, b]) => a.due - b.due)[0];
    if (!due) return;
    held.delete(due[0]);
    due[1].run();
  }
}

/** Stops the page's clock until `later`, so the taps that follow land at once, however slow the machine. */
export function stopClock() {
  const at = Date.now();
  Date.now = () => at;
}

/** Puts the clock back, after each story. */
export function resetClock() {
  ahead = 0;
  Date.now = realNow;
  held = null;
  Object.assign(timers, realTimers);
}
