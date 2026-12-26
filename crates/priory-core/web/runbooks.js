// What the Runbooks page reads from `/api/runbooks` (DESIGN.md, Runbooks page).
import { plural } from "./desk.js";
import { stateWords } from "./stack.js";

// An id no other control's parts can spell, so the focus finds the same button after a redraw.
export const rowId = (...parts) => encodeURIComponent(JSON.stringify(["runbook", ...parts]));

/** The statuses that wait on the person: the stack's pull requests wait on a review or a merge. */
const READY = ["ready to review", "ready to merge"];
export const isReady = (status) => READY.includes(status);

/** A status's text role and icon. @param {string} status */
export function statusLook(status) {
  if (status === "merged" || status === "done") return ["ok", "check"];
  if (status === "dropped") return ["dim", "x"];
  if (isReady(status)) return ["wait", "clock"];
  if (status === "CI running" || status === "in progress") return ["live", "circle-dot"];
  if (status === "changes requested") return ["warn", "circle-alert"];
  if (status.startsWith("waits on ")) return ["warn", "lock"];
  if (status === "failed" || status.endsWith(" failing")) return ["danger", "circle-x"];
  return ["dim", "circle-dashed"];
}

/** The status a row shows: a step to do that a gate holds waits on the step it names, as a pull request step's already says. */
export function shownStatus(step) {
  const held = step.status === "to do" && step.gates?.find((gate) => !gate.met);
  return held ? `waits on step ${held.after_position}` : step.status;
}

/** "3 of 19 done", or "All 19 done." once every step counted is. */
export function progressWords(steps) {
  const total = steps.filter((step) => step.status !== "closed").length;
  const done = steps.filter((step) => ["merged", "done"].includes(step.status)).length;
  return { done, total, words: total && done === total ? `All ${total} done` : `${done} of ${total} done` };
}

/** The steps neither done, merged, dropped nor closed. */
export const left = (runbook) => runbook.steps.filter((step) => !["done", "merged", "dropped", "closed"].includes(step.status)).length;

/** The line under the page's title: "2 runbooks, 7 steps left, 2 ready". */
export function totals(runbooks) {
  const steps = runbooks.reduce((sum, runbook) => sum + left(runbook), 0);
  const ready = runbooks.flatMap((runbook) => runbook.steps).filter((step) => isReady(step.status)).length;
  return [plural(runbooks.length, "runbook"), `${plural(steps, "step")} left`, ready ? `${ready} ready` : null].filter(Boolean).join(", ");
}

/** A pull request's short name, `shop#212`, from `github:acme/shop#212`. */
export const prName = (pull) => `${String(pull.pull_request).replace(/^github:/, "").replace(/#\d+$/, "").split("/").pop()}#${pull.number}`;

/** What a pull request's row says after its name: "merged", "approved, 3/3", "2/3, running", "lint failing". */
export function prWords(pull) {
  if (!pull.state) return null;
  if (pull.state !== "open") return pull.state;
  const checks = pull.checks ?? [];
  const failing = checks.filter((check) => check.conclusion && !["success", "skipped", "neutral", "cancelled"].includes(check.conclusion));
  if (failing.length === 1) return `${failing[0].name} failing`;
  if (failing.length) return `${failing.length} checks failing`;
  // A cancelled check needs a rerun, not a fix (DESIGN.md, Pull request summary).
  const cancelled = checks.filter((check) => check.conclusion === "cancelled");
  if (cancelled.length) return `${cancelled[1] ? `${cancelled.length} checks` : cancelled[0].name} cancelled`;
  const passed = checks.filter((check) => check.conclusion).length;
  const running = checks.length > passed;
  const words = [pull.review ? stateWords(pull.review) : null, checks.length ? `${passed}/${checks.length}` : null, running ? "running" : null];
  return words.filter(Boolean).join(", ") || "open";
}

/** The steps whose title, a task's title or key, or a pull request's name or title holds `query`. */
export function filtered(steps, query) {
  const want = query.trim().toLowerCase();
  if (!want) return steps;
  const texts = (step) => [
    step.title,
    ...step.entries.flatMap((entry) => [entry.title, entry.key]),
    ...step.pull_requests.flatMap((pull) => [prName(pull), `#${pull.number}`, pull.title]),
  ];
  return steps.filter((step) => texts(step).some((text) => text && String(text).toLowerCase().includes(want)));
}

/** What names a runbook: its address part, title and key, a batch's by its id and a standalone one by its slug. */
export function named(runbook) {
  if (runbook.batch) return { id: String(runbook.batch.id), title: runbook.batch.title ?? runbook.batch.key, tag: `batch ${runbook.batch.id}` };
  const key = runbook.runbook.key;
  return { id: key.replace(/^runbook:/, ""), title: runbook.runbook.title, tag: key };
}

/** The runbook part of an address such as `/work/runbooks/4` or `/work/runbooks/invoice-review`, or undefined. */
export const addressed = (href) => String(href ?? "").split(/[?#]/)[0].split("/").filter(Boolean)[2];

/** The runbook an address names, else the first. */
export function picked(runbooks, href) {
  const id = addressed(href);
  return runbooks.find((runbook) => named(runbook).id === id) ?? runbooks[0] ?? null;
}
