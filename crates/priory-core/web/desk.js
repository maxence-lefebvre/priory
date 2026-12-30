// The web Desk's pure parts: where the next thing opens, Since you looked, a task's progress and
// the section chip in view. No drawing, no IO.
import { cardOptions, heldOf } from "./asks.js";

/** The page that answers the desk's `next`: the ask, the task page, the intake banner, or none. @param {any} item */
export function nextLink(item) {
  if (!item) return null;
  if (item.kind === "ask") return `/asks/${encodeURIComponent(item.id)}`;
  if (item.task != null) return `/tasks/${item.task}`;
  if (item.kind === "report" && String(item.what).startsWith("intake: ")) return "#intake";
  return null;
}

/** Whether an Up next run is a queued task waiting for its place, which starts on room, not for its own reason. @param {any} run */
export const onRoom = (run) => run.kind === "queued" && /^(first in the queue|a band above it|queue position \d+)$/.test(run.why);

/** A task's published `progress` for its page, or null until it has a field. @param {any} progress */
export function progressView(progress) {
  const criteria = (progress?.acceptanceCriteria ?? []).map((/** @type {any} */ criterion) => ({
    id: criterion.id,
    description: criterion.description,
    state: criterion.required ? "Required" : "Optional",
  }));
  const view = { goal: progress?.goal ?? null, criteria, latestChange: progress?.latestChange ?? null, nextAction: progress?.nextAction ?? null };
  return view.goal || criteria.length || view.latestChange || view.nextAction ? view : null;
}

/**
 * The section whose chip lights: the last one whose top passed under the sticky chip bar, or the
 * last one once the scroller reaches its end, where a short last section never reaches the top.
 * @param {{ tops: number[], scrollTop: number, height: number, scrollHeight: number, bar: number }} scroller
 */
export function sectionInView({ tops, scrollTop, height, scrollHeight, bar }) {
  if (scrollTop + height >= scrollHeight - 1) return tops.length - 1;
  return Math.max(tops.length ? 0 : -1, tops.findLastIndex((top) => top <= scrollTop + bar));
}

const DUE = /, due (\d{4}-\d\d-\d\dT[\d:]+Z)$/;
const localDay = (/** @type {number} */ at) => Date.UTC(new Date(at).getFullYear(), new Date(at).getMonth(), new Date(at).getDate()) / 86_400_000;

/**
 * A to-do's text split at its `, due <RFC 3339 UTC>` ending: the text before it, the UTC time, and
 * the time in local time with a relative hint (a clock time today, tomorrow or yesterday, else a
 * date and a count of days). Null when the text has no valid due ending.
 * @param {string} what @param {number} now
 */
