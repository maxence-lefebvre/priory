import { taskLabel } from "./tasks.js";

export const ASK_VIEWS = ["open", "snoozed", "answered", "all"];

/** The groups of `askGroups` a saved view lists, in order. @param {string} view */
export const shownGroups = (view) => (view === "all" ? ["open", "snoozed", "answered", "withdrawn"] : [view]);

/** The `POST /api/snooze` body of the S key: 1 h on an open ask of a task here, else null. @param {any} ask @param {number} now */
export const snoozeShortcut = (ask, now) =>
  ask?.state === "open" && ask.task && !runnerOf(ask) && !snoozed(ask, now) ? { kind: "ask", id: ask.id, for: "1h" } : null;

export const snoozed = (ask, now) => ask.state === "open" && Boolean(ask.snoozed_until) && Date.parse(ask.snoozed_until) > now;

// The asks list's groups. An ask snoozed past `now` leaves Open for Snoozed (DESIGN.md, Snooze).
export function askGroups(asks, now) {
  // `since` may carry any offset, so compare instants, not strings.
  const open = asks.filter((ask) => ask.state === "open").sort((a, b) => (Date.parse(a.since) || 0) - (Date.parse(b.since) || 0));
  return {
    open: open.filter((ask) => !snoozed(ask, now)),
    snoozed: open.filter((ask) => snoozed(ask, now)),
    answered: asks.filter((ask) => ask.state === "answered").sort((a, b) => (b.answered_at || "").localeCompare(a.answered_at || "")),
    withdrawn: asks.filter((ask) => ask.state === "withdrawn").reverse(),
  };
}

/**
 * The open asks of this runner's task, snoozed ones too, oldest first: its own, and those its task
 * lists, such as another task's ask that its held result waits on. @param {any[]} asks @param {{ id: number, asks?: any[] }} task
 */
export const openAsksOf = (asks, task) =>
  asks
    .filter((ask) => (ask.task === task.id || task.asks?.some((own) => own.id === ask.id)) && !runnerOf(ask) && ask.state === "open")
    .sort((a, b) => Date.parse(a.since) - Date.parse(b.since));

/** "with <lead>" for an open ask or desk item routed to a lead, else null. @param {any} ask */
export const routedMark = (ask) => (ask?.routed_to && (ask.state ?? "open") === "open" ? `with ${ask.routed_to}` : null);

/** What an open ask's detail says of its lead, else null. @param {any} ask */
export const routedNote = (ask) => (routedMark(ask) ? `${ask.routed_to} is answering. You can still answer first: the first answer stands.` : null);

/** A plan file's path from its worktree, such as `.priory/brief.md`, or the name of a file an asker attached from elsewhere. @param {string} path */
export const planName = (path) => path.slice((path.includes("/.priory/") ? path.lastIndexOf("/.priory/") : path.lastIndexOf("/")) + 1);

/** Whether an open ask approves a plan this page can show: its task's, or the one another runner posted with it. Its answer waits until that plan is read. @param {any} ask */
export const plansFirst = (ask) => ask.state === "open" && Boolean(ask.approves_plan) && (!runnerOf(ask) || Boolean(ask.plan_file));

/** Whether the ask carries the plan it shows: another runner's posts it, and an asker here attaches it. A step's plan comes with its task. @param {any} ask */
const ownPlan = (ask) => Boolean(runnerOf(ask) || ask.plan_file);

/** Whether `task`, as last read, lacks the plan this revision of the ask approves: no answer goes until it is read. An ask that carries its own plan waits for that one. @param {any} ask @param {any} task */
export const planUnread = (ask, task) =>
  plansFirst(ask) && !(ownPlan(ask) ? ask.plan_file?.revision === ask.revision : task?.plan_file?.ask === ask.id && task.plan_file.revision === ask.revision);

/** Whether an open ask waits for its plan, or its batch's, before it takes an answer. @param {any} ask @param {any} task @param {any} batch */
export const planLocked = (ask, task, batch) => planUnread(ask, task) || (!runnerOf(ask) && ask.state === "open" && Boolean(ask.key?.startsWith("batch:")) && !batch);

