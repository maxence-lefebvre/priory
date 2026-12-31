import { useEffect } from "react";
import { openAdd } from "../components/AddSheet.jsx";
import { keysOn, openKeys } from "../components/KeysSheet.jsx";
import { openSearch } from "../components/SearchButton.jsx";
import { openUsage } from "../components/UsageMeters.jsx";
import { first } from "../registry.js";
import { stepped } from "../pages/deck.js";
import { go } from "../router.js";
import { inField, rowsOf, shortcut } from "../shortcuts.js";

// The asks and the Desk's turns the list draws. A thread's, a dock's or an abbot head's link to an ask is no row, so J and K never open it.
const drawnRows = () => rowsOf([...document.querySelectorAll(".list :is([href^='/asks/'], [href^='/?card=']):not(:is(.th, .tdock, .abhead) *), .list tr[data-href^='/asks/']")]);

// Focuses the list's filter, if the page draws one, or opens it, as a report's search; else opens the search.
function find() {
  const box = document.querySelector("input[data-search]");
  const toggle = document.querySelector("[data-search-toggle]");
  if (box) box.focus();
  else if (toggle) toggle.click();
  else openSearch();
  return true;
}

// A move to a Desk turn hands its title the focus, so Enter never acts on a control the page left focused.
const step = (href) => {
  if (href.startsWith("/?card=")) stepped();
  go(href);
};

/**
 * The keydown listener of the shortcuts. A key typed into a field, or a character key while
 * single-key shortcuts are off, asks no entry whether it is held: no shortcut would act on it.
 */
export const pressed = (ask, listUrl, next) => (event) => {
  if (document.querySelector("dialog[open]") || event.metaKey || event.ctrlKey || event.altKey || inField(event)) return;
  const on = keysOn();
  if ((!on && event.key.length === 1) || first("held", event)) return;
  shortcut(event, { at: { ask, listUrl }, rows: drawnRows(), onBody: document.activeElement === document.body, go: step, add: openAdd, find, help: openKeys, usage: () => openUsage(), next, on, keys: (key) => first("key", key) });
};

/** Listens for the shortcuts while the person is signed in. `next` is the id of the ask that ranks first, or null. */
export function useShortcuts({ ask }, listUrl, next) {
  useEffect(() => {
    const press = pressed(ask, listUrl, next);
    document.addEventListener("keydown", press);
    return () => document.removeEventListener("keydown", press);
  }, [ask, listUrl, next]);
}
