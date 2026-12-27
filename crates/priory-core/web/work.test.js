import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { byMachine, byTurn, dropMove, paneId, queueHeld, quietFor, roomBands, span, stepMove, withParam, workAt, workRows } from "./work.js";

const NOW = Date.parse("2026-12-25T12:00:00Z");
const ago = (minutes) => new Date(NOW - minutes * 60000).toISOString();
const task = (id, more = {}) => ({ id, key: `ENG-${id}`, state: "queued", updated_at: ago(id), ...more });
const row = (value, quiet = 0) => ({ task: value, run: null, quiet });

test("each active task lands once, under the party whose turn it is", () => {
  const tasks = [
    task(1, { state: "running", turn: { party: "agent" } }),
    task(2, { position: 2, band: "now", turn: { party: "room" } }),
    task(3, { state: "asleep", turn: { party: "world" } }),
    task(4, { state: "running", turn: { party: "you" } }),
    task(5, { state: "done" }),
    task(6, { state: "queued" }),
  ];
  const groups = byTurn(workRows(tasks, [], NOW), ["now"]);
  const ids = Object.fromEntries(Object.entries(groups).map(([name, rows]) => [name, rows.map((one) => one.task.id)]));
  assert.deepEqual(ids, { agents: [1], room: [2, 6], world: [3], you: [4] }, "a server without turn groups by state; an ended task is in none");
});

test("a task with a place in the queue stays there, in its order, whatever its turn, and once", () => {
  const paused = { party: "you", why: "the factory is paused" };
  const tasks = [
    task(1, { position: 2, band: "now", turn: paused }),
    task(2, { position: 1, band: "now", turn: paused }),
    task(3, { state: "ready", position: 1, band: "later", turn: { party: "you", why: "an ask is open" } }),
    task(4, { state: "held", turn: { party: "world", why: "held" } }),
  ];
  const groups = byTurn(workRows(tasks, [], NOW), ["now", "later"]);
  assert.deepEqual(groups.room.map((one) => one.task.id), [2, 1, 3], "a pause, a spend cap or an open ask keeps each place");
  assert.deepEqual([groups.you.length, groups.world.map((one) => one.task.id)], [0, [4]]);
  assert.equal(queueHeld(groups.room), null, "two reasons: each row says its own");
  assert.deepEqual(queueHeld(groups.room.slice(0, 2)), paused, "one reason holds the whole queue");
  assert.equal(queueHeld([row(task(5, { position: 1, band: "now", turn: { party: "room", why: "queue position 1" } }))]), null);
  const asked = task(6, { position: 3, band: "now", turn: { party: "you", why: "ask 4: which region?", on: { kind: "ask", id: 4, task: null } } });
  assert.deepEqual(queueHeld([...groups.room.slice(0, 2), row(asked)]), paused, "a row that waits on its own ask leaves the head to the others");
  const css = readFileSync(new URL("./app.css", import.meta.url), "utf8");
  const rule = css.indexOf(".work .whold ~ * .drag:not(.ask) .turn { display: none; }");
  assert.ok(rule > css.indexOf(".work .trow > .turn {"), "under the group's head, each queued row leaves its reason out, past the rule that draws it");
});

test("a run is quiet too long past twice its step's usual time, and never under ten minutes", () => {
  const run = (minutes, usual) => ({ started: ago(minutes), usual_ms: usual * 60000 });
  assert.equal(quietFor(run(9, 2), NOW), 0, "under the 10 minute floor");
  assert.equal(quietFor(run(12, 2), NOW), 12 * 60000);
  assert.equal(quietFor(run(30, 20), NOW), 0, "under twice the usual 20 minutes");
  assert.equal(quietFor({ ...run(60, 2), signaled: ago(3) }, NOW), 0, "a signal restarts the silence");
  assert.equal(quietFor({ started: ago(60) }, NOW), 0, "a step with no usual time is never quiet");
  assert.deepEqual([span(6 * 60000), span(125 * 60000), span(1000)], ["6 min", "2 h", "1 min"]);
});

test("a live run joins its task by id here, and by runner and key on another machine", () => {
  const tasks = [task(1, { state: "running" }), { key: "ENG-9", runner: "desktop", state: "running" }];
  const runs = [{ task: 1, started: ago(30), usual_ms: 60000 }, { runner: "desktop", key: "ENG-9", started: ago(1) }];
  const rows = workRows(tasks, runs, NOW);
  assert.deepEqual(rows.map((one) => [one.task.key, one.run?.started, one.quiet]), [["ENG-1", ago(30), 30 * 60000], ["ENG-9", ago(1), 0]]);
  assert.equal(byTurn(rows).agents[0].task.key, "ENG-1", "the quietest run first");
});

