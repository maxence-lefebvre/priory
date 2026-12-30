// Asks (DESIGN.md, Asks panel and Ask detail): the list by saved view and facets, an ask's detail in
// the drawer or alone on a phone, and the answer sheet. The first tap on an option arms it, and a
// second within ARM_MS sends it with the revision drawn. A draft outlives the page.
import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { ARM_MS, HOLD_MS, answerComments, answeredBy, byLine, heldOf, holdable, stillArmed, twoPresses, typedOption, threadOfAsk, undoNote, commentsNote, askHeading, dismissable, CHOICE_ONLY, optionKey, planCut, planLocked, planWait, press, routedMark, routedNote, runnerOf, runsCommand, approvesPlan, APPROVES_NOTE, seenAgo, sentNote, shrunkHead, snoozeShortcut, snoozed, writeLock, writeNote, writeShown } from "../asks.js";
import { acceptAsk, asked, cache, loadOlder, refresh } from "../data.js";
import { deckOf, pipsOf, plural } from "../desk.js";
import { pathOf, searchOf, where } from "../frame.js";
import { emptyDetail } from "../inbox.js";
import { keyOf } from "../queries.js";
import { go, history, hrefOf, replace, toHash } from "../router.js";
import { keepDrafts, keptDrafts } from "../keptdrafts.js";
import { keepOpen, keysHeld, plansHeldNote, unsent } from "../plandrafts.js";
import { onSignOut, post, refuse, session } from "../session.js";
import { answerWithout, broken, answeredWithout, failedPictures, fetching, fetchingPictures } from "../reads/pictures.js";
import { store } from "../store.js";
import { filtered, taskLabel } from "../tasks.js";
import { age, ago, clock, date, today } from "../times.js";
import { AskOption, Busy, keyOnce } from "../components/AskOption.jsx";
import { Icon, Tile } from "../components/Icon.jsx";
import { PageState, readError } from "../components/PageState.jsx";
import { Countdown } from "../components/Countdown.jsx";
import { IssueTitle } from "../components/TaskSections.jsx";
import { Linked, Time } from "../components/Text.jsx";
import { useAsks, useDesk, useStore, useTasks } from "../hooks/useData.js";
import { useKeptScroll } from "../hooks/useKeptScroll.js";
import { useOlder } from "../hooks/useOlder.js";
import { useMinute } from "../hooks/useScreen.js";
import { closePlanEdit } from "./Batch.jsx";
import { usePlace } from "./place.js";
import { LinkCards } from "../components/LinkCards.jsx";
import { reviewHref, reviewable } from "../review.js";
import { AskSections, CommandBlock, Recommended, RiskLine, RunnerNotes, useAskTask, useGoBatch } from "../components/AskSections.jsx";
import { Line1 } from "../components/Lists.jsx";
import { SEND_KEY, SendKbd, sendKey } from "../components/SendKey.jsx";

// What the page holds beyond the reads: the answer in flight, { id, text }; the option the first tap
// armed, { id, revision, text, at, timer }; each ask's draft, note and open write form; whether the
// answer sheet is open.
const EMPTY = () => ({ pending: null, armed: null, drafts: new Map(), notices: new Map(), writing: new Set(), sheet: false });
// A reload gives back each draft kept on the device, with its box open.
const keptWords = keptDrafts("answers");
export const answers = store({ ...EMPTY(), drafts: keptWords, writing: new Set(keptWords.keys()) });
keepDrafts("answers", answers, (value) => value.drafts);
const set = (part) => answers.set({ ...answers.get(), ...part });
onSignOut(() => {
  clearTimeout(answers.get().armed?.timer);
  answers.set(EMPTY());
});
const offline = () => Boolean(session.get().failed);
const NONE = [];
// The time a draw compares snoozes and leases with; useMinute draws the list again each minute.
const now = () => Date.now();

// The ask on screen, the asks its list shows, and the list it was opened from, as its detail drew them last.
let onScreen = { id: null, ask: null, listUrl: "/", picks: new Map() };

// Facets
// Each facet's key, label, an ask's values and the order the picker offers them. An ask with no
// band, such as an outside ask, shows under `none`, and so does an ask with no risk.
export const facetsOf = (list) => [
  ["band", "Band", (ask) => [ask.band ?? "none"], () => [...(list?.bands || []), "none"]],
  ["risk", "Risk", (ask) => (ask.risk?.length ? ask.risk : ["none"]), () => ["irreversible", "high", "medium", "low", "red", "yellow", "green", "none"]],
  ["runner", "Runner", (ask) => [ask.runner ?? "none"], null, (name) => ((list?.asks ?? NONE).some((ask) => ask.runner === name && !runnerOf(ask)) ? `${name} (here)` : name)],
];
const picksOf = (search) => {
  const found = new URLSearchParams(search);
  return new Map(facetsOf(null).map(([key]) => [key, found.get(key)]).filter(([, value]) => value));
};
const faceted = (asks, picks) => filtered(asks, picks, facetsOf(null));

/** The search of the list on screen: while an ask is open, the list keeps the one it was opened from. */
export function useListSearch() {
  const { at, href, trail } = usePlace();
  return at.ask ? searchOf(trail.listUrl) : searchOf(href);
}

// Rows
const RoutedTag = ({ ask }) => (routedMark(ask) ? <span className="tag routed">{routedMark(ask)}</span> : null);
// Only another runner's ask carries its runner. A phone row's tag keeps the name, in warn text while
// the runner is away, and says "last seen" on line 3.
const RunnerTag = memo(function RunnerTag({ ask, full = true }) {
  const away = seenAgo(ask, now(), age);
  if (!runnerOf(ask)) return null;
  return full ? <span className="tag runner">{`${runnerOf(ask)}${away ? `, ${away}` : ""}`}</span> : <span className={`tag runner ${away ? "t-warn" : ""}`}>{runnerOf(ask)}</span>;
});
const SentLine = memo(function SentLine({ ask }) {
  const note = sentNote(ask);
  return note ? <span className={note.refused ? "t-warn" : "t-action"}>{note.text}</span> : null;
});
const snoozedUntil = (ask) => `Snoozed until ${today(ask.snoozed_until) ? clock(ask.snoozed_until) : date(ask.snoozed_until)}`;

export const AskRow = memo(function AskRow({ ask, current }) {
  const options = ask.options || [];
  const line3 = ask.state === "answered" ? <span>Answered <b>{ask.answer}</b>{byLine(ask)}</span>
    : ask.state === "withdrawn" ? <span>{`Withdrawn${ask.withdrawn_why ? `: ${ask.withdrawn_why}` : ""}`}</span>
      : snoozed(ask, now()) ? <span><Icon name="clock" size="s15" />{snoozedUntil(ask)}</span>
        : sentNote(ask) ? <SentLine ask={ask} />
          : ask.recommendation ? <span>Recommends <b>{ask.recommendation}</b></span> : <span>{plural(options.length, "option")}</span>;
  const away = ask.state === "open" && !sentNote(ask) && seenAgo(ask, now(), age);
  return (
    <a className={`row ${ask.state !== "open" ? "past" : ""}${ask.changed ? " changed" : ""}`} href={`/asks/${ask.id}`} aria-current={current ? "true" : "false"}>
      {ask.changed ? <span className="sr">Changed. </span> : null}<Tile state={ask.state === "open" ? "ask" : ask.state} />
      <Line1 age={<span className="age"><Time iso={ask.state === "answered" && ask.answered_at ? ask.answered_at : ask.since} /></span>}><span className="mono">{taskLabel(ask.key)}</span><span>{ask.step}</span>{ask.command ? <span className="tag">Command</span> : null}<RunnerTag ask={ask} full={false} /><RoutedTag ask={ask} /></Line1>
      <span className="l2">{askHeading(ask)}</span>
      <span className="l3">{away ? <span className="t-warn">{`${runnerOf(ask)} ${away}`}</span> : null}{line3}</span>
      <span className="chev"><Icon name="chevron-right" size="s15" /></span></a>
  );
});

// Answers: each is the twin of a CLI verb, sent with the revision the page showed.
const listedNow = () => {
  const desk = cache.getQueryData(keyOf("desk"));
  const list = cache.getQueryData(keyOf("asks", asked.get()));
  if (!desk || !list) return [];
  return listedOpen(desk, list.asks, onScreen.picks);
};

