// Ctrl Enter, or Cmd Enter on a Mac, presses a text box's own Send button (DESIGN.md, Keyboard).
import { memo } from "react";

const mac = () => /Mac|iPhone|iPad/.test(globalThis.navigator?.platform ?? "");

/** The attributes of the button the key presses: spread them on it. */
export const SEND_KEY = { "data-sendkey": "", "aria-keyshortcuts": "Control+Enter Meta+Enter" };

/**
 * A text box's `onKeyDown`: Ctrl or Cmd Enter clicks the nearest button marked with `SEND_KEY`, so it
 * keeps every rule of that button. A held key and an input method's Enter press nothing. Returns
 * whether the key was the shortcut.
 */
export function sendKey(event) {
  if (event.key !== "Enter" || !(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return false;
  if ((event.nativeEvent ?? event).isComposing || event.keyCode === 229) return false;
  event.preventDefault();
  if (event.repeat) return true;
  for (let node = event.currentTarget.parentElement; node; node = node.parentElement) {
    const button = node.querySelector("[data-sendkey]");
    if (button) {
      button.click();
      break;
    }
  }
  return true;
}

/** The shortcut's hint on a Send button: a touch screen hides it. */
export const SendKbd = memo(function SendKbd() {
  return <kbd className="sendkbd" aria-hidden="true">{mac() ? "⌘ Enter" : "Ctrl Enter"}</kbd>;
});
