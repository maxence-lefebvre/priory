// A standalone runbook's count, as GET /api/runbooks gives it (docs/design/migration-progress.md):
// the answer, the bar's parts and their key, when it was counted, and a failed newest run in words.
import { ago, clock } from "./times.js";

const PARTS = [
  ["merged", "merged"],
  ["in_pull_request", "in a pull request"],
  ["left", "left"],
  ["set_aside", "set aside"],
];

/** `count` as the runbook's header draws it, or null when no count ran. */
export function countView(count) {
  if (!count) return null;
  const failed = count.failed ? failure(count) : null;
  if (count.total == null) return { answer: null, parts: [], counted: null, failed };
  // A unit set aside on purpose is out of the answer, so it never looks forgotten.
  const shown = count.total - count.set_aside;
  const unit = shown === 1 ? count.unit : count.units;
  const parts = PARTS.map(([part, words]) => ({ part, n: count[part], words: `${count[part]} ${words}` }))
    .filter(({ part, n }) => n > 0 || part !== "set_aside");
  return {
    answer: { merged: count.merged, rest: `of ${shown} ${unit} merged` },
    parts,
    counted: failed ? null : `Counted at ${clock(count.started)} on ${count.branch} `,
    commit: String(count.commit ?? "").slice(0, 7),
    ago: ago(count.started),
    failed,
  };
}

/** The box over a count whose newest run failed: when, why, and how old the numbers under it are. */
function failure(count) {
  const { started, reason } = count.failed;
  const from = count.started ? `These numbers are from ${clock(count.started)}, ${ago(count.started)}.` : "No count has worked yet.";
  return { head: `The count at ${clock(started)} failed.`, why: `${reason} ${from}` };
}
