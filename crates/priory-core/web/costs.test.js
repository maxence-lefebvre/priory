import { test } from "node:test";
import assert from "node:assert/strict";
import { attentionView, cellOf, costTiles, costliest, coverage, dayRows, money, scaleOf, scoreTable, shares, splitTable, weekChart, weekHead, weekSpan } from "./costs.js";

test("money rounds half a cent up as written in decimal, groups thousands, and shows no cost as -", () => {
  // What Intl.NumberFormat("en", { style: "currency", currency: "USD" }) prints.
  assert.deepEqual([1.005, 2.675, 1234567.891, 0, -3, null].map(money), ["$1.01", "$2.68", "$1,234,567.89", "$0.00", "-$3.00", "-"]);
});

process.env.TZ = "UTC";

const tokens = (input = 0, output = 0) => ({ input, output, cache_read: 0, cache_write: 0 });
const total = (cost_usd, merges = 0, extra = {}) => ({ cost_usd, tokens: tokens(), unpriced: [], unknown: 0, merges, ...extra });
// `/api/costs` as trace.md's Costs example prints it, by workflow.
const costs = (current, previous, rest = {}) => ({
  by: "workflow",
  current: { since: "2026-11-15T23:00:00.000Z", since_day: "2026-11-16", until: "2026-11-17T11:00:00.000Z", ...current },
  previous: { since: "2026-11-08T23:00:00.000Z", since_day: "2026-11-09", until: "2026-11-15T23:00:00.000Z", ...previous },
  days: [],
  split: [],
  ...rest,
});

test("this week's cost and merges compare with last week's as a signed percent", () => {
  const tiles = costTiles(costs(total(2, 3), total(5, 2)));
  assert.deepEqual(tiles.map(({ label, value, delta }) => [label, value, delta]), [
    ["Cost this week", "$2.00", { text: "-60% vs last week", direction: "down" }],
    ["Merges", "3", { text: "+50% vs last week", direction: "up" }],
    ["Cost per merge", "$0.67", { text: "-73% vs last week", direction: "down" }],
  ]);
});

test("a week with no priced token shows no cost and no delta, never $0", () => {
  const unpriced = [{ model: "m2", tokens: tokens(1000, 500) }];
  const [cost, merges, perMerge] = costTiles(costs(total(null, 0, { unpriced }), total(5, 0)));
  assert.deepEqual([cost.value, cost.delta, merges.delta, perMerge.value], ["-", null, null, "-"]);
});

// A week from Monday 21 December, read on Sunday 27 at 14:00, with last week's days beside it.
const day = (date, cost_usd, rest = {}) => ({ day: date, ...total(cost_usd, rest.merges ?? 0), missing: [], landed: [], landed_more: 0, ...rest });
const week = (days, rest = {}) => costs(total(65.15, 7), total(58.9, 5), {
  current: { since: "2026-12-21T00:00:00.000Z", since_day: "2026-12-21", until: "2026-12-27T14:00:00.000Z", ...total(65.15, 7), missing: [], ...rest.current },
  previous: { since: "2026-12-14T00:00:00.000Z", since_day: "2026-12-14", until: "2026-12-21T00:00:00.000Z", ...total(58.9, 5), missing: [] },
  days,
  runners: rest.runners ?? [],
});
const BUSY = [
  day("2026-12-20", 7.1), day("2026-12-16", 11.3),
  day("2026-12-23", 14.75, { merges: 1, landed: [{ pull_request: "acme/shop#212", title: "Add gift receipt links" }] }),
  day("2026-12-27", 9.27, { merges: 4, landed: [{ pull_request: "acme/shop#220", title: "Ship the glaze filter" }, { pull_request: "acme/shop#221", title: null }], landed_more: 2 }),
];

