import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { deskModel, dueText, tomorrowAt } from "../mods/priory-desk/view.js";

process.env.TZ = "UTC";

// Captured from `priory desk --all --json`, `asks --all --json`, `tasks --json` and `queue DIR --json`
// on a scratch state file seeded by SQL, with PRIORY_NOW=2026-11-20T12:00:00Z.
const fixture = (/** @type {string} */ name) => JSON.parse(readFileSync(new URL(`./fixtures/${name}.json`, import.meta.url), "utf8"));
const data = { desk: fixture("desk"), asks: fixture("desk-asks"), tasks: fixture("desk-tasks"), queue: fixture("desk-queue") };
const now = Date.parse("2026-11-20T12:00:00Z");

test("counts the open asks that are not snoozed, the oldest wait, the stopped and the snoozed", () => {
  assert.deepEqual(deskModel(data, { now }).count, {
    number: 3,
    label: "asks need you",
    line: "Oldest waits 42 min. 1 stopped. 2 snoozed.",
  });
});

test("the count line ends with a calm count of the events that reached no task in 24 h", () => {
  const desk = { ...data.desk, counts: { ...data.desk.counts, unrouted: 3 } };
  assert.equal(deskModel({ ...data, desk }, { now }).count.line, "Oldest waits 42 min. 1 stopped. 2 snoozed. 3 events reached no task in 24 h.");
  const one = { ...data.desk, counts: { ...data.desk.counts, unrouted: 1 } };
  assert.match(deskModel({ ...data, desk: one }, { now }).count.line, / 1 event reached no task in 24 h\.$/);
});

test("the count line ends with a calm count of the events no agent read", () => {
  const desk = { ...data.desk, counts: { ...data.desk.counts, unrouted: 3, unheard: 2 } };
  assert.equal(deskModel({ ...data, desk }, { now }).count.line, "Oldest waits 42 min. 1 stopped. 2 snoozed. 3 events reached no task in 24 h. 2 events no agent read.");
  const one = { ...data.desk, counts: { ...data.desk.counts, unheard: 1 } };
  assert.match(deskModel({ ...data, desk: one }, { now }).count.line, / snoozed\. 1 event no agent read\.$/);
});

test("the count line ends with a calm count of the requests a script dropped", () => {
  const desk = { ...data.desk, counts: { ...data.desk.counts, unrouted: 3, unheard: 2, dropped: 2 } };
  assert.equal(deskModel({ ...data, desk }, { now }).count.line, "Oldest waits 42 min. 1 stopped. 2 snoozed. 3 events reached no task in 24 h. 2 events no agent read. 2 requests a script dropped in 24 h.");
  const one = { ...data.desk, counts: { ...data.desk.counts, dropped: 1 } };
  assert.match(deskModel({ ...data, desk: one }, { now }).count.line, / snoozed\. 1 request a script dropped in 24 h\.$/);
});

test("the next thing is the desk's next, so an alarm comes before every ask", () => {
  assert.deepEqual(deskModel(data, { now }).next, {
    ask: null,
    snooze: { kind: "blocked", id: 4 },
    revision: null,
    todo: null,
    task: 4,
    key: "cli:PRI-55",
    step: "triage",
    age: "31 min",
    why: "work stopped and waits on a person",
    whySpans: [{ text: "First because work stopped and waits on a person" }],
    question: "Permission prompt denied: write to ~/.ssh/config, outside the worktree.",
    questionSpans: [{ text: "Permission prompt denied: write to ~/.ssh/config, outside the worktree." }],
    recommendation: "Resume",
    tradeoff: null,
    progress: null,
  });
});

test("an ask as the next thing carries its recommendation and its task's progress", () => {
  const desk = { ...data.desk, next: data.desk.ranked[1] };
  assert.deepEqual(deskModel({ ...data, desk }, { now }).next, {
    ask: 1,
    snooze: { kind: "ask", id: 1 },
    revision: 1,
    todo: null,
    task: 1,
    key: "cli:PRI-61",
    step: "approve",
    age: "42 min",
    why: "its answer lets an irreversible step run",
    whySpans: [{ text: "First because its answer lets an irreversible step run" }],
    question: "Merge #212 into main? Checks are green at a1f3c9e.",
    questionSpans: [{ text: "Merge #212 into main? Checks are green at a1f3c9e." }],
    recommendation: "merge",
    tradeoff: "The diff stays inside priory-core and the docs.",
    progress: { latestChange: "Checks are green at a1f3c9e", nextAction: "Squash-merge #212 once a person says Merge" },
  });
});

test("an empty desk has no next thing and says what appears here", () => {
  const model = deskModel({ desk: fixture("desk-empty"), asks: { asks: [] }, tasks: { tasks: [] }, queue: { up_next: [] } }, { now });
  assert.equal(model.next, null);
  assert.deepEqual(model.count, { number: 0, label: "asks need you", line: "" });
  assert.equal(model.empty, "No open asks. Agents ask here when they need you.");
});

test("a desk with only a note or only a to-do lists it in Needs me and says nothing is empty", () => {
  const note = data.desk.items.find((/** @type {any} */ item) => item.kind === "report");
  const todo = { since: "2026-11-20T11:30:00Z", kind: "todo", id: 2, task: null, key: null, step: null, lane: null, what: "Renew the TLS cert", generation: null, snoozed_until: null, snoozed_at: null, back_early: null };
  for (const [item, title] of [[note, "Notes"], [todo, "To-dos"]]) {
    const desk = { ...fixture("desk-empty"), items: [item] };
    const model = deskModel({ desk, asks: { asks: [] }, tasks: { tasks: [] }, queue: { up_next: [] } }, { now });
    assert.equal(model.empty, null, title);
    assert.deepEqual(model.sections("needs").map((section) => section.title), [title]);
  }
});