/** Where an older runner's approval ask keeps its plan, since it posted none, else null. @param {any} ask */
export const planElsewhere = (ask) =>
  ask.state === "open" && ask.approves_plan && runnerOf(ask) && !("plan_file" in ask) ? `The plan this ask approves is on ${runnerOf(ask)}'s view.` : null;

/** Each part of a plan: its file, else its result, with its text. @param {any} plan */
export const planParts = (plan) => plan.files.map((/** @type {any} */ file) => ({ ...file, from: file.path ? planName(file.path) : `${plan.step}, run ${plan.run}` }));

/** What stands beside the options of an ask whose plan, as read, is cut, else null. @param {any} ask @param {any} task */
export const planCut = (ask, task) => {
  if (!plansFirst(ask) || planUnread(ask, task)) return null;
  const cut = planParts(ownPlan(ask) ? ask.plan_file : task.plan_file).filter((/** @type {any} */ part) => part.truncated);
  return cut.length ? `The plan is cut at 64 KB. Read the rest at ${cut.map((/** @type {any} */ part) => part.path || part.from).join(" and ")} before you answer.` : null;
};

/** Why an ask's options wait for its plan. @param {any} ask @param {string | null | undefined} error why the read failed */
export const planWait = (ask, error) => (error ? `Could not read the plan: ${error}. It must load before you answer.` : `Reading the plan of revision ${ask.revision} before you answer.`);

/** An ask's number on its own runner: `4` for `laptop:4`, as that runner's plan file names it. @param {any} ask */
export const ownAskId = (ask) => (runnerOf(ask) ? Number(String(ask.id).slice(String(ask.id).lastIndexOf(":") + 1)) : ask.id);

/** " by serve", or nothing, after an answer. @param {any} ask */
export const byLine = (ask) => (answeredBy(ask.answered_by) ? ` by ${answeredBy(ask.answered_by)}` : "");

/** The runner of another runner's ask, which alone lists `submissions`, else null. @param {any} ask */
export const runnerOf = (ask) => (Array.isArray(ask?.submissions) ? ask.runner : null);

// How long a runner may be quiet before its asks say when it was last seen: alive messages come once a minute.
const AWAY_MS = 3 * 60 * 1000;

/**
 * "last seen <age> ago" for another runner's ask whose runner is away, else null.
 * @param {any} ask @param {number} now @param {(iso: string) => string} ago
 */
export function seenAgo(ask, now, ago) {
  if (!runnerOf(ask)) return null;
  if (!ask.last_seen) return "never seen";
  return now - Date.parse(ask.last_seen) > AWAY_MS ? `last seen ${ago(ask.last_seen)} ago` : null;
}

/**
 * What became of the latest answer or dismiss sent to another runner's ask, while it waits or once
 * refused, else null: an applied one shows in the ask itself. @param {any} ask
 */
export function sentNote(ask) {
  const runner = runnerOf(ask);
  const last = runner ? ask.submissions.at(-1) : null;
  if (!last) return null;
  const what = last.verb === "dismiss" ? "the dismiss" : last.text;
  if (last.outcome === "refused") return { text: `${runner} refused ${what}: ${last.why}`, refused: true };
  if (last.outcome) return null;
  return { text: last.verb === "dismiss" ? `Dismiss sent to ${runner}` : `Sent to ${runner}: ${last.text}`, refused: false };
}

const SUBMITTED = { answered: "answered", dismissed: "withdrawn", refused: "refused" };

/** Each answer and dismiss sent to another runner's ask as an answer history row, oldest first. @param {any} ask */
export function submitted(ask) {
  const runner = runnerOf(ask);
  if (!runner) return [];
  return ask.submissions.map((/** @type {any} */ sent) => {
    const outcome = sent.outcome === "refused" ? `${runner} refused it: ${sent.why}` : sent.outcome ? `${runner} applied it` : "Not applied yet";
    const what = sent.verb === "dismiss" ? "the dismiss" : sent.text;
    return { tile: SUBMITTED[sent.outcome] ?? "queued", text: `Sent ${what} to ${runner} for revision ${sent.revision}. ${outcome}`, at: sent.sent };
  });
}

/** Who answered, as the views say it: a person, `agent:<lead>`, auto, or `session <name>` for a person's own session. Null when unrecorded. @param {string | null | undefined} by */
export const answeredBy = (by) => (!by ? null : by.startsWith("agent:") ? by : by === "auto" || by === "autopilot" ? by : by.startsWith("session:") ? `session ${by.slice(8)}` : "a person");

