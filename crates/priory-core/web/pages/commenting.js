// Comment mode on a report (DESIGN.md, Reports, Comment mode): the drafts this device keeps per
// report, the mode, the 5 s hold and the send in parts through `POST /api/reports/comments`.
import { refresh } from "../data.js";
import { keep, readKept } from "../hooks/useReviewEnding.js";
import { HOLD_MS, commentOf, commentWords, draftWords, draftsKey, draftsOf, keepDraft, partsOf, placeDrafts, placeOf, reasonOf, storedOf, stoppedWords, unsureKey, unsureOf } from "../reportdrafts.js";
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

/**
 * The report was written again: each draft on a row without an id follows its quote, or is gone,
 * and so does the open box. A row with an id keeps its drafts by it.
 * @param {Map<string, any>} rows the report's rows by their reader id
 */
export function placeAll(rows) {
  const { drafts, open } = commenting.get();
  const next = placeDrafts(drafts, rows);
  if (next !== drafts) putDrafts(next);
  if (!open) return;
  const taken = new Set(next.filter((draft) => draft.row !== open.row.id).map((draft) => draft.row));
  const row = placeOf({ row: open.row.id, quote: open.row.quote }, rows, taken);
  if (rows.has(row)) {
    if (rows.get(row) !== open.row) set({ open: { ...open, row: rows.get(row) } });
    return;
  }
  // Its part is gone: the words become a draft that goes as a comment on the report.
  putDrafts(keepDraft(next, { ...open.row, id: row }, open.text), { open: null, said: "What you were writing on is gone. Your words are kept as a draft." });
}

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

/** Earlier and Later on a dense chart: the open box's words move to `row`, joined to its draft, if any. */
export function move(row) {
  const { open, drafts } = commenting.get();
  if (!open || open.row.id === row.id) return;
  const kept = drafts.filter((draft) => draft.row !== open.row.id && draft.row !== row.id);
  const there = drafts.find((draft) => draft.row === row.id)?.text;
  putDrafts(kept.length === drafts.length ? drafts : kept, { open: { row, text: [there, open.text].filter((text) => text?.trim()).join("\n\n") }, said: `Now on ${row.quote}.` });
}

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
  keep(unsureKey(commenting.get().task), null);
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

/**
 * The reader closed: a held send goes nowhere, the drafts stay on this device, the words of an open
 * box among them, and the next visit reads them again.
 */
export function leaveReport() {
  cancelHold();
  if (commenting.get().open?.text.trim()) closeBox();
  commenting.set(FRESH());
}

// Status 0, a 504 or another 5xx: the daemon may have stored the part, or not.
const unknown = (/** @type {number} */ status) => status === 0 || status >= 500;

/** Why a part did not go, as the page says it. */
function why(status, body) {
  if (status === 409) return "The report changed while you wrote. Read what changed, then send again.";
  if (unknown(status)) return "The connection dropped before Priory confirmed the send. Send again: what it stored, it stores once.";
  const reason = reasonOf(body.error || `the server answered ${status}`);
  return writeRefusal(status, body, () => `${reason[0].toUpperCase()}${reason.slice(1)}${reason.endsWith(".") ? "" : "."}`);
}

// A draft by its quote and words, which a rewrite that moves its row leaves alone.
const wordsOf = (draft) => `${draft.quote}\n${draft.text}`;

// Drops each sent draft, unless the person changed it meanwhile, even once the page has left the report.
function dropSent(task, sent) {
  const gone = new Set(sent.map(wordsOf));
  const left = draftsOf(readKept(draftsKey(task))).filter((draft) => !gone.has(wordsOf(draft)));
  keep(draftsKey(task), left.length ? left : null);
  if (commenting.get().task === task) set({ drafts: left });
}

const posted = (body) => post("/api/reports/comments", body).catch(() => ({ status: 0, body: {} }));

/**
 * The part this device sent whose outcome it never learned goes first, as the same bytes with the
 * same call id, so the daemon stores it once: its old revision, and the drafts as they were then. A
 * 409 says it was never stored, so its drafts go again with the rest. Returns what became of it.
 */
async function settle(task) {
  const unsure = unsureOf(readKept(unsureKey(task)));
  if (!unsure) return { status: 409, drafts: [] };
  const { status, body } = await posted(unsure.body);
  if (!unknown(status) && status !== 401) keep(unsureKey(task), null);
  if (status === 200 || status === 202) dropSent(task, unsure.drafts);
  return { status, body, drafts: unsure.drafts };
}

async function deliver({ task, revision, rows, to, runner, drafts }) {
  set({ hold: null, sending: drafts.length });
  let at = revision;
  let sent = 0;
  const threads = [];
  let stopped = null;
  const settled = await settle(task);
  if (settled.status === 401) {
    set({ sending: 0 });
    return refuse();
  }
  if (settled.status === 200 || settled.status === 202) {
    // Its drafts are stored as they were sent; an edit made since goes as a new comment.
    const stored = new Set(settled.drafts.map(wordsOf));
    drafts = drafts.filter((draft) => !stored.has(wordsOf(draft)));
    sent += settled.drafts.length;
    const found = settled.status === 200 ? storedOf(settled.body.ok) : null;
    threads.push(...(found?.threads ?? []));
    if (found) at = Math.max(at, found.revision);
    if (settled.status === 202 && drafts.length) stopped = { words: stoppedWords(sent, sent + drafts.length, `Send the rest once ${runner} shows the first ${sent}.`), row: null, reason: null };
  } else if (settled.status !== 409) {
    stopped = { words: stoppedWords(0, drafts.length, why(settled.status, settled.body)), row: null, reason: null };
  }
  const total = sent + drafts.length;
  const comments = drafts.map((draft) => commentOf(draft, rows));
  const parts = stopped ? [] : partsOf(comments, { remote: Boolean(runner) });
  for (const [number, part] of parts.entries()) {
    const body = { report: String(task), revision: at, comments: part.map((index) => comments[index]), call: crypto.randomUUID() };
    // Kept beside the drafts before it goes, so a page closed or reloaded meanwhile still sends these bytes again first.
    keep(unsureKey(task), { body, drafts: part.map((index) => drafts[index]) });
    const { status, body: reply } = await posted(body);
    if (!unknown(status) && status !== 401) keep(unsureKey(task), null);
    if (status === 401) {
      set({ sending: 0 });
      return refuse();
    }
    if (status !== 200 && status !== 202) {
      const named = status === 422 && Number.isInteger(reply.comment) ? drafts[part[reply.comment - 1]]?.row ?? null : null;
      stopped = { words: stoppedWords(sent, total, why(status, reply)), row: named, reason: named ? reasonOf(reply.error) : null };
      break;
    }
    dropSent(task, part.map((index) => drafts[index]));
    sent += part.length;
    if (status === 200) {
      const stored = storedOf(reply.ok);
      threads.push(...(stored?.threads ?? []));
      at = stored?.revision ?? at + 1;
      continue;
    }
    // Another runner raises its revision only once it applies a part, so a second part waits for that.
    if (number < parts.length - 1) stopped = { words: stoppedWords(sent, total, `Send the rest once ${runner} shows the first ${sent}.`), row: null, reason: null };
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