test("the week draws a column per day from Monday on a round scale, beside the same weekday a week earlier", () => {
  const chart = weekChart(week(BUSY));
  assert.deepEqual(chart.columns.map((column) => [column.short, column.date, column.nowAt, column.beforeAt]), [
    ["Mon", "21", 0, 0], ["Tue", "22", 0, 0], ["Wed", "23", 14.75 / 15, 11.3 / 15], ["Thu", "24", 0, 0], ["Fri", "25", 0, 0], ["Sat", "26", 0, 0], ["Sun", "27", 9.27 / 15, 7.1 / 15],
  ]);
  assert.deepEqual(chart.lines.map((line) => line.text), ["$0", "$5", "$10", "$15"]);
  assert.equal(chart.columns[6].text, "Sunday 27: $9.27. A week earlier: $7.10. 4 merges.");
  assert.equal(chart.caption, "Sunday 27 cost $9.27 so far, $2.17 more than the Sunday before. Ship the glaze filter, acme/shop#221, and 2 more.");
  assert.equal(weekChart(week(BUSY), "2026-12-22").caption, "Tuesday 22 cost $0.00, the same as the Tuesday before. Nothing landed.");
  assert.deepEqual(dayRows(chart).map((row) => [row.short, cellOf(row.now), cellOf(row.before)]).slice(0, 2), [["Sun", "$9.27", "$7.10"], ["Sat", "$0.00", "$0.00"]]);
  assert.deepEqual(weekHead(week(BUSY), null), { total: "$65.15", line: "This week on every machine. That is $6.25 more than last week, which cost $58.90.", gap: null, short: false });
  assert.equal(weekSpan(week(BUSY)), "21 to 27 December");
});

test("a day an offline runner's costs have not reached is no record on its machine, names it on every machine, and fills in", () => {
  const away = (cost) => day("2026-12-25", cost, { missing: ["laptop"] });
  const runners = [{ runner: "desktop", last_seen: "2026-12-27T13:59:00Z", last_cost: "2026-12-27T13:00:00Z" }, { runner: "laptop", last_seen: "2026-12-24T18:00:00Z", last_cost: "2026-12-24T17:00:00Z" }];
  const every = week([away(2.83)], { current: { missing: ["laptop"] }, runners });
  const friday = weekChart(every).columns[4];
  assert.equal(friday.text, "Friday 25: $2.83 without laptop. A week earlier: $0.00. No merge.");
  assert.equal(weekHead(every, null).gap, "laptop's costs since Friday have not reached this machine.");
  assert.equal(weekHead(week([], { runners }), null).gap, "Every machine's costs have reached this machine.");
  assert.deepEqual(coverage(every).map((runner) => [runner.name, runner.away, runner.since]), [["desktop", false, null], ["laptop", true, "Friday"]]);
  const own = weekChart(week([away(null)], { current: { missing: ["laptop"] } }), "2026-12-25");
  assert.equal(cellOf(own.columns[4].now), "No record");
  assert.equal(own.columns[4].nowAt, 0);
  assert.equal(own.caption, "Friday 25: no record. laptop's costs of the day have not reached this machine.");
  const back = weekChart(week([day("2026-12-25", 4.1)]), "2026-12-25");
  assert.equal(cellOf(back.columns[4].now), "$4.10");
});

test("a first week has no last week to draw or compare, and the days after today draw nothing yet", () => {
  const first = costs(total(3), total(null), {
    current: { since: "2026-12-21T00:00:00.000Z", since_day: "2026-12-21", until: "2026-12-21T09:00:00.000Z", ...total(3), missing: [] },
    days: [day("2026-12-21", 3)],
  });
  const chart = weekChart(first);
  assert.equal(chart.first, true);
  assert.ok(chart.columns.every((column) => column.before === null));
  assert.deepEqual(chart.columns.map((column) => column.future), [false, true, true, true, true, true, true]);
  assert.equal(chart.columns[1].text, "Tuesday 22: not yet.");
  assert.equal(chart.caption, "Monday 21 cost $3.00 so far. Nothing landed.");
  assert.equal(dayRows(chart).length, 1);
  assert.equal(weekHead(first, null).line, "This week on every machine. There is no last week to compare yet.");
});