/**
 * The option index a key press picks on an ask, or null: `1` to `9`, never a key held down, whose
 * repeats would arm and then send. @param {{ key: string, repeat?: boolean }} event
 */
export const optionKey = (event) => (!event.repeat && /^[1-9]$/.test(event.key) ? Number(event.key) - 1 : null);

/** Whether a person may dismiss an ask: a step's or a hold's ask needs an answer. */
export const dismissable = (ask) => ask?.dismissable !== false;

/** Why an ask's daemon refuses a written answer: it takes only one of its options. */
export const CHOICE_ONLY = "This ask takes only a choice.";

/** What locks "Write an answer": the options' lock, or `choice` when the ask takes no written answer. @param {any} ask @param {string | null} locked */
export const writeLock = (ask, locked) => locked || (ask?.takes_text === false ? "choice" : null);

/** How "Write an answer" shows on an ask: a lock hides an open form, and only a shown form sends. @param {boolean} writing @param {string | null} locked @param {boolean} pending */
export const writeShown = (writing, locked, pending) => (writing && !locked ? "form" : locked || pending ? "disabled" : "button");

// How long a first tap on an option stays armed for the second.
export const ARM_MS = 4000;
// How soon after the first tap a second one counts, so a double tap does not send by accident.
const SETTLE_MS = 250;

// The most options the Desk's next card and a task's open ask row draw (DESIGN.md, Desk).
export const CARD_MAX = 4;

/**
 * Whether the next card and a task's open ask row may draw the ask's options, armed then sent there:
 * an open ask of 1 to CARD_MAX options, with no command to read and no plan to read first.
 * @param {any} ask
 */
export const cardOptions = (ask) =>
  Boolean(ask) && (ask.state ?? "open") === "open" && !ask.command && !ask.approves_plan && !ask.key?.startsWith("batch:") &&
  Array.isArray(ask.options) && ask.options.length > 0 && ask.options.length <= CARD_MAX;

/** An agent's command runs on the options in its `runs`; an outside ask's string command never runs. */
export const runsCommand = (ask, option) => Array.isArray(ask.command?.runs) && ask.command.runs.includes(option);

/** Whether the asker marked `option` as approving the ask's attached plan as shown, so a task requested with this ask does not ask again. */
export const approvesPlan = (ask, option) => Array.isArray(ask.plan_options) && ask.plan_options.includes(option);

/** What an option that approves the plan says under its label, before any tap. */
export const APPROVES_NOTE = "Approves the plan as shown. The task will not ask again";

// How long the daemon holds a one-tap answer, so Undo can withdraw it (DESIGN.md, Principle 8).
export const HOLD_MS = 5000;

/**
 * Whether `option` goes out on one tap, held for Undo: not for an irreversible ask's option the
 * server leaves out of `undoable`, a command, a review ask or another runner's ask. With no
 * `undoable`, as from an older server, no option of an irreversible ask holds. The daemon refuses
 * a hold for the rest it cannot undo.
 */
export const holdable = (ask, option) =>
  !runnerOf(ask) && !ask.review && !runsCommand(ask, option) && (!ask.risk?.includes("irreversible") || (Array.isArray(ask.undoable) && ask.undoable.includes(option)));

/**
 * The option written `words` answer as the daemon reads them: words equal to an option, case and
 * outer spaces aside, or `OPTION: NOTE`, which a step's ask reads as that option. Null for other
 * words. @param {any} ask @param {string} words
 */
export function typedOption(ask, words) {
  const options = ask.options ?? [];
  const same = (/** @type {string} */ text) => options.find((/** @type {string} */ option) => option.toLowerCase() === text.trim().toLowerCase()) ?? null;
  const whole = same(words);
  const at = words.indexOf(":");
  if (whole != null || at < 0 || !words.slice(at + 1).trim()) return whole;
  return same(words.slice(0, at));
}

/** Whether written `words` answer an option that takes two taps, so Send takes two presses too. */
export const twoPresses = (ask, words) => {
  const option = typedOption(ask, words);
  return option != null && !holdable(ask, option);
};

