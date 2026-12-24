// The plan comment a person is typing, per ask and part. It outlives the part's section, which closes
// while the ask's new revision and its task's plan arrive in two reads.
import { onSignOut } from "./session.js";
import { store } from "./store.js";

/**
 * `text`: the comment typed. `selected`: its lines, as picked on `revision`, which held `quote`.
 * `raw`: whether the part shows its source lines. `cancelled`: the lines a person cancelled the
 * comment on; its text comes back once they pick those lines again, and holds no keys meanwhile.
 * @typedef {{ text: string, selected: { from: number, to: number } | null, quote: string | null, revision: number | null, raw: boolean, cancelled?: { from: number, to: number } | null }} PlanDraft
 */

/** @type {PlanDraft} */
export const NO_DRAFT = { text: "", selected: null, quote: null, revision: null, raw: false, cancelled: null };

export const planDrafts = store(/** @type {Map<string, PlanDraft>} */ (new Map()));

/** The draft's key: the ask's id, `laptop:4` for another runner's, and the part's file. @param {any} ask @param {{ path?: string | null }} part */
export const draftKey = (ask, part) => `${ask.id}\n${part.path ?? ""}`;
const askOf = (/** @type {string} */ key) => key.slice(0, key.indexOf("\n"));

/** Keeps the draft of `key` changed by `change`. @param {string} key @param {Partial<PlanDraft>} change */
export function keepDraft(key, change) {
  const drafts = new Map(planDrafts.get());
  drafts.set(key, { ...(drafts.get(key) ?? NO_DRAFT), ...change });
  planDrafts.set(drafts);
}

/** After the comment `text` of `key` is stored: its draft goes, unless the person typed more meanwhile. @param {string} key @param {string} text */
export function sent(key, text) {
  const draft = planDrafts.get().get(key);
  if (!draft || draft.text !== text) return;
  const drafts = new Map(planDrafts.get());
  if (draft.raw) drafts.set(key, { ...NO_DRAFT, raw: true });
  else drafts.delete(key);
  planDrafts.set(drafts);
  plansHeldNote.set(false);
}

/** Drops the draft of each ask that `asks`, the asks list, no longer holds open. @param {any[] | undefined} asks */
export function keepOpen(asks) {
  if (!asks) return;
  const open = new Set(asks.filter((ask) => ask.state === "open").map((ask) => String(ask.id)));
  const closed = [...planDrafts.get().keys()].filter((key) => !open.has(askOf(key)));
  if (!closed.length) return;
  const drafts = new Map(planDrafts.get());
  for (const key of closed) {
    drafts.delete(key);
    releaseKeys(key);
  }
  planDrafts.set(drafts);
}

// The draft whose field has the focus, and its caret. Its section closes while a new revision is read,
// and the focus falls to the body; until the field is back, the keys typed belong to it.
/** @type {{ key: string, caret: [number, number, string] | null } | null} */
let typing = null;

/** The field of `key` has the focus, with `caret`. @param {string} key @param {[number, number, string] | null} caret */
export const holdKeys = (key, caret) => {
  typing = { key, caret };
};

/** The person left the field or the note of `key`. @param {string} key */
export const releaseKeys = (key) => {
  if (typing?.key === key) typing = null;
};

/** The caret of `key`'s field, while the keys are its, else null. @param {string} key */
export const heldCaret = (key) => (typing?.key === key ? typing.caret ?? [0, 0, "none"] : null);

/** Whether a key typed now belongs to a plan comment of ask `id` whose field is away: the focus is on the body or its note. @param {string | null} id */
export function keysHeld(id) {
  if (!typing || id === null || askOf(typing.key) !== String(id)) return false;
  const at = document.activeElement;
  return !at || at === document.body || Boolean(at.closest?.("[data-plan-keys]"));
}

/** Whether a comment on the plan of ask `id` holds words not yet sent, in either view, and not cancelled. @param {string | null} id */
export function unsent(id) {
  if (id === null) return false;
  for (const [key, draft] of planDrafts.get()) if (askOf(key) === String(id) && draft.text.trim() && !draft.cancelled) return true;
  return false;
}

/** Whether a held key asked the page to say why the keys wait for a comment. */
export const plansHeldNote = store(false);

/** Drops the draft of `key`, as Discard does on a part a new revision dropped. @param {string} key */
export function discard(key) {
  const drafts = new Map(planDrafts.get());
  drafts.delete(key);
  planDrafts.set(drafts);
  plansHeldNote.set(false);
}

/** The drafts of ask `id` with words, on parts other than `paths`. @param {string} id @param {string[]} paths */
export const draftsElsewhere = (drafts, id, paths) => [...drafts].filter(([key, draft]) => askOf(key) === String(id) && draft.text.trim() && !draft.cancelled && !paths.includes(key.slice(key.indexOf("\n") + 1)));

onSignOut(() => {
  typing = null;
  plansHeldNote.set(false);
  planDrafts.set(new Map());
});
