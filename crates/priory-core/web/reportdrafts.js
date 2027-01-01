// A person's drafts on one report (DESIGN.md, Reports, Comment mode): what each one names, the
// parts a send goes in, and the words of each state. No drawing, no IO.

/** The most comments one send holds, as the daemon takes them. */
export const MOST = 20;
/** The most bytes of comments one send to another runner's report holds, under the log's 64 KB. */
export const REMOTE_BYTES = 60 * 1024;
/** How long a send waits for Undo, in ms, as a review's does. */
export const HOLD_MS = 5000;

/**
 * A draft: `row`, the row's id in the reader, `quote`, the row as it read when the draft was
 * written, and `text`.
 * @typedef {{ row: string, quote: string, text: string }} Draft
 * A part: `kind` "row", "headline", "stat", "chart", "prose" or "table", `target` a row's own id,
 * and `anchor` what names it in a send.
 * @typedef {{ id: string, kind: string, target: string | null, section: string | null, index: number | null, quote: string, anchor: object }} Row
 */

/** The device's key of report `task`'s drafts, `laptop:7` for another runner's. @param {string | number} task */
export const draftsKey = (task) => `priory.report.drafts.${task}`;

/** The drafts a device kept, dropping any entry that is not a draft. @param {unknown} kept @returns {Draft[]} */
export const draftsOf = (kept) => (Array.isArray(kept)
  ? kept.filter((draft) => typeof draft?.row === "string" && typeof draft.text === "string" && draft.text.trim()).map(({ row, quote, text }) => ({ row, quote: String(quote ?? ""), text }))
  : []);

/** `drafts` with the draft on `row` set to `text`, added last when new, and dropped when `text` is blank. @param {Draft[]} drafts @param {Row} row @param {string} text */
export function keepDraft(drafts, row, text) {
  const at = drafts.findIndex((draft) => draft.row === row.id);
  if (!text.trim()) return at < 0 ? drafts : drafts.filter((_, index) => index !== at);
  const draft = { row: row.id, quote: row.quote, text };
  return at < 0 ? [...drafts, draft] : drafts.map((each, index) => (index === at ? draft : each));
}

// A reader id is `[section, id]` for a row with an id and `[section, place]` for one without.
const idOf = (/** @type {string} */ id) => {
  try {
    const found = JSON.parse(id);
    return Array.isArray(found) ? found : [];
  } catch {
    return [];
  }
};

// What places a part named only by its place: the parts that can take its draft, and the id of its draft once gone.
function byPlace(id) {
  const found = idOf(id);
  if (found.length === 2 && typeof found[1] === "number") {
    const [section, place] = found;
    return { same: (/** @type {Row} */ row) => row.kind === "row" && row.section === section && row.target == null, gone: JSON.stringify([section, null, place]) };
  }
  const [kind, section, place] = found;
  if (found.length !== 3 || (kind !== "prose" && kind !== "table") || typeof place !== "number") return null;
  return { same: (/** @type {Row} */ row) => row.kind === kind && row.section === section, gone: JSON.stringify([kind, section, null, place]) };
}

/**
 * Where a draft sits once the report is written again. A part its name finds (a row with an id, the
 * headline, a number or a chart point) keeps its draft by that name, and is gone while no part has it.
 * A part found by its place (a row without an id, a paragraph or a table row) keeps it when the part
 * at its place still reads as its quote, else the one other part of its kind and section that does,
 * else it is gone, under an id no part has. `taken` holds the parts other drafts sit on. Returns the
 * draft's reader id.
 * @param {{ row: string, quote: string }} draft @param {Map<string, Row>} rows @param {Set<string>} taken
 */
export function placeOf(draft, rows, taken = new Set()) {
  const place = byPlace(draft.row);
  if (!place) return draft.row;
  if (rows.get(draft.row)?.quote === draft.quote) return draft.row;
  const same = [...rows.values()].filter((row) => place.same(row) && row.quote === draft.quote && !taken.has(row.id));
  return same.length === 1 ? same[0].id : place.gone;
}

