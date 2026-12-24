import { useEffect } from "react";
import { openAdd } from "../components/AddSheet.jsx";
import { keysOn, openKeys } from "../components/KeysSheet.jsx";
import { first } from "../registry.js";
import { go } from "../router.js";
import { rowsOf, shortcut } from "../shortcuts.js";

// The asks the list draws.
const drawnRows = () => rowsOf([...document.querySelectorAll(".list [href^='/asks/'], .list tr[data-href^='/asks/']")]);

// Focuses the list's search box, if the page draws one.
function find() {
  const box = document.querySelector("input[data-search]");
  box?.focus();
  return Boolean(box);
}

/** Listens for the shortcuts while the person is signed in. `next` is the id of the ask that ranks first, or null. */
export function useShortcuts({ ask }, listUrl, next) {
  useEffect(() => {
    const press = (event) => {
      if (document.querySelector("dialog[open]") || event.metaKey || event.ctrlKey || event.altKey || first("held", event)) return;
      shortcut(event, { at: { ask, listUrl }, rows: drawnRows(), onBody: document.activeElement === document.body, go, add: openAdd, find, help: openKeys, next, on: keysOn(), keys: (pressed) => first("key", pressed) });
    };
    document.addEventListener("keydown", press);
    return () => document.removeEventListener("keydown", press);
  }, [ask, listUrl, next]);
}
