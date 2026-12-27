// A guide's step in the diff: its lines as a window of a file's hunks, and its lines moved through
// a push, from the commit the guide describes to the one on screen.

/** `N` or `N-M` as `{ start, end }`, or null. */
export function rangeOf(text) {
  const found = /^([1-9]\d{0,8})(?:-([1-9]\d{0,8}))?$/.exec(String(text ?? "").trim());
  if (!found) return null;
  const start = Number(found[1]);
  const end = found[2] ? Number(found[2]) : start;
  return end >= start ? { start, end } : null;
}

const hunkOf = (lines, header) => {
  const first = (side) => lines.find((line) => line[side] != null)?.[side];
  const oldLines = lines.filter((line) => line.kind !== "add").length;
  const newLines = lines.filter((line) => line.kind !== "delete").length;
  return { old_start: first("old") ?? 1, old_lines: oldLines, new_start: first("new") ?? 1, new_lines: newLines, header, lines };
};

/**
 * The lines of `hunks` that show `range` on `side`, `new` by default, with `around` lines of the
 * diff on each side: `{ hunks, above, below }`, where `above` and `below` count the diff's lines
 * left out. A removed line sits where the new side's next line is. Null when no line is in it.
 */
export function windowOf(hunks, range, { side = "new", around = 3 } = {}) {
  const from = range.start - around;
  const to = range.end + around;
  const kept = [];
  let seen = 0;
  let above = 0;
  for (const hunk of hunks) {
    let at = side === "new" ? hunk.new_start : hunk.old_start;
    const run = [];
    for (const line of hunk.lines) {
      const own = line[side];
      const where = own ?? at;
      if (own != null) at = own + 1;
      seen += 1;
      if (where >= from && where <= to) run.push(line);
      else if (!kept.length && !run.length) above += 1;
    }
    if (run.length) kept.push(hunkOf(run, hunk.header ?? ""));
  }
  if (!kept.length) return null;
  const shown = kept.reduce((sum, hunk) => sum + hunk.lines.length, 0);
  return { hunks: kept, above, below: seen - above - shown };
}

/**
 * Where `range`, lines of the old side of `hunks`, sits on their new side: `{ start, end, changed,
 * fresh }`, where `changed` says a hunk touches it and `fresh` lists the new side's added lines in
 * it. `cut` says the hunks were not read to their end. Null when every line of it is gone, or when
 * it lies past the lines read, so the page never points at a line it cannot place.
 */
export function moved(hunks, range, { cut = false } = {}) {
  const lineAt = (number) => {
    let offset = 0;
    for (const hunk of hunks) {
      if (number < hunk.old_start) return number + offset;
      if (hunk.old_lines && number < hunk.old_start + hunk.old_lines) {
        return hunk.lines.find((line) => line.kind === "context" && line.old === number)?.new ?? null;
      }
      offset = hunk.new_start + hunk.new_lines - (hunk.old_start + hunk.old_lines);
    }
    return number + offset;
  };
  const last = hunks.at(-1);
  if (cut && (!last || range.end >= last.old_start + last.old_lines)) return null;
  const placed = [];
  for (let number = range.start; number <= range.end; number += 1) {
    const at = lineAt(number);
    if (at != null) placed.push(at);
  }
  if (!placed.length) return null;
  const start = placed[0];
  const end = placed.at(-1);
  const changed = hunks.some((hunk) => hunk.old_start <= range.end && hunk.old_start + Math.max(hunk.old_lines, 1) > range.start);
  const fresh = hunks.flatMap((hunk) => hunk.lines).filter((line) => line.kind === "add" && line.new >= start && line.new <= end).map((line) => line.new);
  return { start, end, changed, fresh };
}

/**
 * The changed lines of `hunks` on `side` that no range of `ranges` holds: `{ count, first, read }`,
 * where `first` is the first of them and `read` counts the changed lines read. A removed line sits
 * where the new side's next line is. A null range holds the whole file.
 */
export function leftOut(hunks, ranges, side = "new") {
  if (ranges.some((range) => !range)) return { count: 0, first: null, read: 0 };
  let count = 0;
  let first = null;
  let read = 0;
  for (const hunk of hunks) {
    let at = side === "new" ? hunk.new_start : hunk.old_start;
    for (const line of hunk.lines) {
      const own = line[side];
      const where = own ?? at;
      if (own != null) at = own + 1;
      if (line.kind === "context") continue;
      read += 1;
      if (ranges.some((range) => where >= range.start && where <= range.end)) continue;
      count += 1;
      first ??= where;
    }
  }
  return { count, first, read };
}
