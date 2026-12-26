// What a person marked in a pull request's review on this device: its folded folders and its viewed
// files. A file stays viewed while both its sides and its modes stay the same, so a push clears only
// the files it changed.

const PREFIX = "priory.review.";
// The pull requests kept: the oldest goes past this many.
const KEPT = 50;

export const EMPTY = Object.freeze({ folded: [], viewed: {} });

/** The marks of pull request `pull`, such as `owner/repo#42`, from `storage`. */
export function load(storage, pull) {
  try {
    const kept = JSON.parse(storage.getItem(PREFIX + pull) ?? "null");
    if (!kept || !Array.isArray(kept.folded) || typeof kept.viewed !== "object") return EMPTY;
    return { folded: kept.folded.filter((path) => typeof path === "string"), viewed: kept.viewed };
  } catch {
    return EMPTY;
  }
}

/** Keeps `marks` for `pull`, at `now`, and forgets the oldest pull request past the kept count. */
export function save(storage, pull, marks, now = Date.now()) {
  try {
    storage.setItem(PREFIX + pull, JSON.stringify({ ...marks, at: now }));
    const keys = [];
    for (let at = 0; at < storage.length; at += 1) if (storage.key(at)?.startsWith(PREFIX)) keys.push(storage.key(at));
    if (keys.length <= KEPT) return;
    const age = (key) => {
      try {
        return JSON.parse(storage.getItem(key)).at ?? 0;
      } catch {
        return 0;
      }
    };
    keys.sort((a, b) => age(a) - age(b)).slice(0, keys.length - KEPT).forEach((key) => storage.removeItem(key));
  } catch {
    // A full or refused storage keeps the marks for this visit only.
  }
}

/**
 * What a file is in this diff: its path, both blobs and both modes. A push that changes either side
 * or the mode makes it another file, which shows as not viewed, and two files whose names read as one
 * path stay two.
 */
export const versionOf = (file) => [file.path, file.old_blob, file.new_blob, file.old_mode, file.new_mode].join("\u0000");

/** Whether `file` is viewed: marked as the version it is now. */
export const isViewed = (marks, file) => Boolean(file && marks.viewed[versionOf(file)]);

/** `marks` with `file` viewed, or not. */
export function viewed(marks, file, on) {
  const next = { ...marks.viewed };
  if (on) next[versionOf(file)] = true;
  else delete next[versionOf(file)];
  return { ...marks, viewed: next };
}

/** `marks` with `paths` folded, or unfolded. */
export function folded(marks, paths, on) {
  const set = new Set(marks.folded);
  for (const path of paths) {
    if (on) set.add(path);
    else set.delete(path);
  }
  return { ...marks, folded: [...set] };
}