test("Needs me lists the asks oldest first, then the notes, then the stopped tasks, then what needs no action", () => {
  const model = deskModel(data, { now });
  assert.deepEqual(model.views.map(({ id, label, count }) => [id, label, count]), [
    ["needs", "Needs me", 5], ["running", "Running", 1], ["asleep", "Asleep", 4], ["snoozed", "Snoozed", 2], ["all", "All tasks", 9],
  ]);
  const sections = model.sections("needs");
  assert.deepEqual(sections.map(({ title, note }) => [title, note]), [["Asks", "3, oldest first"], ["Notes", "1"], ["Stopped", "1"], ["Later", "no action needed"]]);
  assert.deepEqual(sections[0].rows.map((row) => [row.kind, row.key, row.age, row.text, row.recommends, row.note]), [
    ["ask", "cli:PRI-61", "42 min", "Merge #212 into main? Checks are green at a1f3c9e.", "merge", null],
    ["ask", "app-desk", "20 min", "Ship the <b>release</b> notes?", "Ship", null],
    ["ask", "cli:PRI-62", "6 min", "Use the backoff crate for retries, or keep the 20-line loop?", "Use backoff", "Back early: new revision 2"],
  ]);
  assert.deepEqual(sections[1].rows.map((row) => [row.kind, row.text, row.report]), [["report", "ci: 1 report to read: merges this week", 11]]);
  assert.deepEqual(sections[2].rows.map((row) => [row.kind, row.key, row.text, row.recommends, row.snooze]), [
    ["blocked", "cli:PRI-55", "Permission prompt denied: write to ~/.ssh/config, outside the worktree.", "Resume", { kind: "blocked", id: 4 }],
  ]);
  assert.deepEqual(sections[3].rows.map((row) => [row.kind, row.text]), [
    ["asleep", "4 tasks asleep on waits"],
    ["held", "held: waits for the release on Monday"],
    ["stall", "short of disk by 4.1 GB; task 7 waits for room"],
  ]);
});

test("on a diocese, Needs me lists another runner's ask, then its notes, and counts both", () => {
  const ask = { kind: "ask", id: "a:1", task: null, key: "github:acme/shop#1", step: "approve", since: new Date(now - 60_000).toISOString(), what: "Ship it?", runner: "a", last_seen: null, snoozed_until: null };
  const notes = [9, 10].map((id) => ({ kind: "report", id, task: null, key: null, step: null, since: new Date(now - 120_000).toISOString(), what: `notify: task cli:x on a: note ${id}`, snoozed_until: null }));
  const model = deskModel({ ...data, desk: { ...data.desk, items: [ask, ...notes], counts: { asleep: 0 }, next: null }, asks: { asks: [] } }, { now });
  assert.equal(model.views[0].count, 3);
  assert.deepEqual(model.sections("needs").map((section) => [section.title, section.rows.map((row) => row.report ?? row.ask)]), [["Asks", ["a:1"]], ["Notes", [9, 10]]]);
});

test("a report row carries its sequence number, so its Read button marks it read", () => {
  const rows = deskModel(data, { now }).sections("needs").flatMap((section) => section.rows);
  assert.deepEqual(rows.filter((row) => row.report != null).map((row) => [row.kind, row.report]), [["report", 11]]);
});

test("Needs me lists the to-dos after the stopped tasks, each with Done", () => {
  const todo = { since: "2026-11-20T11:30:00Z", kind: "todo", id: 2, task: null, key: null, step: null, lane: null, what: "Renew the TLS cert, due 2026-12-01T09:00:00Z", generation: null, snoozed_until: null, snoozed_at: null, back_early: null };
  const desk = { ...data.desk, items: [...data.desk.items, todo] };
  const model = deskModel({ ...data, desk }, { now });
  const sections = model.sections("needs");
  assert.deepEqual(sections.map(({ title }) => title), ["Asks", "Notes", "Stopped", "To-dos", "Later"]);
  assert.deepEqual(sections[3].rows.map((row) => [row.kind, row.age, row.text, row.recommends, row.todo, row.snooze]), [
    ["todo", "30 min", "Renew the TLS cert, due Dec 1, 09:00 (in 11 days)", "Done", 2, null],
  ]);
  assert.equal(model.views[0].count, 6);
});

test("a to-do's due time reads in the panel's local time with a relative hint", () => {
  process.env.TZ = "America/New_York";
  try {
    const todo = { since: "2026-11-20T11:30:00Z", kind: "todo", id: 2, task: null, key: null, step: null, lane: null, what: "Renew the TLS cert, due 2026-12-01T14:00:00Z", generation: null, snoozed_until: null, snoozed_at: null, back_early: null };
    const model = deskModel({ ...data, desk: { ...data.desk, items: [...data.desk.items, todo] } }, { now });
    const rows = model.sections("needs").find(({ title }) => title === "To-dos").rows;
    assert.deepEqual(rows.map((row) => row.text), ["Renew the TLS cert, due Dec 1, 09:00 (in 11 days)"]);
    assert.equal(dueText("Fix it, due 2026-11-21T14:00:00Z", now), "Fix it, due tomorrow 09:00");
    assert.equal(dueText("Fix it, due 2026-13-20T20:00:00Z", now), "Fix it, due 2026-13-20T20:00:00Z");
  } finally {
    process.env.TZ = "UTC";
  }
});

test("the intake banner and Up next come from the desk and the queue", () => {
  const model = deskModel(data, { now });
  assert.deepEqual(model.banners, [
    "the intake fails to poll github since 2026-11-20T10:58:00Z: gh api repos/owner/repo/issues/events?per_page=100&page=1 failed: HTTP 401: Bad credentials",
  ]);
  assert.deepEqual(model.upNext, [
    { when: "now", key: "cli:PRI-72", task: 7, why: "first in the queue" },
    { when: "Nov 21, 02:00", key: "schedule:nightly", task: null, why: "schedule nightly fires" },
  ]);
});

