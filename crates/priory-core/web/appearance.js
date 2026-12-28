// The theme and the mode this device keeps, and the Desk's one offer of Cobalt to a person who picked another theme.
import { store } from "./store.js";

const OFFER = "priory.cobalt";

/** The mode the page pins, "light" or "dark", or "system" while it follows the system: every pick() sets it. */
export const mode = store(typeof document === "undefined" ? "system" : document.documentElement.dataset.mode || "system");

/** Sets the document's `mode` or `theme` to `value`, and keeps that one on this device. */
export function pick(name, value) {
  document.documentElement.dataset[name] = value;
  localStorage.setItem(`priory.${name}`, value);
  if (name === "mode") mode.set(value);
}

/** Flips the mode between light and dark, from what the page shows now, and keeps it on this device. */
export function flipMode() {
  const pinned = mode.get();
  const dark = pinned === "dark" || (pinned !== "light" && Boolean(globalThis.matchMedia?.("(prefers-color-scheme: dark)").matches));
  pick("mode", dark ? "light" : "dark");
}

/** Whether the Desk offers Cobalt: a theme was picked on this device, it is not Cobalt, and the offer was never answered. */
export function offersCobalt() {
  const theme = localStorage.getItem("priory.theme");
  return Boolean(theme) && theme !== "cobalt" && !localStorage.getItem(OFFER);
}

/** Ends the offer on this device: `tried` also switches to Cobalt, which Appearance can switch back. */
export function answerCobalt(tried) {
  localStorage.setItem(OFFER, tried ? "tried" : "closed");
  if (tried) pick("theme", "cobalt");
}
