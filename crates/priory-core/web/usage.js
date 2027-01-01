// The plan usage meters' model (DESIGN.md, Plan usage): each window of `/api/usage` against the cap
// that applies now, its one word, and the sentences of its detail. It draws only what the read says:
// a window with no reading has no fill, and one with no `pace` has no tick.

const NAMES = { five_hour: ["5h", "5-hour window", "5-hour"], seven_day: ["7d", "7-day window", "7-day"] };
/** How close to the cap a reading turns Near, in points. */
const NEAR = 10;
const MINUTE = 60_000;

/** The short name of window `id`, such as "7-day", for a sentence. */
export const windowWord = (id) => NAMES[id]?.[2] ?? id;

/**
 * The state of `window`: `none` with no reading, `stale` with an old one, `at` at or past the cap
 * that applies now, `near` within 10 points of it or ahead of pace, else `under`.
 */
function stateOf(window, cap) {
  if (window.state === "none" || window.used == null) return "none";
  if (window.state === "stale") return "stale";
  if (cap != null && window.used >= cap) return "at";
  if ((cap != null && cap - window.used <= NEAR) || (window.pace != null && window.used > window.pace)) return "near";
  return "under";
}

const WORDS = { near: "Near cap", ahead: "Ahead of pace", at: "At cap", stale: "Stale", none: "No reading" };

/** The window's word, or null while it is under. */
function wordOf(state, window, cap) {
  if (state === "under") return null;
  if (state === "near") return cap != null && cap - window.used <= NEAR ? WORDS.near : WORDS.ahead;
  return WORDS[state];
}

// Which window's word the top bar says: a cap that holds runs first. A stale reading or no reading
// under a cap that applies holds new runs too, so it outranks Near cap.
const RANK = { at: 6, near: 3, stale: 2, none: 1, under: 0 };
const HELD = 5;
const rank = (window) => (window.cap != null && (window.state === "stale" || window.state === "none") ? HELD : RANK[window.state]);

const percent = (value) => `${Math.round(value * 10) / 10}%`;
const points = (value) => {
  const rounded = Math.round(Math.abs(value) * 10) / 10;
  return `${rounded} ${rounded === 1 ? "point" : "points"}`;
};

/** "2 min ago" from `at` at `now`, in whole minutes. */
const minutesAgo = (at, now) => {
  const minutes = Math.max(0, Math.round((now - Date.parse(at)) / MINUTE));
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.floor(minutes / 60);
  return minutes % 60 ? `${hours} h ${minutes % 60} min ago` : `${hours} h ago`;
};

/** When the window resets: "in 2 h 10 min" under a day, else "Mon 09:00". */
function resetWords(iso, now, long = false) {
  const left = Date.parse(iso) - now;
  if (left <= 0) return null;
  if (left < 24 * 60 * MINUTE) {
    const minutes = Math.max(1, Math.round(left / MINUTE));
    const hours = Math.floor(minutes / 60);
    return `in ${hours ? `${hours} h ` : ""}${minutes % 60} min`.replace(/ 0 min$/, "");
  }
  return new Date(iso).toLocaleString("en", { weekday: long ? "long" : "short", hour: "2-digit", minute: "2-digit", hour12: false }).replace(",", "");
}

/**
 * One window of the read: its names, reading, the cap that applies now (null when none does), its
 * pace, state, word and colour, `when` the cap holds, and whether a cap exists that does not hold now.
 */
function windowOf(window) {
  const [short, long] = NAMES[window.window] ?? [window.window, window.window];
  const cap = window.cap?.applies ? window.cap.ceiling : null;
  const state = stateOf(window, cap);
  return {
    id: window.window, short, long, used: window.used ?? null, at: window.at ?? null, resetsAt: window.resets_at ?? null,
    pace: window.pace ?? null, cap, when: window.cap?.when ?? null, idle: window.cap != null && !window.cap.applies,
    ceiling: window.cap?.ceiling ?? null, state, word: wordOf(state, window, cap),
    // A stale reading turns the warning colour only when a cap then holds new runs.
    tone: state === "stale" && cap == null ? "old" : state,
  };
}

