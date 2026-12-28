// The person's review comments as the page shows them (DESIGN.md, Review): the lines a selection
// covers, where each draft sits on the diff on screen, the counts by file, the task's screenshots,
// what a send carries and the words of each state of a sent review.

const SIDES = { deletions: "LEFT", additions: "RIGHT" };
const numberOf = (row, side) => (side === "LEFT" ? row.old : row.new);

/** The rows of `hunks`, each with both numbers: a context line has both, an added line only `new`. */
const rowsOf = (hunks) => hunks.flatMap((hunk, at) => hunk.lines.map((line) => ({
  hunk: at,
  old: line.kind === "add" ? null : line.old ?? null,
  new: line.kind === "delete" ? null : line.new ?? null,
  text: line.text,
})));

/**
 * The lines a selection of the library covers, as a draft takes them: `side` (`LEFT` or `RIGHT`),
 * `first`, `last` and `quote`, their text joined by newlines. The side is the one of the end nearer
 * the bottom, and the lines stay within that end's hunk, as GitHub takes a comment. Null when the
 * selection names no line of `hunks`.
 */
export function rangeOf(hunks, { start, end, side = "additions", endSide }) {
  const rows = rowsOf(hunks ?? []);
  const ends = [[start, SIDES[side] ?? "RIGHT"], [end, SIDES[endSide ?? side] ?? "RIGHT"]]
    .map(([line, on]) => ({ on, at: rows.findIndex((row) => numberOf(row, on) === line) }));
  if (ends.some((one) => one.at < 0)) return null;
  const [top, bottom] = ends[0].at <= ends[1].at ? ends : [ends[1], ends[0]];
  const covered = rows.slice(top.at, bottom.at + 1).filter((row) => row.hunk === rows[bottom.at].hunk && numberOf(row, bottom.on) != null);
  return {
    side: bottom.on,
    first: numberOf(covered[0], bottom.on),
    last: numberOf(covered.at(-1), bottom.on),
    quote: covered.map((row) => row.text).join("\n"),
  };
}

/** The library's selection of a draft's lines. */
export const selectionOf = ({ side, first, last }) => ({ start: first, end: last, side: side === "LEFT" ? "deletions" : "additions" });

/** "line 10" or "lines 21 to 23", with "old" before a line of the base's side. */
export function linesWords({ side, first, last }) {
  const old = side === "LEFT" ? "old " : "";
  return first === last ? `${old}line ${first}` : `${old}lines ${first} to ${last}`;
}

/**
 * Where a line draft sits on the diff on screen, at commit `head`, when the review read placed the
 * drafts on the diff at commit `now`: `{ lines, moved }` on lines of the diff on screen, or
 * `{ aside }` above the file's lines, with why. A draft never moves without its words saying so.
 */
export function shownAt(draft, head, now) {
  const own = { side: draft.side, first: draft.first, last: draft.last };
  const place = draft.place;
  // The read placed it on another diff than the one on screen, or could not read the diff.
  if (head !== now || !place) return draft.head === head ? { lines: own, moved: false } : { aside: "other" };
  if (place.state === "same" || place.state === "moved") {
    return { lines: { side: draft.side, first: place.first ?? draft.first, last: place.last ?? draft.last }, moved: place.state === "moved" };
  }
  return { aside: place.state === "outside" ? "outside" : "older" };
}

/** What a draft beside the lines says about where it is. */
export function asideWords(draft, why) {
  if (why === "outside") return "On lines this diff does not show. GitHub gets it in the review's text, with its file and lines.";
  if (why === "other") return `Written on commit ${draft.head.slice(0, 7)}, not the one on screen. Show the new push to see it on its lines.`;
  return "On an older commit: a push changed these lines. GitHub gets it in the review's text, marked as on an older commit.";
}

/** The line drafts on each path. */
export function countsOf(drafts) {
  const counts = new Map();
  for (const draft of drafts) if (draft.kind === "line") counts.set(draft.path, (counts.get(draft.path) ?? 0) + 1);
  return counts;
}

/**
 * The task's screenshots, each `{ after, before }`: an image of a result, and the image it replaces,
 * which shows beside it. An image another one replaces shows only as that one's before.
 */
export function screensOf(task) {
  const items = new Map();
  for (const result of task?.results ?? []) for (const item of result.attachments ?? []) if (item.kind === "image") items.set(item.id, item);
  const replaced = new Set([...items.values()].map((item) => item.before).filter((id) => id != null));
  return [...items.values()]
    .filter((item) => !replaced.has(item.id))
    .sort((a, b) => a.id - b.id)
    .map((item) => ({ after: item, before: item.before == null ? null : items.get(item.before) ?? { id: item.before, kind: "image", caption: null } }));
}