test("the room keeps the queue's order: by band in the factory's order, then by place, then the rest", () => {
  const rows = [task(1, { position: 3, band: "now" }), task(2, { state: "ready" }), task(3, { position: 1, band: "later" }), task(4, { position: 2, band: "now" })].map((one) => row(one));
  const room = byTurn(rows, ["now", "later"]).room;
  assert.deepEqual(room.map((one) => one.task.id), [4, 1, 3, 2]);
  assert.deepEqual(roomBands(room).map((band) => [band.band, band.rows.map((one) => one.task.id)]), [["now", [4, 1]], ["later", [3]], [null, [2]]]);
});

test("a drop sends the place among the band's other rows, and the band when it changed", () => {
  const rows = [10, 11, 12].map((id) => row(task(id)));
  assert.equal(dropMove(rows, 11, "now", 1, "now", 7), null, "dropped where it was");
  assert.deepEqual(dropMove(rows, 12, "now", 0, "now", 7), { revision: 7, before: 10 });
  assert.deepEqual(dropMove(rows, 10, "now", 2, "now", 7), { revision: 7, after: 12 });
  assert.deepEqual(dropMove([row(task(20))], 11, "later", 0, "now", 7), { revision: 7, before: 20, band: "later" });
  assert.deepEqual(dropMove([], 11, "later", 0, "now", 7), { revision: 7, band: "later" }, "an empty band takes it alone");
});

test("Alt and an arrow move a row past its neighbour, and stop at the band's end", () => {
  assert.deepEqual(stepMove(10, 12, -1, 3), { revision: 3, before: 10 });
  assert.deepEqual(stepMove(10, 12, 1, 3), { revision: 3, after: 12 });
  assert.equal(stepMove(undefined, 12, -1, 3), null);
  assert.equal(stepMove(10, undefined, 1, 3), null);
});

test("machines list this one first, then by name, and read silent past ten minutes, never lost", () => {
  const rows = [
    row({ key: "ENG-7", runner: "laptop", last_seen: ago(2) }),
    row(task(1)),
    row({ key: "ENG-8", runner: "desktop", last_seen: ago(42) }),
    row({ key: "ENG-9" }),
  ];
  const machines = byMachine(rows, [], NOW);
  assert.deepEqual(machines.map((one) => [one.name, one.here, one.silent, one.never]), [["", true, 0, false], ["desktop", false, 42 * 60000, false], ["laptop", false, 0, false], [null, false, 0, false]]);
  const unheard = byMachine([], ["attic"], NOW);
  assert.deepEqual(unheard.map((one) => [one.name, one.never]), [["attic", true]], "a lapsed lease with no row still shows, never seen alive");
});

test("the address holds the view, the group, the pane's task and the search, and a change keeps the rest", () => {
  assert.deepEqual(workAt("/work"), { view: "floor", group: null, task: null, q: "", machine: null });
  assert.deepEqual(workAt("/work?view=turn&task=7&q=perf&machine=laptop"), { view: "turn", group: null, task: "7", q: "perf", machine: "laptop" });
  assert.equal(workAt("/work?group=room").view, "turn", "a notification's group opens By turn there");
  assert.deepEqual(["machine", "lane", "nope"].map((view) => workAt(`/work?view=${view}`).view), ["floor", "turn", "floor"], "older addresses still land");
  assert.deepEqual(workAt("/work?group=runbooks"), { view: "floor", group: null, task: null, q: "", machine: null }, "a group By turn no longer has opens the floor");
  assert.equal(withParam("/work?state=queued&lane=search", "task", "7"), "/work?state=queued&lane=search&task=7");
  assert.equal(withParam("/work?q=perf&task=7", "task", null), "/work?q=perf");
  assert.equal(withParam("/work?q=perf", "q", null), "/work");
  assert.deepEqual([paneId(task(7)), paneId({ runner: "desktop", key: "linear:ENG 9" })], ["7", "desktop:linear%3AENG%209"]);
  assert.equal(paneId({ key: "cli:new" }), undefined, "a request no runner accepts yet opens its page, not the pane");
});
