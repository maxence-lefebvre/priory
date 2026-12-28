// The view model of the web view's Costs panel: `/api/costs` and `/api/attention` in, stat tiles,
// bars and table rows out. No drawing, no IO. Numbers and dates format by hand.

const grouped = (/** @type {string} */ digits) => digits.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
/** A run's input, output and cache tokens added up: "640", "1.5k", "312k", "3.3M". @param {any} tokens */
export function tokenText(tokens) {
  if (!tokens) return "";
  const total = (tokens.input ?? 0) + (tokens.output ?? 0) + (tokens.cache_read ?? 0) + (tokens.cache_write ?? 0);
  const short = (/** @type {number} */ value, /** @type {string} */ unit) => `${value < 10 ? Math.round(value * 10) / 10 : Math.round(value)}${unit}`;
  if (total >= 1e6) return short(total / 1e6, "M");
  return total >= 1000 ? short(total / 1000, "k") : String(total);
}
export const money = (/** @type {number | null} */ value) => {
  if (value == null) return "-";
  // toPrecision drops the binary noise that makes 1.005 * 100 read 100.4999..., so half a cent rounds up.
  const cents = Math.round(Number((Math.abs(value) * 100).toPrecision(15)));
  return `${value < 0 ? "-" : ""}$${grouped(String(Math.floor(cents / 100)))}.${String(cents % 100).padStart(2, "0")}`;
};

/** The change from `before` to `now`, or null when either is missing or `before` is 0. @param {number | null} now @param {number | null} before */
function delta(now, before) {
  if (now == null || !before) return null;
  const percent = Math.round(((now - before) / before) * 100);
  return { text: `${percent > 0 ? "+" : ""}${percent}% vs last week`, direction: percent > 0 ? "up" : percent < 0 ? "down" : "flat" };
}

const perMerge = (/** @type {any} */ window) => (window.cost_usd == null || !window.merges ? null : window.cost_usd / window.merges);

/** This window against the one before it: cost, merges and cost per merge. @param {any} costs */
export function costTiles(costs) {
  const { current, previous } = costs;
  return [
    { label: "Cost this week", value: money(current.cost_usd), delta: delta(current.cost_usd, previous.cost_usd) },
    { label: "Merges", value: String(current.merges), delta: delta(current.merges, previous.merges) },
    { label: "Cost per merge", value: money(perMerge(current)), delta: delta(perMerge(current), perMerge(previous)) },
  ];
}

const plural = (/** @type {number} */ count, /** @type {string} */ word) => (count ? `${count} ${word}${count === 1 ? "" : "s"}` : `no ${word}`);
// A `day` is a local date with no zone, so it is read and written as UTC to stay the same date.
const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const weekday = (/** @type {string} */ day) => WEEKDAYS[new Date(`${day}T00:00:00Z`).getUTCDay()];
const plusDays = (/** @type {string} */ day, /** @type {number} */ count) => new Date(Date.parse(`${day}T00:00:00Z`) + count * 86400000).toISOString().slice(0, 10);
const pad = (/** @type {number} */ value) => String(value).padStart(2, "0");
/** The local date of an instant on this device. @param {string} iso */
const localDay = (iso) => {
  const at = new Date(iso);
  return `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())}`;
};
const names = (/** @type {string[]} */ list) => (list.length > 1 ? `${list.slice(0, -1).join(", ")} and ${list.at(-1)}` : list[0] ?? "");

/** How `now` reads against `before`: "$2.17 more than", "the same as". @param {number} now @param {number} before */
const versus = (now, before) => {
  const gap = Math.round((now - before) * 100) / 100;
  if (!gap) return "the same as";
  return `${money(Math.abs(gap))} ${gap > 0 ? "more" : "less"} than`;
};

/** Whether the window before this one holds nothing at all: a factory in its first week. @param {any} costs */
const firstWeek = (costs) => !costs.days.some((/** @type {any} */ day) => day.day < costs.current.since_day) && !costs.previous.cost_usd && !costs.previous.merges;

/** Each runner whose costs of this week have not reached this machine, and the first day it lacks. @param {any} costs */
function gaps(costs) {
  return (costs.current.missing ?? []).map((/** @type {string} */ runner) => {
    const first = costs.days.find((/** @type {any} */ day) => day.day >= costs.current.since_day && day.missing?.includes(runner));
    return { runner, since: first ? weekday(first.day) : null };
  });
}

