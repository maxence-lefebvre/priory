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

// Work took the Tasks, Queue, Runs and Terminal pages, so their names find it.
const PLACES = [["Work", "/work", "tasks", ["Tasks", "Queue", "Runs", "Terminal"]], ["Runbooks", "/work/runbooks", "book-open"], ["Journals", "/menu/journals", "journal"], ["Workflows", "/menu/workflows", "workflow", ["Flows"]], ["Memories", "/menu/memories", "brain"], ["Settings", "/menu", "settings", ["Factory menu", "More", "Menu"]]];
const SETTINGS = [
  ["Appearance", "/menu?group=appearance", "Mode, theme and keyboard", ["Settings"]],
  ["Factory", "/menu?group=factory", "Machines, repositories and autopilot", ["Machines", "Autopilot"]],
  ["Notifications", "/menu?group=notifications", "Push on this device", ["Settings"]],
  ["Sign out", "/menu?group=signout", "Forget this device's token", ["Log out"]],
];
// The pages that are gone, by their old name, so a person who types it finds the new place.
const FORMER = [["Inbox", "Unrouted events, in History", "/history?kind=unrouted"], ["Reports", "Reports, in History", "/history?kind=report"], ["Costs", "Costs, in History", "/history?lens=costs"], ["Changed", "What changed, in History", "/history"]];

/**
 * What this device can find with no server: each page, setting and command, then what the reads it
 * holds name. Each item is { group, title, meta, icon, href } or, for a command, { act } in place of href.
 */
export function localItems({ layout, desk, journals, reports }) {
  // A panel that is also a page under Settings, such as Flows, is one page, found by both names.
  const panels = navPanels(layout).map((panel) => {
    const href = panelHref(panel, layout);
    const place = PLACES.find(([, at]) => at === href);
    return [PANELS[panel][0], href, PANELS[panel][1], place ? [place[0], ...(place[3] ?? [])] : []];
  });
  const pages = [...panels, ...PLACES.filter(([, href]) => !panels.some(([, at]) => at === href))]
    .map(([title, href, icon, also = []]) => ({ group: "Pages", title, href, icon, also: also.filter((name) => name !== title) }));
  const settings = SETTINGS.map(([title, href, meta, also]) => ({ group: "Settings", title, href, meta, icon: "settings", also }));
  const former = FORMER.map(([was, title, href]) => ({ group: "Pages", title, href, icon: "history", also: [was], former: true, id: `was ${was}` }));
  const items = desk?.items ?? [];
  const asks = items.filter((item) => item.kind === "ask" && item.task == null)
    .map((item) => ({ group: "Asks with no task", id: item.id, title: item.question ?? item.what, meta: `Ask ${item.id}`, href: `/asks/${encodeURIComponent(item.id)}`, icon: "asks" }));
  const memories = (items.find((item) => item.kind === "memories")?.candidates ?? [])
    .map((candidate) => ({ group: "Memories", id: candidate.id, title: candidate.name ?? "", meta: candidate.description ?? "", href: "/menu/memories", icon: "brain" }));
  const kept = (journals?.journals ?? [])
    .map((journal) => ({ group: "Journals", title: journal.trigger, meta: journal.summary ?? "", href: `/journals/${encodeURIComponent(journal.trigger)}`, icon: "journal", mono: true }));
  const read = (reports ?? []).map((report) => ({ group: "Reports", title: report.greeting ?? "", meta: report.date ?? "", href: `/history?report=${encodeURIComponent(report.task)}`, icon: "reports" }));
  return [...pages, ...former, ...settings, ...asks, ...memories, ...kept, ...read];
}

// A GitHub owner, a repository's name and a pull request's number, as the server checks them too.
const OWNER = "[A-Za-z0-9][A-Za-z0-9-]*";
const NAME = "[A-Za-z0-9._][A-Za-z0-9._-]*";
const NUMBER = "[1-9][0-9]{0,17}";
const PULL_URL = new RegExp(`^(?:https?://)?(?:www\\.)?github\\.com/(${OWNER})/(${NAME})/pull/(${NUMBER})(?:[/?#].*)?$`, "i");
const PULL_SHORT = new RegExp(`^(${OWNER})/(${NAME})#(${NUMBER})$`);
const NUMBER_ONLY = new RegExp(`^#(${NUMBER})$`);

