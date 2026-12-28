import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";

Object.assign(globalThis, { localStorage: { getItem: () => null, setItem() {}, removeItem() {} } });
const { client, hold } = await import("../queries.js");
const { attention: attentionRead } = await import("../reads/attention.js");
const { costs: costsRead } = await import("../reads/costs.js");
const { Place } = await import("./place.js");
const { CostsTab } = await import("./Costs.jsx");

const tokens = { input: 0, output: 0, cache_read: 0, cache_write: 0 };
const total = (cost_usd, merges = 0) => ({ cost_usd, tokens, unpriced: [], unknown: 0, merges });
const day = (date, cost_usd, missing = []) => ({ day: date, ...total(cost_usd), missing, landed: [], landed_more: 0 });
const RUNNERS = [{ runner: "desktop", last_seen: new Date().toISOString(), last_cost: null }, { runner: "laptop", last_seen: "2026-12-24T18:00:00Z", last_cost: "2026-12-24T17:00:00Z" }];
// A week from Monday 21 December, read on Sunday 27, whose laptop has sent nothing since Thursday.
const week = (missing = ["laptop"], friday = 2.5) => ({
  by: "workflow",
  current: { since: "2026-12-21T00:00:00.000Z", since_day: "2026-12-21", until: "2026-12-27T14:00:00.000Z", ...total(12.5, 2), missing, unpriced: [{ model: "local-7b", tokens: { ...tokens, input: 1200 } }] },
  previous: { since: "2026-12-14T00:00:00.000Z", since_day: "2026-12-14", until: "2026-12-21T00:00:00.000Z", ...total(10, 1), missing: [] },
  days: [day("2026-12-16", 10), day("2026-12-21", 10), day("2026-12-25", friday, missing)],
  split: [{ workflow: "implement", ...total(12.5, 2), unpriced: [{ model: "local-7b" }] }],
  scores: [],
  runners: RUNNERS,
});
const TASKS = { ...week(), by: "task", split: [{ task: "linear:ENG-3", title: "Export invoices", machines: ["desktop"], ...total(4) }], split_rest: { tasks: 2, ...total(1) } };
const ATTENTION = {
  since: "2026-12-21T00:00:00.000Z", until: "2026-12-27T14:00:00.000Z", by: "workflow",
  acts: 4, person_minutes: 16, merges: 2, person_minutes_per_merge: 8,
  waits: { acted: 4, open: 0, median_minutes: 45.5, p90_minutes: 61, median_present_minutes: 45.5, p90_present_minutes: 61 },
  split: [],
  tasks: [{ id: 3, key: "ENG-3", workflow: "implement", lane: "web", state: "done", since: "2026-12-26T08:00:00Z", until: "2026-12-26T12:00:00Z", wall_minutes: 240, working_minutes: 110, person_wait_minutes: 30, world_wait_minutes: 90, queued_minutes: 10 }],
};

function draw(t, { wide = true, compact = false, machine = null, costs = week(), every = costs, attention = ATTENTION, at = Date.now() } = {}) {
  const cache = client({ api: () => new Promise(() => {}) });
  t.after(() => cache.clear());
  if (costs) hold(cache, costsRead("workflow", machine), costs, { updatedAt: at });
  if (every && machine) hold(cache, costsRead("workflow"), every, { updatedAt: at });
  hold(cache, costsRead("task", machine), TASKS, { updatedAt: at });
  if (attention) hold(cache, attentionRead(), attention, { updatedAt: at });
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ size: compact ? "compact" : "wide", href: "/history?lens=costs" }}><CostsTab machine={machine} wide={wide} compact={compact} /></Place.Provider></QueryClientProvider>);
}