test("the scale rounds the busiest day up to three to six even steps", () => {
  assert.deepEqual([14.75, 42, 1, 0.3, 0].map(scaleOf), [{ top: 15, step: 5 }, { top: 50, step: 10 }, { top: 1, step: 0.2 }, { top: 0.3, step: 0.05 }, { top: 1, step: 1 }]);
});

test("each workflow takes its share of the priced cost, and the costliest tasks end with the others", () => {
  const split = [{ workflow: "review", ...total(14.98) }, { workflow: "build", ...total(42.35) }, { workflow: "groom", ...total(null) }];
  assert.deepEqual(shares(costs(total(57.33), total(0), { split })).map(({ name, cost, percent }) => [name, cost, percent]), [["build", "$42.35", "74%"], ["review", "$14.98", "26%"]]);
  const tasks = costs(total(10), total(0), { by: "task", split: [{ task: "linear:ENG-320", title: "Export invoices as PDF", machines: ["desktop"], ...total(5.86) }], split_rest: { tasks: 18, ...total(4.14) } });
  assert.deepEqual(costliest(tasks), { tasks: [{ key: "linear:ENG-320", title: "Export invoices as PDF", cost: "$5.86", machines: ["desktop"] }], rest: "18 other tasks cost $4.14." });
});

test("the split names its dimension and gives each value its cost, tokens and what has no cost", () => {
  // The by-model split of tests/costs.rs.
  const both = (input, output, cache_read) => ({ input, output, cache_read, cache_write: 0 });
  const split = [
    { model: "m1", cost_usd: 1.1, tokens: both(1_000_000, 0, 1_000_000), unpriced: [], unknown: 1 },
    { model: "m2", cost_usd: null, tokens: both(1_000, 500, 0), unpriced: [{ model: "m2", tokens: both(1_000, 500, 0) }], unknown: 0 },
  ];
  const current = total(1.1, 0, { unpriced: split[1].unpriced, unknown: 1 });
  const table = splitTable(costs(current, total(0), { by: "model", split }));
  assert.equal(table.dimension, "Model");
  assert.deepEqual(table.rows, [
    { name: "m1", cost: "$1.10", tokens: "2M", note: "tokens unknown for 1 record" },
    { name: "m2", cost: "-", tokens: "1.5k", note: "price missing" },
  ]);
  assert.deepEqual(table.unpriced, [{ model: "m2", tokens: "1.5k" }]);
  assert.equal(table.unknown, "1 record has no tokens");
});

// `/api/attention` as trace.md's Attention example prints it.
const attention = (rest = {}) => ({
  since: "2026-11-16T00:00:00.000Z", until: "2026-11-17T11:00:00.000Z", by: "workflow",
  acts: 4, person_minutes: 16, merges: 2, person_minutes_per_merge: 8,
  waits: { acted: 4, open: 0, median_minutes: 45.5, p90_minutes: 61, median_present_minutes: 45.5, p90_present_minutes: 61 },
  split: [], tasks: [],
  ...rest,
});

test("the headline is the person's minutes per merged pull request, with what it divides", () => {
  assert.deepEqual(attentionView(attention()).headline, { label: "minutes of your attention per merge", value: "8", note: "16 min over 2 merges, 4 acts" });
  const none = attentionView(attention({ merges: 0, person_minutes_per_merge: null })).headline;
  assert.deepEqual(none, { label: "minutes of your attention per merge", value: "-", note: "16 min, no merge yet, 4 acts" });
});

test("ask waits show median and p90, with and without the person's away time", () => {
  const waits = { acted: 4, open: 1, median_minutes: 22.5, p90_minutes: 300, median_present_minutes: 15, p90_present_minutes: 25 };
  assert.deepEqual(attentionView(attention({ waits })).waits, [
    { label: "Ask wait, median", value: "23 min", note: "15 min while you were present" },
    { label: "Ask wait, p90", value: "5 h", note: "25 min while you were present" },
    { label: "Asks acted on", value: "4", note: "1 still open" },
  ]);
});