/** `drafts` with each one on its row by `placeOf`, or `drafts` itself when none moves. @param {Draft[]} drafts @param {Map<string, Row>} rows */
export function placeDrafts(drafts, rows) {
  const taken = new Set(drafts.filter((draft) => placeOf(draft, rows) === draft.row).map((draft) => draft.row));
  let moved = false;
  const next = drafts.map((draft) => {
    if (taken.has(draft.row)) return draft;
    const row = placeOf(draft, rows, taken);
    if (row === draft.row) return draft;
    moved = true;
    if (rows.has(row)) taken.add(row);
    return { ...draft, row };
  });
  return moved ? next : drafts;
}

/** The device's key of the part of report `task` it sent and never heard back about. @param {string | number} task */
export const unsureKey = (task) => `priory.report.unsure.${task}`;

/**
 * That part as a device kept it, `{ body, drafts }`: the send's body as it went, call id included,
 * and the drafts it held, or null.
 * @param {unknown} kept
 */
export function unsureOf(kept) {
  const found = /** @type {any} */ (kept);
  const body = found?.body;
  if (!body || typeof body.call !== "string" || !Array.isArray(body.comments) || body.revision == null) return null;
  return { body, drafts: draftsOf(found.drafts) };
}

/**
 * The comment of the send for `draft`, given the report's parts by their reader id: a row with an id
 * by it, any other part by its anchor, and a draft whose part is gone as a comment on the report,
 * with its quote.
 * @param {Draft} draft @param {Map<string, Row>} rows
 */
export function commentOf(draft, rows) {
  const row = rows.get(draft.row);
  if (!row) return { anchor: { kind: "headline" }, text: `On “${draft.quote}”, which this report no longer shows:\n${draft.text}` };
  if (row.target != null) return { row: row.target, text: draft.text };
  return { anchor: row.anchor, text: draft.text };
}

const bytes = (/** @type {unknown} */ value) => new TextEncoder().encode(JSON.stringify(value)).length;

/**
 * The parts a send of `comments` goes in, in order: at most `MOST` each, and on another runner's
 * report at most `REMOTE_BYTES` of comments each. Each part is a list of indexes into `comments`.
 * @param {object[]} comments @param {{ remote: boolean }} options
 */
export function partsOf(comments, { remote }) {
  /** @type {number[][]} */
  const parts = [];
  let size = 0;
  comments.forEach((comment, index) => {
    const weight = remote ? bytes(comment) + 1 : 0;
    const last = parts.at(-1);
    if (last && last.length < MOST && size + weight <= REMOTE_BYTES) {
      last.push(index);
      size += weight;
      return;
    }
    parts.push([index]);
    size = weight;
  });
  return parts;
}

/** The revision and thread ids a stored send names, from the daemon's `comments 7, 8 on task 1's report at revision 5`. @param {string | undefined} ok */
export function storedOf(ok) {
  const found = /^comments? ([\d, ]+) on .* at revision (\d+)/.exec(ok ?? "");
  if (!found) return null;
  return { threads: found[1].split(",").map((id) => Number(id.trim())).filter(Number.isInteger), revision: Number(found[2]) };
}

/** A refusal's reason without the `comment 3: ` its send names it by. @param {string} error */
export const reasonOf = (error) => error.replace(/^comment \d+: /, "");

const plural = (/** @type {number} */ count, /** @type {string} */ one, /** @type {string} */ many) => `${count} ${count === 1 ? one : many}`;

/** "1 draft" or "3 drafts". @param {number} count */
export const draftWords = (count) => plural(count, "draft", "drafts");

/** "1 comment" or "3 comments". @param {number} count */
export const commentWords = (count) => plural(count, "comment", "comments");

/** What the hold says while it waits: "Sending 3 comments to Lark in 4 s." @param {number} count @param {string} to @param {number} left */
export const holdWords = (count, to, left) => `Sending ${commentWords(count)} to ${to} in ${left} s.`;

/** What the page says when a send of `total` drafts stopped after `sent` of them, and why. @param {number} sent @param {number} total @param {string} why */
export function stoppedWords(sent, total, why) {
  const kept = total - sent;
  const lead = sent ? `${sent} of ${total} sent. The other ${kept} ${kept === 1 ? "is" : "are"} kept as ${kept === 1 ? "a draft" : "drafts"}.` : `Not sent. Your ${plural(total, "draft is", "drafts are")} kept, as you wrote ${total === 1 ? "it" : "them"}.`;
  return `${lead} ${why}`;
}