/**
 * The pull request `q` names: a pasted address, `owner/name#12`, or `#12` with no repository. Null
 * for any other text. Nothing is read to know it.
 */
export function pullAddress(q) {
  const text = q.trim();
  const [, owner, name, number] = PULL_URL.exec(text) ?? PULL_SHORT.exec(text) ?? [];
  if (owner && name !== "." && name !== "..") return { repo: `${owner}/${name}`, number };
  const only = NUMBER_ONLY.exec(text);
  return only ? { repo: null, number: only[1] } : null;
}

/**
 * The Do rows that review the pull request `q` names: one for its repository, or one for each of
 * `repos`, the repositories the factory names, for `#12`. A repository the factory does not name
 * gets a row that says so, which opens the page that says so too. `repos` is null until it is read.
 */
export function reviewItems(q, repos) {
  const named = pullAddress(q);
  if (!named) return [];
  const row = (repo, meta) => ({ group: "Do", title: `Review ${repo}#${named.number}`, meta, href: `/review/${repo}/${named.number}`, icon: "workflow", id: `review ${repo}` });
  if (!named.repo) return (repos ?? []).map((repo) => row(repo, "A repository your factory names."));
  const own = repos?.find((repo) => repo.toLowerCase() === named.repo.toLowerCase());
  if (repos && !own) {
    return [{ group: "Do", title: `Priory does not know ${named.repo}`, meta: "No factory names it, so Priory reads nothing of it.", href: `/review/${named.repo}/${named.number}`, icon: "triangle-alert", id: `review ${named.repo}` }];
  }
  return [row(own ?? named.repo, "Opens its diff here.")];
}

/**
 * The commands, last: Add a task with the text typed, unless a draft already waits there, Switch
 * theme, which flips light and dark on this device, and the shortcuts sheet.
 */
