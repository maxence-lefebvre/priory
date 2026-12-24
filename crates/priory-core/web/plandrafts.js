// The plan comment a person is typing, per ask and part. It outlives the part's section, which closes
// while the ask's new revision and its task's plan arrive in two reads.
import { onSignOut } from "./session.js";
import { store } from "./store.js";

/**
 * `text`: the comment typed. `selected`: its lines, as picked on `revision`, which held `quote`.
 * `raw`: whether the part shows its source lines.
 * @typedef {{ text: string, selected: { from: number, to: number } | null, quote: string | null, revision: number | null, raw: boolean }} PlanDraft
 */

/** @type {PlanDraft} */
export const NO_DRAFT = { text: "", selected: null, quote: null, revision: null, raw: false };

export const planDrafts = store(/** @type {Map<string, PlanDraft>} */ (new Map()));
onSignOut(() => planDrafts.set(new Map()));

/** The draft's key: the ask's id, `laptop:4` for another runner's, and the part's file. @param {any} ask @param {{ path?: string | null }} part */
export const draftKey = (ask, part) => `${ask.id}\n${part.path ?? ""}`;

/** Keeps the draft of `key` changed by `change`. @param {string} key @param {Partial<PlanDraft>} change */
export function keepDraft(key, change) {
  const drafts = new Map(planDrafts.get());
  drafts.set(key, { ...(drafts.get(key) ?? NO_DRAFT), ...change });
  planDrafts.set(drafts);
}