/**
 * The open asks of the deck, in its order and the list's facets. An answer's reply stores its ask
 * before the desk reads again, so an ask the listing shows answered or withdrawn leaves at once.
 */
export const listedOpen = (desk, asks, picks) => {
  const byId = new Map(asks.map((ask) => [ask.id, ask]));
  const open = deckOf(desk).filter((item) => item.kind === "ask").map((item) => byId.get(item.id) ?? { ...item, question: item.question ?? item.what, options: [] });
  return faceted(open.filter((ask) => !ask.state || ask.state === "open"), picks);
};

/** The asks listing, with each plan comment's draft kept while its ask stays open. */
export const useAsksList = () => {
  const result = useAsks(useStore(asked));
  // A plan comment's draft goes with its ask once the list holds it closed.
  useEffect(() => keepOpen(result.data?.asks), [result.data]);
  useEffect(() => wordsRefused(result.data?.asks), [result.data]);
  return result;
};
const shownId = () => where(hrefOf(history.location)).ask;

// An answer leaves at once: a tapped option was already confirmed by its second tap, and Send is a
// deliberate press of its own. "Sending" shows only while the request is in flight.
// Resolves to the stored reply, else to nothing.
function answer(ask, text, written, run = false, hold = false) {
  disarm();
  if (answers.get().pending) return Promise.resolve(null);
  const notices = new Map(answers.get().notices);
  notices.delete(ask.id);
  // An open answer sheet stays while the answer sends, and after a refusal, so both show where the person pressed.
  set({ pending: { id: ask.id, text }, notices });
  return send(ask, text, written, run, hold);
}

/**
 * Sends a written answer, as Send does, held 5 s for Undo where a tapped option of the ask would be:
 * resolves to the stored reply, else to nothing. Words that answer an option a tap arms first arm
 * on the first press of Send too, and go on the second, within ARM_MS.
 */
export function writeAnswer(ask, text) {
  if (twoPresses(ask, text) && !stillArmed(answers.get().armed, ask, text, Date.now())) {
    arm({ id: ask.id, revision: ask.revision, text, at: Date.now() });
    const note = `These words answer ${typedOption(ask, text)}, which cannot be undone. Press Send again to send them.`;
    set({ notices: new Map(answers.get().notices).set(ask.id, note) });
    return Promise.resolve(null);
  }
  return answer(ask, text, true, false, holdsWords(ask, text));
}

// Words are held where a tapped option would be, unless the daemon refused a hold of them already.
const holdsWords = (ask, text) => holdable(ask, text) && !unheld.has(JSON.stringify([ask.id, ask.revision, true, text]));

/** The first tap on an option arms it; the second, within ARM_MS, sends it. */
function arm(armed) {
  disarm();
  set({ armed: { ...armed, timer: setTimeout(() => set({ armed: null }), ARM_MS) } });
}

function disarm() {
  const { armed } = answers.get();
  if (!armed) return;
  clearTimeout(armed.timer);
  set({ armed: null });
}

// The call id of each press: a resend of the same answer to the same revision carries it again,
// so the daemon stores it once. A stored answer forgets it.
const calls = new Map();
// The options of each revision the daemon would not hold: they arm first instead.
const unheld = new Set();
// When each held answer applies by this device's clock, which may run fast or slow of the server's:
// this tab's own from its send, any other from the time the server said was left when it was first read.
const deadlines = new Map();
// This tab's held answers by call id, oldest first, and how many Undo strips draw each: Z presses the newest one drawn.
const mine = store({ order: [], drawn: new Map() });
// What the last Undo took back, for a screen reader.
const tookBack = store("");
// This tab's held written answers by call id: the ask, the words, how many refusals the ask had
// then, and when to stop watching for a refusal at the deadline.
const heldWords = new Map();
// How long after its deadline a held answer's refusal still brings its words back.
const REFUSAL_MS = 60_000;
// The ask whose answer box takes the focus once it draws, with its words back in it.
let wordsFocus = null;
// The call whose Undo takes the focus once its strip draws: this tab's own one-tap answer.
let focusUndo = null;
// The ask and option that take the focus back once an Undo of this tab applies.
let focusOption = null;
// A page that changes leaves no focus to move.
history.subscribe(() => {
  focusUndo = null;
  focusOption = null;
  wordsFocus = null;
});
/** Goes to `href`, keeping the focus an Undo gives back to its option or its words: the Desk's strip undoes on another card. */
export function goKeepingFocus(href) {
  const kept = [focusOption, wordsFocus];
  go(href);
  [focusOption, wordsFocus] = kept;
}

/**
 * Puts written words back in ask `id`'s box, under `notice` if one is given, with the focus in it
 * once it draws: after an Undo, a failed send or a refusal. Words typed since are kept after them.
 */
function giveBack(id, text, notice) {
  const { drafts, writing, notices } = answers.get();
  const typed = drafts.get(id);
  const draft = !typed?.trim() || typed.trim() === text ? text : `${text}\n\n${typed}`;
  wordsFocus = id;
  set({ drafts: new Map(drafts).set(id, draft), writing: new Set(writing).add(id), ...(notice ? { notices: new Map(notices).set(id, notice) } : {}) });
}

/** Gives the focus to ask `id`'s answer box, with the caret after its words, once they came back. */
export function useWordsFocus(id) {
  useLayoutEffect(() => {
    if (wordsFocus !== id) return;
    const field = document.querySelector(`textarea[data-draft="${id}"]`);
    if (!field) return;
    wordsFocus = null;
    field.focus({ preventScroll: true });
    field.setSelectionRange?.(field.value.length, field.value.length);
  });
}

// A held answer the daemon refused at its deadline, as a read shows it: its words come back in the box.
function wordsRefused(asks) {
  if (!asks || !heldWords.size) return;
  const byId = new Map(asks.map((each) => [each.id, each]));
  for (const [call, held] of heldWords) {
    const now = byId.get(held.id);
    if (!now || now.pending?.call === call) continue;
    const refusal = (now.refused ?? []).slice(held.refusals).find((one) => one.by === "serve" && held.text.startsWith(one.answer));
    if (refusal) {
      heldWords.delete(call);
      const note = refusal.revision !== now.revision ? `The question changed. Read revision ${now.revision} and answer again.` : `Not sent: ${refusal.why}.`;
      if (now.state === "open") giveBack(held.id, held.text, note);
    } else if (now.state !== "open" || Date.now() > held.until) heldWords.delete(call);
  }
}
// The focus moves only from where the answer left it: the answered ask's own option or strip, or
// nowhere. A person who went on to type, or to another card's options, keeps the focus.
const focusFree = (id) => {
  const at = document.activeElement;
  return !at || at === document.body || at.closest?.("[data-ask]")?.getAttribute("data-ask") === String(id);
};

export const oneTap = (ask, option) => holdable(ask, option) && !unheld.has(JSON.stringify([ask.id, ask.revision, false, option]));

/** When a held answer applies, in this device's milliseconds. */
export const heldDue = (held) => deadlines.get(held.call) ?? held.until ?? Date.parse(held.due);

async function send(ask, text, written, run, hold) {
  const key = JSON.stringify([ask.id, ask.revision, written, text]);
  if (!calls.has(key)) calls.set(key, crypto.randomUUID());
  // Words a second press of Send confirmed go as the option, as its second tap sends it: the daemon refuses them as text.
  const body = { [written && !twoPresses(ask, text) ? "text" : "option"]: text, revision: ask.revision, call: calls.get(key) };
  if (run) body.run = true;
  if (hold) body.hold_ms = HOLD_MS;
  const at = Date.now();
  const sent = await write(ask, `/api/asks/${encodeURIComponent(ask.id)}/answer`, body, text);
  if (sent === null && written) {
    // Words the daemon would not hold go at once, as they did before any hold.
    unheld.add(key);
    calls.delete(key);
    return send(ask, text, written, run, false);
  }
  if (sent === null) {
    unheld.add(key);
    set({ pending: null, notices: new Map(answers.get().notices).set(ask.id, "This answer cannot be undone. Tap it again to send it.") });
    arm({ id: ask.id, revision: ask.revision, text, at: Date.now() });
    return null;
  }
  if (sent && hold) {
    deadlines.set(body.call, at + HOLD_MS);
    focusUndo = body.call;
    const { order, drawn } = mine.get();
    mine.set({ order: [...order.filter((call) => deadlines.get(call) > at), body.call], drawn });
    if (written) heldWords.set(body.call, { id: ask.id, text, refusals: sent.ask?.refused?.length ?? 0, until: at + HOLD_MS + REFUSAL_MS });
  }
  // A refused or lost answer keeps an open answer sheet, which shows its note.
  set(sent ? { pending: null, sheet: false } : { pending: null });
  // A written answer that did not go keeps its words in the box, which takes the focus back from Send.
  if (!sent && written && document.activeElement?.closest?.("form.writeform")) document.querySelector(`textarea[data-draft="${ask.id}"]`)?.focus({ preventScroll: true });
  if (!sent) return null;
  calls.delete(key);
  // A held answer stays on the ask's page with its Undo: moving on would hide it.
  if (hold && sent.ask) await acceptAsk(sent.ask);
  else await answered(ask, sent.ask);
  return sent;
}