/**
 * Where `/asks/<id>` sends a person who arrived from outside the app, as an older notification
 * does: the ask's entry in its task's thread. An ask opened from a list, an outside ask and another
 * runner's ask keep their page, so this is null. @param {any} ask @param {{ list?: string }} entry
 */
export const threadOfAsk = (ask, entry) => (ask?.task != null && !runnerOf(ask) && !entry.list ? `/tasks/${ask.task}#ask-${ask.id}` : null);

const firstRead = new WeakMap();

/**
 * A read's asks, `{ asks }`, or one ask, with each held answer's `left_ms` turned into `until`, when
 * it applies by this device's clock, as the read arrives: a later draw, or a copy restored later,
 * never counts from its own time. @param {any} body @param {number} now
 */
export function heldUntil(body, now) {
  const local = (ask) => {
    const held = ask?.pending;
    if (held?.left_ms == null) return ask;
    // A 304 hands back the body first read, whose left_ms is as old as that read.
    if (!firstRead.has(held)) firstRead.set(held, now + held.left_ms);
    return { ...ask, pending: { ...held, until: firstRead.get(held) } };
  };
  return Array.isArray(body?.asks) ? { ...body, asks: body.asks.map(local) } : local(body);
}

/** The held answer still waiting on this revision of an open ask, else null. */
export const heldOf = (ask) => (ask.state === "open" && ask.pending ? ask.pending : null);

/** Whether `armed` still arms `option` of this revision of the ask */
export const stillArmed = (armed, ask, option, now) =>
  armed != null && armed.id === ask.id && armed.revision === ask.revision && armed.text === option && now - armed.at < ARM_MS;

/**
 * What a tap on `option` does: the first tap arms it, and a second tap on it within ARM_MS, at the
 * same revision, sends it at once, with `run` set for an option that runs a command (R6.8). A
 * second tap sooner than SETTLE_MS after the first does nothing.
 * @param {any} armed @param {any} ask @param {string} option @param {number} now
 */
export function press(armed, ask, option, now) {
  if (stillArmed(armed, ask, option, now)) return now - armed.at < SETTLE_MS ? {} : { send: { text: option, run: runsCommand(ask, option) } };
  return { arm: { id: ask.id, revision: ask.revision, text: option, at: now } };
}

/**
 * Why an ask write did not apply, for the note on the ask. @param {number} status @param {any} body
 * @param {(iso: string) => string} ago a time as the page says its age @param {any} [ask] the ask written to
 */
export function writeNote(status, body, ago, ask) {
  const fresh = body?.ask;
  if (status === 409 && fresh) {
    if (fresh.state === "open") return heldOf(fresh) ? `An answer is on its way: ${fresh.pending.answer}.` : `The question changed. Read revision ${fresh.revision} and answer again.`;
    return fresh.state === "answered" ? `Already answered ${ago(fresh.answered_at)} ago: ${fresh.answer}.` : `Withdrawn: ${fresh.withdrawn_why}.`;
  }
  if (status === 503 && runnerOf(ask)) return `Could not send: ${body?.error}.`;
  if (status === 503) return "Could not send: no priory daemon runs beside this server. Start priory daemon, then send again.";
  // The answer carries its call id, so sending the same answer again stores it once.
  if (status === 504 || status === 0) return "The connection dropped before Priory confirmed this. It may be stored: send it again, and it is stored once.";
  return `Could not send: ${body?.error || `the server answered ${status}`}.`;
}

/** Why an Undo did not apply, for the note on the ask. @param {number} status @param {any} body */
export function undoNote(status, body) {
  if (body?.ask?.state === "answered") return `Too late to undo: ${body.ask.answer} was sent.`;
  if (status === 504 || status === 0) return "The connection dropped before Priory confirmed the undo. The strip stays while the answer is held: undo it again.";
  return `Could not undo: ${body?.error || `the server answered ${status}`}.`;
}

/** The ask detail's header once its options scroll away: the heading, over the task key, step and revision. */
export const shrunkHead = (ask) => ({
  question: askHeading(ask),
  place: [taskLabel(ask.key), ask.step, `revision ${ask.revision}`].filter(Boolean).join(", "),
});

/** Who answered, as the answered row's icon: auto, autopilot, session, agent or person; null when unrecorded. @param {string | null | undefined} by */
const answererOf = (by) => (!by ? null : by === "auto" || by === "autopilot" ? by : by.startsWith("session:") ? "session" : by.startsWith("agent:") ? "agent" : "person");

