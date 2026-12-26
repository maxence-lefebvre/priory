// The abbot panel's view model (DESIGN.md, Abbot panel): its parts, whose turn it is, each
// automation's line, and the conversation built from its journal notes and asks.
import { money } from "./costs.js";
import { clock, date, today } from "./times.js";

/** The parts of an abbot's page: a phone switches among Talk, Work and Journal, a wide screen's side among Work, Journal and Watching. */
export const PHONE_TABS = [["talk", "Talk"], ["work", "Work"], ["journal", "Journal"]];
export const SIDE_TABS = [["work", "Work"], ["journal", "Journal"], ["watching", "Watching"]];

/** The part an address's `hash` opens: an entry or the documents open the journal, and each screen has its own first part. */
export function tabOf(hash, wide) {
  const name = String(hash ?? "").replace(/^#/, "");
  if (name === "journal" || name === "documents" || name.startsWith("entry-")) return "journal";
  if (name === "work") return "work";
  if (name === "watching") return wide ? "watching" : "work";
  return wide ? "work" : "talk";
}

/** "16:00" today, else "Mon 09:00". */
export function nextLabel(iso) {
  if (!iso) return null;
  return today(iso) ? clock(iso) : `${new Date(iso).toLocaleDateString("en", { weekday: "short" })} ${clock(iso)}`;
}

/** What an automation's row says after its name: when it fires, and whether it waits. */
export function automationLine(automation) {
  const held = automation.paused ? "Paused with the factory." : automation.held ? "Holds each task it starts." : "";
  return [automation.when, held].filter(Boolean).join(". ");
}

/** A note's text: a string as written, else its `text` or `summary` field, else its JSON. */
export function noteText(body) {
  if (typeof body === "string") return body;
  if (body && typeof body === "object" && !Array.isArray(body)) {
    for (const field of ["text", "summary"]) if (typeof body[field] === "string" && body[field].trim()) return body[field];
  }
  return JSON.stringify(body ?? "") ?? "";
}

/** A desk item's line without the options list the desk appends to an ask's question. */
export function withoutOptions(what) {
  const text = String(what ?? "");
  const at = text.lastIndexOf(" [");
  if (at < 0) return text;
  try {
    return Array.isArray(JSON.parse(text.slice(at + 1))) ? text.slice(0, at) : text;
  } catch {
    return text;
  }
}

/** A moment as milliseconds, so times with and without a fraction compare; an unreadable one sorts first. */
const moment = (at) => Date.parse(at) || 0;

/**
 * Journal entries in the log's order, which every machine shares, whatever each writer's clock
 * says. An entry the log has not carried back yet, with no `seq`, is this runner's newest: it
 * follows every entry the log ordered.
 */
const byLog = (a, b) => (a.seq ?? Infinity) - (b.seq ?? Infinity) || moment(a.at) - moment(b.at);

/**
 * The exchange, oldest first: the abbot's `said` notes and the person's `heard` messages in log
 * order, each open item by its time among them, then what this page sent that the journal does not
 * hold yet, as `mine` with its `sending`, `sent` or `failed` mark. A sent message leaves once a
 * `heard` entry holds its key.
 */
export function conversation(panel, said, heard = [], sent = []) {
  const notes = said.map((entry) => ({ id: entry.id, at: entry.written, seq: entry.seq, text: noteText(entry.body), task: entry.task_id }));
  const mine = heard.map((entry) => ({ id: entry.id, at: entry.written, seq: entry.seq, text: noteText(entry.body), task: entry.task_id, mine: true }));
  const asked = (panel.needs ?? []).filter((item) => item.kind === "ask").map((item) => ({ id: `n${item.id}-${item.kind}`, at: item.since, text: withoutOptions(item.what), task: item.task, open: true, item }));
  const held = new Set(heard.map((entry) => entry.id));
  const waiting = sent.filter((message) => !held.has(message.key) && !held.has(message.heard)).map((message) => ({ ...message, id: message.key, mine: true }));
  const known = [];
  const open = asked.sort((a, b) => moment(a.at) - moment(b.at));
  for (const entry of [...notes, ...mine].sort(byLog)) {
    while (open.length && moment(open[0].at) <= moment(entry.at)) known.push(open.shift());
    known.push(entry);
  }
  return [...known, ...open, ...waiting];
}

/**
 * The line under the header: its state in words, a link where the person can act on it, and
 * whether it works on the person's last message. None on a view-only machine, which knows no state.
 */
export function stateLine(panel, thread) {
  const last = thread.at(-1);
  if (panel.state == null) return null;
  const since = panel.state_since ? ` since ${shortTime(panel.state_since)}` : "";
  const until = panel.state_until ? ` until ${endTime(panel.state_until)}` : "";
  switch (panel.state) {
    case "paused":
      return { state: "paused", words: `Paused by its breaker${until || since}`, link: panel.breaker ? { href: `/asks/${panel.breaker.ask}`, words: "Answer its ask" } : null };
    case "capped":
      return { state: "capped", words: until ? `Capped${until}` : "Capped: it spent its day. Its wakes wait for the next budget day." };
    case "awake":
      return { state: "awake", words: last?.mine ? "Awake, thinking about your message" : `Awake${since}`, thinking: Boolean(last?.mine) };
    case "retired":
      return { state: "retired", words: `Retired${since}. A message still wakes it.` };
    default:
      return { state: "asleep", words: `Asleep${since}` };
  }
}

// Past this, a status another runner posted reads as stale: its runner posts a change within 30 s.
const STALE_MS = 10 * 60 * 1000;

/**
 * "From laptop, 4 min ago" for a status another runner posted, stale past 10 minutes, else null.
 * @param {{ runner: string, at: string } | null | undefined} from @param {number} now @param {(iso: string) => string} ago
 */
export function fromLine(from, now, ago) {
  if (!from) return null;
  const age = ago(from.at);
  const words = age === "just now" ? `From ${from.runner}, just now` : `From ${from.runner}, ${age} ago`;
  return { words, stale: now - Date.parse(from.at) > STALE_MS };
}

/**
 * Whose turn an abbot's row says: what waits on the person, why it waits, what it does now, or what
 * it last did and when it wakes next. `word` is the rail's short form and `at` the row's time.
 */
export function turnOf(abbot, now) {
  const needs = abbot.needs ?? [];
  const wake = abbot.wakes?.[0];
  // Its daily compaction is no wake.
  const next = (abbot.automations ?? []).filter((each) => each.trigger !== `${abbot.journal}-compact`).map((each) => each.next).filter(Boolean).sort()[0];
  if (abbot.state === "paused") return { word: "paused", words: "Paused by its breaker until you answer its ask.", at: abbot.state_since };
  if (needs.length) return { word: `${needs.length} yours`, yours: needs.length, words: withoutOptions(needs[0].what), at: needs[0].since };
  if (abbot.state == null) return { word: "elsewhere", words: "Its state shows on the machine that runs it." };
  if (abbot.from && now - Date.parse(abbot.from.at) > STALE_MS) return { word: "silent", words: `${abbot.from.runner} is silent since ${shortTime(abbot.from.at)}. It may still run there.`, at: abbot.from.at };
  if (abbot.state === "capped") return { word: "capped", words: abbot.state_until ? `It spent its day. Its wakes wait until ${endTime(abbot.state_until)}.` : "It spent its day." };
  if (abbot.state === "awake") return { word: "awake", words: wake?.what ? `Awake: ${wake.what}` : "Awake.", at: abbot.state_since };
  if (abbot.state === "retired") return { word: "retired", words: "Retired. A message still wakes it." };
  const last = wake ? `Last: ${String(wake.what || wake.trigger).replace(/\.$/, "")}.` : "It has not woken yet.";
  return { word: "asleep", words: `${last} ${next ? `Next wake ${nextLabel(next)}.` : "No schedule: a message or a trigger wakes it."}` };
}

/** Dollars as the factory counts them: a share of the week once a usage rate prices its plan, else dollars. */
export const amount = (dollars, rate) => (rate ? `${+(dollars / rate).toFixed(dollars / rate < 1 ? 2 : 1)}%` : money(dollars));

/** A stored moment as the header says it: "04:31" today, else "Dec 18". */
const shortTime = (iso) => (today(iso) ? clock(iso) : new Date(iso).toLocaleDateString("en", { month: "short", day: "numeric" }));

/** When a state ends: "06:00" today, else "Dec 21, 00:00", since the hour matters for a wait. */
const endTime = (iso) => (today(iso) ? clock(iso) : date(iso));

/**
 * The header's meter from `spend`: a bar for each cap set, today against `day` and the last hour
 * against `burn`, or a line of the spend when it has no cap. None on a view-only machine.
 */
export function meter(spend) {
  if (!spend) return null;
  const sum = (dollars) => amount(dollars, spend.rate);
  const bars = [];
  if (spend.day != null) bars.push(gauge("Today", spend.today, spend.day, "day", sum));
  if (spend.burn != null) bars.push(gauge("Last hour", spend.hour, spend.burn, "hour", sum));
  const week = spend.rate ? " of the week" : "";
  const line = bars.length ? null : `${sum(spend.today)}${week} today, ${sum(spend.hour)} in the last hour. No caps set.`;
  const unpriced = spend.unpriced ? "Its percent caps hold nothing until a usage reading prices them." : null;
  return { bars, line, unpriced };
}

function gauge(label, spent, cap, per, sum) {
  const share = cap > 0 ? spent / cap : 1;
  const percent = Math.min(100, Math.round(share * 100));
  const of = per === "day" ? `its ${sum(cap)} day` : `its ${sum(cap)} an hour`;
  // Past `day` the abbot waits for the next day; past `burn` its breaker trips, which is worse.
  const level = share >= 1 ? (per === "day" ? "near" : "over") : share >= 0.8 ? "near" : "";
  const note = share >= 1 ? (per === "day" ? "It spent its day." : `Over ${of}.`) : level ? `${percent}% of ${per === "day" ? "its day" : "its hour"}.` : null;
  return { label, spent: sum(spent), cap: sum(cap), percent, level, note, name: `${sum(spent)} of ${of}` };
}

/** A wake's second line: when, and what woke it. */
export function wakeLine(wake) {
  const from = wake.source === "message" ? "your message" : wake.source ? `${wake.source}, ${wake.trigger}` : wake.trigger;
  return `${shortTime(wake.at)}, ${from}`;
}

/** The icon of a wake's source. */
export const sourceIcon = (source) => (source === "schedule" ? "clock" : source === "message" ? "message-text" : "inbox");

/** Whether Enter sends: off a touch screen, without Shift, outside an input method's composition. */
export const entersSend = (event, fine) => fine && event.key === "Enter" && !event.shiftKey && !(event.nativeEvent ?? event).isComposing && event.keyCode !== 229;

/**
 * The abbots in the order the person saved: the ids it lists first, in its order, then the
 * abbots it does not list, in factory order. An id no abbot has is dropped.
 */
export function sortAbbots(abbots, order = []) {
  const at = new Map();
  for (const id of order) if (!at.has(id)) at.set(id, at.size);
  const listed = abbots.filter((abbot) => at.has(abbot.id)).sort((a, b) => at.get(a.id) - at.get(b.id));
  return [...listed, ...abbots.filter((abbot) => !at.has(abbot.id))];
}

/** `ids` with the one at `from` moved to `to`, both indexes into the result's places. */
export function moveId(ids, from, to) {
  const moved = [...ids];
  const [id] = moved.splice(from, 1);
  moved.splice(Math.max(0, Math.min(to, moved.length)), 0, id);
  return moved;
}

/**
 * `list` with the abbot `id` moved to place `to`, clamped to the list. `list` may be newer than the
 * one the move was made on, so the move goes by id. An id the list lacks leaves it as it is.
 */
export function moveById(list, id, to) {
  const from = list.findIndex((abbot) => abbot.id === id);
  return from === -1 ? list : moveId(list, from, to);
}

/** What a screen reader hears once an abbot moved to place `index`. */
export const movedLine = (name, index, count) => `${name} moved to position ${index + 1} of ${count}.`;

/** -1 for Alt+Up, 1 for Alt+Down, else 0: plain arrows keep moving the focus. */
export const stepOf = (event) => (!event.altKey || event.ctrlKey || event.metaKey || event.shiftKey ? 0 : event.key === "ArrowUp" ? -1 : event.key === "ArrowDown" ? 1 : 0);

/** How far a press moves before it counts as a move, in px. */
export const SLOP = 4;

/**
 * A press on a rail abbot after `event` ("hold", or "move" by `distance` px from where it went down):
 * `pressed`, `armed` once held, `lifted` once armed and moved, and null once it moved too soon.
 */
export function pressPhase(phase, event, distance = 0) {
  if (event === "hold") return phase === "pressed" ? "armed" : phase;
  if (phase === "lifted" || distance <= SLOP) return phase;
  return phase === "armed" ? "lifted" : null;
}

/** A project tab's count, progress bar and status line, from `GET /api/abbots/{id}`'s `projects`. */
export function projectView(project) {
  const plan = project.progress;
  const progress = plan ? { ...plan, percent: plan.planned ? Math.round((plan.done / plan.planned) * 100) : 0, name: `${plan.done} of ${plan.planned} issues done` } : null;
  const { running, max } = project.workers ?? {};
  const workers = running == null ? null : max == null ? `${running} ${running === 1 ? "worker" : "workers"} running.` : `${running} of ${max} workers running.`;
  const wake = project.next_wake ? `Next wake at ${clock(project.next_wake)}.` : null;
  const empty = plan ? (project.next.length ? null : "Every planned issue is done.") : project.plan_text ? null : "No plan yet. Its daily wake writes one.";
  return { count: plan ? `${plan.done}/${plan.planned}` : project.plan_text ? null : "no plan", progress, line: [workers, wake].filter(Boolean).join(" "), empty };
}