/** After a stored answer: the reply's ask patches the lists, so the next ask opens without reading them again. */
export async function answered(ask, stored) {
  // The order holds the answered ask only until its reply patches the lists.
  const order = listedIds();
  if (stored) await acceptAsk(stored);
  next(ask, order);
}

// The reply's body once the daemon applied the write, else false: the reason shows on the ask and the draft stays.
// One write at a time: a second tap on Snooze or Dismiss while the first is in flight sends nothing.
let inFlight = false;
// A hold the daemon refused gives null: nothing was stored, and the answer arms instead.
async function write(ask, path, body, draft, method, note = writeNote) {
  if (inFlight) return false;
  inFlight = true;
  let reply;
  try {
    reply = await post(path, body, method);
  } catch {
    reply = { status: 0, body: { error: "the connection dropped" } };
  } finally {
    inFlight = false;
  }
  const { status, body: answered } = reply;
  const { drafts, notices, writing } = answers.get();
  const [nextDrafts, nextNotices, nextWriting] = [new Map(drafts), new Map(notices), new Set(writing)];
  if (status === 200 || status === 202) {
    nextDrafts.delete(ask.id);
    nextWriting.delete(ask.id);
    nextNotices.delete(ask.id);
    set({ drafts: nextDrafts, notices: nextNotices, writing: nextWriting });
    return answered;
  }
  if (status === 401) {
    refuse();
    return false;
  }
  if (status === 422 && body?.hold_ms) return null;
  if (draft) {
    nextDrafts.set(ask.id, draft);
    nextWriting.add(ask.id);
  }
  const fresh = answered.ask;
  if (status === 409 && fresh) await acceptAsk(fresh);
  nextNotices.set(ask.id, note(status, answered, age, ask));
  set({ drafts: nextDrafts, notices: nextNotices, writing: nextWriting });
  if ((status === 409 && fresh) || status === 504 || status === 0) refresh();
  return false;
}

const listedIds = () => listedNow().map((candidate) => candidate.id);

// After an answer, the ask after it in the order the page showed opens at once, or the list once
// none is left; the lists read again behind it.
function next(ask, before = listedIds()) {
  const { listUrl } = onScreen;
  // A failed read says so in the strip; nothing waits on it here.
  refresh().catch(() => {});
  if (shownId() !== String(ask.id)) return;
  const left = listedNow().filter((candidate) => candidate.id !== ask.id);
  const following = left.find((candidate) => before.indexOf(candidate.id) > before.indexOf(ask.id)) || left[0];
  go(following ? `/asks/${encodeURIComponent(following.id)}` : listUrl);
}

/** Snoozes the ask for `how.for`, until `how.tomorrow` o'clock, or ends its snooze with `how.clear`: resolves true once it applied. */
export async function snooze(ask, how) {
  const body = { kind: "ask", id: ask.id };
  if (how.clear) body.clear = true;
  else if (how.for) body.for = how.for;
  else {
    const at = new Date();
    at.setDate(at.getDate() + 1);
    at.setHours(how.tomorrow, 0, 0, 0);
    body.until = at.toISOString();
  }
  if (!(await write(ask, "/api/snooze", body, null))) return false;
  if (body.clear) await refresh();
  else next(ask);
  return true;
}

/** Dismisses the ask at the revision drawn: resolves true once it applied. */
export async function dismiss(ask) {
  if (!(await write(ask, `/api/asks/${encodeURIComponent(ask.id)}/dismiss`, { revision: ask.revision }, null))) return false;
  next(ask);
  return true;
}

/** Undo of the held answer on the ask: the daemon withdraws it, and a reply too late says it applied. Resolves true once withdrawn. */
export async function undo(ask) {
  const held = heldOf(ask);
  if (!held || answers.get().pending) return false;
  set({ pending: { id: ask.id, text: null } });
  // An undone call is spent: the same option's next tap is a new answer, under a new call id.
  for (const [key, call] of calls) if (call === held.call) calls.delete(key);
  const sent = await write(ask, `/api/asks/${encodeURIComponent(ask.id)}/answer/${held.call}`, undefined, null, "DELETE", undoNote);
  set({ pending: null });
  if (!sent) return false;
  const { order, drawn } = mine.get();
  mine.set({ order: order.filter((call) => call !== held.call), drawn });
  tookBack.set(`Took back ${held.answer} to “${askHeading(ask)}”.`);
  // Written words go back in the box, also after a reload, when only the strip knows them.
  const words = heldWords.get(held.call)?.text ?? (ask.options?.includes(held.answer) ? null : held.answer);
  heldWords.delete(held.call);
  if (words != null) giveBack(ask.id, words);
  else if (document.activeElement?.closest?.(".sent")) focusOption = [ask.id, held.answer];
  await acceptAsk(sent.ask);
  return true;
}

// The call of this tab's newest answer that an Undo strip draws and that is still held at `at`.
const lastCall = ({ order, drawn }, at) => order.findLast((call) => drawn.get(call) && deadlines.get(call) > at) ?? null;

/** Z: presses the Undo of this tab's newest answer still held on the page. Another tab's, a phone's or autopilot's is never this tab's. */
export function undoLast() {
  const call = lastCall(mine.get(), Date.now());
  const button = call ? document.querySelector(`.sent[data-call="${call}"] .btn`) : null;
  // Z presses Undo as a hand does: the focus on it, so the option it takes back gets the focus.
  button?.focus();
  button?.click();
}

// An Undo strip of `call` on the page, while it draws.
function useDrawn(call) {
  useEffect(() => {
    const count = (by) => {
      const { order, drawn } = mine.get();
      mine.set({ order, drawn: new Map(drawn).set(call, (drawn.get(call) ?? 0) + by) });
    };
    count(1);
    return () => count(-1);
  }, [call]);
}

/** The last Undo's words, for a screen reader: mounted while the page draws, so it speaks after its strip went. */
export const TookBack = memo(function TookBack() {
  return <p className="sr" role="status">{useStore(tookBack)}</p>;
});

// A press of an option, by its index: the detail's, the bar's, the sheet's, the cards' and the keys' own.
// An option that can be undone sends on the first press, held 5 s; any other arms first.
// Resolves to the stored reply once an answer was sent and stored, else to nothing.
export function pressOption(ask, index, off) {
  if (off || answers.get().pending) return Promise.resolve(null);
  const option = ask.options[index];
  if (oneTap(ask, option)) return answer(ask, option, false, false, true);
  const pressed = press(answers.get().armed, ask, option, Date.now());
  if (pressed.send) return answer(ask, pressed.send.text, false, pressed.send.run);
  if (pressed.arm) arm(pressed.arm);
  return Promise.resolve(null);
}

// A control of the detail: nothing acts while an answer is in flight or on a disabled one.
const acting = (off, run) => (event) => {
  if (off || answers.get().pending) return;
  run(event);
};

// The draft field takes focus once Write an answer opens it. A field the layout moves, as a rotation
// does, takes back its focus and selection.
let focusDraft = false;
let movedDraft = null;
function startWriting(ask) {
  focusDraft = true;
  set({ writing: new Set(answers.get().writing).add(ask.id) });
}
function keepDraft(field) {
  if (focusDraft || (movedDraft && document.activeElement === document.body)) {
    field.focus({ preventScroll: true });
    if (movedDraft) field.setSelectionRange(...movedDraft);
  }
  focusDraft = false;
  movedDraft = null;
  return () => {
    if (document.activeElement === field) movedDraft = [field.selectionStart, field.selectionEnd, field.selectionDirection];
  };
}

