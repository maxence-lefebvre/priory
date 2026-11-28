// What the Journals panel shows of a journal (DESIGN.md, Journals panel). Agent text stays text:
// nothing here builds HTML, and the panel renders each string as a text child.

/** The share of the 8 MB limit over which the bar turns ochre. */
export const NEAR = 0.8;

/** An entry body's one-line summary: its "summary" string when present, else its first line. */
export function summary(body) {
  if (body && typeof body === "object" && !Array.isArray(body) && typeof body.summary === "string" && body.summary.trim()) return firstLine(body.summary);
  return firstLine(typeof body === "string" ? body : JSON.stringify(body) ?? "");
}

const firstLine = (text) => text.split("\n").find((line) => line.trim()) ?? "";

/** A body as the pre block shows it: Markdown text as written, any other JSON indented. */
export const bodyText = (body) => (typeof body === "string" ? body : JSON.stringify(body, null, 2) ?? "");

/** A size in words: KB under 1 MB, else MB with one decimal, a whole MB without one. */
export function size(bytes) {
  if (bytes < 1048576) return `${Math.max(bytes ? 1 : 0, Math.round(bytes / 1024))} KB`;
  const mb = bytes / 1048576;
  return `${Number.isInteger(mb) ? mb : mb.toFixed(1)} MB`;
}

/** A journal's usage bar: its width, whether it is near the limit, and its words. */
export function usage(bytes, limit) {
  const share = limit ? Math.min(1, bytes / limit) : 0;
  const near = share > NEAR;
  const short = `${size(bytes)} of ${size(limit)}`;
  return { pct: `${Math.round(share * 100)}%`, near, label: `${short} used`, short };
}

/** A trigger's `keep` in words: a count, or a duration the log carries as seconds, such as "7776000s". */
export function keepWords(keep) {
  if (typeof keep === "number") return `Keeps its newest ${keep} ${keep === 1 ? "entry" : "entries"}.`;
  const seconds = Number(/^(\d+)s$/.exec(String(keep))?.[1]);
  if (!seconds) return "";
  const [n, unit] = seconds % 86400 === 0 ? [seconds / 86400, "day"] : seconds % 3600 === 0 ? [seconds / 3600, "hour"] : [seconds, "second"];
  return `Keeps ${n} ${unit}${n === 1 ? "" : "s"} of entries.`;
}

/** Who wrote an entry or document: its task's key, or a person's import. */
export const writer = (row) => (row.task ? `task ${row.task}` : "imported by a person");

/** "1 entry, 2 documents": a journal's counts in words. */
export function counts({ entries, documents }) {
  const word = (n, one, many) => `${n} ${n === 1 ? one : many}`;
  return documents ? `${word(entries, "entry", "entries")}, ${word(documents, "document", "documents")}` : word(entries, "entry", "entries");
}

/** The address of a trigger's journal part. */
export const journalHref = (trigger, part = "entries") => `/journals/${encodeURIComponent(trigger)}${part === "documents" ? "/documents" : ""}`;
