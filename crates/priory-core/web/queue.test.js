import { test } from "node:test";
import assert from "node:assert/strict";
import { QUEUE_SECTIONS, closedSections, idleText, keepClosed, laneCap, moveOptions, noneWaitText, queueBands, waitReason } from "./queue.js";

// `/api/queue` as the server sends it: waiting tasks in start order, then the held ones.
const queue = {
  bands: ["blocker", "now", "today", "later"],
  waiting: [
    { id: 4, key: "ENG-231", state: "ready", band: "now", position: 1, band_position: 1, reason: null },
    { id: 8, key: "ENG-240", state: "ready", band: "later", position: 2, band_position: 1, reason: null },
    { id: 13, key: "ENG-247", state: "queued", band: "later", position: 3, band_position: 2, reason: null },
    { id: 14, key: "ENG-250", state: "queued", band: "later", position: 4, band_position: 3, reason: "waits for 2 GB of memory" },
    { id: 7, key: "ENG-239", state: "held", band: "later", position: null, band_position: null, reason: "waits for ENG-201 to merge" },
  ],
};

test("the sections are Running, Waiting, Up next, Held and Last day", () => {
  assert.deepEqual(QUEUE_SECTIONS, ["running", "waiting", "up_next", "held", "ended"]);
});

test("a browser keeps which sections it closed, Last day until opened, and storage that throws keeps the defaults", () => {
  const kept = new Map();
  const storage = { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value) };
  assert.deepEqual([...closedSections(storage)], ["ended"]);
  keepClosed(storage, new Set(["running", "held"]));
  assert.deepEqual([...closedSections(storage)], ["running", "held"]);
  kept.set("priory.queue.closed", '["held", "gone"]');
  assert.deepEqual([...closedSections(storage)], ["held"]);
  const blocked = { getItem() { throw new Error("blocked"); }, setItem() { throw new Error("blocked"); } };
  keepClosed(blocked, new Set());
  assert.deepEqual([...closedSections(blocked)], ["ended"]);
  assert.deepEqual([...closedSections(undefined)], ["ended"]);
});

test("the waiting tasks group by band in the factory's order, each in admission order, without held tasks or empty bands", () => {
  assert.deepEqual(queueBands(queue).map(({ band, tasks }) => [band, tasks.map((task) => task.id)]), [["now", [4]], ["later", [8, 13, 14]]]);
});

test("each waiting task says why it waits: its reason, room, a band ahead or the task ahead", () => {
  const why = (id) => waitReason(queue.waiting.find((task) => task.id === id), queueBands(queue));
  assert.equal(why(4), "Ready: starts when a runner has room.");
  assert.equal(why(8), "Ready: starts when a runner has room.");
  assert.equal(why(13), "Waits behind ENG-240 in band later.");
  assert.equal(why(14), "waits for 2 GB of memory");
  const alone = { bands: queue.bands, waiting: [{ id: 2, key: "ENG-9", state: "queued", band: "today", band_position: 1 }, { id: 3, key: "ENG-10", state: "queued", band: "later", band_position: 1 }] };
  assert.equal(waitReason(alone.waiting[1], queueBands(alone)), "Waits behind band today.");
  assert.equal(waitReason(alone.waiting[0], queueBands(alone)), "Waits for its turn: first in band today.");
});

test("the move menu offers top, up and down within the band, then every other band of the factory, each at the revision the page drew", () => {
  const bands = queueBands(queue);
  const later = (id) => bands[1].tasks.find((task) => task.id === id);
  assert.deepEqual(moveOptions(later(13), bands, queue.bands, 40), [
    { label: "To the top", body: { revision: 40, top: true } },
    { label: "Up one", body: { revision: 40, before: 8 } },
    { label: "Down one", body: { revision: 40, after: 14 } },
    { label: "To band blocker", body: { revision: 40, band: "blocker" } },
    { label: "To band now", body: { revision: 40, band: "now" } },
    { label: "To band today", body: { revision: 40, band: "today" } },
  ]);
  assert.deepEqual(moveOptions(later(8), bands, queue.bands, 40).map((option) => option.label), ["Down one", "To band blocker", "To band now", "To band today"]);
  assert.deepEqual(moveOptions(bands[0].tasks[0], bands, ["now", "later"], 7), [{ label: "To band later", body: { revision: 7, band: "later" } }]);
});

test("a capped lane reads its live runs against the cap in force, then the cap and its window", () => {
  const lane = { lane: "OSS/priory", running: 2, cap: 2, max_running: 2, window: "mon-fri 08:00-18:00", max_running_outside: null };
  assert.deepEqual(laneCap(lane), { lane: "OSS/priory", now: "2 of 2 running", cap: "max_running 2 mon-fri 08:00-18:00, no cap outside", full: true });
  assert.deepEqual(laneCap({ ...lane, running: 3, cap: null }), { lane: "OSS/priory", now: "3 running, no cap now", cap: "max_running 2 mon-fri 08:00-18:00, no cap outside", full: false });
  assert.deepEqual(laneCap({ ...lane, running: 1, cap: 6, max_running_outside: 6 }), { lane: "OSS/priory", now: "1 of 6 running", cap: "max_running 2 mon-fri 08:00-18:00, 6 outside", full: false });
  assert.equal(laneCap({ ...lane, window: null }).cap, "max_running 2");
});

test("the factory reads idle only when every runner is heard from and no task runs, is blocked, waits or is held", () => {
  const none = { bands: ["now"], waiting: [], asleep: [], running: [] };
  const idle = "The factory is idle: no task runs or waits. Add a task, or wait for the next schedule below.";
  assert.equal(idleText(none), idle);
  assert.equal(idleText({ ...none, view_only: true, unheard: [] }), idle);
  assert.equal(idleText({ ...none, unheard: ["laptop", "server", "desk"] }), "No task runs on this runner now. This machine has not heard from laptop, server and desk lately, so they may still run tasks.");
  assert.equal(idleText({ ...none, view_only: true, waiting: [{ state: "queued", band: "now" }] }), "No task runs on any runner now. The first waiting task starts when a runner has room.");
  assert.equal(idleText({ ...none, busy: { running: 1, blocked: 0 } }), "No agent runs on this runner now, but the factory is not idle: 1 running at a step with no agent, 0 blocked.");
  assert.equal(idleText({ ...none, view_only: true, busy: { running: 2, blocked: 1 }, asleep: [{}] }), "No agent runs on any runner now, but the factory is not idle: 2 running at a step with no agent, 1 blocked.");
  assert.equal(idleText({ ...none, busy: { running: 0, blocked: 0 } }), idle);
  assert.equal(idleText({ ...none, asleep: [{}] }), "No task runs on this runner now. 1 task waits for a person or a condition: 1 asleep.");
  assert.equal(noneWaitText({ ...none, waiting: [{ state: "held" }, { state: "held" }] }), "No task waits for room. 2 tasks wait for a person or a condition: 2 held.");
  assert.equal(noneWaitText(none), "Nothing waits. A new task starts as soon as a runner has room.");
});