const typeDraft = (ask, text) => set({ drafts: new Map(answers.get().drafts).set(ask.id, text) });

// Whether `node` draws, and some of it is on the screen.
const inView = (node) => {
  if (!node || node.checkVisibility?.() === false) return false;
  const box = node.getBoundingClientRect();
  return box.height > 0 && box.bottom > 0 && box.top < innerHeight;
};

// A held key says why: the comment box, or the line that holds the words, comes on screen with a note.
function sayHeld() {
  plansHeldNote.set(true);
  const holder = () => document.querySelector(".cform, [data-plan-keys], .gonedraft");
  if (inView(holder())) return;
  if (holder()?.checkVisibility?.() === false || !holder()) toHash("#plan");
  globalThis.requestAnimationFrame?.(() => holder()?.scrollIntoView({ block: "center" }));
}

/**
 * Whether no shortcut acts on `event`: a plan comment's field is away and the key is a character, or
 * a comment on the ask's plan holds unsent words, wherever the focus is. Tab still moves the focus.
 */
export function asksHeld(event) {
  const id = shownId() ?? null;
  if (event.key.length === 1 && keysHeld(id)) return true;
  if (event.key === "Tab" || !unsent(id)) return false;
  if (event.key.length === 1 || event.key === "Enter" || event.key === "Escape") sayHeld();
  return true;
}

/** L puts the ask on screen off for 1 h, as Later on the Desk does, T opens its task, Z undoes this tab's last held answer, 1 to 9 press its options. Never inside an input. */
export function asksKey(event) {
  const ask = onScreen.id !== null && onScreen.id === shownId() ? onScreen.ask : null;
  if (shownId() && (event.key === "z" || event.key === "Z")) {
    if (!event.repeat) undoLast();
  } else if (shownId() && (event.key === "l" || event.key === "L")) {
    const body = ask && !offline() && !answers.get().pending && snoozeShortcut(ask, Date.now());
    if (body) snooze(ask, { for: body.for });
  } else if (shownId() && (event.key === "t" || event.key === "T")) {
    document.querySelector('.ask [data-action="ask-task"]')?.click();
  } else if (shownId() && /^[1-9]$/.test(event.key)) {
    const index = optionKey(event);
    if (index !== null) document.querySelector(`.opts:not(.card-opts) .opt[data-answer="${index}"]`)?.click();
  } else return false;
  return true;
}

// The detail
const RAN = {
  running: "The command runs.",
  done: "The command ran: exit 0.",
  failed: "The command failed",
  uncertain: "Priory stopped while this ran. Check the target before you act on it.",
};

const Ran = memo(function Ran({ ran }) {
  if (!ran) return null;
  const text = ran.status === "failed" ? `${RAN.failed}: ${ran.error}.` : RAN[ran.status] || ran.status;
  return <p className={ran.status === "uncertain" ? "warnline" : "note"} role="status"><Icon name="terminal" size="s15" /><span>{text}</span></p>;
});

// An armed option: what the second tap does, the option, and the ring that drains over ARM_MS.
const ArmedLabel = ({ option, runs, at }) => <><span><small>{`Tap again to ${runs ? "run" : "send"}`}</small>{`Confirm: ${option}`}<small>{`This press lapses in ${ARM_MS / 1000} s`}</small></span><Countdown at={at} /></>;

// The loading state of the pressed option or button, on it, beside its readable label (DESIGN.md, Ask states).

const armedOn = (armed, ask) => (armed?.id === ask.id && armed.revision === ask.revision ? armed : null);

// One button per option, as the detail and the answer sheet draw them. An armed command option also shows its command.
const OptionList = memo(function OptionList({ ask, wide, locked, bound }) {
  const { pending: held, armed: armedAny } = useStore(answers);
  const pending = held?.id === ask.id ? held : null;
  const armed = armedOn(armedAny, ask);
  const takes = useShownGuard(optionsShown(ask, false));
  return (ask.options || []).map((option, i) => {
    const recommended = option === ask.recommendation;
    const runs = runsCommand(ask, option);
    const chosen = pending?.text === option;
    const on = armed?.text === option;
    const button = <AskOption key={i} option={option} index={i} recommended={recommended} approves={approvesPlan(ask, option)} runs={runs} sending={chosen} armed={on} off={Boolean(locked || pending)} label={on ? <ArmedLabel option={option} runs={runs} at={armed.at} /> : undefined} hint={wide ? i + 1 : null} describedBy={locked ? "answer-locked" : undefined} onPress={(event) => takes(event) && pressOption(ask, i, Boolean(locked))} />;
    return on && runs ? [button, <CommandBlock key={`${i}cmd`} ask={ask} note={bound} />] : button;
  });
});

// After an Undo of this tab, the option it withdrew takes the focus back in `group`, wherever the options draw.
function useUndoneFocus(ask, group, kept) {
  useLayoutEffect(() => {
    if (kept || focusOption?.[0] !== ask.id) return;
    if (focusFree(ask.id)) group.current?.querySelector(`[data-answer="${ask.options.indexOf(focusOption[1])}"]`)?.focus();
    focusOption = null;
  });
}

// The detail's and the sheet's options, as one group.
const OptionGroup = memo(function OptionGroup({ ask, wide, locked, bound }) {
  const group = useRef(null);
  useUndoneFocus(ask, group, false);
  return <div ref={group} className="opts" role="group" aria-label="Options" data-ask={ask.id}><OptionList ask={ask} wide={wide} locked={locked} bound={bound} /></div>;
});

/** Leaving a card disarms its ask, so opening that ask never finds an option armed by the card. */
function leaveCard(id) {
  if (answers.get().armed?.id === id) disarm();
}

// The answer the daemon holds on the ask, on every tab that shows it: the answer, the ask it answers
// when `named`, the seconds left, and Undo, offered until the server says the answer applied.
const Held = memo(function Held({ ask, held, named, onUndone }) {
  const { pending } = useStore(answers);
  const [, tick] = useState(0);
  const due = heldDue(held);
  const left = Math.ceil((due - now()) / 1000);
  useEffect(() => {
    if (left <= 0) return undefined;
    const timer = setTimeout(() => tick((n) => n + 1), Math.min(1000, due - Date.now()));
    return () => clearTimeout(timer);
  });
  const button = useRef(null);
  useEffect(() => {
    if (focusUndo !== held.call) return;
    focusUndo = null;
    if (focusFree(ask.id)) button.current?.focus();
  }, [held.call, ask.id]);
  // A hold that ends with the focus on Undo leaves it on the dock, on no option of the next ask.
  useLayoutEffect(() => {
    const node = button.current;
    return () => {
      if (document.activeElement !== node || focusOption) return;
      const dock = node.closest(".tdock, .deck");
      globalThis.requestAnimationFrame?.(() => {
        if (document.activeElement === document.body) dock?.focus({ preventScroll: true });
      });
    };
  }, []);
  useDrawn(held.call);
  const z = lastCall(useStore(mine), now()) === held.call;
  const busy = pending?.id === ask.id ? "true" : undefined;
  return (
    <div className="sent" data-ask={ask.id} data-call={held.call}><span><b>Answered</b>{` ${clipWords(held.answer)}`}{named ? <> to <q>{askHeading(ask)}</q></> : null}{". "}<span aria-hidden="true">{left > 0 ? `Sends in ${left} s.` : "Sending…"}</span></span>
      <button ref={button} type="button" className="btn" aria-disabled={busy} aria-busy={busy} aria-keyshortcuts={z ? "Z" : undefined} onKeyDown={keyOnce} onClick={() => undo(ask).then((undone) => undone && onUndone?.(ask))}><Countdown at={due - HOLD_MS} ms={HOLD_MS} />Undo{z ? <kbd>Z</kbd> : null}</button></div>
  );
});

// Long written words show their start on the strip; the live region says them all.
const STRIP_CHARS = 120;
const clipWords = (text) => (text.length > STRIP_CHARS ? `${text.slice(0, STRIP_CHARS - 1).trimEnd()}…` : text);

