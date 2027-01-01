// Comment mode on a report (DESIGN.md, Reports, Comment mode): the drafts this device keeps per
// report, the mode, the 5 s hold and the send in parts through `POST /api/reports/comments`.
import { refresh } from "../data.js";
import { keep, readKept } from "../hooks/useReviewEnding.js";
import { HOLD_MS, commentOf, commentWords, draftWords, draftsKey, draftsOf, keepDraft, partsOf, reasonOf, storedOf, stoppedWords } from "../reportdrafts.js";
import { onSignOut, post, refuse, writeRefusal } from "../session.js";
import { store } from "../store.js";
import { timers } from "../times.js";

/**
 * `task`: the report the state belongs to. `drafts`: its drafts, as this device keeps them.
 * `restored`: they were kept from an earlier visit. `mode`: comment mode is on. `open`: the draft box,
 * `{ row, text }`. `sheet`: "leave" or "list". `armed`: Discard waits for its second tap. `hold`:
 * a send waiting out its Undo, `{ count, to, until }`. `sending`: how many go now. `refused`: why
 * the last send stopped, `{ words, row, reason }`, `row` the draft it names. `live`: what the last
 * send stored, `{ count, to, threads, runner }`. `said`: the last words for a screen reader.
 */
const FRESH = () => ({ task: null, drafts: [], restored: false, mode: false, open: null, sheet: null, armed: false, hold: null, sending: 0, refused: null, live: null, said: "" });
export const commenting = store(FRESH());
const set = (part) => commenting.set({ ...commenting.get(), ...part });
let holdTimer = null;

const putDrafts = (drafts, rest = {}) => {
  const { task } = commenting.get();
  keep(draftsKey(task), drafts.length ? drafts : null);
  set({ drafts, ...rest });
};

/** The reader shows report `task`: its kept drafts load, and another report's mode and hold end. */
export function showReport(task) {
  if (commenting.get().task === task) return;
  cancelHold();
  const drafts = draftsOf(readKept(draftsKey(task)));
  commenting.set({ ...FRESH(), task, drafts, restored: drafts.length > 0 });
}

/** Another tab kept or dropped this report's drafts. */
export const readDrafts = () => set({ drafts: draftsOf(readKept(draftsKey(commenting.get().task))) });

export const enter = () => set({ mode: true, restored: false, refused: null, sheet: null, said: "Comment mode on. Picks wait until you leave." });

// The open box's words become its draft, so no way out of the box loses them.
function closeBox() {
  const { open, drafts } = commenting.get();
  if (!open) return drafts;
  const next = keepDraft(drafts, open.row, open.text);
  if (next !== drafts) putDrafts(next);
  set({ open: null });
  return next;
}

/** Done, C or Esc: with drafts, the leave sheet asks what becomes of them. */
export function leave() {
  const drafts = closeBox();
  if (drafts.length) return set({ sheet: "leave", armed: false });
  set({ mode: false, sheet: null, said: "Comment mode off." });
}

/** Opens the draft box on `row`, with its draft's words. */
export function write(row) {
  const { open, drafts } = commenting.get();
  if (open?.row.id === row.id) return;
  closeBox();
  set({ open: { row, text: drafts.find((draft) => draft.row === row.id)?.text ?? "" } });
}

export const type = (text) => set({ open: { ...commenting.get().open, text } });

/** Save draft: the box's words become its draft, or a blank box drops it. */
export function saveDraft() {
  const { open, refused } = commenting.get();
  if (!open) return;
  const drafts = closeBox();
  const at = drafts.findIndex((draft) => draft.row === open.row.id);
  set({ refused: refused?.row === open.row.id ? null : refused, said: at < 0 ? "Draft closed." : `Draft ${at + 1} saved. ${draftWords(drafts.length)} in all.` });
}

export const cancelBox = () => set({ open: null });

export function removeDraft(row) {
  const { drafts, refused, open } = commenting.get();
  putDrafts(drafts.filter((draft) => draft.row !== row), { refused: refused?.row === row ? null : refused, open: open?.row.id === row ? null : open, said: "Draft deleted." });
}

export const showList = () => set({ sheet: "list" });
export const closeSheet = () => set({ sheet: null, armed: false });

/** Keep as drafts: the mode ends, and the drafts stay on this device. */
export const keepAll = () => set({ sheet: null, mode: false, open: null, said: `${draftWords(commenting.get().drafts.length)} kept on this device.` });

/** Discard takes a second tap. */
export function discard() {
  if (!commenting.get().armed) return set({ armed: true });
  putDrafts([], { sheet: null, armed: false, mode: false, open: null, refused: null, said: "Drafts discarded." });
}

/**
 * Send: every draft waits 5 s for Undo, then goes in parts. `report` is what the send needs of the
 * report on screen: its `task`, `revision`, rows by their reader id, the receiver's name `to`, and
 * whether it is another runner's.
 */