/** The axis: a round top over `max` and the step between its lines, three to six of them. @param {number} max */
export function scaleOf(max) {
  if (!(max > 0)) return { top: 1, step: 1 };
  const power = 10 ** Math.floor(Math.log10(max / 6));
  const step = /** @type {number} */ ([1, 2, 5, 10].map((times) => Number((times * power).toPrecision(12))).find((each) => max / each <= 6 + 1e-9));
  return { top: Number((Math.ceil(Number((max / step).toPrecision(12))) * step).toPrecision(12)), step };
}

const landedWords = (/** @type {any} */ row) => {
  const titles = (row?.landed ?? []).map((/** @type {any} */ merge) => merge.title ?? merge.pull_request);
  if (row?.landed_more) titles.push(`and ${row.landed_more} more`);
  return titles.length ? titles.join(", ") : (row?.merges ? plural(row.merges, "merge") : "Nothing landed");
};

/** One side of a column: a day's cost, whose costs it lacks, and whether that leaves it with no record. @param {any} row @param {boolean} future */
const sideOf = (row, future) => {
  const missing = row?.missing ?? [];
  return { cost: future ? null : row ? row.cost_usd : 0, missing, unknown: !future && row?.cost_usd == null && missing.length > 0 };
};

/** A side's cost in words: "$7.31", "$7.31 without laptop", "no record", "no priced tokens". @param {any} side */
const costWords = (side) => {
  if (side.unknown) return "no record";
  if (side.cost == null) return "no priced tokens";
  return `${money(side.cost)}${side.missing.length ? ` without ${names(side.missing)}` : ""}`;
};

/**
 * The week's chart: a column per day from Monday, this week's cost beside the same weekday's a
 * week earlier, on one round dollar scale. A day after today has last week's side only. A day a
 * runner's costs have not reached is unknown, never zero. `picked` is the day the caption reads.
 * @param {any} costs @param {string | null} [picked]
 */
export function weekChart(costs, picked = null) {
  const start = costs.current.since_day;
  const byDay = new Map(costs.days.map((/** @type {any} */ row) => [row.day, row]));
  const today = localDay(costs.current.until) < start ? start : localDay(costs.current.until);
  const first = firstWeek(costs);
  const columns = Array.from({ length: 7 }, (_, at) => {
    const day = plusDays(start, at);
    const row = byDay.get(day) ?? null;
    const future = day > today;
    const now = sideOf(row, future);
    const before = first ? null : sideOf(byDay.get(plusDays(day, -7)) ?? null, false);
    const name = weekday(day);
    const date = String(Number(day.slice(8)));
    const said = future ? "not yet" : costWords(now);
    const earlier = before ? ` A week earlier: ${costWords(before)}.` : "";
    return {
      day, name, short: name.slice(0, 3), date, today: day === today, future,
      now, before, merges: row?.merges ?? 0, landed: future ? "" : landedWords(row),
      text: `${name} ${date}: ${said}.${earlier}${future ? "" : ` ${row?.merges ? plural(row.merges, "merge") : "No merge"}.`}`,
    };
  });
  const max = Math.max(0, ...columns.flatMap((column) => [column.now.cost ?? 0, column.before?.cost ?? 0]));
  const { top, step } = scaleOf(max);
  const lines = Array.from({ length: Math.round(top / step) + 1 }, (_, at) => {
    const value = Number((at * step).toPrecision(12));
    return { value, text: step >= 1 ? `$${value}` : money(value), at: value / top };
  });
  const shown = columns.find((column) => column.day === picked && !column.future) ?? columns.find((column) => column.today);
  return { columns: columns.map((column) => ({ ...column, nowAt: (column.now.cost ?? 0) / top, beforeAt: (column.before?.cost ?? 0) / top })), lines, first, picked: shown?.day, caption: captionOf(shown) };
}

/** The sentence under the chart for one day. @param {any} column */
function captionOf(column) {
  if (!column) return "";
  const { name, date, now, before, today } = column;
  if (now.unknown) return `${name} ${date}: no record. ${names(now.missing)}'s costs of the day have not reached this machine.`;
  const cost = now.cost == null ? "has no priced tokens" : `cost ${costWords(now)}${today ? " so far" : ""}`;
  const against = before && now.cost != null && before.cost != null && !before.unknown ? `, ${versus(now.cost, before.cost)} the ${name} before` : "";
  return `${name} ${date} ${cost}${against}. ${column.landed}.`;
}

