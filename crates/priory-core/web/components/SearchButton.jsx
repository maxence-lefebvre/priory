// The search's button and keys: Ctrl K or Cmd K anywhere, and `/` on a page with no filter
// (components/Search.jsx draws it).
import { memo } from "react";
import { first } from "../registry.js";
import { Icon } from "./Icon.jsx";

let from = null;
/** The element that opened the search, while it is still on the page. */
export const searchOpener = () => (from?.isConnected ? from : null);
const field = () => document.getElementById("search-q");

// The sheets that only show, which the search closes to open over the page: the menu and the shortcuts.
const SHOWING = ["menu", "shortcuts"];

/**
 * Opens the search, or selects its text when it is open. It closes the menu or the shortcuts sheet
 * first. Another sheet, such as Add or an answer with its draft, keeps the screen.
 */
export function openSearch() {
  const dialog = document.getElementById("search");
  if (dialog.open) return field()?.select();
  const other = document.querySelector("dialog[open]");
  if (other && !SHOWING.includes(other.id)) return;
  // The menu gives the focus back to its opener as it closes: the search returns it there.
  other?.close();
  from = document.activeElement;
  dialog.showModal();
  dialog.dispatchEvent(new Event("opened"));
  field()?.select();
}

/** Ctrl K or Cmd K opens the search from any page, in a field too, unless a control the page took away holds the key or a sheet with words in it is open. */
export function chord(event) {
  if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey || event.key.toLowerCase() !== "k" || first("held", event)) return;
  event.preventDefault();
  openSearch();
}

const mac = () => /Mac|iPhone|iPad/.test(globalThis.navigator?.platform ?? "");

/** Its words and keys on a wide screen, its icon alone on a phone. */
export const SearchButton = memo(function SearchButton({ compact = false }) {
  return (
    <button type="button" className={compact ? "iconbtn srchbtn" : "srchbtn"} data-action="search-open" aria-label={compact ? "Search" : undefined} aria-haspopup="dialog" aria-keyshortcuts="Control+K Meta+K" onClick={openSearch}>
      <Icon name="search" size="s20" />{compact ? null : <><span>Search or run</span><kbd>{mac() ? "⌘ K" : "Ctrl K"}</kbd></>}
    </button>
  );
});