test("a reached spend cap is a banner after the intake banner, as on the web Desk", () => {
  const cap = "spend cap: the factory spent $41.20 of its day cap of $40.00";
  const model = deskModel({ ...data, desk: { ...data.desk, caps: [cap] } }, { now });
  assert.equal(model.banners.length, 2);
  assert.equal(model.banners[1], cap);
});

test("the pause banner says when in the web Desk's relative words, not a raw time", () => {
  const banners = (/** @type {any} */ fields) => deskModel({ ...data, desk: { ...data.desk, ...fields } }, { now }).banners.slice(0, 1);
  assert.deepEqual(banners({ paused: "paused since 2026-11-18T08:00:00Z: freeze since 2026-11-17T00:00:00Z" }), [
    "paused on Nov 18, 08:00: freeze since 2026-11-17T00:00:00Z",
  ]);
});

test("a stalled queue shows once on the Desk, as its stall row in Later, with no stall banner", () => {
  const model = deskModel(data, { now });
  assert.equal(data.desk.banner, "stalled since 2026-11-20T11:02:00Z: short of disk by 4.1 GB; task 7 waits for room");
  assert.deepEqual(model.banners.filter((text) => text.includes("waits for room")), []);
  const rows = model.sections("needs").flatMap((section) => section.rows).filter((row) => row.kind === "stall");
  assert.deepEqual(rows.map((row) => row.text), ["short of disk by 4.1 GB; task 7 waits for room"]);
});

test("an empty desk says nothing is queued or scheduled to run next", () => {
  const model = deskModel({ desk: fixture("desk-empty"), asks: { asks: [] }, tasks: { tasks: [] }, queue: { up_next: [] } }, { now });
  assert.deepEqual(model.banners, []);
  assert.deepEqual(model.upNext, []);
  assert.equal(model.upNextEmpty, "Nothing is queued or scheduled to run next.");
});

test("Snoozed lists each snoozed item with when it comes back, and Running shows each task's progress", () => {
  const model = deskModel(data, { now });
  assert.deepEqual(model.sections("snoozed")[0].rows.map((row) => [row.kind, row.key, row.note, row.snooze, row.snoozed]), [
    ["failed", "cli:PRI-70", "Snoozed until Nov 21, 09:00", { kind: "failed", id: 5 }, true],
    ["ask", "cli:PRI-63", "Snoozed until Nov 21, 12:05", { kind: "ask", id: 3 }, true],
  ]);
  assert.equal(model.sections("needs")[0].rows[2].snoozed, false);
  assert.deepEqual(model.sections("running")[0].rows.map((row) => [row.key, row.text, row.progress]), [
    ["cli:PRI-66", "Retry with backoff", ["Goal: Retry failed fetches", "Latest: Added a backoff test", "Next: Wire the crate into the fetcher"]],
  ]);
});


test("a prompt or delivery row keeps the desk's own text; blocked and failed show the task's reason", () => {
  const items = [
    { kind: "prompt", id: 9, task: 4, key: "cli:PRI-55", step: "triage", lane: null, since: "2026-11-20T11:00:00Z", what: "Allow write to ~/.ssh/config?", generation: 1, snoozed_until: null, snoozed_at: null, back_early: null },
    { kind: "delivery", id: 4, task: null, key: null, step: null, lane: null, since: "2026-11-20T11:00:00Z", what: "the answer did not reach t3wc after 3 tries: gone", generation: null, snoozed_until: null, snoozed_at: null, back_early: null },
  ];
  const model = deskModel({ ...data, desk: { ...data.desk, items } }, { now });
  assert.deepEqual(model.sections("needs")[0].rows.map((row) => [row.kind, row.text, row.snooze]), [
    ["prompt", "Allow write to ~/.ssh/config?", { kind: "prompt", id: 9 }],
    ["delivery", "the answer did not reach t3wc after 3 tries: gone", null],
  ]);
});

test("tomorrow at 09:00 is local time, for priory snooze --until", () => {
  assert.equal(tomorrowAt(9, Date.parse("2026-11-20T23:30:00Z")), "2026-11-21T09:00:00.000Z");
});

test("an ask's question and a task's title turn the factory's keys into link spans", () => {
  const { links } = fixture("links");
  const asks = { asks: data.asks.asks.map((ask) => (ask.id === 1 ? { ...ask, repo: "acme/app" } : ask)) };
  const tasks = { tasks: data.tasks.tasks.map((task) => (task.key === "cli:PRI-66" ? { ...task, tldr: "Retry ENG-7 with backoff" } : task)) };
  const desk = { ...data.desk, next: data.desk.ranked[1] };
  const model = deskModel({ ...data, desk, asks, tasks }, { now, links });
  const pr = [{ text: "Merge " }, { text: "#212", url: "https://github.com/acme/app/issues/212" }, { text: " into main? Checks are green at a1f3c9e." }];
  assert.deepEqual(model.next.questionSpans, pr);
  assert.deepEqual(model.sections("needs")[0].rows[0].textSpans, pr);
  assert.deepEqual(model.sections("running")[0].rows[0].textSpans,
    [{ text: "Retry " }, { text: "ENG-7", url: "https://linear.app/acme/issue/ENG-7" }, { text: " with backoff" }]);
});

/** A stack entry as `tasks --json` lists it. @param {number} number @param {string} branch @param {string} base @param {string} state */
const pull = (number, branch, base, state) => ({ pull_request: `github:acme/app#${number}`, number, branch, base, state });

