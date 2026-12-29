// Quick run's pure parts (DESIGN.md, Quick run): which asks it takes, the order it keeps, and what
// each of its rows shows. No drawing, no IO.
import { heldOf, holdable } from "./asks.js";
import { quickAsk } from "./desk.js";

/**
 * Whether Quick run takes `ask`: every option goes out on one tap with Undo, by `holdable`, the one
 * rule every answer place follows. @param {any} ask
 */
export const takes = (ask) => Boolean(ask) && (ask.state ?? "open") === "open" && ask.options.every((/** @type {string} */ option) => holdable(ask, option));

/**
 * The asks Quick run takes from the deck, in the bands' order: the quick asks, so an ask that needs
 * reading stays out, then only the asks `takes` allows.
 * @param {any[]} deck @param {any[]} asks the asks listing's asks
 * @returns {any[]} the asks
 */
export function quickAsks(deck, asks) {
  const byId = new Map(asks.map((ask) => [String(ask.id), ask]));
  return deck.filter((item) => item.kind === "ask").map((item) => byId.get(String(item.id))).filter((ask) => quickAsk(ask) && takes(ask));
}

/**
 * The run's order: the ids it showed first keep their place, and new ones join the end.
 * @param {string[] | null} shown @param {any[]} asks
 */
export function runOrder(shown, asks) {
  const ids = asks.map((ask) => String(ask.id));
  if (!shown) return ids;
  const known = new Set(shown);
  return [...shown, ...ids.filter((id) => !known.has(id))];
}

/**
 * What a row of the run shows, now that the listing holds `ask` (undefined once it left it): `open`
 * to answer, `held` with its Undo, `sent` once the answer this page sent applied, `elsewhere` once
 * another answer did, `reading` once it needs reading, or `gone` once it no longer waits.
 * @param {any} ask @param {string | null} sent the answer this page sent, or null
 * @param {(ask: any) => boolean} quick whether every option still goes out on one tap
 */
export function rowState(ask, sent, quick) {
  if (!ask) return sent != null ? "sent" : "gone";
  if (ask.state === "withdrawn") return "gone";
  if (ask.state === "answered") return sent != null && ask.answer === sent ? "sent" : "elsewhere";
  if (heldOf(ask)) return "held";
  return quick(ask) ? "open" : "reading";
}
