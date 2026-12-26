// The search over every page (DESIGN.md, Search): what GET /api/search finds, and what this device
// already holds that it does not: pages, settings, commands, asks with no task, memories, journals
// and reports. Each reply carries its sequence number, so an older one never replaces a newer one.
import { navPanels, panelHref } from "./frame.js";
import { PANELS } from "./pages.js";

/** The words of `q` a match needs, lowercased. */
export const wordsOf = (q) => q.toLowerCase().split(/\s+/).filter(Boolean);

/** `text` as spans of `text` and `match`, the shape of a passage, with each word of `words` marked. */
export function marked(text, words) {
  const lower = text.toLowerCase();
  const hit = new Array(text.length).fill(false);
  for (const word of words) {
    for (let at = lower.indexOf(word); at >= 0; at = lower.indexOf(word, at + word.length)) hit.fill(true, at, at + word.length);
  }
  const spans = [];
  hit.forEach((match, at) => {
    const last = spans.at(-1);
    if (last?.match === match) last.text += text[at];
    else spans.push({ text: text[at], match });
  });
  return spans;
}

const PLACES = [["Runbooks", "/runbooks", "book-open"], ["Journals", "/menu/journals", "journal"], ["Workflows", "/menu/workflows", "workflow", ["Flows"]], ["Memories", "/menu/memories", "brain"], ["Factory menu", "/menu", "more", ["More"]]];
const SETTINGS = [["Appearance", "/menu/appearance", "Mode, theme and keyboard", ["Settings"]], ["Notifications", "/menu/notifications", "Push on this device", ["Settings"]]];
// The pages that are gone, by their old name, so a person who types it finds the new place.
const FORMER = [["Inbox", "Unrouted events, in History", "/history?kind=unrouted"], ["Reports", "Reports, in History", "/history?kind=report"], ["Costs", "Costs, in History", "/history?lens=costs"], ["Changed", "What changed, in History", "/history"]];

/**
 * What this device can find with no server: each page, setting and command, then what the reads it
 * holds name. Each item is { group, title, meta, icon, href } or, for a command, { act } in place of href.
 */
export function localItems({ layout, desk, journals, reports }) {
  const panels = navPanels(layout).map((panel) => [PANELS[panel][0], panelHref(panel, layout), PANELS[panel][1]]);
  const pages = [...panels, ...PLACES.filter(([, href]) => !panels.some(([, at]) => at === href))]
    .map(([title, href, icon, also = []]) => ({ group: "Pages", title, href, icon, also }));
  const settings = SETTINGS.map(([title, href, meta, also]) => ({ group: "Settings", title, href, meta, icon: "settings", also }));
  const former = FORMER.map(([was, title, href]) => ({ group: "Pages", title, href, icon: "history", also: [was], former: true }));
  const items = desk?.items ?? [];
  const asks = items.filter((item) => item.kind === "ask" && item.task == null)
    .map((item) => ({ group: "Asks with no task", title: item.what, meta: `Ask ${item.id}`, href: `/asks/${encodeURIComponent(item.id)}`, icon: "asks" }));
  const memories = (items.find((item) => item.kind === "memories")?.candidates ?? [])
    .map((candidate) => ({ group: "Memories", title: candidate.name ?? "", meta: candidate.description ?? "", href: "/menu/memories", icon: "brain" }));
  const kept = (journals?.journals ?? [])
    .map((journal) => ({ group: "Journals", title: journal.trigger, meta: journal.summary ?? "", href: `/journals/${encodeURIComponent(journal.trigger)}`, icon: "journal", mono: true }));
  const read = (reports ?? []).map((report) => ({ group: "Reports", title: report.greeting ?? "", meta: report.date ?? "", href: `/history?report=${encodeURIComponent(report.task)}`, icon: "reports" }));
  return [...pages, ...former, ...settings, ...asks, ...memories, ...kept, ...read];
}

/** The commands, last: Add a task with the text typed, and the shortcuts sheet. */
const commands = (q) => [
  { group: "Do", title: q ? `Add a task: "${q}"` : "Add a task", act: "add", icon: "plus", shortcut: "N" },
  { group: "Do", title: "Keyboard shortcuts", act: "keys", icon: "keyboard", shortcut: "?" },
];

// The groups whose items come first when their name starts with what was typed: what a person opens by name.
const NAMED = ["Pages", "Settings", "Do"];

// The name a local item is found by that the person typed: its title, or the old name it had.
const startsWith = (item, q) => [item.title, ...(item.also ?? [])].some((name) => name.toLowerCase().startsWith(q));

/**
 * The local items whose title, meta or old name hold every word of `q`, each with its title marked.
 * One found by its old name says so, and `named` marks one whose name starts with `q`.
 */
export function findLocal(items, q) {
  const words = wordsOf(q);
  const text = words.join(" ");
  const held = (item) => words.every((word) => `${item.title} ${item.meta ?? ""} ${(item.also ?? []).join(" ")}`.toLowerCase().includes(word));
  const found = words.length ? items.filter(held) : items.filter((item) => (item.group === "Pages" && !item.former) || item.group === "Settings");
  const acts = commands(q.trim()).filter((item) => !words.length || item.act === "add" || words.every((word) => item.title.toLowerCase().includes(word)));
  return [...found, ...acts].map(({ also, ...item }) => {
    const was = words.length && !words.every((word) => `${item.title} ${item.meta ?? ""}`.toLowerCase().includes(word)) ? also?.find((name) => words.every((word) => name.toLowerCase().includes(word))) : null;
    return { ...item, meta: was ? `Was ${was}` : item.meta, named: Boolean(text) && NAMED.includes(item.group) && item.act !== "add" && startsWith({ title: item.title, also }, text), spans: marked(item.title, item.act ? [] : words) };
  });
}