test("a task row with a stack of two or more says how many PRs; one PR or none says nothing", () => {
  const stack = [pull(57, "pri-66-a", "main", "merged"), pull(58, "pri-66-b", "pri-66-a", "open"), pull(59, "pri-66-c", "pri-66-b", "open")];
  const tasks = data.tasks.tasks.map((/** @type {any} */ task) => ({ ...task, stack: task.id === 6 ? stack : task.id === 4 ? [pull(60, "pri-55", "main", "open")] : [] }));
  const model = deskModel({ ...data, tasks: { tasks } }, { now });
  assert.deepEqual(model.sections("running")[0].rows.map((row) => [row.key, row.prs]), [["cli:PRI-66", "3 PRs"]]);
  assert.deepEqual(model.sections("needs")[2].rows.map((row) => [row.key, row.prs]), [["cli:PRI-55", null]]);
  assert.deepEqual(model.sections("all")[0].rows.map((row) => row.prs).filter(Boolean), ["3 PRs"]);
});

test("an ask routed to a lead shows with the lead in its row and as the next thing, and an unrouted row is unchanged", () => {
  const items = data.desk.items.map((item) => (item.kind === "ask" && item.id === 1 ? { ...item, routed_to: "lead" } : item));
  const desk = { ...data.desk, items, next: { ...data.desk.ranked[1], routed_to: "lead" } };
  const model = deskModel({ ...data, desk }, { now });
  const rows = model.sections("needs").flatMap((section) => section.rows).filter((row) => row.kind === "ask");

  assert.deepEqual(rows.map((row) => [row.id, row.routed]), [["ask:1", "with lead"], ["ask:4", undefined], ["ask:2", undefined]]);
  assert.equal(model.next.routed, "with lead");
  assert.equal("routed" in deskModel(data, { now }).next, false);
});

/** The Desk panel drawn from the fixtures, in Node, with the fake kit. */
async function deskPanel(links = /** @type {{ pattern: string, url: string }[]} */ ([]), desk = data.desk) {
  const { context, herdr, settle } = await import("./kit.js");
  const { default: Desk } = await import("../mods/priory-desk/main.js");
  herdr.reset();
  herdr.replies = { desk, asks: data.asks, tasks: data.tasks, queue: data.queue, links: { links } };
  const panel = new Desk();
  const cx = context();
  panel.init({}, cx);
  await settle();
  return { panel, cx, herdr };
}

test("an Up next line opens its task in the Task panel, and a schedule's line opens nothing", async () => {
  const { draw, press } = await import("./kit.js");
  const { panel, cx, herdr } = await deskPanel();

  press(draw(panel, cx), "up-next-1");
  assert.equal(herdr.shared.get("priory.task.open"), undefined);
  press(draw(panel, cx), "up-next-0");
  assert.equal(herdr.shared.get("priory.task.open").task, 7);
});

test("Answer opens the ask in the Asks aside, shown", async () => {
  const { draw, press } = await import("./kit.js");
  const { layout } = await import("../lib/layout.js");
  const { panel, cx, herdr } = await deskPanel();
  const frame = JSON.parse(readFileSync(new URL("../layouts/frame.json", import.meta.url), "utf8"));
  const tabs = ["desk", "asks", "tasks"].map((panel) => ({ panel }));
  herdr.layout = layout("default", { layout: { tabs } }, frame);

  press(draw(panel, cx), "row-ask:2");
  press(draw(panel, cx), "answer-ask:2");

  assert.equal(herdr.shared.get("priory.asks.open").ask, 2);
  assert.deepEqual(herdr.runs, [["layout.show", { id: "aside-asks" }]]);
});

test("Answer opens an Asks tab when the view has no Asks block", async () => {
  const { draw, press } = await import("./kit.js");
  const { layout } = await import("../lib/layout.js");
  const { panel, cx, herdr } = await deskPanel();
  const frame = JSON.parse(readFileSync(new URL("../layouts/frame.json", import.meta.url), "utf8"));
  herdr.layout = layout("default", { layout: { panel: "desk" } }, frame);

  press(draw(panel, cx), "row-ask:2");
  press(draw(panel, cx), "answer-ask:2");

  assert.equal(herdr.shared.get("priory.asks.open").ask, 2);
  assert.deepEqual(herdr.runs, [["tab.new", { space: "space-1", name: "Asks", mod: "priory-asks" }]]);
});

test("the wide Desk records a visit only when its pane takes the focus, as of the last read", async (t) => {
  const { draw, nodeOf, settle } = await import("./kit.js");
  t.mock.timers.enable({ apis: ["Date"], now: Date.parse("2026-11-20T12:00:00Z") });
  const { panel, cx, herdr } = await deskPanel();
  herdr.replies.seen = {};
  const visits = () => herdr.argv.filter((args) => args[0] === "seen");
  nodeOf(draw(panel, cx)).on.on_size_change({ width: 1440 }, cx);

  draw(panel, cx);
  assert.deepEqual(visits(), [], "a Desk Herdr opens without focus records no visit");

  herdr.command("focus");
  await settle();
  draw(panel, cx);
  draw(panel, cx);
  await settle();
  assert.deepEqual(visits(), [["seen", "--at", "2026-11-20T12:00:00Z"]]);

  herdr.focused = null;
  draw(panel, cx);
  t.mock.timers.setTime(Date.parse("2026-11-20T12:30:00Z"));
  herdr.wake();
  await settle();
  draw(panel, cx);
  assert.equal(visits().length, 1, "a read while the pane has no focus records no visit");

  herdr.command("focus");
  await settle();
  draw(panel, cx);
  await settle();
  assert.deepEqual(visits().at(-1), ["seen", "--at", "2026-11-20T12:30:00Z"]);
});

test("Open task opens the Task panel, and Attach stays its own action", async () => {
  const { draw, press } = await import("./kit.js");
  const { panel, cx, herdr } = await deskPanel();

  press(draw(panel, cx), "next-open");
  assert.equal(herdr.shared.get("priory.task.open").task, 4);
  assert.equal(herdr.shared.get("priory.attach"), undefined);
  press(draw(panel, cx), "next-attach");
  assert.equal(herdr.shared.get("priory.attach").task, 4);

  press(draw(panel, cx), "row-ask:2");
  press(draw(panel, cx), "open-ask:2");
  assert.equal(herdr.shared.get("priory.task.open").task, 2);
});

