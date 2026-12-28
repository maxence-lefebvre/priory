// Ctrl Enter, or Cmd Enter on a Mac, presses a text box's own Send button (DESIGN.md, Keyboard).
import { memo } from "react";

const mac = () => /Mac|iPhone|iPad/.test(globalThis.navigator?.platform ?? "");

/** The attributes of the button the key presses: spread them on it. */
export const SEND_KEY = { "data-sendkey": "", "aria-keyshortcuts": "Control+Enter Meta+Enter" };
const SEND_SCOPE = "data-sendscope";
/** Marks a box's group that is not a form, such as a composer, as the only place its key looks for Send. */
export const SEND_SCOPE_PROPS = { [SEND_SCOPE]: "" };

/**
 * A text box's `onKeyDown`: Ctrl or Cmd Enter clicks the button marked with `SEND_KEY` in the box's
 * own form or `SEND_SCOPE_PROPS` group, never another box's, so it keeps every rule of that button.
 * A held key and an input method's Enter press nothing. Returns whether the key was the shortcut.
 */
export function sendKey(event) {
  if (event.key !== "Enter" || !(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return false;
  if ((event.nativeEvent ?? event).isComposing || event.keyCode === 229) return false;
  event.preventDefault();
  if (event.repeat) return true;
  event.currentTarget.closest(`form, [${SEND_SCOPE}]`)?.querySelector("[data-sendkey]")?.click();
  return true;
}

/** The shortcut's hint on a Send button: a touch screen hides it. */
export const SendKbd = memo(function SendKbd() {
  return <kbd className="sendkbd" aria-hidden="true">{mac() ? "⌘ Enter" : "Ctrl Enter"}</kbd>;
});