// Stays mounted, so a screen reader hears a held answer arrive and go.
const HeldNote = ({ held }) => <p className="sr" role="status">{held ? `Answered ${held.answer}. Undo before it sends.` : ""}</p>;

/** The answer the daemon holds on `ask`, named, with Undo, and why its last write did not apply: the Desk's strip once its card moved on. */
export const HeldAnswer = memo(function HeldAnswer({ ask, onUndone }) {
  const held = heldOf(ask);
  return <><HeldNote held={held} />{held ? <Held ask={ask} held={held} named onUndone={onUndone} /> : null}<AskNotice id={ask.id} /></>;
});

/** A held answer's strip in place of the options, else `options`, under the live region. */
const HeldOr = ({ ask, named, children }) => {
  const held = heldOf(ask);
  return <><HeldNote held={held} />{held ? <Held ask={ask} held={held} named={named} /> : children}</>;
};

/**
 * How long options that take another ask's place, or a new revision's, ignore taps and keys: a
 * double tap's second tap lands within about 300 ms, and a key repeats from about 500 ms, while a
 * person who reads a new question takes longer than 600 ms to choose.
 */
export const SHOWN_MS = 600;

/** Whether a tap at `at` counts on options first shown at `shownAt`: one within SHOWN_MS is a double tap's second, or a held key's. */
export const takesTap = (shownAt, at) => at - shownAt >= SHOWN_MS;

/** What options show, so a new ask, revision or option list, or options back from a held answer, start the guard again. */
export const optionsShown = (ask, held) => JSON.stringify([ask.id, ask.revision, ask.options, held]);

/**
 * Whether a tap counts on what `shown` names: none until the first frame that draws it, and
 * then none for SHOWN_MS. A slow phone that draws late so moves the guard with the draw.
 */
export function useShownGuard(shown) {
  const drawn = useRef([]);
  // A frame for an older `shown` comes first and names it, so it sets nothing that counts.
  useEffect(() => void requestAnimationFrame(() => (drawn.current = [shown, now()])), [shown]);
  // The tap's own time: one queued behind a slow phone's work keeps the time of the finger, not of its handler.
  return (event) => drawn.current[0] === shown && takesTap(drawn.current[1], now() - performance.now() + event.timeStamp);
}

/** Why the last write to ask `id` did not apply, as the ask's note; in a task's thread, on its entry once it leaves the dock. */
export const AskNotice = memo(function AskNotice({ id }) {
  const notice = useStore(answers).notices.get(id);
  return notice ? <p className="warnline" role="status">{notice}</p> : null;
});

/**
 * The options of an ask on a Desk card or in a task's answer bar (DESIGN.md, Desk and Task
 * detail): as everywhere, an answer that can be undone sends on one tap, and the daemon holds it
 * 5 s for Undo; any other arms on the first tap and sends on the second. New options take no tap for SHOWN_MS. `onAnswered` hears each answer stored. Without `notice`, the place
 * that draws the card shows the ask's notice itself, so it outlives the card. `locked` disables
 * them, and an armed command option shows its command with `bound`: in a dock (`fit`) above the
 * options, so none moves, else under the armed one. A `fit` row too narrow for every option turns
 * into a column, and `wraps` wraps it onto more lines instead.
 */
export const CardOptions = memo(function CardOptions({ ask, label = "Options", named = false, notice = true, locked = null, bound = "", fit = false, wraps = false, onSend, onAnswered }) {
  // Offline disables the options.
  useStore(session);
  const id = ask.id;
  useEffect(() => () => leaveCard(id), [id]);
  const { pending: held, armed: armedAny } = useStore(answers);
  const pending = held?.id === ask.id ? held : null;
  const armed = armedOn(armedAny, ask);
  const away = offline();
  const off = away || Boolean(locked);
  // Every place that offers the options shows a held answer instead, with its Undo.
  const kept = heldOf(ask);
  const group = useRef(null);
  useUndoneFocus(ask, group, kept);
  const takes = useShownGuard(optionsShown(ask, Boolean(kept)));
  const shape = useColumn(fit && !wraps ? group : null, ask, Boolean(kept));
  // The box of the option last tapped: armed, it keeps that box, so the second tap lands on it.
  const [tapped, setTapped] = useState(null);
  const tap = (i, event) => {
    if (!takes(event)) return;
    const { width, height } = event.currentTarget.getBoundingClientRect();
    setTapped({ i, box: { width, height } });
    if (!off && !held) onSend?.(ask);
    pressOption(ask, i, off).then((stored) => stored && onAnswered?.(ask, stored));
  };
  const layout = fit ? ` fit${shape.column ? " column" : ""}${wraps ? " wrap" : ""}` : "";
  const command = armed && runsCommand(ask, armed.text) ? <CommandBlock key="cmd" ask={ask} note={bound} scrolls={fit} /> : null;
  const options = <div ref={group} className={`opts card-opts${layout}`} style={shape.cap ? { maxHeight: shape.cap } : undefined} role="group" aria-label={label} data-ask={ask.id}>{ask.options.map((option, i) => {
    const on = armed?.text === option;
    const recommended = option === ask.recommendation;
    const runs = runsCommand(ask, option);
    const twice = !oneTap(ask, option);
    // In a dock the star says recommended and the digit is the key; an option that takes two taps says so before the first.
    const note = fit ? [twice && "Tap twice", approvesPlan(ask, option) && APPROVES_NOTE, runs && "Runs a command"].filter(Boolean).join(". ")
      : [recommended && "Recommended", approvesPlan(ask, option) && APPROVES_NOTE, runs && "Runs a command", twice && "Tap twice"].filter(Boolean).join(". ");
    const armedLabel = !on ? undefined : fit ? <KeptLabel option={option} runs={runs} at={armed.at} /> : <ArmedLabel option={option} runs={runs} at={armed.at} />;
    const button = <AskOption key={i} option={option} index={i} recommended={recommended} filled={fit && recommended && !twice && pipsOf(ask.confidence) >= 2} twice={fit && twice} note={note} runs={runs} sending={pending?.text === option} armed={on} off={off || Boolean(held)} box={fit && on && tapped?.i === i ? tapped.box : undefined} hint={fit && i < 9 ? i + 1 : null} label={armedLabel} onPress={(event) => tap(i, event)} />;
    // Always an array: a change of shape would remount the button, and drop its focus.
    return [button, on && !fit ? command : null];
  })}</div>;
  return (
    <>
      <HeldOr ask={ask} named={named}>{fit ? <>{command}<div className={`optrow${shape.column ? " column" : ""}`}>{options}</div></> : options}</HeldOr>
      {away ? <p className="note"><Icon name="unplug" size="s15" /><span>Reconnect to answer.</span></p> : null}
      {notice ? <AskNotice id={ask.id} /> : null}
      {kept || !notice ? null : <a className="ghost notelink" href={`/asks/${encodeURIComponent(ask.id)}`}>Answer with a note…</a>}
    </>
  );
});

// An armed option in a dock keeps its words and its box: the ring takes the star's place, and the second tap's words the note's.
const KeptLabel = ({ option, runs, at }) => <><Countdown at={at} /><span><span className="clip">{option}</span><small className="clip">{`Tap again to ${runs ? "run" : "send"}`}</small><span className="sr">{` Confirm: ${option}. This press lapses in ${ARM_MS / 1000} s.`}</span></span></>;

/**
 * Whether the options in `group` stand in a column, as they do once their one row overflows, and
 * the column's height: a column taller than half the reader, the dock's parent, less the rest of
 * the dock, stops halfway through an option, so a person sees there is more. It measures again on
 * a new size of the reader, ask, revision or option list, and never on a refresh of the same ask.
 * A null `group` measures nothing.
 */