/**
 * The meters of `read`, the body of `/api/usage`: null before the read, and null when it says
 * nothing, with no reading and no cap. `api` marks an account billed by use, with no window.
 */
export function metersOf(read) {
  const account = read?.accounts?.[0];
  if (!account) return null;
  if (account.api) return { name: "Claude", api: true, windows: [], word: "api", at: null };
  const windows = (account.windows ?? []).map(windowOf);
  if (!windows.length) return null;
  const worst = windows.reduce((one, other) => (rank(other) > rank(one) ? other : one));
  const at = windows.map((window) => window.at).filter(Boolean).sort().at(-1) ?? null;
  return { name: "Claude", api: false, windows, worst, word: worst.word, at };
}

/** The cap's words, with when it holds: "60% (mon-fri 08:00-18:00 Europe/Paris)". */
const capWords = (window) => `${window.ceiling}%${window.when ? ` (${window.when})` : ""}`;

/**
 * The detail's sentences for `window` at `now`: how old the reading is when stale, where it stands
 * against an even spend, against the cap, and when the window resets.
 */
export function sentencesOf(window, now = Date.now()) {
  if (window.state === "none") return [`Not reported yet: no run has read the ${windowWord(window.id)} window.${window.cap != null ? " New runs wait for a reading." : ""}`];
  const said = [];
  if (window.state === "stale") said.push(`As of ${minutesAgo(window.at, now)}.${window.cap != null ? " New runs wait for a fresh reading." : ""}`);
  if (window.pace != null) {
    const ahead = window.used - window.pace;
    said.push(Math.abs(ahead) < 0.05 ? "On an even spend." : `${points(ahead)} ${ahead > 0 ? "ahead of" : "behind"} an even spend.`);
  }
  if (window.cap != null) said.push(window.used >= window.cap ? `New runs wait: the reading is at the cap of ${capWords(window)}.` : `${points(window.cap - window.used)} left before new runs wait at the cap of ${capWords(window)}.`);
  else if (window.idle) said.push(`Its cap of ${capWords(window)} does not hold now.`);
  else said.push("No cap holds this window.");
  const reset = window.resetsAt ? resetWords(window.resetsAt, now) : null;
  if (reset) said.push(`Resets ${reset}.`);
  return said;
}

/** How old the account's newest reading is, for the detail's head: "as of 2 min ago". */
export const readingAge = (meters, now = Date.now()) => (meters?.at ? `as of ${minutesAgo(meters.at, now)}` : "no reading yet");

/** What the Desk's row says under its title: the window's word, and when new runs wait. */
export function rowLine(window) {
  if (window.cap == null) return window.word ?? "Under";
  if (window.state === "at") return "At cap, new runs wait";
  if (window.state === "stale" || window.state === "none") return `${window.word}, new runs wait for a fresh reading`;
  return `${window.word ?? "Under"}, new runs wait at ${window.cap}%`;
}

/** What the window's percent says: its reading, "none" or nothing. */
export const usedWords = (window) => (window.used == null ? "none" : percent(window.used));

/** A meter's accessible name, whole: "Claude, 7-day window, 51%, cap 60%, ahead of pace, resets Monday 09:00." */
export function meterLabel(name, window, now = Date.now()) {
  const parts = [name, window.long, window.used == null ? "no reading" : percent(window.used)];
  if (window.cap != null) parts.push(`cap ${window.cap}%`);
  if (window.word && window.state !== "none") parts.push(window.word.toLowerCase());
  const reset = window.resetsAt ? resetWords(window.resetsAt, now, true) : null;
  if (reset) parts.push(`resets ${reset}`);
  return `${parts.join(", ")}.`;
}