test("each task's wall time splits into working, waiting on you, on the world and queued", () => {
  const task = { id: 1, key: "issue-1", workflow: "implement", lane: "lane-a", state: "done", since: "2026-11-16T08:00:00Z", until: "2026-11-16T12:00:00Z",
    wall_minutes: 240, working_minutes: 110, person_wait_minutes: 30, world_wait_minutes: 90, queued_minutes: 10 };
  const empty = { ...task, id: 2, key: "issue-2", state: "running", until: null, wall_minutes: 0, working_minutes: 0, person_wait_minutes: 0, world_wait_minutes: 0, queued_minutes: 0 };
  const [row, idle] = attentionView(attention({ tasks: [task, empty] })).tasks;
  assert.deepEqual(row, {
    id: 1, key: "issue-1", workflow: "implement", state: "done", wall: "4 h",
    parts: [
      { part: "working", label: "Working", fraction: 110 / 240, value: "1 h 50 min" },
      { part: "person", label: "Waiting on you", fraction: 30 / 240, value: "30 min" },
      { part: "world", label: "Waiting on the world", fraction: 90 / 240, value: "1 h 30 min" },
      { part: "queued", label: "Queued", fraction: 10 / 240, value: "10 min" },
    ],
    text: "Task issue-1, 4 h: working 1 h 50 min, waiting on you 30 min, waiting on the world 1 h 30 min, queued 10 min",
  });
  assert.deepEqual(idle.parts.map((part) => part.fraction), [0, 0, 0, 0]);
});

test("the week starts on the local date the daemon names, however far its zone is from the browser's", () => {
  // Kiritimati is UTC+14: Monday 00:00 local is Sunday 10:00 UTC, and this browser runs in UTC.
  const window = { since: "2026-11-15T10:00:00.000Z", since_day: "2026-11-16", until: "2026-11-17T11:00:00.000Z", missing: [] };
  const chart = weekChart(costs({ ...total(2), ...window }, total(1), { days: [{ day: "2026-11-09", ...total(1) }, { day: "2026-11-16", ...total(2) }] }));
  assert.deepEqual(chart.columns.slice(0, 2).map((column) => [column.day, column.now.cost, column.before.cost, column.today]), [["2026-11-16", 2, 1, false], ["2026-11-17", 0, 0, true]]);
});

test("a task's time over a day reads in days and hours", () => {
  const task = { id: 1, key: "issue-1", workflow: "implement", lane: "lane-a", state: "running", since: "2026-11-16T08:00:00Z", until: null,
    wall_minutes: 6884.7, working_minutes: 0, person_wait_minutes: 5204.7, world_wait_minutes: 0, queued_minutes: 1680 };
  const [row] = attentionView(attention({ tasks: [task] })).tasks;
  assert.deepEqual([row.wall, row.parts[1].value, row.parts[3].value], ["4 d 18 h", "3 d 14 h", "1 d 4 h"]);
});

test("a scorer's pass rate is pass over pass and fail, with errors and not applicable counted apart", () => {
  const scores = [
    { workflow: "implement", scorer: "gate", pass: 11, fail: 3, error: 1, not_applicable: 1 },
    { workflow: "plan-batch", scorer: "gate", pass: 0, fail: 0, error: 2, not_applicable: 4 },
  ];
  assert.deepEqual(scoreTable(costs(total(0), total(0), { scores })), {
    dimension: "Workflow",
    rows: [
      { name: "implement", scorer: "gate", rate: "79%", pass: 11, fail: 3, error: 1, notApplicable: 1, line: "pass rate 79%, 11 pass, 3 fail, 1 error, 1 not applicable" },
      { name: "plan-batch", scorer: "gate", rate: "-", pass: 0, fail: 0, error: 2, notApplicable: 4, line: "no pass rate, 2 error, 4 not applicable" },
    ],
  });
});
