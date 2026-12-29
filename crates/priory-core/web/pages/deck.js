// What the Desk's list and reader share beyond the reads (DESIGN.md, Desk): the order the person
// first saw, each turn's last refused Later, what the turn after a put-off one says, the answers this
// tab sent from the reader, and how the person's own act moves the reader on.
import { useLayoutEffect } from "react";
import { cardAfter, cardHref, cardKey, steadied } from "../desk.js";
import { refresh } from "../data.js";
import { go, history, hrefOf } from "../router.js";
import { post, refuse, writeRefusal } from "../session.js";
import { store } from "../store.js";
import { clock } from "../times.js";
import { snooze } from "./Asks.jsx";

export const deck = store({ notices: new Map(), said: null });
// The keys in the order the person first saw them; a read never changes it, so it needs no store.
let seen = null;
let drawn = [];

/** The asks this tab sent an answer to from the reader, by id, until it stored or their turn shows again. */
export const tried = new Map();

/** The deck in the order the person first saw it, and the turns that came in since: the first look keeps the server's order. */
export function useSteady(deckList) {
  if (!seen?.length) seen = deckList.map(cardKey);
  const steady = steadied(deckList, seen);
  drawn = steady.deck.map(cardKey);
  return steady;
}

/** Takes the server's order again, on the person's own ask: a new turn then ranks where it waits. */
export const resort = () => { seen = null; };

/** The card key the address names: null when it names none, "" for none on purpose. */
export const cardOf = (search) => new URLSearchParams(search).get("card");
const shownCard = () => cardOf(new URL(hrefOf(history.location), "http://here").search);

// What takes the focus once the next turn draws: true for its title, or the selector of a control in its reader.
let titleFocus = false;

/**
 * A step the person takes to another turn: J or K, or the reader's Previous or Next. The new turn's
 * control at `selector` takes the focus once it draws, else its title, so the focus never falls to the page.
 */
export const stepped = (selector = null) => { titleFocus = selector ?? true; };

/**
 * Moves the reader on from `key` after the person's own act on it, to the turn after it in `order`,
 * the keys the list showed: only while its turn is still on screen, so a late reply moves nothing.
 */
export function moveOn(key, order) {
  if (shownCard() !== key) return;
  // The focus was on the turn that leaves: the next turn's title, or the caught-up page's, takes it.
  titleFocus = true;
  // The turns that came in are no longer new once the person acts: they keep the place they were drawn at.
  seen = drawn;
  const list = new URLSearchParams(new URL(hrefOf(history.location), "http://here").search).get("list");
  const next = cardAfter(order, key) ?? "";
  go(`${cardHref(next)}${list && next ? `&list=${list}` : ""}`);
}

/** The title of the turn or caught-up page the person's own act moved to takes the focus, once. */
export function useTitleFocus() {
  useLayoutEffect(() => {
    if (!titleFocus) return;
    const selector = titleFocus;
    titleFocus = false;
    const control = selector === true ? null : document.querySelector(`.deck ${selector}`);
    (control ?? document.querySelector(".deck #card-q, .deck .dhero"))?.focus({ preventScroll: true });
  }, []);
}

/** Says `text` on the turn after `key` while the person stays there, and moves on to it. */
export function putOff(key, order, text) {
  if (shownCard() === key) deck.set({ ...deck.get(), said: { on: cardAfter(order, key) ?? "", text } });
  moveOn(key, order);
}

const LATER = ["blocked", "failed", "prompt"];
/** Whether Later puts `item` off: an ask that can snooze, or a stopped task or prompt. */
export const putsOff = (item) => LATER.includes(item.kind);

/** Later on a turn: the ask's 1 h snooze, or a stopped task's, then the turn after it. */
export async function later(item, ask, order, title) {
  const key = cardKey(item);
  const back = `Later: ${title} is back in 1 h, at ${clock(new Date(Date.now() + 3_600_000).toISOString())}.`;
  if (ask) {
    if (await snooze(ask, { for: "1h" })) putOff(key, order, back);
    return;
  }
  const { status, body } = await post("/api/snooze", { kind: item.kind, id: item.id, for: "1h" }).catch(() => ({ status: 0, body: {} }));
  if (status === 401) return refuse();
  deck.set({ ...deck.get(), notices: new Map(deck.get().notices).set(key, status === 200 ? null : writeRefusal(status, body)) });
  if (status !== 200) return;
  await refresh();
  putOff(key, order, back);
}