const commands = (q, drafted) => [
  { group: "Do", title: q && !drafted ? `Add a task: "${q}"` : "Add a task", meta: q && drafted ? "Your draft waits there" : undefined, act: "add", icon: "plus", shortcut: "N" },
  { group: "Do", title: "Switch theme", meta: "Light or dark, on this device", act: "mode", icon: "moon" },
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
export function findLocal(items, q, { drafted = false, repos = null } = {}) {
  const words = wordsOf(q);
  const text = words.join(" ");
  const held = (item) => words.every((word) => `${item.title} ${item.meta ?? ""} ${(item.also ?? []).join(" ")}`.toLowerCase().includes(word));
  const found = words.length ? items.filter(held) : items.filter((item) => (item.group === "Pages" && !item.former) || item.group === "Settings");
  const acts = commands(q.trim(), drafted).filter((item) => !words.length || item.act === "add" || words.every((word) => item.title.toLowerCase().includes(word)));
  return [...found, ...reviewItems(q, repos), ...acts].map(({ also, ...item }) => {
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
  const group = Object.hasOwn(SERVER_GROUP, result.kind) ? SERVER_GROUP[result.kind] : "Places";
  if (result.kind !== "task") return { group, server: true, title: result.title, href: result.href, icon: Object.hasOwn(SERVER_ICON, result.kind) ? SERVER_ICON[result.kind] : "more", spans: marked(result.title, words) };
  const text = words.join(" ");
  const keyed = Boolean(text) && [result.key, result.key?.split(":").at(-1)].some((key) => key?.toLowerCase().startsWith(text));
  return { group, server: true, title: result.title, href: result.href, party: result.turn?.party, key: result.key, keyed, meta: result.turn?.why ?? result.state, spans: marked(result.title, words), passage: shownPassage(result) };
}

/** The filters over the tasks found: [name, label, the turn's party or null for every task]. */
export const FILTERS = [["all", "Everything", null], ["yours", "Yours", "you"], ["running", "Running", "agent"], ["ended", "Ended", "nobody"]];

/** How many tasks each filter keeps. */
export const filterCounts = (items) => Object.fromEntries(FILTERS.map(([name, , party]) => [name, items.filter((item) => item.group === "Tasks" && (!party || item.party === party)).length]));

const ORDER = ["Tasks", "Abbots", "Runbooks", "Workflows", "Asks with no task", "Pages", "Settings", "Memories", "Journals", "Reports", "Do"];

// Tasks: the person's own first, then the other open ones, then the ended ones, each in the server's order.
const TURN_RANK = { you: 0, nobody: 2 };
const rank = (item) => (item.keyed ? -1 : Object.hasOwn(TURN_RANK, item.party ?? "") ? TURN_RANK[item.party] : 1);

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
// The longest text the server searches, in characters.
const MAX_CHARS = 200;

export const START = { q: "", seq: 0, results: [], answered: "", status: "idle", error: null };

/** The state as the person types `q`: a new sequence number, unless the server cannot be asked. */
export function typed(state, q, online) {
  // Cut by characters, as the server counts them, so no emoji is cut in two.
  const text = [...q].slice(0, MAX_CHARS).join("").trim();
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

/** The key a row keeps while the rows around it change: its group, where it leads and its own id. */
export const itemKey = (item) => `${item.group} ${item.href ?? item.act} ${item.id ?? ""}`;

/**
 * What the person did in the search: the text, the filter, the selected row's key, whether they
 * moved it themselves, and whether an Enter waits for the newest text's reply.
 */
export const VIEW = { text: "", filter: "all", selected: null, moved: false, held: false, note: null };

/** The index of the selected row in `list`, or the first row once it is gone. */
export function selectedAt(view, list) {
  const at = view.selected === null ? -1 : list.findIndex((item) => itemKey(item) === view.selected);
  return at < 0 ? 0 : at;
}

/** The view after `action`: type, open, close, filter, point (a pointer over a row), move (an arrow key) or hold. */
export function viewed(view, action) {
  switch (action.type) {
    case "type": return { ...VIEW, text: action.text };
    case "open": return { ...view, filter: "all", selected: null, moved: false, held: false, note: null };
    case "close": return { ...view, held: false };
    case "filter": return { ...view, filter: action.filter, selected: null, moved: false, held: false };
    case "point": return view.selected === action.key ? view : { ...view, selected: action.key };
    case "hold": return { ...view, held: true, note: null };
    case "drop": return { ...view, held: false, note: action.note };
    case "move": {
      const { list, step } = action;
      if (!list.length) return view;
      return { ...view, selected: itemKey(list[(selectedAt(view, list) + step + list.length) % list.length]), moved: true, note: null };
    }
    default: return view;
  }
}

// Whether the newest text's reply is still out.
const pending = (state) => state.status === "asking" || state.status === "slow";

// A row the server found for an older text than the one typed, kept through a 503 or a slow reply.
const stale = (item, state) => Boolean(item?.server) && state.answered !== state.q;

/**
 * What Enter does: { pick } a row, { hold } until the newest text's reply lands, or null. It picks
 * at once a row the person moved to, or a first row whose name starts with the text while it is the
 * row selected, as such a row ranks before any task. It never picks a task of an older text that the person did not move to.
 * Once the search settled, the row on screen that is selected opens, Add included.
 */
export function entered(view, state, list) {
  const at = selectedAt(view, list);
  const item = list[at];
  if (view.moved) return item ? { pick: item } : null;
  if (at === 0 && list[0]?.named) return { pick: list[0] };
  if (pending(state)) return { hold: true };
  return item && !stale(item, state) ? { pick: item } : null;
}

/**
 * What a held Enter does once the reply landed or failed: { pick } the row then selected, or
 * { drop, note } when it is a command or a task of an older text, or null while the reply is out.
 * A held Enter never opens Add: the person did not see it selected. The status line says what
 * happened, or else the note does.
 */
export function released(view, state, list) {
  if (!view.held || pending(state)) return null;
  const item = list[selectedAt(view, list)];
  if (item && !item.act && !stale(item, state)) return { pick: item };
  return { drop: true, note: statusLine(state) ? null : "Nothing found to open. Press Enter again to add it as a task." };
}

/** Whether `event` is an Enter that picks, not one that ends an input method's composition. */
export const isEnter = (event) => event.key === "Enter" && !event.isComposing && event.keyCode !== 229;
