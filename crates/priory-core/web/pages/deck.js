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

/** The group and cause rows the person unfolded, by card key: their members show under them. */
export const unfolded = store(new Set());

/** Folds or unfolds the row `key`, by its chevron or X. */
export function toggleFold(key) {
  const next = new Set(unfolded.get());
  if (next.has(key)) next.delete(key);
  else next.add(key);
  unfolded.set(next);
}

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

/**
 * Says `text` on the turn after `key` while the person stays there, and moves on to it. `undo`, when
 * given, is the act the line's Undo runs.
 */
export function putOff(key, order, text, undo = null) {
  if (shownCard() === key) deck.set({ ...deck.get(), said: { on: cardAfter(order, key) ?? "", text, undo } });
  moveOn(key, order);
}

/** Opens the turn `key` again after an Undo, with its title in focus. */
function backTo(key) {
  deck.set({ ...deck.get(), said: null });
  titleFocus = true;
  go(cardHref(key));
}

/** Shows `notice` under the dock of turn `key`, or clears it with null. */
export const noteOn = (key, notice) => deck.set({ ...deck.get(), notices: new Map(deck.get().notices).set(key, notice) });

const LATER = ["blocked", "failed", "prompt"];
/** Whether Later puts `item` off: an ask that can snooze, or a stopped task or prompt. */
export const putsOff = (item) => LATER.includes(item.kind);

/** Later on a turn: the ask's 1 h snooze, or a stopped task's, then the turn after it. */
export async function later(item, ask, order, title) {
  const key = cardKey(item);
  const back = `Later: ${title} is back in 1 h, at ${clock(new Date(Date.now() + 3_600_000).toISOString())}.`;
  const undo = () => bringBack(item, ask);
  if (ask) {
    if (await snooze(ask, { for: "1h" })) putOff(key, order, back, undo);
    return;
  }
  const { status, body } = await post("/api/snooze", { kind: item.kind, id: item.id, for: "1h" }).catch(() => ({ status: 0, body: {} }));
  if (status === 401) return refuse();
  noteOn(key, status === 200 ? null : writeRefusal(status, body));
  if (status !== 200) return;
  await refresh();
  putOff(key, order, back, undo);
}

/** Undo of Later: the snooze ends now and the turn opens again. Resolves true once it applied. */
async function bringBack(item, ask) {
  const key = cardKey(item);
  if (ask) {
    if (!(await snooze(ask, { clear: true }))) return false;
    backTo(key);
    return true;
  }
  const { status, body } = await post("/api/snooze", { kind: item.kind, id: item.id, clear: true }).catch(() => ({ status: 0, body: {} }));
  if (status === 401) return refuse();
  if (status !== 200) {
    deck.set({ ...deck.get(), said: { ...deck.get().said, text: `Not brought back: ${writeRefusal(status, body)}`, undo: null } });
    return false;
  }
  await refresh();
  backTo(key);
  return true;
}

/** How long a Seen waits in the daemon for its Undo, as an answer does. */
export const SEEN_HOLD_MS = 5000;

/** The Seen presses this tab holds, by call: `{ key, title, due }`, until the hold ends. */
export const seens = store(new Map());

const forget = (call) => {
  const left = new Map(seens.get());
  left.delete(call);
  seens.set(left);
};

// The turns whose Seen waits on its reply.
const seeing = new Set();

/**
 * Seen on a turn (docs/daemon/desk.md, Acknowledge): the daemon holds it for SEEN_HOLD_MS with its
 * `mark`, so it applies only to the alarm the person saw, and the reader moves on. The turn stays in
 * its band. Resolves true once it is held.
 */
export async function see(item, order, title) {
  const key = cardKey(item);
  // A second press while the first waits on its reply sends nothing.
  if (seeing.has(key)) return false;
  seeing.add(key);
  const call = crypto.randomUUID();
  const { status, body } = await post("/api/ack", { kind: item.kind, id: item.id, mark: item.mark, call, hold_ms: SEEN_HOLD_MS }).catch(() => ({ status: 0, body: {} })).finally(() => seeing.delete(key));
  if (status === 401) return refuse();
  noteOn(key, status === 200 ? null : writeRefusal(status, body, () => `Not marked seen: ${body.error || `the server answered ${status}`}.`));
  if (status !== 200) return false;
  const due = Date.now() + SEEN_HOLD_MS;
  seens.set(new Map(seens.get()).set(call, { key, title, due }));
  setTimeout(() => forget(call), SEEN_HOLD_MS + 1000);
  refresh();
  moveOn(key, order);
  return true;
}