export function send(report) {
  const { drafts, hold, sending } = closeBoxState();
  if (!drafts.length || hold || sending) return;
  const snapshot = { ...report, drafts };
  const until = Date.now() + HOLD_MS;
  holdTimer = timers.set(() => {
    holdTimer = null;
    deliver(snapshot);
  }, HOLD_MS);
  set({ hold: { count: drafts.length, to: report.to, until }, sheet: null, mode: false, refused: null, live: null, said: `Sending ${commentWords(drafts.length)} to ${report.to} in 5 seconds. Press Z to undo.` });
}

function closeBoxState() {
  closeBox();
  return commenting.get();
}

/** Undo: nothing went, and the mode comes back with every draft. */
export function undo() {
  if (!commenting.get().hold) return false;
  timers.clear(holdTimer);
  holdTimer = null;
  set({ hold: null, mode: true, said: `Undone. Your ${draftWords(commenting.get().drafts.length)} ${commenting.get().drafts.length === 1 ? "is" : "are"} back.` });
  return true;
}

function cancelHold() {
  if (!holdTimer) return;
  timers.clear(holdTimer);
  holdTimer = null;
}

/** The reader closed: a held send goes nowhere, the drafts stay on this device, and the next visit reads them again. */
export function leaveReport() {
  cancelHold();
  commenting.set(FRESH());
}

// Each part keeps its call id until it applies, so the same part sent again is stored once.
const calls = new Map();
const callOf = (key) => {
  if (!calls.has(key)) calls.set(key, crypto.randomUUID());
  return calls.get(key);
};

/** Why a part did not go, as the page says it. */
function why(status, body) {
  if (status === 409) return "The report changed while you wrote. Read what changed, then send again.";
  if (status === 0 || status === 504) return "The connection dropped before Priory confirmed the send. Send again: what it stored, it stores once.";
  const reason = reasonOf(body.error || `the server answered ${status}`);
  return writeRefusal(status, body, () => `${reason[0].toUpperCase()}${reason.slice(1)}${reason.endsWith(".") ? "" : "."}`);
}

// Drops each sent draft, unless the person changed it meanwhile, even once the page has left the report.
function dropSent(task, sent) {
  const gone = new Set(sent.map((draft) => `${draft.row}\n${draft.text}`));
  const left = draftsOf(readKept(draftsKey(task))).filter((draft) => !gone.has(`${draft.row}\n${draft.text}`));
  keep(draftsKey(task), left.length ? left : null);
  if (commenting.get().task === task) set({ drafts: left });
}

async function deliver({ task, revision, rows, to, runner, drafts }) {
  set({ hold: null, sending: drafts.length });
  const comments = drafts.map((draft) => commentOf(draft, rows));
  const parts = partsOf(comments, { remote: Boolean(runner) });
  let at = revision;
  let sent = 0;
  const threads = [];
  let stopped = null;
  for (const [number, part] of parts.entries()) {
    const unsent = { report: String(task), revision: at, comments: part.map((index) => comments[index]) };
    const key = JSON.stringify(unsent);
    const { status, body } = await post("/api/reports/comments", { ...unsent, call: callOf(key) }).catch(() => ({ status: 0, body: {} }));
    if (status === 401) {
      set({ sending: 0 });
      return refuse();
    }
    if (status !== 200 && status !== 202) {
      const named = status === 422 && Number.isInteger(body.comment) ? drafts[part[body.comment - 1]]?.row ?? null : null;
      stopped = { words: stoppedWords(sent, drafts.length, why(status, body)), row: named, reason: named ? reasonOf(body.error) : null };
      break;
    }
    calls.delete(key);
    dropSent(task, part.map((index) => drafts[index]));
    sent += part.length;
    if (status === 200) {
      const stored = storedOf(body.ok);
      threads.push(...(stored?.threads ?? []));
      at = stored?.revision ?? at + 1;
      continue;
    }
    // Another runner raises its revision only once it applies a part, so a second part waits for that.
    if (number < parts.length - 1) stopped = { words: stoppedWords(sent, drafts.length, `Send the rest once ${runner} shows the first ${sent}.`), row: null, reason: null };
    break;
  }
  // The report reads again for the new threads; a read that hangs never holds the send's outcome.
  refresh();
  if (commenting.get().task !== task) return;
  const live = sent ? { count: sent, to, threads, runner: threads.length ? null : runner } : null;
  set({ sending: 0, refused: stopped, live, mode: stopped ? true : commenting.get().mode, said: stopped ? stopped.words : `Sent. ${to} is reading your ${commentWords(sent)}.` });
}

onSignOut(() => {
  cancelHold();
  commenting.set(FRESH());
});
