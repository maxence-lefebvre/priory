// What the Journals panel shows of a journal (DESIGN.md, Journals panel). Agent text stays text:
// nothing here builds HTML, and the panel renders each string as a text child.
import { LIMITS, plain, treeOf } from "./md.js";

/** The share of the 8 MB limit over which the bar turns ochre. */
const NEAR = 0.8;

/**
 * An entry body's one-line summary: its "summary" string when present, else its first line, as the
 * words its Markdown shows. Another body is its JSON.
 */
export function summary(body) {
  if (body && typeof body === "object" && !Array.isArray(body) && typeof body.summary === "string" && body.summary.trim()) return words(firstLine(body.summary));
  return typeof body === "string" ? words(firstLine(body)) : firstLine(JSON.stringify(body) ?? "");
}

const firstLine = (text) => text.split("\n").find((line) => line.trim()) ?? "";
// A line that parses to no words, such as a lone image, stays as written. A refresh draws the same
// lines again, so each line's words are kept, up to WORDS_KEPT lines.
const WORDS_KEPT = 500;
const kept = new Map();
const words = (line) => {
  let said = kept.get(line);
  if (said !== undefined) return said;
  const tree = treeOf(line.slice(0, LIMITS.now));
  said = (tree && plain(tree).trim()) || line;
  if (kept.size >= WORDS_KEPT) kept.delete(kept.keys().next().value);
  kept.set(line, said);
  return said;
};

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

/** A trigger's `keep` as the journal line's end, ", keeps 90 days": a count, or a duration the log carries as seconds, such as "7776000s". */
export function keepWords(keep) {
  if (typeof keep === "number") return `, keeps its newest ${keep} ${keep === 1 ? "entry" : "entries"}`;
  const seconds = Number(/^(\d+)s$/.exec(String(keep))?.[1]);
  if (!seconds) return "";
  const [n, unit] = seconds % 86400 === 0 ? [seconds / 86400, "day"] : seconds % 3600 === 0 ? [seconds / 3600, "hour"] : [seconds, "second"];
  return `, keeps ${n} ${unit}${n === 1 ? "" : "s"}`;
}

/** Who wrote an entry or document: its task's key, or a person's import. */
export const writer = (row) => (row.task ? `task ${row.task}` : "imported by a person");

/** "1 entry, 2 documents": a journal's counts in words. */
export function counts({ entries, documents }) {
  const word = (n, one, many) => `${n} ${n === 1 ? one : many}`;
  return documents ? `${word(entries, "entry", "entries")}, ${word(documents, "document", "documents")}` : word(entries, "entry", "entries");
}

/**
 * The abbot that owns `trigger`'s journal, or null. `owners` is what the abbots' panels name: `ids`,
 * and `triggers`, each one's own journal, its triggers and its projects' journals, by the abbot's id.
 * Its compaction triggers are `abbot-<id>-compact` and `abbot-<id>.<key>-compact`.
 */
export const ownerOf = (trigger, { ids, triggers }) => triggers.get(trigger) ?? ids.find((id) => trigger.startsWith(`abbot-${id}-`) || trigger.startsWith(`abbot-${id}.`)) ?? null;

/** An abbot's journal on its page: its own unless `trigger` names another it owns, at the entry or the part `hash` names. */
export const abbotJournal = (id, trigger, hash = "journal") => `/abbots/${encodeURIComponent(id)}${trigger === `abbot-${id}` ? "" : `?journal=${encodeURIComponent(trigger)}`}#${hash}`;

/**
 * The address of a trigger's journal part: under its abbot, else under Settings, or the old
 * address while `owners` are not read yet, which moves once they are.
 */
export function journalHref(trigger, part = "entries", owners = null) {
  const owner = owners && ownerOf(trigger, owners);
  if (owner) return abbotJournal(owner, trigger, part === "documents" ? "documents" : "journal");
  return `${owners ? "/menu" : ""}/journals/${encodeURIComponent(trigger)}${part === "documents" ? "/documents" : ""}`;
}

/**
 * What a list of entries, newest first, saw before and what just arrived. `ids` is the list's ids;
 * `scope` the kind filter, whose change seeds the list again; `atTop` whether the person is at its
 * top. Only ids above the newest one shown arrive: an older page appends below and counts for
 * nothing. `above` is how many rows the last change put above the person's place, and `unseen`
 * how many arrived while they were scrolled.
 */
export function arrive(seen, ids, scope, atTop) {
  if (!seen || seen.scope !== scope || (!seen.all && ids.length)) {
    return { scope, ids, all: ids.length ? new Set(ids) : null, fresh: new Set(), above: 0, unseen: 0 };
  }
  if (!seen.all) return seen;
  if (ids.join("\n") === seen.ids.join("\n")) return atTop && seen.unseen ? { ...seen, above: 0, unseen: 0 } : seen;
  const top = ids.findIndex((id) => seen.all.has(id));
  const added = (top < 0 ? ids : ids.slice(0, top)).filter((id) => !seen.all.has(id));
  return {
    scope,
    ids,
    all: new Set([...seen.all, ...ids]),
    fresh: new Set([...seen.fresh, ...added]),
    above: added.length,
    unseen: atTop ? 0 : seen.unseen + added.length,
  };
}
