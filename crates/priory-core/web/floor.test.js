import { test } from "node:test";
import assert from "node:assert/strict";
import { agentOf, agentsOf, cardKind, floorOf, sentenceOf, steady } from "./floor.js";
import { byTurn, workRows } from "./work.js";

const NOW = Date.parse("2026-12-27T12:00:00Z");
const ago = (minutes) => new Date(NOW - minutes * 60000).toISOString();
const task = (id, state, more = {}) => ({ id, key: `ENG-${id}`, state, step: "implement", stage: "build", since: ago(id), turn: { party: state === "running" ? "agent" : "room", why: "", since: ago(id) }, ...more });
const yours = (why, more) => ({ turn: { party: "you", why, since: ago(1) }, ...more });
const keys = (rows) => rows.map((row) => row.task.key);

test("a band holds this machine's running and waiting-on-you tasks by stage, stopped first, and folds the rest", () => {
  const tasks = [
    task(5, "running"),
    task(6, "running", { stage: "plan" }),
    task(7, "blocked", yours("tests failed")),
    task(8, "queued", { position: 1 }),
    task(14, "queued", { position: 2, turn: { party: "you", why: "paused", since: ago(14) } }),
    task(9, "asleep", { turn: { party: "world", why: "waits on CI" } }),
    task(10, "held", yours("held: until the release")),
    task(11, "running", { stage: null }),
  ];
  const [band] = floorOf(workRows(tasks, [], NOW), [task(12, "done", { since: ago(30) }), task(13, "done", { since: ago(2000) })], [], "workstation", NOW);
  assert.deepEqual(keys(band.columns.build), ["ENG-7", "ENG-10", "ENG-5"], "stopped, held, then the agents' work");
  assert.deepEqual(keys(band.columns.plan), ["ENG-6"]);
  assert.deepEqual(keys(band.columns.none), ["ENG-11"], "a task with no stage is never guessed into one");
  assert.deepEqual(keys(band.waiting), ["ENG-8", "ENG-14", "ENG-9"], "a queued task folds in its place, even when a pause makes it the person's turn");
  assert.deepEqual(band.answered.map((one) => one.key), ["ENG-12"], "only the last day's");
  assert.deepEqual([band.running, band.stopped], [3, [7]]);
});

test("a card is blue exactly when By turn puts its task under Waits on you, so a hold that waits for a date folds", () => {
  const tasks = [
    task(1, "held", yours("held: one deploy a day")),
    task(2, "held", { turn: { party: "world", why: "held: one deploy a day, until 2026-12-29T09:00:00Z", since: ago(2) } }),
    task(3, "blocked", yours("tests failed")),
    task(4, "asleep", yours("Open the pull request?", { turn: { party: "you", why: "Open the pull request?", on: { kind: "ask" }, since: ago(4) } })),
    task(5, "asleep", { turn: { party: "agent", why: "autopilot answers it", since: ago(5) } }),
    task(6, "running"),
  ];
  const rows = workRows(tasks, [], NOW);
  const [band] = floorOf(rows, [], [], "workstation", NOW);
  const blue = Object.values(band.columns).flat().filter((row) => cardKind(row.task) !== "agent");
  assert.deepEqual(keys(blue).sort(), keys(byTurn(rows).you).sort());
  assert.deepEqual(keys(band.waiting), ["ENG-2"], "the date hold is the world's turn, as Priory says");
});

test("another machine gets its own band, named away once silent, and an empty factory still draws this one", () => {
  const remote = { key: "ENG-40", runner: "desktop", state: "waiting", last_seen: ago(42), turn: { party: "you", why: "desktop was last seen 42 min ago" } };
  const bands = floorOf(workRows([task(1, "running", { runner: "workstation" }), remote], [], NOW), [], ["attic"], "workstation", NOW);
  assert.deepEqual(bands.map((band) => [band.name, band.silent > 0, band.never]), [["workstation", false, false], ["attic", true, true], ["desktop", true, false]]);
  assert.deepEqual(keys(bands[2].columns.none), ["ENG-40"], "an older runner sends no stage");
  assert.deepEqual(floorOf([], [], [], "workstation", NOW).map((band) => [band.name, band.here]), [["workstation", true]]);
});

test("a card's sentence: the agent's words from a message or progress, Priory's from a tool or a wait", () => {
  const running = (doing) => task(1, "running", { doing });
  assert.deepEqual(sentenceOf(running({ text: "I'd retry twice.", source: "message", time: ago(1) }), null, NOW), { text: "I'd retry twice.", voice: "agent", at: null });
  assert.deepEqual(sentenceOf(running({ text: "Shipped the parser", source: "progress", time: ago(3) }), null, NOW), { text: "Shipped the parser", voice: "agent", at: ago(3) }, "its age once 2 minutes old");
  assert.equal(sentenceOf(running({ text: "Running `cargo test`", source: "tool", time: ago(1) }), null, NOW).voice, "priory");
  assert.deepEqual(sentenceOf(running({ text: "I'd retry twice.", source: "message", time: ago(12) }), null, NOW), { text: "No word for 12 min", voice: "priory", at: null });
  assert.deepEqual(sentenceOf(task(1, "running"), { started: ago(3) }, NOW), { text: "On `implement` for 3 min", voice: "priory", at: null }, "nothing made up");
  const autopilot = { turn: { party: "agent", why: "autopilot answers it: Open the pull request?", on: { kind: "ask" }, since: ago(40) } };
  assert.deepEqual(sentenceOf(task(4, "asleep", autopilot), null, NOW), { text: "autopilot answers it: Open the pull request?", voice: "priory", at: null }, "a task that runs nothing says its turn");
  const said = { doing: { text: "I'd ship it.", source: "message", time: ago(1) } };
  assert.deepEqual(sentenceOf(task(2, "blocked", yours("I could not reach the cluster.", said)), null, NOW), { text: "I could not reach the cluster.", voice: "agent", at: null }, "a stop shows its summary, the agent's, and no older word");
  assert.deepEqual(sentenceOf(task(3, "held", yours("held: until the release", said)), null, NOW), { text: "held: until the release", voice: "priory", at: null }, "a hold is Priory's line");
});

test("the agent comes from the step that runs, and a human step has none", () => {
  const agents = agentsOf({ workflows: [{ name: "build", steps: [{ id: "implement", agent: "builder" }, { id: "approve" }] }] });
  assert.equal(agentOf(agents, { workflow: "build", step: "implement" }), "builder");
  assert.equal(agentOf(agents, { workflow: "build", step: "approve" }), null);
});

test("a refresh keeps each drawn card at its place, a gone card's slot above a kept one, and new ones after", () => {
  const rows = (...ids) => ids.map((id) => ({ task: { id } }));
  const before = new Map([["here build", ["3", "1", "2", "6"]]]);
  const kept = steady(before, "here", { build: rows(2, 4, 1), plan: rows(5) });
  assert.deepEqual(kept.build.map((row) => row.gone ?? row.task.id), ["3", 1, 2, 4], "3 left its slot, 6 left the end");
  assert.deepEqual(kept.plan.map((row) => row.task.id), [5]);
});