/** The days of this week up to today, newest first, as the By day rows read them. @param {any} chart */
export const dayRows = (chart) => chart.columns.filter((column) => !column.future).reverse();

/** A side's cost in a cell: the money, "No record", or "-" with no priced token. @param {any} side */
export const cellOf = (side) => (side.unknown ? "No record" : money(side.cost));

/**
 * The head: the week's total and a sentence that compares it, then `gap`, which names the runners
 * whose costs it leaves out, or says every machine's are in. `gap` is null with one runner.
 * @param {any} costs @param {string | null} machine
 */
export function weekHead(costs, machine) {
  const { current, previous } = costs;
  const words = [`This week on ${machine ?? "every machine"}.`];
  if (firstWeek(costs)) words.push("There is no last week to compare yet.");
  else if (current.cost_usd != null && previous.cost_usd != null) words.push(`That is ${versus(current.cost_usd, previous.cost_usd)} last week, which cost ${money(previous.cost_usd)}.`);
  const missing = gaps(costs).map((gap) => `${gap.runner}'s costs${gap.since ? ` since ${gap.since}` : ""} have not reached this machine.`);
  const gap = missing.length ? missing.join(" ") : (costs.runners ?? []).length > 1 ? "Every machine's costs have reached this machine." : null;
  return { total: money(current.cost_usd), line: words.join(" "), gap, short: missing.length > 0 };
}

/** "21 to 27 December": the week's days, from its Monday. @param {any} costs */
export function weekSpan(costs) {
  const start = costs.current.since_day;
  const end = plusDays(start, 6);
  const month = (/** @type {string} */ day) => MONTHS[Number(day.slice(5, 7)) - 1];
  const from = `${Number(start.slice(8))}${month(start) === month(end) ? "" : ` ${month(start)}`}`;
  return `${from} to ${Number(end.slice(8))} ${month(end)}`;
}

/** Each workflow's share of this week's priced cost, costliest first. @param {any} costs */
export function shares(costs) {
  const priced = costs.split.filter((/** @type {any} */ row) => row.cost_usd > 0).sort((/** @type {any} */ a, /** @type {any} */ b) => b.cost_usd - a.cost_usd);
  const sum = priced.reduce((/** @type {number} */ all, /** @type {any} */ row) => all + row.cost_usd, 0);
  return priced.map((/** @type {any} */ row) => ({ name: row[costs.by] ?? "-", cost: money(row.cost_usd), share: row.cost_usd / sum, percent: `${Math.round((row.cost_usd / sum) * 100)}%` }));
}

/** The `shown` costliest tasks of `/api/costs?by=task`, and a line for every other. @param {any} costs @param {number} [shown] */
export function costliest(costs, shown = 5) {
  const rest = costs.split.slice(shown);
  const others = rest.length + (costs.split_rest?.tasks ?? 0);
  const sum = rest.reduce((/** @type {number} */ all, /** @type {any} */ row) => all + (row.cost_usd ?? 0), costs.split_rest?.cost_usd ?? 0);
  return {
    tasks: costs.split.slice(0, shown).map((/** @type {any} */ row) => ({ key: row.task, title: row.title, cost: money(row.cost_usd), machines: row.machines ?? [] })),
    rest: others ? `${others === 1 ? "1 other task" : `${others} other tasks`} cost ${money(sum)}.` : null,
  };
}

/**
 * The runners and what of each reached this machine: `away` with the first day it lacks while its
 * costs of this week are missing. A factory of one runner lists none.
 * @param {any} costs
 */
export function coverage(costs) {
  const runners = costs.runners ?? [];
  if (runners.length < 2) return [];
  const away = new Map(gaps(costs).map((gap) => [gap.runner, gap.since]));
  return runners.map((/** @type {any} */ runner) => ({ name: runner.runner, lastSeen: runner.last_seen, away: away.has(runner.runner), since: away.get(runner.runner) ?? null }));
}

export const SPLITS = ["workflow", "agent", "model", "machine", "repo", "lane"];
const records = (/** @type {number} */ n) => `${n} record${n === 1 ? "" : "s"}`;

