// The report view model of the web view's Reports panel: `priory report show --json` in, sections,
// rows, picks and threads out. No drawing, no IO. It knows no section by name.
import { changesOf, placeOf } from "./changes.js";
import { dayText } from "./shelf.js";

const sameDay = (/** @type {number} */ at, /** @type {number} */ now) => new Date(at).toDateString() === new Date(now).toDateString();
const clock = (/** @type {number} */ at) => new Date(at).toLocaleTimeString("en", { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
const date = (/** @type {number} */ at) => new Date(at).toLocaleString("en", { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", hourCycle: "h23" });

/** A time of day today, else a date; a time that is not RFC 3339 shows as written. @param {string | null} text @param {number} now */
function when(text, now) {
  const at = Date.parse(text ?? "");
  if (Number.isNaN(at)) return text ?? null;
  return sameDay(at, now) ? clock(at) : date(at);
}

/**
 * @typedef {{ label: string, key: string, recommended: boolean }} Option
 * @typedef {{ id: string, state: "open" | "agreed" | "applied", options: Option[], chosen: string | null, note: string | null, recommended: string | null }} Pick
 * @typedef {ReturnType<typeof row>} Row
 * @typedef {{ state?: "all" | "open" | "picked", recommends?: (string | null)[] }} Filter a section's chips:
 *   the picks' state, and the options they recommend, null for none
 * @typedef {{ state: { id: "all" | "open" | "picked", count: number }[], recommends: { option: string | null, count: number }[] }} Chips
 * @typedef {{ id: string, title: string, count: number, rows: Row[], chips: Chips | null, filter: Required<Filter>,
 *   recommended: { row: string, pick: string, option: string }[], note: string | null }} Section
 */

/**
 * An open pick's options; a chosen one folds to its choice and what the workflow did with it, and
 * keeps its options until the workflow applies it, since Change reopens them.
 * @param {any} pick @returns {Pick}
 */
function choice(pick) {
  const options = pick.options.map((/** @type {string} */ label, /** @type {number} */ index) => ({
    label,
    key: index < 9 ? String(index + 1) : "",
    recommended: label === pick.recommended,
  }));
  if (pick.chosen != null) {
    return {
      id: pick.id,
      state: pick.applied == null ? "agreed" : "applied",
      options: pick.applied == null ? options : [],
      chosen: pick.chosen,
      note: pick.applied ?? "Waiting for the workflow to apply it.",
      recommended: pick.recommended ?? null,
    };
  }
  // The recommended option carries its own mark, so an open pick needs no note.
  return { id: pick.id, state: "open", options, note: null, chosen: null, recommended: pick.recommended ?? null };
}

/** The longest quote of a part the web view shows, in characters, as the daemon cuts its own. */
const QUOTE = 280;

/** `text` cut at `QUOTE` characters, not UTF-16 units, with `…` when it was longer. @param {string} text */
const cut = (text) => {
  const chars = Array.from(text);
  return chars.length > QUOTE ? `${chars.slice(0, QUOTE).join("")}…` : text;
};

/** The reader id of the part an anchor names, as `part` gives it. @param {any} anchor */
function placeOfAnchor(anchor) {
  if (anchor.kind === "headline") return JSON.stringify(["headline"]);
  if (anchor.kind === "row") return anchor.row == null ? JSON.stringify([anchor.section, anchor.index]) : null;
  return JSON.stringify([anchor.kind, anchor.section, anchor.label ?? anchor.index]);
}

/** @param {any} thread @param {number} now */
const threadOf = (thread, now) => ({
  ...comment(thread, now),
  resolved: thread.resolved,
  quote: thread.quote ?? null,
  part: thread.part ?? "here",
  replies: thread.replies.map((/** @type {any} */ reply) => comment(reply, now)),
});

/**
 * A part of a block, or the headline: its reader id, its anchor, and its quote as the daemon makes it.
 * @param {string} kind @param {string | null} section @param {string | number | null} key @param {string} text @param {Map<string, any[]>} on
 */
function part(kind, section, key, text, on) {
  const id = kind === "headline" ? JSON.stringify(["headline"]) : JSON.stringify([kind, section, key]);
  const named = typeof key === "string" ? { label: key } : { index: key };
  return {
    id,
    kind,
    section,
    index: typeof key === "number" ? key : null,
    target: null,
    anchor: kind === "headline" ? { kind } : { kind, section, ...named },
    text,
    quote: cut(text),
    commentable: true,
    threads: on.get(id) ?? [],
  };
}

/** The paragraphs of `text` as the daemon splits them: its lines between blank lines. @param {string} text */
const paragraphs = (text) => text.split("\n").reduce((found, line) => {
  if (!line.trim()) found.push([]);
  else found.at(-1).push(line);
  return found;
}, [[]]).filter((lines) => lines.length).map((lines) => lines.join("\n"));

/**
 * What a block section draws, each of its parts with its threads: numbers, chart points, table rows
 * or paragraphs. A number's and a point's text is the row that stands in for it.
 * @param {any} section @param {Map<string, any[]>} on
 */
function block(section, on) {
  const lines = section.rows.map((/** @type {any} */ row) => row.text);
  if (section.kind === "stats") {
    return { kind: "stats", stats: section.stats.map((/** @type {any} */ stat, /** @type {number} */ at) => ({ ...stat, part: part("stat", section.id, stat.label, lines[at] ?? stat.label, on) })) };
  }
  if (section.kind === "chart") {
    const { chart } = section;
    const points = chart.labels.map((/** @type {string} */ label, /** @type {number} */ at) => ({
      label, value: chart.values[at], previous: chart.previous?.[at] ?? null, part: part("chart", section.id, label, lines[at] ?? label, on),
    }));
    return { kind: "chart", form: chart.form, unit: chart.unit ?? null, note: chart.note ?? null, points, most: Math.max(0, ...chart.values, ...(chart.previous ?? [])) };
  }
  if (section.kind === "table") {
    const { columns, cells } = section.table;
    return { kind: "table", columns, rows: cells.map((/** @type {string[]} */ row, /** @type {number} */ at) => ({ cells: row, part: part("table", section.id, at, row.join(" · "), on) })) };
  }
  if (section.kind === "prose") return { kind: "prose", paragraphs: paragraphs(section.text ?? "").map((text, at) => part("prose", section.id, at, text, on)) };
  return null;
}

/** The parts of a block, in the order it draws them. @param {NonNullable<ReturnType<typeof block>>} drawn */
const blockParts = (drawn) => {
  if (drawn.kind === "stats") return drawn.stats.map((stat) => stat.part);
  if (drawn.kind === "chart") return drawn.points.map((point) => point.part);
  if (drawn.kind === "table") return drawn.rows.map((each) => each.part);
  return drawn.paragraphs;
};

/**
 * @param {any} section @param {any} row @param {number} index @param {number} now @param {Map<string, any[]>} on
 *   the report's threads by the reader id of their part
 * @param {Map<number, any>} anchored each thread of the report by its id, with its quote and part
 */
function row(section, row, index, now, on, anchored, tagged) {
  const quote = [row.key, row.text].filter(Boolean).join(" ");
  const id = JSON.stringify([section.id, row.id ?? index]);
  const own = row.id == null
    ? on.get(id) ?? []
    : (row.comments ?? []).map((/** @type {any} */ thread) => threadOf({ ...anchored.get(thread.id), ...thread }, now));
  return {
    // A row without an id goes by its place: a number, which no row id (a string) equals.
    id,
    kind: "row",
    tile: row.state ?? null,
    key: row.key ?? null,
    text: row.text,
    meta: row.meta ?? null,
    owner: row.owner ?? null,
    time: when(row.time, now),
    pick: row.pick ? choice(row.pick) : null,
    // The row's own id, which a comment names; a row without one is named by its section and place.
    target: row.id ?? null,
    section: section.id,
    index,
    anchor: { kind: "row", section: section.id, index },
    commentable: true,
    // New since the report before, and tagged so: a section mostly new tags none of its rows.
    fresh: Boolean(tagged?.has(placeOf(section.id, index))),
    quote: cut(quote),
    threads: own,
  };
}

/** @param {any} entry @param {number} now */
const comment = (entry, now) => ({ id: entry.id, author: entry.author, when: when(entry.created, now), text: entry.text });

/**
 * @param {{ revision: number, report: any }} read
 * @param {{ now: number, view?: string, query?: string, filters?: Record<string, Filter> }} options
 *   `view` is "all", the default, or "picks"; `query` keeps the rows that hold it;
 *   `filters` holds each section's chips by its id
 */
export function dossier(read, { now, view = "all", query = "", filters = {} }) {
  const { report } = read;
  const threads = report.comments ?? [];
  const anchored = new Map(threads.map((/** @type {any} */ thread) => [thread.id, thread]));
  /** @type {Map<string, any[]>} */
  const on = new Map();
  for (const thread of threads) {
    const at = thread.anchor && thread.part !== "gone" ? placeOfAnchor(thread.anchor) : null;
    if (at) on.set(at, [...(on.get(at) ?? []), threadOf(thread, now)]);
  }
  const headline = part("headline", null, null, report.headline ?? report.greeting, on);
  const changed = changesOf(report.changes, dayText(new Date(now || Date.now())));
  const needle = query.trim().toLowerCase();
  const picks = report.sections.flatMap((/** @type {any} */ section) => section.rows).map((/** @type {any} */ row) => row.pick).filter(Boolean);
  const agreed = picks.filter((/** @type {any} */ pick) => pick.chosen != null).length;
  const open = picks.length - agreed;
  const since = Date.parse(report.since);
  const from = sameDay(since, now) ? clock(since) : `${new Date(since).toLocaleDateString("en", { weekday: "short" })} ${clock(since)}`;
  const left = !picks.length ? "" : open ? ` ${open} ${open === 1 ? "pick" : "picks"} to agree.` : " Every pick is agreed.";
  /** @type {Section[]} */
  const sections = report.sections.map((/** @type {any} */ section) => {
    // A block draws itself, and the rows that stand in for it are left out.
    const drawn = section.kind ? block(section, on) : null;
    const all = drawn ? [] : section.rows.map((/** @type {any} */ candidate, /** @type {number} */ index) => row(section, candidate, index, now, on, anchored, changed?.tagged))
      .filter((/** @type {Row} */ candidate) => view !== "picks" || candidate.pick?.state === "open");
    const parts = drawn ? blockParts(drawn) : [];
    const found = needle ? parts.filter((candidate) => holds(candidate, needle)).length : parts.length;
    // A filter kept from another report applies only through the chips this section still shows.
    const state = filters[section.id]?.state ?? "all";
    const offered = chips(all, state);
    const filter = offered
      ? { state, recommends: (filters[section.id]?.recommends ?? []).filter((option) => offered.recommends.some((chip) => chip.option === option)) }
      : { state: /** @type {const} */ ("all"), recommends: [] };
    const rows = all.filter((candidate) => keeps(candidate, filter) && (!needle || holds(candidate, needle)));
    return {
      id: section.id,
      title: section.title,
      count: section.count ?? (drawn ? parts.length : section.rows.length),
      rows,
      block: drawn && view !== "picks" && (!needle || found) ? drawn : null,
      parts,
      found,
      chips: offered,
      filter,
      note: changed?.notes.get(section.id) ?? null,
      recommended: rows.flatMap((candidate) => (candidate.pick?.state === "open" && candidate.pick.recommended != null
        ? [{ row: candidate.id, pick: candidate.pick.id, option: candidate.pick.recommended }] : [])),
    };
  });
  const shown = sections.filter((section) => (view !== "picks" && !needle) || section.rows.length || section.block);
  return {
    task: report.task,
    revision: report.revision,
    waited: read.revision,
    date: new Date(`${report.date}T00:00:00Z`).toLocaleDateString("en", { month: "short", day: "numeric", timeZone: "UTC" }),
    greeting: report.greeting,
    since: `Since ${from}.${left}`,
    progress: { agreed, total: picks.length, label: picks.length ? `${agreed} of ${picks.length} agreed` : "No picks" },
    views: [{ id: "all", label: "All sections", count: null }, { id: "picks", label: "Picks", count: open }],
    sections: shown,
    // How many rows a search found; null without one.
    found: needle ? shown.reduce((sum, section) => sum + section.rows.length + (section.block ? section.found : 0), 0) : null,
    headline,
    changed,
    // The threads whose part the report no longer shows, each with its quote.
    gone: threads.filter((/** @type {any} */ thread) => thread.part === "gone" && thread.quote != null).map((/** @type {any} */ thread) => threadOf(thread, now)),
  };
}

const picked = (/** @type {Row} */ candidate) => candidate.pick != null && candidate.pick.state !== "open";

/** Whether a section's chips keep `candidate`: a state chip other than all, or a recommends chip, keeps only picks. @param {Row} candidate @param {Required<Filter>} filter */
function keeps(candidate, { state, recommends }) {
  if (state !== "all" && (!candidate.pick || picked(candidate) !== (state === "picked"))) return false;
  return !recommends.length || (candidate.pick != null && recommends.includes(candidate.pick.recommended));
}

/**
 * A section's chips with their counts, none for a section without a pick. The recommends chips count
 * the rows the state chip keeps, in the order their options first show, with None last.
 * @param {Row[]} rows @param {Required<Filter>["state"]} state @returns {Chips | null}
 */
function chips(rows, state) {
  const picks = rows.filter((candidate) => candidate.pick);
  if (!picks.length) return null;
  const open = picks.filter((candidate) => !picked(candidate)).length;
  /** @type {Map<string | null, number>} */
  const counts = new Map();
  for (const candidate of picks.filter((each) => keeps(each, { state, recommends: [] }))) {
    const option = candidate.pick?.recommended ?? null;
    counts.set(option, (counts.get(option) ?? 0) + 1);
  }
  const none = counts.get(null);
  counts.delete(null);
  if (none) counts.set(null, none);
  return {
    state: [{ id: "all", count: rows.length }, { id: "open", count: open }, { id: "picked", count: picks.length - open }],
    recommends: [...counts].map(([option, count]) => ({ option, count })),
  };
}

/** Whether a row's key, text, meta, owner or a comment in its threads holds `needle`. @param {Row} row @param {string} needle */
const holds = (row, needle) => [row.key, row.text, row.meta, row.owner, ...row.threads.flatMap((thread) => [thread, ...thread.replies].map((entry) => entry.text))]
  .some((text) => text?.toLowerCase().includes(needle));

/**
 * The next row with a pick to agree after row `after`, wrapping to the first; null when none is left.
 * @param {ReturnType<typeof dossier>} view @param {string | null} after
 */
export function nextPick(view, after) {
  const rows = view.sections.flatMap((section) => section.rows);
  const at = rows.findIndex((candidate) => candidate.id === after);
  const open = (/** @type {Row} */ candidate) => candidate.pick?.state === "open";
  return (rows.slice(at + 1).find(open) ?? rows.find(open))?.id ?? null;
}

/**
 * Why a pick did not go, given what was sent, the report as Priory shows it now, and the CLI's error.
 * `from` is the choice a Change replaces.
 * @param {{ pick: string, option: string, revision: number, from?: string | null }} sent
 * @param {{ revision: number, report: any } | null} fresh
 * @param {string} error
 */
export function refusal(sent, fresh, error) {
  if (!fresh) return `Not sent: ${error}.`;
  const pick = fresh.report.sections.flatMap((/** @type {any} */ section) => section.rows)
    .map((/** @type {any} */ row) => row.pick).find((/** @type {any} */ candidate) => candidate?.id === sent.pick);
  if (!pick) return "The report no longer holds this pick.";
  if (pick.chosen != null && (pick.chosen !== sent.from || pick.applied != null)) return `Already picked ${pick.chosen}.`;
  if (fresh.report.revision !== sent.revision) return `The report changed to revision ${fresh.report.revision}. Read it and pick again.`;
  return `Not sent: ${error}.`;
}

/** Every part of the report that takes a comment: the headline, then each section's rows or block parts. @param {ReturnType<typeof dossier>} view */
export const everyPart = (view) => [view.headline, ...view.sections.flatMap((section) => (section.block ? section.parts : section.rows))];

const ENDED = ["done", "failed", "dropped"];

/**
 * Who reads a new comment on `report`, as its `reader` says, or, from a server before it, as the
 * task's `state` on this machine says: `closed` with the task's state and why once nobody does,
 * else `abbot` once its task ended, and `to`, the name the page gives the receiver.
 * @param {any} report @param {string | undefined} state the task's state, for this machine's report
 * @returns {{ closed: { task: string, why: string | null } | null, abbot: { name: string, task: string, state: string | null, until: string | null } | null, to: string }}
 */
export function readerOf(report, state) {
  const reader = report.reader;
  const named = report.writer?.abbot?.name ?? "the agent";
  if (reader?.kind === "nobody") return { closed: { task: reader.task, why: reader.why ?? null }, abbot: null, to: named };
  if (reader?.kind === "abbot") {
    const { name, state: now, until } = reader.abbot;
    const abbotName = name ?? reader.abbot.id;
    return { closed: null, abbot: { name: abbotName, task: reader.task, state: now ?? null, until: until ?? null }, to: abbotName };
  }
  if (!reader && !report.runner && ENDED.includes(state ?? "")) return { closed: { task: state ?? "", why: null }, abbot: null, to: named };
  return { closed: null, abbot: null, to: named };
}

/**
 * What the page says of an abbot's state when it reads comments later, or null when it reads them now.
 * @param {{ name: string, state: string | null, until: string | null }} abbot @param {(at: string) => string} at a time of day
 */
export function abbotLater({ name, state, until }, at) {
  const by = until ? ` until ${at(until)}` : "";
  if (state === "paused") return `${name} is paused by its breaker: it reads them once a person answers its ask.`;
  if (state === "capped") return `${name} is at its day cap: it reads them${by ? ` after${by.slice(" until".length)}` : " once the next budget day starts"}.`;
  if (state === "retired") return `${name} is retired. Its message wakes still read them.`;
  return null;
}
