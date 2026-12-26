// A story's hands. Under `web:stories` they go through Chromium as a person's do: a tap lands at
// the point the element held when the finger went down, so a control that moves loses it. In
// Storybook's own page they fall back to storybook/test's userEvent.
import { userEvent } from "storybook/test";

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

/** Presses `key` and keeps it down: a second call repeats, as a held key does. */
export const holdKey = (key) => (chromium() ? chromium().keyDown(key) : userEvent.keyboard(`{${key}>}`));

export const releaseKey = (key) => (chromium() ? chromium().keyUp(key) : userEvent.keyboard(`{/${key}}`));

const realNow = Date.now;
let ahead = 0;

/** Moves the page's clock `ms` ahead, for the product's own timers, such as the options' guard. */
export function later(ms) {
  ahead += ms;
  Date.now = () => realNow() + ahead;
}

/** Puts the clock back, after each story. */
export function resetClock() {
  ahead = 0;
  Date.now = realNow;
}
