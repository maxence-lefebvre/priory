// What app.js holds of the review page: whether a task has one, its address, the loads of its own
// code and of the diff library, and its keys. The page itself loads on demand from the library's
// folder, as page.js (build.mjs), and reading.js holds its model.
import { chording, inField } from "./shortcuts.js";

/**
 * The pull request the review reads: the one of the task's own branch, as its diff and description.
 * With none, there is no review: another pull request's title must not sit over this diff.
 */
export const ownPull = (task) => task?.own_pull_request ?? null;

/** Whether review `id` is a pull request's that no task holds, `owner/name/number`, not a task's. */
export const isPull = (id) => typeof id === "string" && id.split("/").length === 3;

/** The address of the reads of review `id`: a task's, or a pull request's that no task holds. */
export const apiOf = (id) => (isPull(id) ? `/api/pulls/${id}` : `/api/tasks/${id}`);

/** Whether the review page can open for `task`: its own diff, read, with a pull request. */
export const reviewable = (task) => task?.id != null && task.diff?.state === "ready" && Boolean(ownPull(task));

/** The page's address: the task, and the file and line it shows, or the place a phone shows. */
export function reviewHref(task, { file = null, line = null, side = "new", place = null } = {}) {
  const query = new URLSearchParams();
  if (file) query.set("file", file);
  if (file && line) query.set("line", side === "old" ? `old${line}` : String(line));
  // Diff stays in the address: a phone with no place opens the description.
  if (place) query.set("place", place);
  const text = query.toString();
  return `/review/${task}${text ? `?${text}` : ""}`;
}

const loads = new Map();
// A load that fails is tried again by the next call.
const load = (name) => {
  if (!loads.has(name)) loads.set(name, import(/* @vite-ignore */ `/diff.${DIFF_HASH}/${name}`).catch((error) => {
    loads.delete(name);
    throw error;
  }));
  return loads.get(name);
};

/** The diff library, at this build's path: build.mjs sets DIFF_HASH. */
export const loadDiffs = () => load("view.js");

/** The page's own code, page.js, which build.mjs builds beside the library. */
export const loadPage = () => load("page.js");

const KEYS = new Set(["[", "]", "v", "V", "d", "D", "t", "T", "a", "A", "c", "C", "p", "P", "f", "F", "z", "Z", "j", "J", "k", "K", "0", "/", "Escape"]);

const GUIDE_ON_OPEN = "priory.review.guide-on-open";

/** Whether this device starts a review's guide as the review opens: on unless the person turned it off. */
export function guideOnOpen() {
  try {
    return localStorage.getItem(GUIDE_ON_OPEN) !== "off";
  } catch {
    return true;
  }
}

export function keepGuideOnOpen(on) {
  try {
    localStorage.setItem(GUIDE_ON_OPEN, on ? "on" : "off");
  } catch {
    // The choice lasts this visit.
  }
}

/** The mounted page's key handler, which the page sets: the entry asks it first, so no other shortcut takes its keys. */
export const reviewKeys = { press: null };
const decided = new WeakMap();
/**
 * Whether the page takes `event`. With `on` false, the setting that turns single-key shortcuts off,
 * it takes Esc alone. A key that ends a G chord is the place's. The answer is kept per event, so the
 * entry and the page agree after the chord ends, whichever listener asks first.
 */
export function reviewHeld(event, on = true) {
  if (!decided.has(event)) {
    decided.set(event, Boolean(reviewKeys.press) && KEYS.has(event.key) && !chording() && !inField(event) && !event.metaKey && !event.ctrlKey && !event.altKey);
  }
  return decided.get(event) && (on || event.key.length > 1);
}
