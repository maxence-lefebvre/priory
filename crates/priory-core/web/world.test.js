import { test } from "node:test";
import assert from "node:assert/strict";
import { dayLabel, named, waitOf, worldSections } from "./world.js";

const NOW = Date.parse("2026-12-25T12:00:00Z");
const hours = (count) => new Date(NOW + count * 3600000).toISOString();
const held = (id, conditions, more = {}) => ({ task: { id, key: `ENG-${id}`, state: "held", conditions, turn: { party: "world", why: "held", on: { kind: "hold", id: conditions[0]?.id ?? null } }, ...more } });
const asleep = (id, waits) => ({ task: { id, key: `ENG-${id}`, state: "asleep", waits, turn: { party: "world", why: "asleep", on: { kind: "wait", id: waits[0]?.id ?? null } } } });
const condition = (id, kind, more = {}) => ({ id, kind, until: null, task: null, resource: null, met: null, met_as: null, ...more });
const ids = (sections) => Object.fromEntries(sections.map((section) => [section.kind, section.groups.flatMap((group) => group.rows.map((row) => row.task.id))]));

test("each kind of hold and wait lands in its section, in the sections' order", () => {
  const rows = [
    asleep(9, [{ id: 90, kind: "slack_reply", resource: "slack:C1/1", until: null, task: null }]),
    held(1, [condition(10, "time", { until: hours(3) })]),
    held(2, [condition(20, "merge", { resource: "github:acme/shop#212" })]),
    held(3, [condition(30, "deploy", { resource: "github:acme/shop@deploy:production" })]),
    asleep(4, [{ id: 40, kind: "checks", resource: "github:acme/shop#219", until: null, task: null }]),
    held(5, [condition(50, "task", { task: 231 })]),
    asleep(6, [{ id: 60, kind: "review", resource: "github:acme/api#88", until: null, task: null }]),
    held(7, [condition(70, "issue", { resource: "linear:ENG-7" })]),
    held(8, [condition(80, "parked", { resource: "github:acme/shop#212" })]),
    { task: { id: null, key: "ENG-11", runner: "laptop", state: "asleep", turn: { party: "world", why: "asleep on laptop", on: { kind: "claim", id: null } } } },
  ];
  const sections = worldSections(rows, NOW);
  assert.deepEqual(sections.map((section) => section.kind), ["date", "pull", "deploy", "ci", "task", "rest"]);
  assert.deepEqual(ids(sections), { date: [1], pull: [2, 8, 6], deploy: [3], ci: [4], task: [5, 7], rest: [9, null] });
  assert.deepEqual(sections.map((section) => section.count), [1, 3, 1, 1, 2, 2]);
});

test("dates run soonest first, and the shut fold's hint spans the first to the last", () => {
  const rows = [held(1, [condition(1, "time", { until: hours(48) })]), held(2, [condition(2, "time", { until: hours(1) })]), asleep(3, [{ id: 3, kind: "time", until: hours(5), resource: null, task: null }])];
  const [dates] = worldSections(rows, NOW);
  assert.deepEqual(dates.groups[0].rows.map((row) => row.task.id), [2, 3, 1]);
  assert.equal(dates.hint, `${dayLabel(hours(1), NOW)} to ${dayLabel(hours(48), NOW)}`);
  assert.match(dayLabel(hours(1), NOW), /^Today \d\d:\d\d$/);
  assert.match(dayLabel(hours(24), NOW), /^Tomorrow /);
  assert.match(dayLabel(hours(24 * 60), NOW), /^\w{3} \d+ \w{3} 2027 \d\d:\d\d$/, "another year names it");
});

test("tasks that wait on one pull request sit together under its name, the one that blocks most first", () => {
  const rows = [
    held(1, [condition(1, "merge", { resource: "github:acme/api#88" })]),
    held(2, [condition(2, "merge", { resource: "github:acme/shop#212" })]),
    asleep(3, [{ id: 3, kind: "pull_request", resource: "github:acme/shop#212", until: null, task: null }]),
    held(4, [condition(4, "merge", { resource: "github:acme/shop#212" })]),
  ];
  const [pulls] = worldSections(rows, NOW);
  assert.deepEqual(pulls.groups.map((group) => [group.name, group.rows.map((row) => row.task.id)]), [["acme/shop#212", [2, 3, 4]], ["acme/api#88", [1]]]);
  assert.equal(pulls.hint, "acme/shop#212 and acme/api#88");
});

test("a task with several unmet conditions shows once, under the one its turn is on", () => {
  const both = held(1, [condition(1, "time", { until: hours(2) }), condition(2, "merge", { resource: "github:acme/shop#7" })]);
  both.task.turn.on.id = 2;
  const sections = worldSections([both], NOW);
  assert.deepEqual(ids(sections), { pull: [1] });
  // With no turn to follow, the first unmet condition decides; a met one never does.
  const met = held(2, [condition(3, "merge", { resource: "github:acme/shop#7", met: hours(-1) }), condition(4, "time", { until: hours(2) })], { turn: { party: "world", on: { kind: "claim", id: null } } });
  assert.equal(waitOf(met.task).kind, "date");
});

test("the kind comes from the condition, never from the sentence", () => {
  const row = held(1, [condition(1, "merge", { resource: "github:acme/shop#7" })]);
  row.task.reason = "held: until 2027-01-01T00:00:00Z";
  row.task.turn.why = "held: until 2027-01-01T00:00:00Z";
  assert.deepEqual(ids(worldSections([row], NOW)), { pull: [1] });
  assert.equal(named("github:acme/shop#7"), "acme/shop#7");
});

test("a deploy section names its environments, and an empty world draws no section", () => {
  const rows = [held(1, [condition(1, "deploy", { resource: "github:acme/shop@deploy:production" })]), held(2, [condition(2, "deploy", { resource: "github:acme/shop@deploy:staging" })])];
  assert.equal(worldSections(rows, NOW)[0].hint, "production and staging");
  assert.deepEqual(worldSections([], NOW), []);
});