/** A confidence's bars, of three. */
const CONFIDENCE_BARS = { high: 3, medium: 2, low: 1 };

/**
 * The answered asks of this runner's task `task`, newest answer first, as its page shows them: who
 * answered, whether the answer redirected a plan, the confidence and rationale the agent stated, and the recommendation when another option won.
 * @param {any[]} asks @param {number} task
 */
export const answeredAsks = (asks, task) => asks
  .filter((ask) => ask.task === task && !runnerOf(ask) && ask.state === "answered")
  .sort((a, b) => (Date.parse(b.answered_at) || 0) - (Date.parse(a.answered_at) || 0))
  .map((ask) => ({
    id: ask.id,
    title: askHeading(ask),
    question: ask.question ?? null,
    answer: ask.answer,
    redirected: ask.redirected === true,
    at: ask.answered_at ?? null,
    answerer: answererOf(ask.answered_by),
    by: answeredBy(ask.answered_by),
    confidence: ask.confidence ?? null,
    bars: CONFIDENCE_BARS[ask.confidence] ?? 0,
    rationale: ask.rationale ?? null,
    why: ask.autopilot_why ?? null,
    tradeoff: ask.tradeoff ?? null,
    recommended: ask.recommendation != null && ask.recommendation !== ask.answer ? ask.recommendation : null,
  }));

/** The withdrawn asks of this runner's task `task`, as its thread shows them: the question, when and why. @param {any[]} asks @param {number} task */
export const withdrawnAsks = (asks, task) => asks
  .filter((ask) => ask.task === task && !runnerOf(ask) && ask.state === "withdrawn")
  .map((ask) => ({ id: ask.id, title: askHeading(ask), at: ask.withdrawn_at ?? null, why: ask.withdrawn_why ?? null }));

/** What follows an auto answer's confidence word: whose it is, and the level its task answers at. @param {string | null} level */
export const confidenceNote = (level) => `confidence, the agent's own.${level ? ` The task answers at ${level} and above.` : ""}`;

/** How a person changes course after an answer nobody chose. Autopilot's plan answer has no confidence. @param {string} answerer @param {string | null} confidence */
export const courseNote = (answerer, confidence) => answerer !== "autopilot" ? "The first answer stands. To change course, tell the agent."
  : confidence ? "Until the agent gets it, priory answer replaces it. After that, tell the agent."
  : "To change course, cancel the task, then revive it at the plan's step.";

/** The longest heading of an untitled ask, in characters, before its ellipsis. */
export const HEADING_MAX = 80;

/**
 * An ask's heading, where its text is a heading or one line: its title, unless the title is the question
 * with no question mark, so it would say it twice; else its question when that
 * is one line of at most 80 characters; else one derived from its task's key and step, or from the
 * question's first sentence when it has no task, cut at a word to about 80 characters. The detail
 * shows the full question in its body. @param {any} ask
 */
export function askHeading(ask) {
  if (ask?.title && `${ask.title}?` !== ask.question?.trim()) return ask.title;
  const question = String(ask?.question ?? "").trim();
  if (question.length <= HEADING_MAX && !question.includes("\n")) return question;
  const key = String(ask?.key ?? "").replace(/^(linear|github|slack|cli):/, "");
  if (key && ask?.step) return cutAt(`${key} asks at ${ask.step}`, HEADING_MAX);
  const end = question.search(/[.?!](\s|$)|\n/);
  const first = end < 0 ? question : question.slice(0, question[end] === "\n" ? end : end + 1).trim();
  const step = ask?.step && !first.startsWith(ask.step) ? `${ask.step}: ` : "";
  return cutAt(`${step}${first}`, HEADING_MAX);
}

/** `text` cut at the last word that ends within `max` characters, with an ellipsis. @param {string} text @param {number} max */
export function cutAt(text, max) {
  if (text.length <= max) return text;
  const space = text.slice(0, max + 1).lastIndexOf(" ");
  const kept = space > max / 2 ? text.slice(0, space) : text.slice(0, max);
  return `${kept.replace(/[\s.,;:!?-]+$/, "")}…`;
}

/** The full question, for the detail's body when its heading does not show all of it, else null. @param {any} ask */
export const askBody = (ask) => (ask?.question && askHeading(ask) !== ask.question ? ask.question : null);