test("a going batch is one Later row with its whole line, which no action or snooze takes", () => {
  const batch = {
    since: "2026-11-20T07:00:00Z", kind: "batch", id: 4, task: 30, key: "batch:2026-11-21-1", step: "close", lane: "billing/exports",
    what: "Invoice exports: 1 merged, 3 started, 2 planned. Next: tasks 36 and 37 start when task 34 merges.",
    generation: 1, snoozed_until: null, snoozed_at: null, back_early: null,
  };
  const desk = { ...data.desk, items: [...data.desk.items, batch] };
  const later = deskModel({ ...data, desk }, { now }).sections("needs")[3].rows;
  const row = later.find((/** @type {any} */ row) => row.kind === "batch");
  assert.deepEqual([row.key, row.text, row.recommends, row.snooze], [
    "batch:2026-11-21-1", "Invoice exports: 1 merged, 3 started, 2 planned. Next: tasks 36 and 37 start when task 34 merges.", null, null,
  ]);
});

test("a press on a row's link opens the link and leaves the selection where it was", async () => {
  const { draw, press } = await import("./kit.js");
  const { panel, cx } = await deskPanel([{ pattern: "backoff", url: "https://crates.io/crates/backoff" }]);
  const tree = draw(panel, cx);
  const before = panel.selected;

  press(tree, "text-ask:2");
  assert.notEqual(before, "ask:2");
  assert.equal(panel.selected, before);
  press(draw(panel, cx), "row-ask:2");
  assert.equal(panel.selected, "ask:2");
});

// The report a person could not open: a bare URL and an `owner/repo#N` the factory's rule links.
const LANDED = "priory: landed wrong: acme/shop#212 of task 7 is red on dev: deploy cancelled https://github.com/acme/shop/actions/runs/1001.";
const REPO_RULE = [{ pattern: String.raw`\b([\w.-]+)/([\w.-]+)#(\d+)\b`, url: "https://github.com/$1/$2/issues/$3" }];
const landedDesk = () => ({ ...data.desk, items: [...data.desk.items, { ...data.desk.items[0], id: 12, what: LANDED }] });

test("a report's bare URL and owner/repo#N draw as links in its popup, and a press on its row's text opens it", async () => {
  const { draw, find, press, text } = await import("./kit.js");
  const row = deskModel({ ...data, desk: landedDesk() }, { now, links: REPO_RULE }).sections("needs").flatMap((section) => section.rows).find((each) => each.id === "report:12");
  const spans = [
    { text: "priory: landed wrong: " },
    { text: "acme/shop#212", url: "https://github.com/acme/shop/issues/212" },
    { text: " of task 7 is red on dev: deploy cancelled " },
    { text: "https://github.com/acme/shop/actions/runs/1001", url: "https://github.com/acme/shop/actions/runs/1001" },
    { text: "." },
  ];
  assert.deepEqual(row.textSpans, spans);
  assert.deepEqual(row.opened.spans, [spans], "the popup draws the links");

  const { panel, cx, herdr } = await deskPanel(REPO_RULE, landedDesk());
  const tree = draw(panel, cx);
  assert.equal(find(tree, "text-report:12"), null, "the row's one line holds no link to take the press");
  assert.ok(text(find(tree, "row-report:12")).includes(LANDED));
  press(tree, "row-report:12");
  assert.equal(panel.selected, "report:12");
  assert.equal(herdr.overlays.length, 1, "the press opens the note");
});

test("a note's row shows its title on one line with Read, and Enter opens its paragraphs in a popup with Read", async () => {
  const { all, draw, find, keydown, press, text, context, settle } = await import("./kit.js");
  const body = "PR 7 passed every check.\n\nIt waits for a review.\n\nNo answer is needed.";
  const note = { ...data.desk.items[0], id: 12, task: 7, key: "cli:PRI-7", what: `notify: PR 7 is green: ${body}`, note: { title: "PR 7 is green", text: body, source: "notify", key: null, runner: null } };
  const { panel, cx, herdr } = await deskPanel([], { ...data.desk, items: [...data.desk.items, note] });
  const row = () => find(draw(panel, cx), "row-report:12");
  assert.equal(text(row()).includes("waits for a review"), false, "the row holds the title only");
  assert.ok(find(row(), "row-read-report:12"), "the row has Read");
  assert.ok(all(row(), "div").some((node) => node.calls.truncate && text(node) === "PR 7 is green"), "the title stays on one line");

  panel.selected = "report:12";
  keydown(draw(panel, cx), "priory-desk", "enter");
  assert.deepEqual(herdr.overlays, [{ mod: "priory-desk", kind: "popup", width: 420, height: 480 }]);
  const opened = herdr.shared.get("priory.note.open");
  assert.deepEqual([opened.title, opened.paragraphs, opened.seq, opened.task, opened.key], ["PR 7 is green", ["PR 7 passed every check.", "It waits for a review.", "No answer is needed."], 12, 7, "cli:PRI-7"]);

  const { default: Desk } = await import("../mods/priory-desk/main.js");
  herdr.props = { overlay: "overlay-1" };
  herdr.replies.inbox = { read: "12 read" };
  const popup = new Desk();
  const pcx = context();
  popup.init({}, pcx);
  const drawn = draw(popup, pcx);
  assert.equal(text(find(drawn, "note-title")), "PR 7 is green");
  assert.deepEqual([0, 1, 2].map((i) => text(find(drawn, `note-part-${i}`))), opened.paragraphs);
  press(drawn, "note-read");
  await settle();
  assert.deepEqual(herdr.argv.at(-1), ["inbox", "read", "12"]);
  assert.deepEqual(herdr.overlays, [], "Read closes the popup");
});