test("a wide tab puts the week, its days and the kept tables beside coverage, shares and the costliest tasks", (t) => {
  const html = draw(t);
  assert.match(html, /^<div data-costs=""><div class="cgrid"><div class="cmain"><div class="chead"><b class="ctotal num">\$12\.50<\/b><p>This week on every machine\. That is \$2\.50 more than last week, which cost \$10\.00\.<\/p><p class="cgap short">.*laptop&#x27;s costs since Friday have not reached this machine\.<\/p><\/div><figure class="wchart fresh">/);
  assert.match(html, /<span class="sr">Friday 25: \$2\.50 without laptop\. A week earlier: \$0\.00\. No merge\.<\/span>/);
  assert.match(html, /<tr><th scope="row" class="mono">Fri 25<\/th><td class="now">\$2\.50<small>without laptop<\/small><\/td><td>\$0\.00<\/td><td class="landed">Nothing landed<\/td><\/tr>/);
  assert.match(html, /<h2 class="sh" id="costs-split">This week by workflow<label class="by"><span>Split by<\/span><select aria-disabled="false"><option value="workflow" selected="">workflow<\/option>/);
  assert.match(html, /<p><b>Not in the cost\.<\/b> Tokens with no price: <span class="mono">local-7b<\/span> [^<]+ tokens\. Add each model to <code>prices\.toml<\/code> to price them\. <\/p>/);
  assert.match(html, /<ol class="tsplit"><li><p><a class="mono" href="\/tasks\/3" title="task 3">ENG-3<\/a>/);
  assert.match(html, /<aside class="caside" aria-label="Machines and shares"><section class="coverage" aria-labelledby="coverage-head"><h2 id="coverage-head">Machine coverage<\/h2><div class="seg ctabs" role="radiogroup" aria-label="Machine"><button type="button" role="radio" aria-checked="true" tabindex="0">Every machine<\/button>/);
  assert.match(html, /<p class="offline">.*<b>laptop is offline<\/b>, last seen on [^<]+<\/span><\/p>/);
  assert.match(html, /<span class="meter" role="meter" aria-label="implement" aria-valuemin="0" aria-valuemax="100" aria-valuenow="100" aria-valuetext="100% of this week&#x27;s priced cost"><i style="width:100%"><\/i><\/span>/);
  assert.match(html, /<ol class="dear"><li><a href="\/work\?q=ENG-3"><span class="mono">ENG-3<\/span><span class="t">Export invoices<\/span><b class="num">\$4\.00<\/b><\/a><\/li><\/ol><p class="cap">2 other tasks cost \$1\.00\.<\/p>/);
  assert.ok(!html.includes("asof"), "a fresh read names no time");
});

test("on the offline machine its days since Friday are no record, never $0, and fill in once its costs arrive", (t) => {
  const own = draw(t, { machine: "laptop", costs: week(["laptop"], null), every: week() });
  assert.match(own, /<p>This week on laptop\./);
  assert.match(own, /<tr><th scope="row" class="mono">Fri 25<\/th><td class="nr">No record<\/td>/);
  assert.match(own, /<i class="this none"><\/i><small class="nr" aria-hidden="true"><span class="exact">No record<\/span>/);
  assert.match(own, /aria-checked="true" tabindex="0">laptop<\/button>/);
  const back = draw(t, { machine: "laptop", costs: week([], 1.2), every: week([]) });
  assert.match(back, /<td class="now">\$1\.20<\/td>/);
  assert.match(back, /<p class="cgap">Every machine&#x27;s costs have reached this machine\.<\/p>/);
  assert.ok(!back.includes("offline"));
});

test("a phone puts the machines first, without their heading's row or a second offline line", (t) => {
  const html = draw(t, { wide: false, compact: true });
  assert.match(html, /^<div data-costs="" class="cstack"><section class="coverage" aria-labelledby="coverage-head"><h2 id="coverage-head" class="sr">Machine coverage<\/h2><div class="seg ctabs"[^>]*>.*<\/div><\/section><div class="chead">/);
  assert.ok(!html.includes('class="offline"'));
});

test("a read older than a minute says when it was read", (t) => {
  assert.match(draw(t, { at: Date.now() - 120000 }), /^<div data-costs=""><p class="note asof"><span>Costs as read <time dateTime="[^"]+" title="[^"]+">[^<]+<\/time>\.<\/span><\/p><div class="cgrid">/);
});

test("a week with no cost keeps its scores and their Split by", (t) => {
  const scores = [{ workflow: "implement", scorer: "tests", pass: 3, fail: 1, error: 0, not_applicable: 0 }];
  const html = draw(t, { costs: { ...week(), days: [], split: [], scores } });
  assert.match(html, /<p class="empty">No cost in the last two weeks\./);
  assert.match(html, /<h3 class="sh" id="costs-scores">Scores by workflow<\/h3>/);
  assert.ok(!html.includes("costs-shares"));
});

test("nothing read yet draws the tab empty", (t) => {
  assert.equal(draw(t, { costs: null, attention: null }), '<div data-costs=""></div>');
});