// The daemon's limit on a comment's quote, in `plan/comments.rs`.
const COMMENT_BYTES = 4 * 1024;

/** A plan part's lines, numbered from 1 as the daemon numbers them. @param {{ text: string }} part */
export const planLines = (part) => part.text.split("\n");

/**
 * What a comment on lines `from` to `to` of a part sends, in either order: the part, the range and
 * the quoted lines, which the daemon checks against the plan it showed.
 * @param {{ path?: string | null, text: string }} part @param {number} from @param {number} to
 */
export function lineAnchor(part, from, to) {
  const first = Math.min(from, to);
  const last = Math.max(from, to);
  return { file: part.path ?? null, first, last, quote: planLines(part).slice(first - 1, last).join("\n") };
}

/**
 * The selection after a tap on line `line`: a first tap starts one, a tap on another line extends
 * it, and a tap on a selected line clears it. @param {{ from: number, to: number } | null} selected @param {number} line
 */
export function pickLine(selected, line) {
  if (!selected) return { from: line, to: line };
  const [low, high] = [Math.min(selected.from, selected.to), Math.max(selected.from, selected.to)];
  if (line >= low && line <= high) return null;
  return { from: selected.from, to: line };
}

/**
 * A plan part's selection and view after a tap on source line `line`. A tap while the part parses
 * keeps its source lines, so the tree landing never takes the comment box away.
 * @param {{ selected: { from: number, to: number } | null, raw: boolean }} view @param {number} line @param {boolean} parsing
 */
export const pickSource = (view, line, parsing) => ({ selected: pickLine(view.selected, line), raw: view.raw || parsing });

/**
 * A parsed plan part as the rows a person comments on: one per top-level block, and one per item of
 * a top-level list, each with the source lines it spans. @param {any} tree an mdast root
 */
export function planBlocks(tree) {
  const span = (/** @type {any} */ node) => ({ first: node.position.start.line, last: node.position.end.line });
  return tree.children.flatMap((/** @type {any} */ node) => (node.type === "list" ? node.children.map((/** @type {any} */ item, /** @type {number} */ at) => ({ node: item, list: node, at, ...span(item) })) : [{ node, ...span(node) }]));
}

/**
 * The index of the row that shows line `line`: the last row that starts at or before it, so a
 * blank line between blocks belongs to the row above. @param {{ first: number }[]} rows @param {number} line
 */
export function rowOf(rows, line) {
  let found = 0;
  rows.forEach((row, at) => {
    if (row.first <= line) found = at;
  });
  return found;
}

/**
 * The selection after a tap on the number of a block of lines `first` to `last`: a first tap selects
 * them, a tap outside the selection extends it to cover both, and a tap inside it clears it.
 * @param {{ from: number, to: number } | null} selected @param {number} first @param {number} last
 */
export function pickSpan(selected, first, last) {
  if (!selected) return { from: first, to: last };
  const [low, high] = [Math.min(selected.from, selected.to), Math.max(selected.from, selected.to)];
  if (first >= low && last <= high) return null;
  return { from: Math.min(low, first), to: Math.max(high, last) };
}

// A slice past the end is null, since a cut one would join to "", a blank line's quote.
const quoteAt = (/** @type {string[]} */ lines, /** @type {number} */ start, /** @type {number} */ span) => (start >= 1 && start - 1 + span <= lines.length ? lines.slice(start - 1, start - 1 + span).join("\n") : null);
// Every first line where `quote`, of `span` lines, sits in `lines`.
const startsOf = (/** @type {string[]} */ lines, /** @type {number} */ span, /** @type {string} */ quote) => lines.map((_, at) => at + 1).filter((start) => quoteAt(lines, start, span) === quote);

/**
 * A selection of `quote` held over a new text of its part: the one place the quote now sits, else
 * null, since no comment goes on lines nobody picked. Its old lines holding the quote are not
 * enough while the quote also sits elsewhere.
 * @param {{ text: string }} part @param {{ from: number, to: number, quote: string }} held
 */
export function moveSelection(part, held) {
  const span = Math.abs(held.to - held.from) + 1;
  const places = startsOf(planLines(part), span, held.quote);
  return places.length === 1 ? { from: places[0], to: places[0] + span - 1 } : null;
}