test("a pressed Read turns a ring on itself and fades its row until a read drops it", async () => {
  const { draw, find, nodeOf, press, settle } = await import("./kit.js");
  const note = { ...data.desk.items[0], id: 12, task: 7, key: "cli:PRI-7", what: "notify: PR 7 is green", note: { title: "PR 7 is green", text: "PR 7 is green", source: "notify", key: null, runner: null } };
  const { panel, cx, herdr } = await deskPanel([], { ...data.desk, items: [...data.desk.items, note] });
  herdr.replies.inbox = { read: "12 read" };
  const opacity = (id) => find(draw(panel, cx), id)?.calls.opacity?.[0];
  assert.deepEqual(find(draw(panel, cx), "row-report:12").calls.transition, ["opacity", { duration: 160, easing: "ease-in" }]);
  assert.equal(opacity("row-report:12"), undefined, "the row is whole before the press");

  press(draw(panel, cx), "row-read-report:12");
  const drawn = draw(panel, cx);
  const ring = find(drawn, "row-read-report:12-ring");
  assert.deepEqual([ring?.calls.spin?.[0], nodeOf(find(drawn, "row-read-report:12")).calls.opacity], [900, undefined], "the pressed Read turns a ring at full strength");
  assert.equal(opacity("row-report:12"), 0.55, "its row fades while the read runs");

  await settle();
  assert.equal(find(draw(panel, cx), "row-read-report:12-ring"), null, "the ring stops once the read answers");
  assert.equal(opacity("row-report:12"), 0.55, "the row stays faded until the next read");
  herdr.wake();
  await settle();
  assert.equal(opacity("row-report:12"), 0.55, "a read that still lists the row keeps it faded");
  herdr.replies.desk = data.desk;
  herdr.wake();
  await settle();
  assert.equal(opacity("row-report:12"), undefined, "a read that drops the row ends the fade");
});

test("a read row a read still lists unfades after 10 s", async () => {
  const { draw, find, press, settle } = await import("./kit.js");
  const note = { ...data.desk.items[0], id: 12, task: 7, key: "cli:PRI-7", what: "notify: PR 7 is green", note: { title: "PR 7 is green", text: "PR 7 is green", source: "notify", key: null, runner: null } };
  const { panel, cx, herdr } = await deskPanel([], { ...data.desk, items: [...data.desk.items, note] });
  herdr.replies.inbox = { read: "12 read" };
  const opacity = (id) => find(draw(panel, cx), id)?.calls.opacity?.[0];
  const before = herdr.timers.length;
  press(draw(panel, cx), "row-read-report:12");
  await settle();
  assert.equal(opacity("row-report:12"), 0.55);
  herdr.timers.slice(before).forEach((timer) => timer.fire());
  assert.equal(opacity("row-report:12"), undefined, "the fade ends with the row still listed");
});

test("a key pressed while another row's Read runs leaves the ring and the fade on that row", async () => {
  const { draw, find, keydown, press, settle } = await import("./kit.js");
  const note = (id) => ({ ...data.desk.items[0], id, task: 7, key: "cli:PRI-7", what: `notify: note ${id}`, note: { title: `note ${id}`, text: `note ${id}`, source: "notify", key: null, runner: null } });
  const { panel, cx, herdr } = await deskPanel([], { ...data.desk, items: [...data.desk.items, note(12), note(13)] });
  herdr.replies.inbox = { read: "read" };
  const opacity = (id) => find(draw(panel, cx), id)?.calls.opacity?.[0];
  press(draw(panel, cx), "row-read-report:12");
  for (let at = 0; at < 20 && panel.selected !== "report:13"; at += 1) keydown(draw(panel, cx), "priory-desk", "j");
  keydown(draw(panel, cx), "priory-desk", "r");
  const drawn = draw(panel, cx);
  assert.deepEqual([Boolean(find(drawn, "row-read-report:12-ring")), Boolean(find(drawn, "row-read-report:13-ring"))], [true, false], "the ring stays on the row whose Read runs");
  await settle();
  assert.deepEqual([opacity("row-report:12"), opacity("row-report:13")], [0.55, undefined], "its answer fades its own row");
  assert.deepEqual(herdr.argv.filter((argv) => argv[0] === "inbox"), [["inbox", "read", "12"]], "the key read nothing");
});

test("a key's Read turns the ring and fades the row it reads, not the row whose Read was clicked last", async () => {
  const { draw, find, keydown, press, settle } = await import("./kit.js");
  const note = (id) => ({ ...data.desk.items[0], id, task: 7, key: "cli:PRI-7", what: `notify: note ${id}`, note: { title: `note ${id}`, text: `note ${id}`, source: "notify", key: null, runner: null } });
  const { panel, cx, herdr } = await deskPanel([], { ...data.desk, items: [...data.desk.items, note(12), note(13)] });
  herdr.replies.inbox = { read: "read" };
  const opacity = (id) => find(draw(panel, cx), id)?.calls.opacity?.[0];
  press(draw(panel, cx), "row-read-report:12");
  await settle();
  herdr.replies.desk = { ...data.desk, items: [...data.desk.items, note(13)] };
  herdr.wake();
  await settle();
  for (let at = 0; at < 20 && panel.selected !== "report:13"; at += 1) keydown(draw(panel, cx), "priory-desk", "j");
  assert.equal(panel.selected, "report:13");

  keydown(draw(panel, cx), "priory-desk", "r");
  const drawn = draw(panel, cx);
  assert.deepEqual([Boolean(find(drawn, "row-read-report:13-ring")), Boolean(find(drawn, "row-read-report:12-ring"))], [true, false], "the ring turns on the row the key read");
  assert.deepEqual([opacity("row-report:13"), opacity("row-report:12")], [0.55, undefined], "and only that row fades");
  await settle();
});

