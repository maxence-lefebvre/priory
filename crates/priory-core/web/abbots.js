// The abbot panel's view model (DESIGN.md, Abbot panel): its views, whose turn it is, when it
// wakes, its plan as rungs, its reports, and the conversation built from its journal notes and asks.
import { money } from "./costs.js";
import { seriesName, writtenWords } from "./shelf.js";
import { clock, date, today } from "./times.js";

/** An abbot's four views, each `[name, words, icon]`. */
export const VIEWS = [["talk", "Talk", "message-text"], ["reports", "Reports", "reports"], ["watching", "Watching", "clock"], ["plan", "Plan", "clipboard-list"]];

/** The address of abbot `id`'s page with its report of task `task` open, or its Reports view with none. */
export const reportHref = (id, task = null) => `/abbots/${encodeURIComponent(id)}${task == null ? "" : `?report=${encodeURIComponent(task)}`}#reports`;

/**
 * An abbot's reports as `/api/reports?abbot=` lists them, newest first: each its task, when it is
 * for and was written, its headline, its line when that says more, its open picks in words, and
 * the runner of another runner's report.
 */
export function reportRows(reports, now) {
  return (reports ?? []).map((report) => {
    const headline = report.headline || report.greeting || "Report";
    const open = report.picks?.open ?? 0;
    return {
      task: report.task,
      when: writtenWords(report, now),
      headline,
      line: report.line && report.line !== headline ? report.line : null,
      picks: open ? `${open} ${open === 1 ? "pick" : "picks"} open` : null,
      runner: report.runner ?? null,
      about: aboutChip({ report: report.task, series: report.series, date: report.date }, now),
    };
  });
}

const DAY = /^\d{4}-\d{2}-\d{2}$/;

/**
 * The chip of a message about a report: "About Nightly, Tue 29 Dec", with the series' name as the
 * shelf says it, and `report`, the task the chip opens as this machine names it. Null for none.
 */
export function aboutChip(about, now = Date.now()) {
  if (about?.report == null) return null;
  const series = seriesName(about.series);
  const day = DAY.test(about.date ?? "") ? writtenWords({ date: about.date }, now) : null;
  const named = [series, day].filter(Boolean).join(", ");
  return { report: String(about.report), words: named ? `About ${series ? "" : "the report of "}${named}` : `About report ${about.report}` };
}

/**
 * The view an address's `hash` opens, and whether it opens the journal under Watching. The older
 * parts still land: `#work` on Plan, and `#journal`, `#documents` or `#entry-ID` on the journal.
 */
