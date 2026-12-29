// The review guide's model (DESIGN.md, Review): what its panel says, when it starts by itself, its
// steps and the files of the diff they name, what it leaves out, its stations and the quiz's score.
// Only page.js holds it.
import { leftOut, rangeOf } from "./steps.js";

/** A change smaller than this many lines gets a guide on a tap only. */
export const SMALL = 50;

/** How long a run takes before the panel says it is slower than a guide's usual minute. */
export const SLOW_MS = 90_000;

/**
 * What a press costs, for a pull request no task holds: one run of `model`, and where `usage`, the
 * read of `/api/usage`, says the daemon's account stands against its five-hour window. Before the
 * read, `usage` is undefined and a line of the same height holds its place, so no button moves.
 */
export function costWords(model, usage) {
  const run = `A guide is one run of ${model ?? "the guide's model"}, about a minute and 32k tokens. Nothing starts until you press.`;
  if (usage === undefined) return { run, window: "Reading where the usage limits stand." };
  const account = usage?.accounts?.[0];
  if (account?.api) return { run, window: "This account is billed by use: the run is paid by its tokens." };
  const window = account?.windows?.find((one) => one.window === "five_hour");
  if (!window || window.used == null || window.state === "none") return { run, window: null };
  const used = `The five-hour usage window is at ${Math.round(window.used)}%${window.state === "stale" ? ", in an older reading" : ""}`;
  const cap = window.cap?.applies ? `; runs wait at ${window.cap.ceiling}%` : "";
  return { run, window: `${used}${cap}.` };
}

/**
 * What the guide's panel shows for `read`, the guide's read: `loading`, `idle` (none asked for at
 * this head), `none` (none can be, `reason` says why), `waiting`, `writing`, `ready`, `failed` or
 * `stopped`. A guide of an older head that did not end ready reads `idle`: nothing asked for this one.
 */
export function stateOf(read) {
  if (!read) return "loading";
  if (read.state === "none") return read.head ? "idle" : "none";
  if (read.stale && !["ready", "queued", "running"].includes(read.state)) return "idle";
  return { queued: "waiting", running: "writing" }[read.state] ?? read.state;
}

/**
 * Whether the guide starts as the review opens, at the first read only: no guide was asked for at
 * this head, the change has `lines` changed lines or more than SMALL, `auto` is this device's
 * setting, and the pull request is not merged. A failed or stopped guide, or an older head's, waits
 * for a tap, since a start would run it again.
 */
export const startsOnOpen = ({ read, lines, auto, merged }) => Boolean(auto && !merged && lines >= SMALL && read?.state === "none" && read.head);

// The characters the server writes out as \u{..} in a file's name: a control other than a newline
// or a tab, a bidirectional control, or an invisible format character.
const RUN_HIDDEN = /(?![\n\t])[\p{Cc}\u00ad\u061c\u180e\u200b-\u200f\u2028-\u202e\u2060-\u2069\ufeff\u{e0000}-\u{e007f}]/gu;

/** `path` as the guide names it: each hidden character as `\u{202e}`. */
const nameOf = (path) => path.replace(RUN_HIDDEN, (char) => `\\u{${char.codePointAt(0).toString(16)}}`);

/** Each file of `files` by the name the guide reads it by, with ` (2)` after a name two paths share, and by its path. */
export function namesOf(files) {
  const named = new Map();
  for (const file of [...files].sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0))) {
    const base = nameOf(file.path);
    let name = base;
    for (let next = 2; named.has(name); next += 1) name = `${base} (${next})`;
    named.set(name, file);
  }
  for (const file of files) if (!named.has(file.path)) named.set(file.path, file);
  return named;
}

/**
 * The guide's steps, each with `n`, `title`, `text`, `name` (the file as the guide wrote it), `file`
 * (the file of the diff, or null), `range` and `more`, its other ranges.
 */
export function stepsOf(guide, named) {
  return (guide?.steps ?? []).slice(0, 8).map((step, at) => ({
    n: at + 1,
    title: String(step.title ?? ""),
    text: step.text ? String(step.text) : "",
    name: String(step.file ?? ""),
    file: named.get(step.file) ?? null,
    range: rangeOf(step.lines),
    more: (step.more ?? []).map((one) => ({ name: String(one.file ?? ""), file: named.get(one.file) ?? null, range: rangeOf(one.lines) })),
  }));
}