function useColumn(group, ask, held) {
  const [shape, setShape] = useState(NO_COLUMN);
  useLayoutEffect(() => {
    const row = group?.current;
    if (!row) return undefined;
    const dock = row.closest(".tdock") ?? row.parentElement;
    const reader = dock.parentElement;
    const check = () => {
      row.classList.remove("column");
      row.parentElement.classList.remove("column");
      row.style.removeProperty("max-height");
      const column = row.scrollWidth > row.clientWidth + 1;
      row.classList.toggle("column", column);
      row.parentElement.classList.toggle("column", column);
      // A reader taller than the screen, as in a story's frame, counts only what shows.
      const cap = column ? cutAt(row, Math.min(reader.clientHeight, innerHeight) / 2 - (dock.offsetHeight - row.offsetHeight)) : null;
      if (cap) row.style.setProperty("max-height", `${cap}px`);
      setShape((last) => (last.column === column && last.cap === cap ? last : { column, cap }));
    };
    check();
    // It checks in the next frame, so the class it sets resizes nothing while the observer delivers.
    let size = null;
    let frame = 0;
    const watch = new ResizeObserver(([entry]) => {
      const next = `${entry.contentRect.width}x${entry.contentRect.height}`;
      if (next === size) return;
      const first = size === null;
      size = next;
      if (first) return;
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(check);
    });
    watch.observe(reader);
    return () => {
      cancelAnimationFrame(frame);
      watch.disconnect();
    };
  }, [group, ask.id, ask.revision, ask.options, held]);
  return shape;
}
const NO_COLUMN = { column: false, cap: null };

// The height of a column of options that fits `room` and ends halfway through an option, or null when all fit.
function cutAt(column, room) {
  if (column.scrollHeight <= room) return null;
  const top = column.getBoundingClientRect().top - column.scrollTop;
  const halves = [...column.children].map((option) => {
    const box = option.getBoundingClientRect();
    return Math.round(box.top - top + box.height / 2);
  });
  return halves.filter((half) => half <= room).at(-1) ?? halves[0];
}

const CutNote = memo(function CutNote({ ask, task }) {
  const cut = planCut(ask, task);
  return cut ? <p className="note warn"><Icon name="file-text" size="s15" /><span>{cut}</span></p> : null;
});

// Why an ask's options are disabled: offline, or an ask whose plan is not read yet for this
// revision, so no answer approves a plan the page did not show.
function lockOf(ask, task, batch) {
  if (offline()) return "offline";
  if (planLocked(ask, task, batch)) return "plan";
  return failedPictures(ask, task) || fetchingPictures(ask, task) ? "pictures" : null;
}

// What a lock of the options shows them as: offline, the options say so themselves.
const optionsLock = (locked) => (locked === "offline" ? null : locked);

/** Reads the pictures that failed, so the options lock and open as they do. */
const usePictureFails = () => {
  useStore(broken);
  useStore(fetching);
  useStore(answeredWithout);
};

const LockedNote = memo(function LockedNote({ ask, task, locked, error, id }) {
  if (locked === "offline") return <p className="note" id={id}><Icon name="unplug" size="s15" /><span>Reconnect to answer.</span></p>;
  if (locked === "pictures") {
    const failed = failedPictures(ask, task);
    if (!failed) {
      const coming = fetchingPictures(ask, task);
      return (
        <p className="note" id={id}><Icon name="hourglass" size="s15" />
          <span>{`${coming === 1 ? "A picture" : `${coming} pictures`} of this ask ${coming === 1 ? "is" : "are"} still on the way. Wait, or answer without ${coming === 1 ? "it" : "them"}.`}</span>
          <button type="button" className="ghost" onClick={() => answerWithout(ask)}>Answer without {coming === 1 ? "it" : "them"}</button></p>
      );
    }
    return (
      <p className="note" id={id}><Icon name="triangle-alert" size="s15" />
        <span>{`${failed === 1 ? "A picture" : `${failed} pictures`} of this ask did not load. Retry above, or answer without ${failed === 1 ? "it" : "them"}.`}</span>
        <button type="button" className="ghost" onClick={() => answerWithout(ask)}>Answer without {failed === 1 ? "it" : "them"}</button></p>
    );
  }
  if (locked) return <p className="note" id={id}><Icon name="layers" size="s15" /><span>{planWait(ask, error)}</span></p>;
  return <CutNote ask={ask} task={task} />;
});

// The answer bar shows once the options scroll away; only options scrolled past shrink the header.
function showBar(part, { bar: shown, shrunk }) {
  const bar = part.current?.querySelector(".abar");
  if (bar) bar.hidden = !shown;
  part.current?.querySelector(".ahead:has(.aq)")?.classList.toggle("shrunk", shrunk);
}
function useBar(part, scroll, ready) {
  const state = useRef({ bar: false, shrunk: false });
  useEffect(() => {
    const options = scroll.current?.querySelector(".opts");
    if (!options) return undefined;
    const observer = new IntersectionObserver(([entry]) => {
      state.current = { bar: !entry.isIntersecting, shrunk: !entry.isIntersecting && entry.boundingClientRect.bottom <= (entry.rootBounds?.top ?? 0) };
      showBar(part, state.current);
    }, { root: scroll.current });
    observer.observe(options);
    return () => observer.disconnect();
  }, [part, scroll, ready]);
  // A bar drawn again keeps the place the options left it in.
  useLayoutEffect(() => showBar(part, state.current));
}

const Nav = ({ to, label, name }) => (to
  ? <a className="iconbtn" href={`/asks/${to.id}`} aria-label={label}><Icon name={name} size="s20" /></a>
  : <span className="iconbtn" role="link" aria-disabled="true" aria-label={label}><Icon name={name} size="s20" /></span>);

// The answer sheet (DESIGN.md, Answer while reading): every option of the ask on screen, opened by the bar's "N options".
const sheet = () => document.getElementById("answer");
// The task key opens the task's page, or, for another runner's task, the Tasks list searched for it.
const TaskKey = ({ ask, owner }) => {
  const label = taskLabel(ask.key);
  if (ask.task == null) return <span className="mono">{label}</span>;
  return owner
    ? <a className="mono" data-action="ask-task" href={`/tasks?q=${encodeURIComponent(label)}`} title={`${label} on ${owner}`}>{label}</a>
    : <a className="mono" data-action="ask-task" href={`/tasks/${ask.task}`} title={`task ${ask.task}`}>{label}</a>;
};

const AnswerSheet = memo(function AnswerSheet({ ask, task, locked, bound }) {
  const { sheet: open, pending, notices } = useStore(answers);
  // The sheet stays while its answer is sending, so the pressed option shows it, and after a
  // refusal, so its note shows where the person pressed.
  const shown = open && ask.state === "open" && (!pending || pending.id === ask.id);
  const notice = notices.get(ask.id);
  useEffect(() => {
    const dialog = sheet();
    const closed = () => set({ sheet: false });
    const outside = (event) => { if (event.target === dialog) dialog.close(); };
    dialog.addEventListener("close", closed);
    dialog.addEventListener("click", outside);
    return () => {
      dialog.removeEventListener("close", closed);
      dialog.removeEventListener("click", outside);
      // The close listener is gone, so clear the store here, or the next ask opens the sheet unasked.
      set({ sheet: false });
      if (dialog.open) dialog.close();
    };
  }, []);
  // Closes itself once the ask is answered.
  useLayoutEffect(() => {
    const dialog = sheet();
    if (shown && !dialog.open) dialog.showModal();
    if (!shown && dialog.open) dialog.close();
  }, [shown]);
  if (!shown) return null;
  return createPortal(
    <>
      <div className="shead"><h2 id="answer-title">{`Answer ask #${ask.id}`}<small>{`revision ${ask.revision}`}</small></h2><button type="button" className="iconbtn" aria-label="Close" onClick={() => sheet().close()}><Icon name="x" size="s20" /></button></div>
      {notice ? <p className="warnline" role="status">{notice}</p> : null}
      <HeldOr ask={ask}><OptionGroup ask={ask} wide={false} locked={locked} bound={bound} /></HeldOr><CutNote ask={ask} task={task} />
    </>,
    sheet(),
  );
});

/** The Desk card's scroll part for `ask`: what the ask's page shows under its question, from the same parts. */
export const AskPanel = memo(function AskPanel({ ask, by = null, sure = null }) {
  const { data: task, error: taskError } = useAskTask(ask);
  const { batch, read, error: batchError } = useGoBatch(ask);
  const owner = runnerOf(ask);
  const notes = <><LinkCards links={ask.links} heading="Open these before you answer" /><RunnerNotes ask={ask} owner={owner} /></>;
  return (
    <div id="card-why">
      {sentNote(ask) ? <p className="sentline"><SentLine ask={ask} /></p> : null}
      {routedNote(ask) ? <p className="routednote"><Icon name="corner-down-right" size="s15" />{routedNote(ask)}</p> : null}
      <RiskLine ask={ask} /><Recommended ask={ask} card />
      <AskSections ask={ask} task={task} taskError={taskError} batch={batch} batchRead={read} batchError={batchError} card by={by} sure={sure} notes={notes} />
    </div>
  );
});