/**
 * The comments on one part, for the ask's `revision`: each placed under the last line its quote
 * now spans, `from` the revision it was written on. A carried comment keeps its lines while they
 * still hold its quote, else moves to the one place the quote now matches. One whose quote is gone,
 * or now matches more than once, is `resolved`, with `why` "gone" or "repeated".
 * @param {any} plan the task's `plan_file` @param {{ path?: string | null, text: string }} part @param {number} revision
 */
export function partComments(plan, part, revision) {
  const lines = planLines(part);
  /** @type {Map<number, any[]>} */
  const under = new Map();
  const resolved = [];
  for (const comment of plan.comments || []) {
    if ((comment.file ?? null) !== (part.path ?? null) || comment.revision > revision) continue;
    const span = comment.last - comment.first + 1;
    const matches = comment.revision === revision || quoteAt(lines, comment.first, span) === comment.quote ? [comment.first] : startsOf(lines, span, comment.quote);
    if (matches.length !== 1) {
      resolved.push({ ...comment, why: matches.length ? "repeated" : "gone" });
      continue;
    }
    const last = matches[0] + span - 1;
    under.set(last, [...(under.get(last) || []), { ...comment, carried: comment.revision !== revision }]);
  }
  return { under, resolved };
}

/**
 * The comments up to the ask's `revision` on a part the plan no longer holds, which no part lists,
 * with `why` "lost". @param {any} plan the task's `plan_file` @param {number} revision
 */
export function lostComments(plan, revision) {
  const held = new Set((plan.files || []).map((/** @type {any} */ part) => part.path ?? null));
  return (plan.comments || []).filter((/** @type {any} */ comment) => comment.revision <= revision && !held.has(comment.file ?? null)).map((/** @type {any} */ comment) => ({ ...comment, why: "lost" }));
}

/** How many comments go with an answer to the ask's revision. @param {any} ask @param {any} task */
export const answerComments = (ask, task) => (task?.plan_file?.ask === ask.id ? (task.plan_file.comments || []).filter((/** @type {any} */ comment) => comment.revision === ask.revision).length : 0);

/** The note beside the options while comments go with the answer, else null. @param {number} count */
export const commentsNote = (count) => (count ? `${count === 1 ? "1 comment goes" : `${count} comments go`} with your answer, whichever option you pick.` : null);

// The call id of each comment or removal: a resend of the same one to the same revision carries
// it again, so it is stored once. A stored one forgets it.
const commentCalls = new Map();

/**
 * Posts a comment on `anchor`, or removes comment `remove`, on the ask's revision. Resolves to null
 * once applied, else to why not, as an answer's note says it.
 * @param {(path: string, body: any) => Promise<{ status: number, body: any }>} post
 * @param {any} ask @param {{ anchor?: any, body?: string, remove?: number }} write @param {(iso: string) => string} ago
 */
export async function writeComment(post, ask, { anchor, body, remove }, ago) {
  if (anchor && new TextEncoder().encode(anchor.quote).length > COMMENT_BYTES) return "These lines are over 4 KB, more than a comment can quote. Open Source lines and pick fewer lines.";
  const id = encodeURIComponent(ask.id);
  const key = JSON.stringify([ask.id, ask.revision, anchor ?? null, body ?? null, remove ?? null]);
  if (!commentCalls.has(key)) commentCalls.set(key, crypto.randomUUID());
  const call = commentCalls.get(key);
  const sent = await (remove === undefined
    ? post(`/api/asks/${id}/comments`, { revision: ask.revision, ...anchor, body, call })
    : post(`/api/asks/${id}/comments/${remove}/delete`, { revision: ask.revision, call })
  ).catch(() => ({ status: 0, body: {} }));
  if (sent.status === 200) {
    commentCalls.delete(key);
    return null;
  }
  // The comment carries its call id, so sending the same comment again stores it once.
  if (sent.status === 504 || sent.status === 0) return "The connection dropped before Priory confirmed this comment. It may be stored: send it again, and it is stored once.";
  if (sent.status === 409 && sent.body?.ask?.state === "open") return `The plan changed. Read revision ${sent.body.ask.revision}; your comment was not sent.`;
  return writeNote(sent.status, sent.body, ago, ask);
}