test("a press on a note row's title, age or empty space opens the note, and one on Read reads it without opening", async () => {
  const { all, draw, find, nodeOf, press, settle, text } = await import("./kit.js");
  const title = "PR 7 is green: https://example.com/pr/7";
  const note = { ...data.desk.items[0], id: 12, what: `notify: ${title}`, note: { title, text: title, source: "notify" } };
  // The deepest node that shows `words`, given an id so `press` can reach it as a mouse would.
  const at = (/** @type {any} */ root, /** @type {string} */ words, /** @type {string} */ id) => {
    const node = [...all(root, "div"), ...all(root, "text")].filter((each) => text(each).includes(words)).at(-1);
    nodeOf(node).id = id;
    return id;
  };
  for (const [what, place] of /** @type {[string, (root: any) => string][]} */ ([
    ["title", (root) => at(root, "PR 7 is green", "the-title")],
    // The phone row reads "report <age> Read <title>".
    ["age", (root) => at(find(root, "row-report:12"), text(find(root, "row-report:12")).split(" Read ")[0].slice("report ".length), "the-age")],
    ["empty space", () => "row-report:12"],
  ])) {
    const { panel, cx, herdr } = await deskPanel([], { ...data.desk, items: [...data.desk.items, note] });
    const drawn = draw(panel, cx);
    press(drawn, place(drawn));
    assert.equal(herdr.overlays.length, 1, `a press on the ${what} opens the note`);
    assert.equal(herdr.shared.get("priory.note.open").seq, 12);
  }
  const { panel, cx, herdr } = await deskPanel([], { ...data.desk, items: [...data.desk.items, note] });
  herdr.replies.inbox = { read: "12 read" };
  const drawn = draw(panel, cx);
  assert.ok(nodeOf(find(drawn, "row-report:12")).calls.cursor_pointer, "the row shows a pointer");
  press(drawn, "row-read-report:12");
  await settle();
  assert.deepEqual(herdr.overlays, [], "Read opens nothing");
  assert.ok(herdr.argv.some((args) => args.join(" ") === "inbox read 12"), "Read reads the note");
});

test("Read in a note's popup says Reading until priory answers, closes on its success, and keeps the popup with the error on a failure", async () => {
  const { draw, find, press, settle, text, context } = await import("./kit.js");
  const note = { ...data.desk.items[0], id: 12, what: "notify: PR 7 is green", note: { title: "PR 7 is green", text: "It waits.", source: "notify" } };
  const { panel, cx, herdr } = await deskPanel([], { ...data.desk, items: [...data.desk.items, note] });
  panel.selected = "report:12";
  press(draw(panel, cx), "row-report:12");
  assert.equal(herdr.overlays.length, 1);

  const { default: Desk } = await import("../mods/priory-desk/main.js");
  herdr.props = { overlay: "overlay-1" };
  const popup = new Desk();
  const pcx = context();
  popup.init({}, pcx);
  // The read's answer waits on the test, as a view-only machine's waits on the log.
  /** @type {(error?: Error) => void} */
  let answer = () => {};
  const reads = /** @type {number[]} */ ([]);
  popup.client = Promise.resolve({ theme: "graphite", client: { read: (/** @type {number} */ seq) => { reads.push(seq); return new Promise((resolve, reject) => { answer = (error) => (error ? reject(error) : resolve("12 read")); }); } } });

  press(draw(popup, pcx), "note-read");
  await settle();
  assert.equal(text(find(draw(popup, pcx), "note-read")), "Reading…");
  answer(new Error("the log refused it"));
  await settle();
  assert.equal(herdr.overlays.length, 1, "a failed read keeps the popup");
  assert.match(text(draw(popup, pcx)), /Could not mark it read: the log refused it/);
  assert.equal(text(find(draw(popup, pcx), "note-read")), "Read");

  // The note is still on the desk, as on a view-only machine, and the popup closes on the read's success.
  popup.client = Promise.resolve({ theme: "graphite", client: { read: () => Promise.resolve("12 read") } });
  press(draw(popup, pcx), "note-read");
  await settle();
  assert.deepEqual(reads, [12]);
  assert.deepEqual(herdr.overlays, [], "a read that succeeds closes the popup");
});

test("a note's popup takes the focus, and Escape closes it", async () => {
  const { draw, keydown, context } = await import("./kit.js");
  const note = { ...data.desk.items[0], id: 12, what: "notify: PR 7 is green", note: { title: "PR 7 is green", text: "It waits.", source: "notify" } };
  const { panel, cx, herdr } = await deskPanel([], { ...data.desk, items: [...data.desk.items, note] });
  panel.selected = "report:12";
  keydown(draw(panel, cx), "priory-desk", "enter");
  assert.equal(herdr.overlays.length, 1, "Enter opens the popup");

  const { default: Desk } = await import("../mods/priory-desk/main.js");
  herdr.props = { overlay: "overlay-1" };
  const popup = new Desk();
  const pcx = context();
  popup.init({}, pcx);
  assert.equal(herdr.focused, popup.focus, "the popup holds the focus");
  keydown(draw(popup, pcx), "note-popup", "escape");
  assert.deepEqual(herdr.overlays, [], "Escape closes the popup");
});

test("a note read elsewhere closes its open popup at the desk's next read", async () => {
  const { draw, keydown, settle } = await import("./kit.js");
  const note = { ...data.desk.items[0], id: 12, what: "notify: PR 7 is green", note: { title: "PR 7 is green", text: "It waits.", source: "notify" } };
  const { panel, cx, herdr } = await deskPanel([], { ...data.desk, items: [...data.desk.items, note] });
  panel.selected = "report:12";
  keydown(draw(panel, cx), "priory-desk", "enter");
  herdr.wake();
  await settle();
  assert.equal(herdr.overlays.length, 1, "a read that still lists the note keeps its popup");

  herdr.replies.desk = { ...data.desk, revision: data.desk.revision + 5 };
  herdr.wake();
  await settle();
  assert.deepEqual(herdr.overlays, [], "the popup closes once its note leaves the desk");
});