/**
 * The dock of a Desk card or a task's page for `ask`: every option, one tap for an answer the daemon
 * can hold and two for the rest, locked until its plan is read, and the comments that go with the
 * answer. `named` and `notice` pass to `CardOptions`.
 */
export const AskDock = memo(function AskDock({ ask, named = false, notice = false, fit = false, lead = null, tail = null, onSend, onAnswered }) {
  const { data: task, error: taskError } = useAskTask(ask);
  const { read, error: batchError } = useGoBatch(ask);
  usePictureFails();
  const locked = lockOf(ask, task, read);
  if (!ask.options?.length) return fit && (lead || tail) ? <div className="drow">{lead}<span className="drowgap" />{tail}</div> : null;
  const owner = runnerOf(ask);
  const bound = `${owner ? `Runs on ${owner}. ` : ""}Bound to revision ${ask.revision}.`;
  const comments = commentsNote(answerComments(ask, task));
  // In the reader the options share one row with what `lead` and `tail` hold: the list on a phone, then the other acts.
  const options = <CardOptions key={`${ask.id}:${ask.revision}`} ask={ask} fit={fit} named={named} notice={notice} locked={optionsLock(locked)} bound={bound} label={`Options for ${askHeading(ask)}`} onSend={onSend} onAnswered={onAnswered} />;
  return (
    <>
      {fit ? <div className="drow">{lead}{options}{tail}</div> : options}
      <LockedNote ask={ask} task={task} locked={optionsLock(locked)} error={(ask.approves_plan ? taskError : batchError)?.message} />
      {comments ? <p className="note" role="status"><Icon name="corner-down-right" size="s15" /><span>{comments}</span></p> : null}
    </>
  );
});

const AskBody = memo(function AskBody({ ask, id, wide, compact, list, listUrl, listed, part }) {
  useMinute();
  // Offline locks the options.
  useStore(session);
  const { pending: held, armed: armedAny, notices, writing, drafts } = useStore(answers);
  const { data: task, error: taskError } = useAskTask(ask);
  const { batch, read: batchRead, error: batchError } = useGoBatch(ask);
  usePictureFails();
  const scroll = useKeptScroll(`ask ${wide} ${compact} ${id}`);
  useWordsFocus(ask.id);
  const pending = held?.id === ask.id ? held : null;
  const armed = armedOn(armedAny, ask);
  const owner = runnerOf(ask);
  const locked = lockOf(ask, task, batchRead);
  const planError = (ask.approves_plan ? taskError : batchError)?.message;
  const bound = `${owner ? `Runs on ${owner}. ` : ""}Bound to revision ${ask.revision}.`;
  const options = ask.options || [];
  const at = listed.findIndex((candidate) => String(candidate.id) === id);
  const back = [listUrl, where(pathOf(listUrl)).here === "history" ? "History" : list === "asks" ? "Asks" : "Desk"];
  const shrunk = shrunkHead(ask);
  const notice = notices.get(ask.id);
  const away = seenAgo(ask, now(), age);
  const sent = sentNote(ask);
  const editable = Boolean(batch) && ask.state === "open" && batch.state === "asked" && !locked;
  // A new revision is a new question: a tap armed on the old one must not run it.
  useEffect(() => {
    const { armed: now } = answers.get();
    if (now && (now.id !== ask.id || now.revision !== ask.revision)) disarm();
  }, [ask.id, ask.revision]);
  // A resize moves the options in or out of the scroll.
  // A held answer takes the options away, and an Undo brings them back.
  useBar(part, scroll, `${wide} ${options.length} ${Boolean(heldOf(ask))}`);
  const barTakes = useShownGuard(optionsShown(ask, Boolean(heldOf(ask))));
  const header = (
    <div className="ahead">
      {wide
        ? <span className="ctx"><Tile state="ask" size="sm" /><span>ask <span className="mono">{`#${ask.id}`}</span></span><span>{`revision ${ask.revision}`}</span><span><Time iso={ask.since} /></span></span>
        : <><a className="back" href={back[0]} aria-label={back[1]}><Icon name="chevron-left" size="s22" /><span>{back[1]}</span></a><span className="aq" aria-hidden="true"><b>{shrunk.question}</b><small>{shrunk.place}</small></span></>}
      {at >= 0 ? <span className="pos num">{at + 1}<span>{`/${listed.length}`}</span></span> : <span className="sp" />}
      <Nav to={listed[at - 1]} label="Previous ask" name="chevron-up" /><Nav to={listed[at + 1]} label="Next ask" name="chevron-down" />
      {wide ? <a className="iconbtn" href={back[0]} aria-label="Close"><Icon name="x" size="s20" /></a> : null}</div>
  );
  const commentsLine = commentsNote(answerComments(ask, task));
  const commented = commentsLine ? <p className="note" role="status"><Icon name="corner-down-right" size="s15" /><span>{commentsLine}</span></p> : null;
  const shown = writeShown(writing.has(ask.id), writeLock(ask, locked), Boolean(pending));
  const choiceOnly = !locked && writeLock(ask, locked) === "choice";
  const busy = pending ? "true" : "false";
  const submit = (event) => {
    event.preventDefault();
    const text = (answers.get().drafts.get(ask.id) || "").trim();
    if (text && writeShown(answers.get().writing.has(ask.id), writeLock(ask, lockOf(ask, task, batchRead)), Boolean(answers.get().pending)) === "form") writeAnswer(ask, text);
  };
  const writeForm = shown === "form"
    ? <form className="writeform" onSubmit={submit}><label className="sr" htmlFor="draft">Your answer</label><textarea id="draft" name="text" rows="3" ref={keepDraft} data-draft={ask.id} value={drafts.get(ask.id) || ""} onKeyDown={sendKey} onChange={(event) => typeDraft(ask, event.target.value)} /><button type="submit" className="btn primary" {...SEND_KEY} aria-disabled={pending ? "true" : undefined} aria-busy={pending ? "true" : undefined}>{pending ? <><Busy />Sending…</> : <>Send<SendKbd /></>}</button></form>
    : <button type="button" className="ghost write" aria-disabled={shown === "disabled" ? "true" : "false"} aria-describedby={choiceOnly ? "write-locked" : undefined} onClick={acting(shown === "disabled", () => startWriting(ask))}><Icon name="pencil" size="s15" />Write an answer</button>;
  const snoozeButtons = !ask.task || owner || locked === "offline" ? null
    : ask.snoozed_until
      ? <button type="button" className="ghost" aria-disabled={busy} onClick={acting(false, () => snooze(ask, { clear: true }))}>Unsnooze</button>
      : <><button type="button" className="ghost" aria-disabled={busy} onClick={acting(false, () => snooze(ask, { for: "1h" }))}>Snooze 1 h</button><button type="button" className="ghost" aria-disabled={busy} onClick={acting(false, () => snooze(ask, { tomorrow: 9 }))}>Snooze until tomorrow 09:00</button></>;
  const more = (
    <div className="more">{editable ? <a className="ghost" href="#batchplan"><Icon name="pencil" size="s15" />Edit the plan</a> : null}{writeForm}
      {locked || !dismissable(ask) ? null : <button type="button" className="ghost" aria-disabled={busy} onClick={acting(false, () => dismiss(ask))}>Dismiss</button>}{snoozeButtons}</div>
  );
  // A closed ask still says why its runner refused an answer sent to it.
  const sentShown = !sent || notice || (ask.state !== "open" && !sent.refused) ? null : sent.refused
    ? <p className="warnline" role="status">{`${sent.text}.`}</p>
    : <p className="routednote" role="status"><Icon name="corner-down-right" size="s15" /><span>{`${sent.text}. It applies when ${owner} reads the log.${away ? ` ${owner} was ${away}.` : ""}`}</span></p>;
  const noticeLine = notice ? <p className="warnline" role="status">{notice}</p> : null;
  const decided = ask.state !== "open"
    ? <>{noticeLine}{sentShown}<div className="rec">{ask.state === "answered" ? <span><b>{`Answered: ${ask.answer}.`}</b>{` ${ask.answered_at ? ago(ask.answered_at) : ""}${byLine(ask) ? ` By ${answeredBy(ask.answered_by)}.` : ""}`}</span> : <span><b>{`Withdrawn${ask.withdrawn_why ? `: ${ask.withdrawn_why}` : ""}.`}</b></span>}</div><Ran ran={ask.ran} /><LinkCards links={ask.links} /></>
    : <>{noticeLine}{sentShown}{routedNote(ask) ? <p className="routednote"><Icon name="corner-down-right" size="s15" />{routedNote(ask)}</p> : null}<Recommended ask={ask} />
      {reviewable(task) ? <a className="btn secondary review-link" href={reviewHref(task.id)}><Icon name="file-text" size="s15" />{`Review the diff, ${task.diff.files} ${task.diff.files === 1 ? "file" : "files"}`}</a> : null}
      <HeldOr ask={ask}><OptionGroup ask={ask} wide={wide} locked={locked} bound={bound} /></HeldOr><LinkCards links={ask.links} heading="Open these before you answer" /><LockedNote ask={ask} task={task} locked={locked} error={planError} id="answer-locked" />{commented}{more}
      {choiceOnly ? <p className="note" id="write-locked"><Icon name="lock" size="s15" /><span>{CHOICE_ONLY}</span></p> : null}
      <RunnerNotes ask={ask} owner={owner} /></>;
  const top = (
    <div className="ask">
      <p className="ctx">{wide ? null : <Tile state="ask" size="sm" />}<TaskKey ask={ask} owner={owner} /><span>{ask.step}</span><span>{ask.lane || ""}</span>{ask.command ? <span className="tag">Command</span> : null}<RunnerTag ask={ask} />{wide ? null : <><span><Time iso={ask.since} /></span><span>{`revision ${ask.revision}`}</span></>}</p>
      <RiskLine ask={ask} />
      {compact ? <h1 className="question"><Linked text={askHeading(ask)} repo={ask.repo} /></h1> : <h2 className="question"><Linked text={askHeading(ask)} repo={ask.repo} /></h2>}<IssueTitle title={ask.task_title} heading={askHeading(ask)} />{decided}<TookBack /></div>
  );
  const sections = <AskSections ask={ask} task={task} taskError={taskError} batch={batch} batchRead={batchRead} batchError={batchError} editable={editable} />;
  if (wide) return <><div className="pinned">{header}{top}</div><div className="scroll" data-sections ref={scroll}>{sections}</div></>;
  const recommended = options.find((option) => option === ask.recommendation) || options[0];
  const barArmed = armed !== null && armed.text === recommended;
  const runs = runsCommand(ask, recommended);
  const barSending = pending?.text === recommended;
  // A refused or lost answer's note shows in the bar too, since the ask's own copy has scrolled away.
  const bar = (!pending || barSending) && ask.state === "open" && options.length && !heldOf(ask) ? (
    <div className="abar" hidden>{notice ? <p className="warnline" role="status">{notice}</p> : null}{barArmed && runs ? <CommandBlock ask={ask} note={bound} /> : null}<button type="button" className="btn secondary" aria-disabled={pending ? "true" : undefined} onClick={acting(Boolean(pending), () => set({ sheet: true }))}><Icon name="chevron-up" size="s15" />{plural(options.length, "option")}</button>
      <button type="button" id="bar-answer" className={`btn primary ${barArmed ? "armed" : ""}`} data-answer={options.indexOf(recommended)} aria-disabled={locked || pending ? "true" : "false"} aria-busy={barSending ? "true" : undefined} onClick={(event) => barTakes(event) && pressOption(ask, options.indexOf(recommended), Boolean(locked))}>{barSending
        ? <><Busy /><span>{recommended}</span><small>Sending…</small></>
        : barArmed
        ? <ArmedLabel option={recommended} runs={runs} at={armed.at} />
        : <><span>{recommended}</span><small>{[recommended === ask.recommendation ? "Recommended" : "First option", runs && "Runs a command"].filter(Boolean).join(". ")}</small></>}</button>
      <LockedNote ask={ask} task={task} locked={locked} error={planError} /></div>
  ) : null;
  return (
    <>
      {header}<div className="scroll" data-sections ref={scroll}>{top}{sections}</div>{bar}
      <AnswerSheet ask={ask} task={task} locked={locked} bound={bound} />
    </>
  );
});

