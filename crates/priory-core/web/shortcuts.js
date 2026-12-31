// The desktop shortcuts of every page: J and K move, Enter opens, Esc closes, N adds, / searches,
// ? lists every key, U opens the plan usage, and G then a letter opens a panel. Never inside a field or under a sheet.
// `keys` are the entries' own, `at` the place on screen, and `rows` the asks and turns the list draws, each
// { href, current }, `onBody` whether no control has the focus, `find` focuses the list's search
// box, false when it has none, `help` opens the shortcuts sheet, `usage` the plan usage's detail
// and says whether it opened, `next` the id of the open ask that
// ranks first, null with none, `on` whether single-key shortcuts are on, and `now` the time of the
// press in ms.

import { cardHref } from "./desk.js";

/** G then one of these letters opens its panel: [address, name]. */
export const GO = { d: ["/", "Desk"], a: ["/history?kind=asks", "Asks"], w: ["/work", "Work"], h: ["/history", "History"], r: ["/reports", "Reports"], b: ["/work/runbooks", "Runbooks"] };
/** How long G waits for its letter, in ms. */
const CHORD_MS = 1500;
let chordAt = -Infinity;
/** Whether a G was pressed less than `CHORD_MS` ago, so the next key ends a chord of the place. */
export const chording = (now = Date.now()) => now - chordAt < CHORD_MS;

/** The asks the list draws, as `rows`, from its elements in page order. A link inside a wide row is that row's, not another. */
export const rowsOf = (elements) => elements
  .filter((row) => (row.closest("tr") ?? row) === row)
  .map((row) => ({ href: row.getAttribute("href") || row.dataset.href, current: row.getAttribute("aria-current") === "true" }));

/** The elements a key typed into is the element's own, never a shortcut. */
const FIELD = "input, textarea, select, [contenteditable]";
/** Whether `event` is a key typed into a field. */
export const inField = (event) => Boolean(event.target?.closest?.(FIELD));

export function shortcut(event, { at, rows, onBody, go, add, find, help, usage = () => false, keys, next = null, on = true, now = Date.now() }) {
  if (inField(event)) return;
  // WCAG 2.1.4: the setting turns off every character key; Enter and Esc are not character keys.
  if (!on && event.key.length === 1) return;
  // A key that is no chord's letter ends the chord and acts as itself.
  const chord = now - chordAt < CHORD_MS;
  chordAt = -Infinity;
  if (chord && GO[event.key]) {
    event.preventDefault();
    go(GO[event.key][0]);
    return;
  }
  // G then N opens the card of the ask that ranks first, or the Desk, which says none is open.
  if (chord && event.key === "n") {
    event.preventDefault();
    go(next == null ? "/" : cardHref(`ask:${next}`));
    return;
  }
  const current = rows.findIndex((row) => row.current);
  // J and K step from the open row. With none open, only the Desk's turns open their first: a list
  // of links elsewhere, such as History's, is that page's, and J never leaves it.
  const steps = current >= 0 || rows.some((row) => row.href?.startsWith("/?card="));
  const move = (to) => to && steps && go(to.href);
  if (event.key === "g") chordAt = now;
  else if (event.key === "?") {
    event.preventDefault();
    help();
  } else if (event.key === "/") {
    if (find()) event.preventDefault();
  } else if (event.key === "n" || event.key === "N") {
    event.preventDefault();
    add();
  } else if (keys(event)) {
    return;
  } else if (event.key === "u" || event.key === "U") {
    if (usage()) event.preventDefault();
  } else if (event.key === "j") move(rows[Math.min(rows.length - 1, current + 1)]);
  else if (event.key === "k") move(rows[Math.max(0, current - 1)]);
  else if (event.key === "Enter" && current >= 0 && onBody) move(rows[current]);
  else if (event.key === "Escape" && at.ask) go(at.listUrl);
}