test("a report from an older daemon has no note: its row shows its line, and the popup shows it as one paragraph", () => {
  const row = deskModel(data, { now }).sections("needs")[1].rows[0];
  assert.equal(row.text, "ci: 1 report to read: merges this week");
  assert.deepEqual(row.opened.paragraphs, ["ci: 1 report to read: merges this week"]);
});

test("the next thing's why draws its URLs as links", () => {
  const next = { ...data.desk.next, why: "see https://ci.example.com/r/7" };
  const model = deskModel({ ...data, desk: { ...data.desk, next } }, { now });
  assert.deepEqual(model.next.whySpans.filter((span) => span.url), [{ text: "https://ci.example.com/r/7", url: "https://ci.example.com/r/7" }]);
});

test("the selected row's text selects and copies, and so does the next thing's question", async () => {
  const { draw, find } = await import("./kit.js");
  const { panel, cx } = await deskPanel();
  panel.selected = "ask:2";
  const tree = draw(panel, cx);
  for (const id of ["text-ask:2", "next-question"]) assert.equal(find(tree, id)?.calls.selectable?.[0], true, id);
});

test("another runner's ask names its runner and when it was last seen, says what an answer sent to it became, and offers no snooze", () => {
  const since = new Date(now - 30 * 60_000).toISOString();
  const item = { kind: "ask", id: "desktop:12", task: null, key: "ENG-260", step: "approve-pr", since, what: "Merge?", runner: "desktop", last_seen: new Date(now - 40 * 60_000).toISOString(), snoozed_until: null };
  const ask = { id: "desktop:12", task: 4, key: "ENG-260", question: "Merge?", options: ["approved"], revision: 1, runner: "desktop", last_seen: item.last_seen, submissions: [{ verb: "answer", text: "approved", outcome: null }] };
  const model = deskModel({ ...data, desk: { ...data.desk, items: [item] }, asks: { ...data.asks, asks: [ask] } }, { now });
  const [row] = model.sections("needs").flatMap((section) => section.rows);

  assert.equal(row.ask, "desktop:12");
  assert.equal(row.runner, "desktop");
  assert.equal(row.away, "last seen 40 min ago");
  assert.deepEqual(row.sent, { text: "Sent to desktop: approved", refused: false });
  assert.equal(row.snooze, null);
});

test("another runner's ask as the next thing names its runner and offers no snooze", () => {
  const item = { kind: "ask", id: "desktop:12", task: null, key: "ENG-260", step: "approve-pr", since: new Date(now - 60_000).toISOString(), what: "Merge?", why: "oldest ask", runner: "desktop", last_seen: null, snoozed_until: null };
  const ask = { id: "desktop:12", task: 4, key: "ENG-260", question: "Merge?", options: ["approved"], revision: 1, runner: "desktop", last_seen: null, submissions: [] };
  const model = deskModel({ ...data, desk: { ...data.desk, items: [item], next: item }, asks: { ...data.asks, asks: [ask] } }, { now });

  assert.equal(model.next.snooze, null);
  assert.equal(model.next.runner, "desktop");
  assert.equal(model.next.away, "never seen");
});

test("the memories row lists each candidate with its full text, its tag and the text it replaces", () => {
  const item = { kind: "memories", id: "memories", what: "2 memory candidates wait for a person: release-day, kit-fact; see them with `priory memories`", since: "2026-11-20T10:00:00Z", candidates: [] };
  const desk = { ...data.desk, items: [...data.desk.items, item] };
  // `priory memories DIR --json`: each candidate with the memory of its name runs get now.
  const memories = { candidates: [
    { id: "c-1", name: "release-day", description: "When releases go out.", text: "Wednesdays.", forget: false, task: "ENG-212", runner: "laptop", replaces: true, current_text: "Tuesdays." },
    { id: "c-2", name: "kit-fact", description: null, text: null, forget: true, task: "ENG-224", runner: null, replaces: false, current_text: null },
    // Read without the factory folder, or where the kit is not checked out: unknown, never "new".
    { id: "c-3", name: "search-staging", description: "Which cluster.", text: "Use b.", forget: false, task: "ENG-224", runner: null },
  ] };
  const row = deskModel({ ...data, desk, memories }, { now }).sections("needs").flatMap((section) => section.rows).find((each) => each.kind === "memories");
  assert.equal(row.text, "3 memory candidates: release-day, kit-fact, search-staging");
  assert.equal(row.age, "2 h");
  assert.deepEqual(row.memories, [
    { id: "c-1", name: "release-day", tag: "replaces a memory runs get", warn: true, description: "When releases go out.", text: "Wednesdays.", current: "Tuesdays.", by: "Written by ENG-212 on laptop, candidate c-1" },
    { id: "c-2", name: "kit-fact", tag: "forget", warn: false, description: null, text: "Forgets kit-fact: runs stop getting it.", current: null, by: "Written by ENG-224, candidate c-2" },
    { id: "c-3", name: "search-staging", tag: "may replace a memory runs get", warn: true, description: "Which cluster.", text: "Use b.", current: null, by: "Written by ENG-224, candidate c-3" },
  ]);
});

test("an untitled ask with a 12-line question heads its row and the next thing with a short title", () => {
  const LONG = Array.from({ length: 12 }, (_, line) => `approve-implementation: line ${line + 1} of the plan for ENG-2434, which changes apps/admin-api/src/mcp/routes.ts.`).join("\n");
  const asks = { ...data.asks, asks: data.asks.asks.map((ask) => (ask.id === 1 ? { ...ask, title: null, question: LONG } : ask)) };
  const desk = { ...data.desk, next: data.desk.ranked[1] };
  const model = deskModel({ ...data, asks, desk }, { now });
  assert.equal(model.next?.question, "PRI-61 asks at approve");
  assert.equal(model.sections("needs")[0].rows[0].text, "PRI-61 asks at approve");
});