export function dueParts(what, now) {
  const found = DUE.exec(what);
  const at = found ? Date.parse(found[1]) : NaN;
  if (!found || Number.isNaN(at)) return null;
  const clock = new Date(at).toLocaleTimeString("en", { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
  const days = localDay(at) - localDay(now);
  const near = { "-1": "yesterday", 0: "today", 1: "tomorrow" }[/** @type {"0"} */ (String(days))];
  const day = new Date(at).toLocaleString("en", { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
  const hint = days > 0 ? `in ${days} days` : `${-days} days ago`;
  return { text: what.slice(0, found.index), iso: found[1], label: near ? `${near} ${clock}` : `${day} (${hint})` };
}

/** A to-do's text with its due time in local time, or as it is without one. @param {string} what @param {number} now */
export function dueText(what, now) {
  const parts = dueParts(what, now);
  return parts ? `${parts.text}, due ${parts.label}` : what;
}

/**
 * The write a desk row offers: Read for a report, Release for a held task, with the revision the
 * page drew as `priory release --expected` takes it. Null for a row with no action here.
 * @param {any} item @param {number} revision
 */
export function rowAction(item, revision) {
  if (item.kind === "report") return { label: "Read", pending: "Reading…", path: `/api/inbox/${item.id}/read`, body: {} };
  if (item.kind === "held") return { label: "Release", pending: "Releasing…", path: `/api/tasks/${item.task}/release`, body: { revision } };
  return null;
}

/**
 * A note's one-line title, the text its modal shows as markdown, and where it
 * came from (DESIGN.md, Desk). A report from an older daemon has no `note`: its line is both.
 * @param {any} item
 */
export function noteView(item) {
  const note = item.note ?? {};
  const text = String((item.note ? note.text : item.what) ?? "");
  return {
    title: note.title ?? text,
    text,
    key: item.key ?? note.key ?? null,
    runner: note.runner ?? null,
    from: note.source && note.source !== "notify" ? `from ${note.source}` : null,
  };
}

/** Why a row action did not apply, for the note under the row. @param {string} label @param {number} status @param {any} body */
export function actionNote(label, status, body) {
  if (status === 409) return "The state changed since this page loaded. Read the task again, then tap again.";
  if (status === 503) return "Could not send: no priory daemon runs beside this server. Start priory daemon, then send again.";
  if (status === 504 || status === 0) return "The daemon may have applied this but did not confirm it. Check the desk before you send again.";
  return `Could not ${label.toLowerCase()} it: ${body?.error || `the server answered ${status}`}.`;
}

/** A `batch` row's line split into its counts and its `Next: ...` sentence, or null. @param {string} what */
export function batchParts(what) {
  // The daemon's sentence comes last, after a title that may hold the same words.
  const at = what.lastIndexOf(" Next: ");
  return at < 0 ? { line: what, next: null } : { line: what.slice(0, at), next: what.slice(at + 1) };
}

/** A memory candidate's tag: whether it replaces or forgets a memory runs get now. @param {any} candidate */
export function memoryTag(candidate) {
  if (candidate.forget) return candidate.replaces ? { label: "forgets a memory runs get", warn: true } : { label: "forget", warn: false };
  if (candidate.replaces == null) return { label: "may replace a memory runs get", warn: true };
  return candidate.replaces ? { label: "replaces a memory runs get", warn: true } : { label: "new", warn: false };
}

/** What an accept or a drop did, or why it was not sent, for the note under the candidate. @param {string} verb @param {number} status @param {any} body */
export function memoryNote(verb, status, body) {
  if (status === 200) return `${body.ok.charAt(0).toUpperCase()}${body.ok.slice(1)}, then it leaves this list.`;
  if (status === 404 || status === 409) return `Not sent: ${body.error}. The list reads it again.`;
  if (status === 503) return `Could not send: ${body.error}.`;
  if (status === 504 || status === 0) return "The server may have sent this but did not confirm it. Check the list before you send again.";
  return `Could not ${verb} it: ${body?.error || `the server answered ${status}`}.`;
}

/** A count and its noun: "1 task", "2 tasks"; `many` covers irregular plurals. @param {number} count @param {string} one @param {string} [many] */
/** The repository of task `id` in `tasks`, so a Desk row's `#n` links where its task lives; null without one. */
export const taskRepo = (tasks, id) => (id == null ? null : (tasks || []).find((task) => task.id === id)?.repo ?? null);

export const plural = (count, one, many = `${one}s`) => `${count} ${count === 1 ? one : many}`;

/**
 * The Desk's banners, each the daemon's sentence: the pause, the intake, the build output
 * reclaimed in the last 24 hours, then one per day or week spend cap reached, as `priory desk` prints them, and last
 * the green trust while green labels are trusted from any setter. The pause says when it began in
 * the page's words: "paused 12 min ago", not "paused since <time>". A stalled queue is its `stall`
 * row, so the desk's `banner` is not one. A `loud` banner says that nothing starts: the pause, the
 * intake down and a spend cap reached. The others are one line each. A desk that carries `pause`
 * and `spend_caps` draws those as cause rows in the list, so they are no banner.
 * @param {any} desk `/api/desk` @param {(iso: string) => string} ago
 */
export function deskBanners(desk, ago) {
  const began = (/** @type {string | null | undefined} */ text) => text?.replace(/^paused since (\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ)/, (_, iso) => `paused ${ago(iso)}`);
  return [
    { text: desk.pause ? null : began(desk.paused), icon: "pause", intake: false, loud: true },
    { text: desk.intake, icon: "unplug", intake: true, loud: true },
    { text: desk.reclaim, icon: "hard-drive", intake: false, loud: false },
    ...(desk.spend_caps ? [] : desk.caps ?? []).map((/** @type {string} */ text) => ({ text, icon: "hourglass", intake: false, loud: true })),
    { text: desk.keep_busy?.green === "any" ? "Green labels are trusted from any setter." : null, icon: "shield", intake: false, loud: false },
  ].filter((banner) => banner.text);
}

/**
 * The autopilot banner's sentence (DESIGN.md, Desk): until when, its level and lanes, and what it
 * answered and left here. Offline, the last read and how old it is; off here with no other runner
 * told, why.
 * @param {any} autopilot the desk's `autopilot` @param {{ untold?: string | null, readAt?: string | null }} state
 * @param {{ clock: (iso: string) => string, ago: (iso: string) => string }} times
 */
function autopilotWords(autopilot, { untold = null, readAt = null }, { clock, ago }) {
  if (untold !== null) return `Autopilot is off here, and no other runner was told: ${untold.replace(/\.$/, "")}.`;
  const scope = `${autopilot.level}, ${autopilot.lanes.length ? autopilot.lanes.join(", ") : "every lane"}`;
  if (readAt) return `Autopilot was on ${ago(readAt)}, until ${clock(autopilot.until)} (${scope}).`;
  return `Autopilot is on until ${clock(autopilot.until)} (${scope}). It answered ${autopilot.answered} and left ${autopilot.left}.`;
}

/**
 * What the autopilot banner draws, or null for none: its sentence, its button's label, whether the
 * button waits, and whether the sentence is an error. `off` is the page's last off: the window it
 * ended, whether it is in flight, and why no other runner was told. That window stays off until a read
 * shows another, even before the desk is read again.
 * @param {any} autopilot the desk's `autopilot`
 * @param {{ window: number | null, sending: boolean, untold: string | null }} off
 * @param {string | null} offline when the desk was last read, while the page is offline
 * @param {{ clock: (iso: string) => string, ago: (iso: string) => string }} times
 */
export function autopilotView(autopilot, off, offline, times) {
  const ended = off.window !== null && (!autopilot || autopilot.window === off.window);
  if (ended ? off.untold === null : !autopilot) return null;
  const untold = ended ? off.untold : null;
  return {
    words: autopilotWords(autopilot, { untold, readAt: offline }, times),
    label: off.sending ? "Turning off" : untold !== null ? "Tell them again" : "Turn off",
    busy: off.sending || offline !== null,
    error: untold !== null,
  };
}

/**
 * The Also waiting list: every other item, with each chain of planned holds as one `planned` line
 * in its oldest member's place, holding the chain's `held` items (docs/daemon/desk.md, Planned holds).
 * @param {any[]} rest the items Also waiting holds @param {any[]} chains the desk's `planned`
 */
function alsoWaiting(rest, chains) {
  const shown = new Set();
  return rest.flatMap((item) => {
    if (item.planned == null) return [item];
    const chain = chains.find((other) => other.root === item.planned);
    if (!chain) return [item];
    if (shown.has(chain.root)) return [];
    shown.add(chain.root);
    return [{ ...chain, kind: "planned", id: chain.root, items: rest.filter((other) => other.planned === chain.root) }];
  });
}

/**
 * The id of the open ask that ranks first: the desk's first ranked ask, else its oldest, or null
 * with no open ask or no desk read yet. The `g n` chord opens it.
 * @param {any} desk the desk listing
 */
export function firstAsk(desk) {
  const isAsk = (/** @type {any} */ item) => item.kind === "ask";
  const ask = desk?.ranked?.find(isAsk) ?? desk?.items.find(isAsk);
  return ask ? ask.id : null;
}

/** A desk item's card in an address, such as `ask:3` or `unrouted:events`. @param {any} item */
export const cardKey = (item) => `${item.kind}:${item.id}`;

/** The address of a card on the Desk. @param {string} key */
export const cardHref = (key) => `/?card=${encodeURIComponent(key)}`;

/**
 * Whether a ranked item is the person's turn: theirs, or an alarm that waits on no one else. A jam,
 * or a stall whose sweeper is still at work, is an alarm the room clears.
 * @param {any} item
 */
const yours = (item) => item.turn?.party === "you" || (item.priority === "alarm" && item.turn?.party !== "room");

/** The longest text a quick ask may carry, in characters: about three lines of the reader. */
const QUICK_TEXT = 280;

/**
 * Whether an ask is quick: its card draws its options, and it holds nothing to read first, no
 * picture, link, plan or long text. A turn's Quick kind and Quick run both follow it.
 * @param {any} ask
 */
export const quickAsk = (ask) => Boolean(ask) && cardOptions(ask) && !ask.plan_file && !ask.pictures?.length && !ask.links?.length && String(ask.text ?? "").length <= QUICK_TEXT;

/**
 * The deck: every ranked item that is the person's turn (`yours`), once each, in the server's order,
 * which is the order of the bands (docs/design/desk-alerts.md, slice 15).
 * @param {any} desk the desk listing
 */
export function deckOf(desk) {
  const seen = new Set();
  return (desk?.ranked ?? []).filter((/** @type {any} */ item) => {
    const key = cardKey(item);
    if (seen.has(key) || !yours(item)) return false;
    seen.add(key);
    return true;
  });
}

/**
 * The turns that still wait on the person: the deck without the asks whose answer the daemon holds,
 * so every count drops on the answer and an Undo brings the ask back.
 * @param {any[]} deck @param {any[]} [asks] the asks listing's asks
 */
export function waitingOf(deck, asks = []) {
  const held = new Set(asks.filter((ask) => heldOf(ask)).map((ask) => String(ask.id)));
  return held.size ? deck.filter((item) => item.kind !== "ask" || !held.has(String(item.id))) : deck;
}

/** The queue jams of the desk, of this runner and the others, which Work shows above the queue. @param {any} desk */
export const jamsOf = (desk) => (desk?.items ?? []).filter((/** @type {any} */ item) => item.kind === "jam");

/**
 * What the Desk lists that is not the person's turn: every other item but the queue and the asks
 * with this runner's lead, which have a list of their own, planned holds folded.
 * @param {any} desk @param {any[]} deck
 */
export function othersOf(desk, deck) {
  const mine = new Set(deck.map(cardKey));
  const withLead = (/** @type {any} */ item) => item.kind === "ask" && item.routed_to && !item.runner;
  return alsoWaiting(desk.items.filter((/** @type {any} */ item) => item.kind !== "queue" && !mine.has(cardKey(item)) && !withLead(item)), desk.planned ?? []);
}

/**
 * The card the deck shows for `key`: its place in the deck and the turns either side. A key the deck
 * no longer lists is `gone`: the card stays until the person moves on.
 * @param {any[]} deck @param {string} key
 */
export function cardIn(deck, key) {
  const at = deck.findIndex((item) => cardKey(item) === key);
  const after = at < 0 ? deck[0] ?? null : deck[at + 1] ?? null;
  return { at, item: deck[at] ?? null, gone: at < 0, next: after, previous: at > 0 ? deck[at - 1] : null };
}

/**
 * The deck in the order the person first saw it (DESIGN.md, Desk): the turns of `seen` still in it,
 * then the turns that came in since, as `fresh`. A new turn never moves a row the person reads.
 * @param {any[]} deck in the server's order @param {string[] | null} seen the keys the person saw, null for none yet
 */
export function steadied(deck, seen) {
  if (!seen) return { deck, fresh: [] };
  const byKey = new Map(deck.map((item) => [cardKey(item), item]));
  const known = new Set(seen);
  const fresh = deck.filter((item) => !known.has(cardKey(item)));
  return { deck: [...seen.filter((key) => byKey.has(key)).map((key) => byKey.get(key)), ...fresh], fresh };
}

/**
 * Each kind of turn (DESIGN.md, Desk): its name, its icon and the colour role its icon and chip take.
 * A row shows the icon, and the reader opens with the name on a chip tinted in that colour.
 */
export const TURN_KINDS = {
  stopped: { name: "Stopped", icon: "octagon-alert", role: "danger", waits: "Needs help" },
  plan: { name: "Plan", icon: "clipboard-list", role: "agent", waits: "Approval requested" },
  merge: { name: "Merge", icon: "git-merge", role: "ok", waits: "Waiting for you" },
  quick: { name: "Quick", icon: "zap", role: "warn", waits: "Waiting for you" },
  todo: { name: "To-do", icon: "square-check", role: "muted", waits: "Due" },
  read: { name: "Read", icon: "file-text", role: "action", waits: "Waiting for you" },
};

/**
 * The kind of turn `item` is, a key of TURN_KINDS: stopped work first, then a to-do, then an ask
 * that approves a plan, merges, or that the dock answers in a tap. Everything else is read.
 * @param {any} item a desk item @param {any} [ask] its ask from the asks listing
 */
export function turnKind(item, ask = null) {
  if (item.priority === "alarm") return "stopped";
  if (item.kind === "todo") return "todo";
  if (item.kind !== "ask" || !ask) return "read";
  if (ask.approves_plan || ask.plan_file) return "plan";
  if (ask.step === "merge" || (ask.options ?? []).some((/** @type {string} */ option) => /^merge\b/i.test(option))) return "merge";
  return quickAsk(ask) ? "quick" : "read";
}

/**
 * The Desk's four bands, one per priority in the server's order (DESIGN.md, Desk): each its key in
 * the address, its name and the line that says what it holds.
 */
const BANDS = [
  { priority: "alarm", key: "stopped", name: "Stopped", hint: "Work halted. Only you can move it." },
  { priority: "warning", key: "decide", name: "Decide", hint: "Work waits on your answer." },
  { priority: "caution", key: "limits", name: "Limits", hint: "Clears by itself. Nothing to decide." },
  { priority: "info", key: "anytime", name: "Anytime", hint: "To read or file when you like." },
];

/** The band of a turn, by its priority; a turn with none reads as Anytime. @param {any} item */
const bandOf = (item) => (BANDS.find((band) => band.priority === item.priority) ?? BANDS[3]).key;

/** The old filters' addresses, and the band each opens now. */
const OLD_LISTS = { quick: "decide", read: "decide" };

/** The list an address's `list` names: a band, `all` or `later`, an old filter's band, else null. @param {string | null} name */
export const listNamed = (name) => (name && OLD_LISTS[name]) || (["all", "later", ...BANDS.map((band) => band.key)].includes(name ?? "") ? name : null);

/**
 * The deck in its bands, as the list draws it: each band's turns in the order the person saw them,
 * then `fresh`, the turns that came in since, which wait below the bands so no row moves. `all` is
 * that order, and each band's key holds its own turns, the new ones after.
 * @param {any[]} deck @param {any[]} [fresh]
 */
export function bandsOf(deck, fresh = []) {
  const late = new Set(fresh.map(cardKey));
  const settled = deck.filter((item) => !late.has(cardKey(item)));
  const bands = BANDS.map((band) => ({ ...band, items: settled.filter((item) => bandOf(item) === band.key) }));
  const newer = deck.filter((item) => late.has(cardKey(item)));
  /** @type {Record<string, any>} */
  const lists = { bands, fresh: newer, all: [...bands.flatMap((band) => band.items), ...newer] };
  for (const band of bands) lists[band.key] = [...band.items, ...newer.filter((item) => bandOf(item) === band.key)];
  return lists;
}

/**
 * Whether Seen takes `item` now (docs/daemon/desk.md, Acknowledge): an alarm or a warning of this
 * runner with its `mark`, that no one saw since it came back and whose Seen no one holds.
 * @param {any} item
 */
export const seeable = (item) => ["alarm", "warning"].includes(item?.priority) && Boolean(item.mark) && !item.acknowledged_by && !item.pending_seen && !item.runner;

/** Who saw an item, as its row says it: "you" for this desk's person. @param {string} person */
export const seenBy = (person) => (person === "me" ? "you" : person);

/**
 * How sure the agent is, as pips: 3 for high, 2 for medium, 1 for low, 0 for none stated. Only high
 * and medium fill the recommended option (docs/design/approve-by-confidence.md, slice 5).
 * @param {string | null | undefined} confidence
 */
export const pipsOf = (confidence) => ({ high: 3, medium: 2, low: 1 })[confidence ?? ""] ?? 0;

/**
 * The card an answer or an act on `key` moves the deck to: the turn after it in the order the
 * person saw, else the first turn left, else none.
 * @param {string[]} order the keys the deck listed @param {string} key
 */
export function cardAfter(order, key) {
  const at = order.indexOf(key);
  const left = order.filter((other) => other !== key);
  return order.slice(at + 1).find((other) => other !== key) ?? left[0] ?? null;
}

/** The card the Desk lands on when a person arrives at it with no card: the first turn, else none. @param {any} desk */
/**
 * A `comment` item's words, from its `what`, `<subject>: <count>, the newest by <actor>, reached no
 * agent: <why>[; <url>]`: the title says each thing once, and the line why no agent read it.
 * @param {string} what
 */
export function commentWords(what) {
  const parts = /^(.*?): (a comment|\d+ comments), the newest by (.*?), reached no agent: (.*?)(?:; (\S+))?$/.exec(what);
  if (!parts) return { title: what, line: null, url: null };
  const [, subject, count, actor, why, url = null] = parts;
  return { title: `${count === "a comment" ? "A comment" : count[0].toUpperCase() + count.slice(1)} on ${subject} reached no agent`, line: `The newest by ${actor}: ${why}.`, url };
}

/**
 * What a stopped task's card says beside its reason: the last lines its last code step or run left,
 * else its last result's words, and what the task's own act does. `detail` is `/api/tasks/<id>`, or
 * undefined before it is read.
 * @param {any} detail @param {string} state blocked or failed
 */
export function stoppedView(detail, state) {
  const step = [...(detail?.steps ?? [])].reverse().find((each) => each.error || each.stderr || each.stdout);
  const tail = step ? String(step.stderr || step.error || step.stdout).trimEnd().split("\n").slice(-8).join("\n") : null;
  const result = [...(detail?.results ?? [])].reverse().find((each) => each.summary || each.reason);
  const at = detail?.step ?? null;
  const act = state === "blocked"
    ? `Resume makes it ready: its next run resumes the agent's session${at ? ` at ${at}` : ""} and tells it why it stopped.`
    : `Revive starts it again as its next generation${at ? ` at ${at}` : ""}. The agent keeps its session, worktree and branch; its old asks and waits are withdrawn.`;
  return { tail, tailOf: step ? `${step.action ?? step.step}${step.status ? `, ${step.status}` : ""}` : null, result: tail ? null : result?.summary || result?.reason || null, act };
}

export const landing = (desk) => {
  const [first] = deckOf(desk);
  return first ? cardKey(first) : null;
};

/**
 * What a quiet Desk says (DESIGN.md, Desk): how many tasks wait on agents or the world, and
 * when the person's last answer went out, from the asks listing. Null parts are left out.
 * @param {any[]} tasks @param {any[]} asks
 */
export function quietWords(tasks, asks) {
  const elsewhere = tasks.filter((task) => ["agent", "world", "room"].includes(task.turn?.party)).length;
  const last = asks
    .filter((ask) => ask.state === "answered" && ask.answered_at && ["cli", "serve"].includes(ask.answered_by))
    .map((ask) => ask.answered_at)
    .sort()
    .at(-1) ?? null;
  return { elsewhere: elsewhere ? `${plural(elsewhere, "task is", "tasks are")} with agents or the world.` : null, last };
}

/**
 * The agent whose words a turn shows, from its task's runs: the run that asked, else the newest run
 * at its step, else null when the task view is not read or names none.
 * @param {any} task `/api/tasks/<id>` @param {number | null} run @param {string | null} step
 */
export function agentOf(task, run, step) {
  const runs = task?.runs ?? [];
  const found = (run != null ? runs.find((/** @type {any} */ each) => each.id === run) : null) ?? runs.findLast((/** @type {any} */ each) => !step || each.step === step);
  return found?.agent ?? null;
}