/**
 * What the guide does not show: `files`, each file of the diff that no step names or that the
 * server lists as outside, and `names`, what the server lists that matches no file on screen. A
 * file stays outside unless a step names it and the server agrees, so a guide never hides one.
 */
export function outsideOf(read, files, named, steps) {
  const shown = new Set(steps.flatMap((step) => [step.file, ...step.more.map((one) => one.file)]).filter(Boolean));
  const listed = new Set();
  const names = [];
  for (const name of read?.outside ?? []) {
    const file = named.get(name);
    if (file) listed.add(file);
    else names.push(name);
  }
  return { files: files.filter((file) => listed.has(file) || !shown.has(file)), names };
}

/**
 * The changed lines of the steps' own files that no step shows, each file's `{ file, count, first, side }`,
 * from `pages`, each file's first page of hunks. A file in `outside` counts there, so not here.
 */
export function unshownOf(steps, pages, outside) {
  const out = new Set(outside);
  const own = [...new Set(steps.flatMap((step) => [step.file, ...step.more.map((one) => one.file)]).filter((file) => file && !out.has(file)))];
  return own.map((file) => {
    const ranges = steps.flatMap((step) => [...(step.file === file ? [step.range] : []), ...step.more.filter((one) => one.file === file).map((one) => one.range)]);
    const side = file.status === "deleted" ? "old" : "new";
    const left = leftOut(pages.find((one) => one.path === file.path)?.hunks ?? [], ranges, side);
    // Lines past the first page are in no step unless a step holds the whole file.
    const past = ranges.some((range) => !range) ? 0 : Math.max((file.added ?? 0) + (file.deleted ?? 0) - left.read, 0);
    return { file, count: left.count + past, first: left.first, side };
  }).filter((one) => one.count > 0);
}

/**
 * Whether guide `read` is for a later push than `shown`, the commit on screen. When both differ from
 * the pull request's head, only `earlier`, what the page decided before for this guide and screen, can tell.
 */
export function aheadOf(read, shown, earlier) {
  if (!read?.head || !shown || read.head === shown || read.current_head === shown) return false;
  if (!read.stale) return true;
  return earlier ?? false;
}

/** The stations of a walk, in order: each step's number as text, then `outside` and `quiz` when the guide has them. */
export const stationsOf = (steps, outside, questions) => [...steps.map((step) => String(step.n)), ...(outside ? ["outside"] : []), ...(questions ? ["quiz"] : [])];

const PROGRESS = "priory.review.guide.";

/** What this device keeps of guide `id`: the stations visited, the last one, and each question's first try. */
export function progressOf(storage, id) {
  try {
    const kept = JSON.parse(storage.getItem(PROGRESS + id) ?? "null");
    return { visited: Array.isArray(kept?.visited) ? kept.visited : [], at: typeof kept?.at === "string" ? kept.at : null, first: kept?.first && typeof kept.first === "object" ? kept.first : {} };
  } catch {
    return { visited: [], at: null, first: {} };
  }
}

export function keepProgress(storage, id, progress) {
  try {
    storage.setItem(PROGRESS + id, JSON.stringify(progress));
  } catch {
    // A full or refused storage keeps the walk for this visit.
  }
}

/**
 * The quiz's score: `right` at the first try, out of `total`, against `pass`. A first try this device
 * did not see counts the server's answer.
 */
export function scoreOf(quiz, answers, first) {
  const questions = quiz?.questions ?? [];
  const right = questions.filter((question) => (question.id in first ? first[question.id] : answers?.[question.id]?.right)).length;
  const pass = Number(quiz?.pass) || questions.length;
  return { right, total: questions.length, pass, passed: right >= pass };
}

/** Who wrote the guide, as the page says it: a model's run, or the pull request's description. */
export function authorOf(read) {
  if (read?.source === "description") return "From the pull request's description";
  return read?.model ? `Written by a run of ${read.model}` : "Written by a model's run";
}
