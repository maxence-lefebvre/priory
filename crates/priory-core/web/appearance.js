// The theme and the mode this device keeps, and the Desk's one offer of Cobalt to a person who picked another theme.

const OFFER = "priory.cobalt";

/** Sets the document's `mode` or `theme` to `value`, and keeps that one on this device. */
export function pick(name, value) {
  document.documentElement.dataset[name] = value;
  localStorage.setItem(`priory.${name}`, value);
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