// The open asks the list shows, so previous, next and the ask after an answer stay in its facets.
function useListed(picks) {
  const desk = useDesk().data;
  const list = useAsksList().data;
  if (!desk || !list) return NONE;
  return listedOpen(desk, list.asks, picks);
}

/** One ask, in the drawer or alone on a phone. `part` holds the element it draws in. */
function AskDetail({ id, wide, compact, part }) {
  const { trail, entry } = usePlace();
  const asksResult = useAsksList();
  const picks = picksOf(searchOf(trail.listUrl));
  const listed = useListed(picks);
  const list = asksResult.data;
  const ask = list?.asks.find((candidate) => String(candidate.id) === id) ?? null;
  const older = list ? list.older.answered + list.older.withdrawn : 0;
  useOlder("tasks", false);
  useEffect(() => {
    onScreen = { id, ask, listUrl: trail.listUrl, picks };
  });
  useEffect(() => {
    if (list && !ask && older) loadOlder("asks");
  }, [list, ask, older]);
  // An ask of a task opened from outside the app, as an older notification does, opens in its task's thread.
  const thread = threadOfAsk(ask, entry);
  useEffect(() => {
    if (thread) replace(thread);
  }, [thread]);
  // Leaving the ask disarms its option and closes the plan's menus.
  useEffect(() => () => {
    disarm();
    closePlanEdit();
    if (onScreen.id === id) onScreen = { ...onScreen, id: null, ask: null };
  }, [id]);
  const heading = compact ? <h1 className="sr">{`Ask #${id}`}</h1> : null;
  if (!ask) return <>{heading}{older ? <PageState what={`ask ${id}`} shape="detail" /> : <p className="empty">{`No ask ${id} here. It may belong to another factory. Check `}<code>priory asks --all</code>.</p>}</>;
  return <>{heading}<AskBody ask={ask} id={id} wide={wide} compact={compact} list={trail.list} listUrl={trail.listUrl} listed={listed} part={part} /></>;
}

// Whether the ask's listings are read; else the part says why, when no part before it does.
function useAskReady() {
  const asksResult = useAsksList();
  const tasksResult = useTasks(useStore(asked));
  return { ready: Boolean(asksResult.data && tasksResult.data), results: [asksResult, tasksResult], listsAsks: Boolean(asksResult.data) };
}

/** An ask alone on a phone. */
export const AskPage = memo(function AskPage({ id }) {
  const part = useRef(null);
  const { ready, results } = useAskReady();
  return <div className="flat" ref={part}>{ready ? <AskDetail id={id} wide={false} compact part={part} /> : <><h1 className="sr">{`Ask #${id}`}</h1><PageState what={`ask ${id}`} error={readError(results)} shape="detail" /></>}</div>;
});

/** The drawer beside a list: the ask the address names, or what to select. */
export const AskDrawer = memo(function AskDrawer({ id, panels }) {
  // With no ask it needs nothing.
  return id ? <AskInDrawer id={id} /> : <aside className="drawer" aria-label="Ask"><p className="empty">{emptyDetail(panels)}</p></aside>;
});

const AskInDrawer = memo(function AskInDrawer({ id }) {
  const part = useRef(null);
  const { size, trail } = usePlace();
  const { ready, results, listsAsks } = useAskReady();
  // The list beside it speaks first: the Desk needs the tasks too, the Asks list only the asks.
  if (!ready) return listsAsks && trail.list !== "desk" ? <aside className="drawer" aria-label="Ask"><PageState what={`ask ${id}`} error={readError(results)} shape="detail" /></aside> : null;
  return <aside className="drawer" aria-label="Ask" ref={part}><AskDetail id={id} wide={size === "wide"} compact={false} part={part} /></aside>;
});