/** The current window split by `costs.by`, and what in it has no cost. @param {any} costs */
export function splitTable(costs) {
  const { by, current } = costs;
  return {
    dimension: by[0].toUpperCase() + by.slice(1),
    rows: costs.split.map((/** @type {any} */ row) => ({
      name: row[by] ?? "-",
      cost: money(row.cost_usd),
      tokens: tokenText(row.tokens),
      note: [row.unpriced.length ? "price missing" : "", row.unknown ? `tokens unknown for ${records(row.unknown)}` : ""].filter(Boolean).join(", "),
    })),
    unpriced: current.unpriced.map((/** @type {any} */ entry) => ({ model: entry.model, tokens: tokenText(entry.tokens) })),
    unknown: current.unknown ? `${records(current.unknown)} ${current.unknown === 1 ? "has" : "have"} no tokens` : null,
  };
}

/** Each scorer's verdicts in the current window, by `costs.by`. An error means the scorer broke, so the rate leaves it out. @param {any} costs */
export function scoreTable(costs) {
  const { by } = costs;
  return {
    dimension: by[0].toUpperCase() + by.slice(1),
    rows: (costs.scores ?? []).map((/** @type {any} */ row) => {
      const graded = row.pass + row.fail;
      const rate = graded ? `${Math.round((row.pass / graded) * 100)}%` : "-";
      const counts = [[row.pass, "pass"], [row.fail, "fail"], [row.error, "error"], [row.not_applicable, "not applicable"]]
        .filter(([count]) => count).map(([count, word]) => `${count} ${word}`);
      return {
        name: row[by] ?? "-", scorer: row.scorer, rate, pass: row.pass, fail: row.fail, error: row.error, notApplicable: row.not_applicable,
        line: [graded ? `pass rate ${rate}` : "no pass rate", ...counts].join(", "),
      };
    }),
  };
}

const PARTS = [
  ["working", "Working", "working_minutes"],
  ["person", "Waiting on you", "person_wait_minutes"],
  ["world", "Waiting on the world", "world_wait_minutes"],
  ["queued", "Queued", "queued_minutes"],
];

/** Minutes as "12 min" or "1 h 5 min"; "-" with no value. @param {number | null} value */
function minutes(value) {
  if (value == null) return "-";
  const whole = Math.round(value);
  if (whole < 60) return `${whole} min`;
  if (whole >= 1440) {
    const hours = Math.floor((whole % 1440) / 60);
    return `${Math.floor(whole / 1440)} d${hours ? ` ${hours} h` : ""}`;
  }
  const rest = whole % 60;
  return `${Math.floor(whole / 60)} h${rest ? ` ${rest} min` : ""}`;
}

/** The person's attention: minutes per merge, ask waits, and each task's time split. @param {any} report */
export function attentionView(report) {
  const { waits } = report;
  const present = (/** @type {number | null} */ value) => (value == null ? "" : `${minutes(value)} while you were present`);
  return {
    headline: {
      label: "minutes of your attention per merge",
      value: report.person_minutes_per_merge == null ? "-" : String(Math.round(report.person_minutes_per_merge)),
      note: `${minutes(report.person_minutes)}${report.merges ? ` over ${plural(report.merges, "merge")}` : ", no merge yet"}, ${plural(report.acts, "act")}`,
    },
    waits: [
      { label: "Ask wait, median", value: minutes(waits.median_minutes), note: present(waits.median_present_minutes) },
      { label: "Ask wait, p90", value: minutes(waits.p90_minutes), note: present(waits.p90_present_minutes) },
      { label: "Asks acted on", value: String(waits.acted), note: waits.open ? `${waits.open} still open` : "" },
    ],
    tasks: report.tasks.map((/** @type {any} */ task) => {
      const parts = PARTS.map(([part, label, field]) => ({
        part, label, fraction: task.wall_minutes ? task[field] / task.wall_minutes : 0, value: minutes(task[field]),
      }));
      return {
        id: task.id, key: task.key, workflow: task.workflow, state: task.state, wall: minutes(task.wall_minutes), parts,
        text: `Task ${task.key}, ${minutes(task.wall_minutes)}: ${parts.map((each) => `${each.label.toLowerCase()} ${each.value}`).join(", ")}`,
      };
    }),
  };
}
