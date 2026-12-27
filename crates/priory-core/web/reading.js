// The review page's reading model: its address, what each file is, the description's sections,
// folds and summary, a push while the person reads, and the lines a keyboard walks. Only page.js holds
// it: app.js keeps review.js, what other pages and the keys need.
const PLACES = ["guide", "diff", "files", "description", "shots", "send"];

/** What the address `search` names: a file, a line on its old or new side, and a place. */
export function reviewOf(search) {
  const query = new URLSearchParams(search);
  const line = /^(old)?([1-9]\d{0,8})$/.exec(query.get("line") ?? "");
  const place = query.get("place");
  return {
    file: query.get("file") || null,
    line: line ? Number(line[2]) : null,
    side: line?.[1] ? "old" : "new",
    place: PLACES.includes(place) ? place : null,
  };
}

// Files a tool writes, which a person rarely reads line by line.
const GENERATED = /(^|\/)(Cargo\.lock|pnpm-lock\.yaml|package-lock\.json|yarn\.lock|poetry\.lock|go\.sum|flake\.lock|Gemfile\.lock|composer\.lock)$|(^|\/)(dist|vendor|node_modules)\/|\.min\.(js|css)$|\.(snap|map)$/;
const generated = (path) => GENERATED.test(path);

const LINK = "120000";
const SUBMODULE = "160000";
const NONE = "000000";
const modeName = (mode) => ({ [LINK]: "symbolic link", [SUBMODULE]: "submodule", "100755": "executable file", "100644": "file" }[mode] ?? mode);

/** The sentence for a mode change, when both sides of `file` exist and their modes differ, else null. */
function modeChange(file) {
  const { old_mode: before, new_mode: after } = file;
  if (!before || !after || before === NONE || after === NONE || before === after) return null;
  return `Its mode changed from ${modeName(before)} (${before}) to ${modeName(after)} (${after}).`;
}

/**
 * What `file` is, from `GET /api/tasks/{id}/files` and its read when there is one: `tag`, a word for
 * its header, `says`, the sentence that replaces its lines, or null when it has lines to draw,
 * `hold`, true when its lines draw only on request, and `mode`, the change of mode its head says.
 */
export function kindOf(file, read = null) {
  const lines = (file.added ?? 0) + (file.deleted ?? 0);
  const mode = modeChange(file);
  if (!file.readable && file.readable !== undefined) return { tag: "unreadable name", says: "Its name is not UTF-8, so Priory cannot read its lines.", mode };
  if (read?.too_large) return { tag: "too large", says: "Too large to show: a side is over 8 MB, or its diff over 16 MB.", mode };
  if (file.binary || read?.binary) return { tag: "binary", says: "A binary file: there are no lines to show.", mode };
  if (file.status === "type_changed") return { tag: "type changed", says: lines ? null : `Its type changed from ${modeName(file.old_mode)} to ${modeName(file.new_mode)}.` };
  if (file.new_mode === SUBMODULE || file.old_mode === SUBMODULE) return { tag: "submodule", says: null };
  if (file.status === "renamed" && !lines) return { tag: "renamed", says: mode ? `Renamed from ${file.old_path}, with no change to its lines.` : `Renamed from ${file.old_path}, with no change.`, mode };
  if (file.status === "added" && !lines) return { tag: "new", says: "A new empty file." };
  if (file.status === "deleted" && !lines) return { tag: "deleted", says: "Deleted an empty file." };
  // Only the mode changed: the sentence that replaces the lines says it, once.
  if (!lines && mode) return { tag: "mode", says: `Only its mode changed, from ${file.old_mode} to ${file.new_mode}.`, mode: null };
  if (!lines) return { tag: null, says: "No line changed." };
  const moved = file.status === "renamed" || file.status === "copied";
  const tag = file.status === "added" ? "new" : file.status === "deleted" ? "deleted" : moved ? `${file.status}, ${file.similarity}% alike` : file.new_mode === LINK ? "symbolic link" : mode ? "mode" : null;
  if (generated(file.path)) return { tag: "generated", says: null, hold: true, mode };
  // The tree has room for one word: the file's head keeps the detail.
  return moved ? { tag, short: file.status, says: null, mode } : { tag, says: null, mode };
}