const SERVER_GROUP = { task: "Tasks", abbot: "Abbots", runbook: "Runbooks", workflow: "Workflows" };
const SERVER_ICON = { abbot: "user", runbook: "book-open", workflow: "workflow" };

// A passage of the title alone says nothing the row does not.
const shownPassage = ({ passage, title }) => (passage?.length && passage.map((span) => span.text).join("") !== title ? passage : null);

/** A result of /api/search as an item: a task's spans are its passage, else its title marked. */
export function serverItem(result, words) {
  const group = SERVER_GROUP[result.kind] ?? "Places";
  if (result.kind !== "task") return { group, title: result.title, href: result.href, icon: SERVER_ICON[result.kind] ?? "more", spans: marked(result.title, words) };
  const text = words.join(" ");
  const keyed = Boolean(text) && [result.key, result.key?.split(":").at(-1)].some((key) => key?.toLowerCase().startsWith(text));
  return { group, title: result.title, href: result.href, party: result.turn?.party, key: result.key, keyed, meta: result.turn?.why ?? result.state, spans: marked(result.title, words), passage: shownPassage(result) };
}

/** The filters over the tasks found: [name, label, the turn's party or null for every task]. */
export const FILTERS = [["all", "Everything", null], ["yours", "Yours", "you"], ["running", "Running", "agent"], ["ended", "Ended", "nobody"]];

/** How many tasks each filter keeps. */
export const filterCounts = (items) => Object.fromEntries(FILTERS.map(([name, , party]) => [name, items.filter((item) => item.group === "Tasks" && (!party || item.party === party)).length]));

const ORDER = ["Tasks", "Abbots", "Runbooks", "Workflows", "Asks with no task", "Pages", "Settings", "Memories", "Journals", "Reports", "Do"];

// Tasks: the person's own first, then the other open ones, then the ended ones, each in the server's order.
const TURN_RANK = { you: 0, nobody: 2 };
const rank = (item) => (item.keyed ? -1 : TURN_RANK[item.party] ?? 1);

/**
 * The rows to draw, by group: the server's results that `filter` keeps, then the local ones. A group
 * that holds a task whose key starts with the text comes first, then each group with a page, setting
 * or command whose name starts with it, then the rest in ORDER. In a group those come first too. A
 * filter other than Everything keeps only tasks, and the commands.
 */
export function rows(server, local, filter = "all") {
  const party = FILTERS.find(([name]) => name === filter)?.[2];
  const kept = [...server, ...local].filter((item) => filter === "all" || item.group === "Do" || (item.group === "Tasks" && item.party === party));
  const sorted = (name, items) => (name === "Tasks" ? [...items].sort((a, b) => rank(a) - rank(b)) : [...items].sort((a, b) => Number(b.named ?? false) - Number(a.named ?? false)));
  const lead = (items) => (items.some((item) => item.keyed) ? 0 : items.some((item) => item.named) ? 1 : 2);
  const groups = ORDER.map((name) => [name, sorted(name, kept.filter((item) => item.group === name))]).filter(([, items]) => items.length)
    .sort(([, a], [, b]) => lead(a) - lead(b));
  return groups.flatMap(([name, items]) => items.map((item, at) => ({ ...item, first: at === 0 ? { name, count: items.length } : null })));
}

/**
 * Where the server's search stands: the text it last asked, its newest sequence number, the results
 * on screen and the text they answer, and `status`: idle, asking, slow, busy (a 503: the last results
 * stay), failed, or offline (only what this device holds).
 */
export const START = { q: "", seq: 0, results: [], answered: "", status: "idle", error: null };

/** The state as the person types `q`: a new sequence number, unless the server cannot be asked. */
export function typed(state, q, online) {
  const text = q.trim();
  if (!text) return { ...START, seq: state.seq + 1 };
  if (!online) return { ...state, q: text, seq: state.seq + 1, results: [], answered: "", status: "offline" };
  return { ...state, q: text, seq: state.seq + 1, status: "asking", error: null };
}

/** The state once a search of sequence `seq` was slow to answer: only the newest one counts. */
export const slow = (state, seq) => (seq === state.seq && state.status === "asking" ? { ...state, status: "slow" } : state);

/**
 * The state once the search of sequence `seq` answered `reply`: { results } or { status, message }
 * for a refusal. A reply of an older search changes nothing.
 */
export function answered(state, seq, reply) {
  if (seq !== state.seq) return state;
  if (reply.results) return { ...state, results: reply.results, answered: state.q, status: "idle", error: null };
  if (reply.status === 503) return { ...state, status: "busy", error: null };
  return { ...state, results: [], answered: "", status: "failed", error: reply.message ?? "the server did not answer" };
}

/** The line that says how the search stands, or null while it has nothing to say. */
export function statusLine({ status, error, answered: of }) {
  if (status === "slow") return "Still searching tasks…";
  if (status === "busy") return of ? `The server is busy. These tasks are for "${of}".` : "The server is busy. Keep typing to try again.";
  if (status === "failed") return `Could not search tasks: ${error}. Pages and commands still show.`;
  if (status === "offline") return "Offline: pages and commands only. Tasks and the rest need the server.";
  return null;
}