/** The pins on each screenshot, by its evidence id, numbered in the order they were written. */
export function pinsOf(drafts) {
  const pins = new Map();
  for (const draft of drafts) {
    if (draft.kind !== "shot") continue;
    if (!pins.has(draft.evidence)) pins.set(draft.evidence, []);
    pins.get(draft.evidence).push({ key: draft.id, number: pins.get(draft.evidence).length + 1, x: draft.x, y: draft.y, draft });
  }
  return pins;
}

/** A screenshot's name, from its caption and the screen it was made on. */
export function screenName(item, at = null) {
  const screen = [item.viewport?.width, item.scheme].filter(Boolean).join(" ");
  const caption = item.caption?.trim() || `screenshot ${item.id}`;
  return [at, caption, screen].filter(Boolean).join(", ");
}

/** A point of a picture, from a pointer at `x`, `y` in a box: fractions from 0 to 1. */
export const pointOf = (x, y, box) => ({
  x: Math.min(Math.max((x - box.left) / box.width, 0), 1),
  y: Math.min(Math.max((y - box.top) / box.height, 0), 1),
});

/**
 * How far to scroll, down when positive, so a box and `above` pixels of lines over it show between
 * `viewTop` and `viewBottom`. With too little room for both, the box's bottom wins: the person
 * sees what they type, and the lines nearest it.
 */
export function fitDelta({ top, bottom, above, viewTop, viewBottom }) {
  const least = bottom - viewBottom;
  const most = top - above - viewTop;
  if (least > most) return least;
  return Math.min(Math.max(0, least), most);
}

/** What a send of `drafts` carries: comments on code, which GitHub gets too, and notes on screenshots, which only the agent gets. */
export const outgoing = (drafts) => ({ code: drafts.filter((one) => one.kind === "line"), shots: drafts.filter((one) => one.kind === "shot") });

/** "3 comments and 1 note", or "no comment". */
export function countWords({ code, shots }) {
  const parts = [];
  if (code.length) parts.push(code.length === 1 ? "1 comment" : `${code.length} comments`);
  if (shots.length) parts.push(shots.length === 1 ? "1 note" : `${shots.length} notes`);
  return parts.join(" and ") || "no comment";
}

/**
 * The body of `POST /api/tasks/{id}/review`, or of a pull request's: its `event`, and `merges` once
 * the person tapped Approve twice on one that may merge.
 */
export function sendBody({ call, head, drafts, summary, answer, hold, event = null, merges = false, login = null }) {
  return {
    call,
    head,
    drafts: drafts.map((one) => one.id),
    ...(summary.trim() ? { summary: summary.trim() } : {}),
    ...(answer ? { answer } : {}),
    ...(hold ? { hold_ms: hold } : {}),
    ...(event ? { event } : {}),
    ...(merges ? { merges: true } : {}),
    ...(login ? { login } : {}),
  };
}

/** How many whole seconds of undo `held` has left at `now`, by its due time. */
export const secondsLeft = (held, now) => Math.max(0, Math.ceil((Date.parse(held.due) - now) / 1000));

/** What a sent review's copy on GitHub says, as `{ tone, title, text }`. */
export function githubWords(github, count) {
  const login = github.login ? ` as ${github.login}` : "";
  const comments = count === 1 ? "the comment" : `the ${count} comments`;
  switch (github.state) {
    case "posted": return { tone: "ok", title: "Posted on GitHub", text: `One review with ${comments}, posted${login}.` };
    case "due": case "posting": return { tone: "busy", title: "Posting on GitHub", text: `One review with ${comments}${login}.` };
    case "unsure": return { tone: "warn", title: "GitHub may have the review", text: `The post did not say whether it landed. Priory reads GitHub before it tries again${github.next_try ? "" : ", once you post again"}.` };
    case "failed": return { tone: "danger", title: "Not posted on GitHub", text: `${github.why ? `GitHub refused the review${login}: ${github.why}.` : `The review did not reach GitHub${login}.`} Tried ${github.tries === 1 ? "once" : `${github.tries} times`}.` };
    default: return { tone: "muted", title: "Nothing went to GitHub", text: "The review had no comment on code." };
  }
}

/** What the agent got of a sent review, as `{ tone, title, text }`. */
export function agentWords(review) {
  if (review.agent?.unheard) return { tone: "warn", title: "No agent has it yet", text: `${review.agent.unheard}. The desk shows why.` };
  return { tone: "ok", title: "Delivered to the agent", text: `${review.ask ? "Your answer, and the" : "The"} comments with their lines and the notes on screenshots.` };
}