/** Undo of a held Seen: the daemon withdraws it and the turn opens again. Resolves true once withdrawn. */
export async function unsee(call, key) {
  const { status, body } = await post(`/api/ack/${call}`, undefined, "DELETE").catch(() => ({ status: 0, body: {} }));
  if (status === 401) return refuse();
  if (status !== 200) {
    noteOn(key, status === 409 ? "Too late to undo: it is marked seen." : writeRefusal(status, body));
    forget(call);
    return false;
  }
  forget(call);
  // The turn never left its band, so the reader opens it before the read lands.
  backTo(key);
  refresh();
  return true;
}

// Holds a hand-over strip in this tab until its daemon hold ends: `calls` the asks' ids and calls it undoes.
function holdHandover(key, title, verb, calls) {
  const call = calls[0].call;
  const due = Date.now() + SEEN_HOLD_MS;
  seens.set(new Map(seens.get()).set(call, { key, title, due, verb, covers: calls.map((each) => each.call), undo: () => unhand(call, key, calls) }));
  setTimeout(() => forget(call), SEEN_HOLD_MS + 1000);
}

/**
 * Hands the open ask to its lead (docs/daemon/tools.md, Hand an ask to the lead), held for
 * SEEN_HOLD_MS with an Undo, and moves the reader on. Resolves true once it is held.
 */
export async function handOver(item, ask, order, title) {
  const key = cardKey(item);
  if (seeing.has(key)) return false;
  seeing.add(key);
  const call = crypto.randomUUID();
  const { status, body } = await post(`/api/asks/${encodeURIComponent(item.id)}/handover`, { revision: ask?.revision ?? item.revision, call, hold_ms: SEEN_HOLD_MS }).catch(() => ({ status: 0, body: {} })).finally(() => seeing.delete(key));
  if (status === 401) return refuse();
  noteOn(key, status === 200 ? null : writeRefusal(status, body, () => `Not handed over: ${body.error || `the server answered ${status}`}.`));
  if (status !== 200) return false;
  holdHandover(key, title, `Handed to ${item.lead}`, [{ id: item.id, call }]);
  refresh();
  moveOn(key, order);
  return true;
}

/**
 * Hands several asks over at once (`POST /api/handovers`), each held with one Undo for all of them.
 * `asks` are `{ item, ask }`. Resolves the daemon's reply, or `{ error }` when nothing was sent.
 */
export async function handMany(asks, from, lead) {
  const calls = asks.map(({ item, ask }) => ({ id: item.id, revision: ask?.revision ?? item.revision, call: crypto.randomUUID() }));
  const { status, body } = await post("/api/handovers", { asks: calls, hold_ms: SEEN_HOLD_MS }).catch(() => ({ status: 0, body: {} }));
  if (status === 401) return refuse();
  refresh();
  if (status !== 200) return { error: writeRefusal(status, body, () => `Not handed over: ${body.error || `the server answered ${status}`}.`) };
  const handed = new Set((body.handed ?? []).map((each) => String(each.id)));
  const held = calls.filter((each) => handed.has(String(each.id)));
  if (held.length) holdHandover(from, held.length === 1 ? "1 ask" : `${held.length} asks`, `Handed to ${lead}`, held);
  return { reply: { handed: body.handed ?? [], refused: body.refused ?? [], unknown: body.unknown ?? [], unsent: body.unsent ?? [] } };
}

/** Undo of a held hand-over: the daemon withdraws each one, and the page that sent them opens again. */
export async function unhand(call, key, calls) {
  const replies = await Promise.all(calls.map((each) => post(`/api/asks/${encodeURIComponent(each.id)}/handover/${each.call}`, undefined, "DELETE").catch(() => ({ status: 0, body: {} }))));
  if (replies.some((reply) => reply.status === 401)) return refuse();
  forget(call);
  const late = replies.filter((reply) => reply.status !== 200);
  if (late.length) noteOn(key, late.length === calls.length ? "Too late to undo: the lead has it." : `Too late to undo ${late.length} of ${calls.length}: the lead has them.`);
  if (late.length < calls.length) backTo(key);
  refresh();
  return !late.length;
}

/** Takes a handed ask back from its lead (`POST /api/asks/{id}/takeback`), until the lead answered. Resolves true once taken back. */
export async function takeBack(item, ask) {
  const key = cardKey(item);
  const { status, body } = await post(`/api/asks/${encodeURIComponent(item.id)}/takeback`, { revision: ask?.revision ?? item.revision }).catch(() => ({ status: 0, body: {} }));
  if (status === 401) return refuse();
  noteOn(key, status === 200 ? null : writeRefusal(status, body, () => `Not taken back: ${body.error || `the server answered ${status}`}.`));
  await refresh();
  return status === 200;
}