export function viewOf(hash) {
  const name = String(hash ?? "").replace(/^#/, "");
  if (name === "journal" || name === "documents" || name.startsWith("entry-")) return { view: "watching", journal: true };
  if (name === "watching") return { view: "watching", journal: false };
  if (name === "reports") return { view: "reports", journal: false };
  if (name === "plan" || name === "work") return { view: "plan", journal: false };
  return { view: "talk", journal: false };
}

// The daily compaction of its journal, or of a project's, fires as a trigger, but it is no wake a person waits for.
const compacts = (panel, trigger) => trigger.startsWith(panel.journal) && trigger.endsWith("-compact");

/**
 * When it wakes next and what fires it: the earliest of its triggers' `next` and its projects'
 * `next_wake`, `{ at, trigger, when }` for a trigger or `{ at, project }` for a project, else null.
 */
export function nextWake(panel) {
  const triggers = (panel.automations ?? []).filter((each) => each.next && !compacts(panel, each.trigger)).map((each) => ({ at: each.next, trigger: each.trigger, when: each.when }));
  const projects = (panel.projects ?? []).filter((each) => each.next_wake).map((each) => ({ at: each.next_wake, project: each.name }));
  return [...triggers, ...projects].sort((a, b) => moment(a.at) - moment(b.at))[0] ?? null;
}

/** "in 12 minutes" or "in 3 h 5 min" until `iso`, within a day, else null. */
export function untilWords(iso, now) {
  const minutes = Math.round((moment(iso) - now) / 60000);
  if (!iso || minutes < 0 || minutes >= 24 * 60) return null;
  if (minutes < 1) return "in less than a minute";
  if (minutes < 60) return `in ${minutes} ${minutes === 1 ? "minute" : "minutes"}`;
  return `in ${Math.floor(minutes / 60)} h${minutes % 60 ? ` ${minutes % 60} min` : ""}`;
}

/** A trigger's latest reading: when its newest wake among `wakes` came and what woke it, else null. */
export function latestReading(automation, wakes) {
  const wake = (wakes ?? []).find((each) => each.trigger === automation.trigger);
  if (!wake) return null;
  const what = String(wake.what || taskLabelOf(wake.key)).replace(/\.$/, "");
  return `Woke ${today(wake.at) ? "at" : "on"} ${shortTime(wake.at)}: ${what}`;
}

const taskLabelOf = (key) => String(key ?? "").replace(/^[a-z]+:/, "");

/** What a wake's triage decided, in Priory's words, when the triage left no sentence. */
export const OUTCOMES = { act: "It acted.", note: "It took a note.", ignore: "It let it go.", ask: "It asked you." };

/**
 * The triage's sentence for each wake, by wake id, from the journal's `triage` entries. Only this
 * machine's wakes join: another runner's wake id is `<runner>:<key>`, which no entry names.
 */
export function triageSaid(entries) {
  const said = new Map();
  for (const entry of entries ?? []) {
    const body = entry.body && typeof entry.body === "object" ? entry.body : null;
    if (body?.wake != null && typeof body.summary === "string" && body.summary.trim() && !said.has(body.wake)) said.set(body.wake, body.summary.trim());
  }
  return said;
}

const RUNG = { done: ["done", "Done"], running: ["running", "Running"], your_turn: ["yours", "Your turn"], stopped: ["stopped", "Stopped"], waiting: ["waiting", "Waiting"], next: ["next", "Next"] };

/**
 * A plan's issues as the ladder's rungs: each one's state in words, "Waiting on ENG-6" for an issue
 * it names, and the tasks given out for it. The first issue not done is the current rung.
 */
export function planRungs(issues) {
  const first = issues.findIndex((issue) => issue.state !== "done");
  return issues.map((issue, index) => {
    const [state, word] = RUNG[issue.state] ?? RUNG.next;
    const on = state === "waiting" && issue.on?.length ? `Waiting on ${issue.on.join(", ")}` : word;
    const note = state === "waiting" && !issue.on?.length && issue.waits ? issue.waits : null;
    return { id: `${issue.id ?? ""}#${index}`, title: issue.title || issue.id || "Untitled issue", state, word: on, facts: issue.id ? [issue.id] : [], note, lock: false, current: index === first, tasks: issue.tasks ?? [], more: issue.tasks_left_out ?? 0 };
  });
}

/** The workers that no issue of `projects` lists, so each task an abbot gave out shows once. */
export function unplaced(workers, projects) {
  const placed = new Set((projects ?? []).flatMap((project) => (project.issues ?? []).flatMap((issue) => (issue.tasks ?? []).map((task) => String(task.id)))));
  return (workers ?? []).filter((worker) => !placed.has(String(worker.id)));
}

/** Today's spend against its day cap, for the meter: `{ share, words }`, else null with no day cap. */
export function dayMeter(spend) {
  if (!spend || spend.day == null) return null;
  const sum = (dollars) => amount(dollars, spend.rate);
  const share = spend.day > 0 ? spend.today / spend.day : 1;
  const near = share >= 1 ? "it spent its day" : share >= 0.8 ? `${Math.floor(share * 100)}% of its day` : null;
  return { share, near, words: `${sum(spend.today)} of ${sum(spend.day)} today`, short: `${sum(spend.today)} of ${sum(spend.day)}` };
}

/**
 * A directory row's words: `state`, its state beside the name when it is not asleep, with `kind` for
 * its colour, and `line`, when it wakes next for the third line. Its asks are For you's, so they
 * hide no state, and its plan is the side column's.
 */
export function directoryLine(panel, now) {
  const kind = stateOf(panel, now).word;
  const state = { paused: "Paused", capped: "Capped", awake: "Awake", retired: "Retired", silent: `${panel.from?.runner} is silent` }[kind] ?? null;
  // A paused or capped abbot does not wake on time, so its row leaves the next wake out, as its page does.
  if (kind === "paused" || kind === "capped") return { state, kind, line: null };
  const wake = nextWake(panel);
  const line = wake ?`Next wake ${nextLabel(wake.at)}` : (panel.automations ?? []).some((each) => !compacts(panel, each.trigger)) ? null : "No trigger";
  return { state, kind, line };
}

const STOPPED = { blocked: "'s task stopped", failed: "'s task failed", prompt: "'s task waits at its pane" };

/**
 * "For you": one row per open ask and stopped task of `panels`, stopped ones first, each group in
 * the abbots' order and then oldest first, so a refresh moves no row. An ask opens on its abbot.
 */
export function forYou(panels) {
  const rows = panels.flatMap((panel) => (panel.needs ?? []).map((item) => {
    const stopped = item.kind !== "ask" || panel.breaker?.ask === item.id;
    const title = item.kind === "ask" ? (stopped ? `${panel.name} paused itself` : `${panel.name} asks`) : `${panel.name}${STOPPED[item.kind] ?? "'s task stopped"}`;
    const href = item.kind === "ask" ? `/abbots/${encodeURIComponent(panel.id)}?ask=${encodeURIComponent(item.id)}` : `/tasks/${encodeURIComponent(item.task)}`;
    return { key: `${panel.id}:${item.kind}:${item.id}`, stopped, title, words: withoutOptions(item.what), at: item.since, href };
  }));
  return [...rows.filter((row) => row.stopped), ...rows.filter((row) => !row.stopped)];
}

const VERDICTS = [["act", "acted"], ["note", "wrote a note"], ["ignore", "went back to sleep"], ["ask", "asked you"]];

/**
 * Its last wakes as bars, oldest first, each as tall as its cost against the dearest, with the
 * first and last wake's times and a count in words, "6 acted, 2 went back to sleep". Null with none.
 */
export function wakeBars(wakes) {
  if (!wakes?.length) return null;
  const oldest = [...wakes].reverse();
  const top = Math.max(...oldest.map((wake) => wake.cost ?? 0));
  const bars = oldest.map((wake) => ({ id: wake.id, verdict: wake.verdict ?? null, share: wake.verdict === "ignore" ? 0 : top > 0 ? (wake.cost ?? 0) / top : 1 }));
  const count = (verdict) => oldest.filter((wake) => (wake.verdict ?? null) === verdict).length;
  const said = VERDICTS.map(([verdict, words]) => [count(verdict), words]);
  const running = oldest.filter((wake) => !wake.verdict && wake.state === "running").length;
  const silent = oldest.length - said.reduce((sum, [n]) => sum + n, 0) - running;
  said.push([running, "still running"], [silent, "left no verdict"]);
  const words = said.filter(([n]) => n).map(([n, text]) => `${n} ${text}`).join(", ");
  return { bars, first: nextLabel(oldest[0].at), last: oldest.length > 1 ? nextLabel(oldest.at(-1).at) : null, words: `${words.charAt(0).toUpperCase()}${words.slice(1)}.` };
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
 * A card for each report one of its wakes wrote, from `/api/reports?abbot=` rows matched by the
 * wake's `report`: the wake, what woke it by its series' name, when the report was written, its headline, line and open
 * picks, oldest first. A report no wake of the panel names, such as one written by hand, gets none.
 */
export function reportCards(panel, reports, now) {
  const rows = new Map(reportRows(reports, now).map((row) => [String(row.task), row]));
  return [...(panel.wakes ?? [])].reverse().flatMap((wake) => {
    const row = wake.report == null ? null : rows.get(String(wake.report));
    if (!row) return [];
    const listed = reports.find((report) => String(report.task) === String(wake.report));
    // The series' name, as the shelf names it, so a report has one name everywhere.
    const woke = wake.source === "message" ? null : seriesName(listed?.series) ?? seriesName(`trigger/${wake.trigger}`);
    return [{ id: `report-${row.task}`, at: listed?.put ?? wake.at, wake, card: { ...row, woke } }];
  });
}

/**
 * The exchange, as `conversation` gives it, with each report card under the wake that wrote it:
 * after the wake's last note, else at the time the report was written.
 */
export function withCards(messages, cards) {
  const thread = [...messages];
  for (const card of cards) {
    const own = thread.findLastIndex((entry) => entry.task != null && String(entry.task) === String(card.wake.id));
    const later = thread.findIndex((entry) => !entry.state && !entry.card && moment(entry.at) > moment(card.at));
    const at = own >= 0 ? own + 1 : later >= 0 ? later : thread.findIndex((entry) => entry.mine && entry.state);
    thread.splice(at >= 0 ? at : thread.length, 0, card);
  }
  return thread;
}

/**
 * The exchange, oldest first: the abbot's `said` notes and the person's `heard` messages in log
 * order, each open item by its time among them, then what this page sent that the journal does not
 * hold yet, as `mine` with its `sending`, `sent` or `failed` mark. A sent message leaves once a
 * `heard` entry holds its key.
 */
export function conversation(panel, said, heard = [], sent = []) {
  const notes = said.map((entry) => ({ id: entry.id, at: entry.written, seq: entry.seq, text: noteText(entry.body), task: entry.task_id }));
  const mine = heard.map((entry) => ({ id: entry.id, at: entry.written, seq: entry.seq, text: noteText(entry.body), task: entry.task_id, mine: true, about: aboutChip(entry.about) }));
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
 * it last did and when it wakes next. `word` is its short form and `at` the row's time.
 */
export function turnOf(abbot, now) {
  // A stopped task is no ask: For you lists it, and it hides no state.
  const asks = (abbot.needs ?? []).filter((item) => item.kind === "ask");
  if (abbot.state === "paused") return stateOf(abbot, now);
  if (asks.length) return { word: `${asks.length} ${asks.length === 1 ? "ask" : "asks"}`, yours: asks.length, words: withoutOptions(asks[0].what), at: asks[0].since };
  return stateOf(abbot, now);
}

/** What an abbot does, whatever waits on the person: its state, or a silent runner's. */
function stateOf(abbot, now) {
  const wake = abbot.wakes?.[0];
  // Its daily compaction is no wake.
  const next = (abbot.automations ?? []).filter((each) => !compacts(abbot, each.trigger)).map((each) => each.next).filter(Boolean).sort()[0];
  if (abbot.state === "paused") return { word: "paused", words: "Paused by its breaker until you answer its ask.", at: abbot.state_since };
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
 * A press on an abbot's row after `event` ("hold", or "move" by `distance` px from where it went down):
 * `pressed`, `armed` once held, `lifted` once armed and moved, and null once it moved too soon.
 */
export function pressPhase(phase, event, distance = 0) {
  if (event === "hold") return phase === "pressed" ? "armed" : phase;
  if (phase === "lifted" || distance <= SLOP) return phase;
  return phase === "armed" ? "lifted" : null;
}

/** A project's facts beside its plan: its workers against their cap, its next daily wake, and what a missing plan says. */
export function projectView(project) {
  const { running, max } = project.workers ?? {};
  const workers = running == null ? null : max == null ? `${running} ${running === 1 ? "worker" : "workers"} running.` : `${running} of ${max} workers running.`;
  const wake = project.next_wake ? `Its daily wake is at ${clock(project.next_wake)}.` : null;
  const empty = project.progress || project.plan_text ? null : "No plan yet. Its daily wake writes one.";
  return { line: [workers, wake].filter(Boolean).join(" "), empty };
}