/** The file after `path` in `order`, or before it with `step` -1, or null at an end. */
export function nextOf(order, path, step = 1) {
  const at = order.indexOf(path);
  return order[at < 0 ? (step > 0 ? 0 : order.length - 1) : at + step] ?? null;
}

const FENCE = /^ {0,3}(`{3,}|~{3,})/;

/** The description's headings outside its code blocks, in order: each section's `title` and `depth`. */
export function sectionsOf(body) {
  const found = [];
  let fence = null;
  for (const [at, line] of body.split("\n").entries()) {
    const open = FENCE.exec(line);
    if (open && (!fence || open[1][0] === fence[0])) {
      fence = fence ? null : open[1];
      continue;
    }
    const heading = !fence && /^ {0,3}(#{1,6})[ \t]+(.+?)[ \t#]*$/.exec(line);
    if (heading) found.push({ title: heading[2], depth: heading[1].length, line: at });
  }
  const top = Math.min(...found.map((section) => section.depth));
  return found.filter((section) => section.depth === top);
}

/**
 * The description cut where GitHub folds it: each part's `text`, and `fold`, the summary GitHub
 * shows for the fold the part opens, so the page draws what GitHub hides, open, and says so.
 */
export function unfolded(body) {
  const parts = [{ text: "", fold: null }];
  for (const line of body.split("\n")) {
    const tag = /^\s*<\/?details(\s+open)?\s*>\s*$/i.test(line);
    const summary = /^\s*(?:<details(?:\s+open)?\s*>\s*)?<summary>(.*)<\/summary>\s*$/i.exec(line);
    if (summary) parts.push({ text: "", fold: summary[1].trim() || "Details" });
    else if (!tag) parts.at(-1).text += `${line}\n`;
  }
  return parts.filter((part) => part.text.trim() || part.fold);
}

/** The file of `order` a description names with `text`: its path, or the one path that ends with it. */
export function namedFile(order, text) {
  const name = text.trim().replace(/^\.?\//, "");
  if (!name || /\s/.test(name)) return null;
  if (order.includes(name)) return name;
  const ends = order.filter((path) => path.endsWith(`/${name}`));
  return ends.length === 1 ? ends[0] : null;
}

/** The head a push brought while the person reads commits `shown`, or null. */
export function pushed(task, shown) {
  const diff = task?.diff;
  if (!shown || diff?.state !== "ready" || !diff.head) return null;
  return diff.head !== shown.head || diff.base !== shown.base ? { base: diff.base, head: diff.head } : null;
}

const STYLE = "priory.review.style";

/** The diff's layout a person picked, split or unified, kept on this device, or null before a pick. */
export function styleOf(storage) {
  try {
    const kept = storage.getItem(STYLE);
    return kept === "split" || kept === "unified" ? kept : null;
  } catch {
    return null;
  }
}

// The diff column's width at which each side of a split keeps 320 px for its code, about 40
// characters: both sides' code, their 62 px of numbers and bars, the card's 20 px margins and 1 px edges.
export const SPLIT_WIDTH = 2 * (320 + 62) + 2 * 20 + 2;

/** The layout drawn: the kept one, else split while the diff column is `roomy`, `SPLIT_WIDTH` or wider. */
export const layoutOf = (kept, roomy) => kept ?? (roomy ? "split" : "unified");

export function keepStyle(storage, style) {
  try {
    storage.setItem(STYLE, style);
  } catch {
    // The choice lasts this visit.
  }
}

/** Each line a keyboard moves to in a file's hunks, in the unified order: its number and side. */
export const linesOf = (hunks) => hunks.flatMap((hunk) => hunk.lines.map((line) => (line.kind === "delete" ? { line: line.old, side: "old", kind: line.kind, text: line.text } : { line: line.new, side: "new", kind: line.kind, text: line.text })));

/** The description's summary: the text before its first top heading, else its first section. */
export function summaryOf(body) {
  const [first, second] = sectionsOf(body);
  const lines = body.split("\n");
  // The text before the first heading, when the author wrote one; else the first section.
  if (first && lines.slice(0, first.line).join("\n").trim()) return lines.slice(0, first.line).join("\n").trimEnd();
  return second ? lines.slice(0, second.line).join("\n") : body;
}
