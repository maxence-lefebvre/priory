import { test } from "node:test";
import assert from "node:assert/strict";
import { countView, groupsView } from "./count.js";
import { clock } from "./times.js";

const NOW = Date.parse("2027-01-21T14:17:00Z");
const count = {
  unit: "operation", units: "operations", started: "2027-01-21T14:05:00Z", commit: "3f2a1c9d".padEnd(40, "0"), branch: "main",
  total: 256, merged: 131, in_pull_request: 41, left: 83, set_aside: 1, failed: null,
};

test("the answer leaves out the units set aside, and the key names every part in words", (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: NOW });
  const view = countView(count);

  assert.deepEqual(view.answer, { merged: 131, rest: "of 255 operations merged" });
  assert.deepEqual(view.parts.map((part) => part.words), ["131 merged", "41 in a pull request", "83 left", "1 set aside"]);
  assert.equal(`${view.counted}${view.commit}, ${view.ago}.`, `Counted at ${clock(count.started)} on main 3f2a1c9, 12 min ago.`);
  assert.equal(countView({ ...count, set_aside: 0 }).parts.length, 3, "no unit set aside, no part for it");
  assert.equal(countView({ ...count, total: 1, merged: 1, in_pull_request: 0, left: 0, set_aside: 0 }).answer.rest, "of 1 operation merged");
});

test("a failed newest run says so over the old numbers, with their time, and no Counted at", (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: NOW + 2 * 3600_000 });
  const failed = { started: "2027-01-21T16:05:00Z", reason: "It timed out after 120 s." };
  const view = countView({ ...count, failed });

  assert.equal(view.counted, null);
  assert.deepEqual(view.failed, {
    head: `The count at ${clock(failed.started)} failed.`,
    why: `It timed out after 120 s. These numbers are from ${clock(count.started)}, 2 h ago.`,
  });
  assert.equal(countView({ unit: null, units: null, failed }).failed.why, "It timed out after 120 s. No count has worked yet.");
  assert.equal(countView({ unit: null, units: null, failed }).answer, null);
  assert.equal(countView(undefined), null);
});

const stack = (numbers, status, extra = {}) => ({
  pull_requests: numbers.map((number) => `acme/api#${number}`), top: `acme/api#${numbers.at(-1)}`,
  url: `https://github.com/acme/api/pull/${numbers.at(-1)}`, status, draft: status === "draft", ...extra,
});
const group = (key, state, extra = {}) => ({
  key, title: key[0].toUpperCase() + key.slice(1), state, total: 10, merged: 4, in_pull_request: 3, left: 3,
  set_aside: [], pull_requests: [], tasks: [], stacks: [], ...extra,
});
const groups = [
  group("billing", "stopped", {
    tasks: [{ key: "cli:billing-2", state: "failed", role: "stopped", stops: true, step: "build", since: "2027-01-21T11:17:00Z", runner: null }],
    stacks: [stack([531, 532, 533], "CI running")],
  }),
  group("search", "yours", { stacks: [stack([547, 548], "ready to review")], tasks: [{ key: "cli:search-3", state: "running", role: "running", step: "review" }] }),
  group("inventory", "running", { stacks: [stack([559], "CI running")], tasks: [{ key: "cli:inventory-1", state: "running", role: "running", step: "build", runner: "b" }] }),
  group("shipping", "next", { stacks: [stack([560], "draft")] }),
  group("admin", "next"),
  group("accounts", "done", { merged: 10, in_pull_request: 0, left: 0 }),
  { key: "unknown", title: "No group", state: "unknown", total: 0, merged: 0, in_pull_request: 0, left: 0, set_aside: [] },
];
const text = (parts) => parts.map((part) => part.text).join("");

test("each group says what blocks it or what runs, and a stack links to its top pull request", (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: NOW });
  const view = groupsView({ ...count, groups });
  const [billing, search, inventory, shipping, admin, accounts, unknown] = view.rows;

  assert.equal(view.head, "6, stuck and your turn first");
  assert.equal(text(billing.line), "cli:billing-2 failed at build 3 h ago. Its stack of 3 waits, top api#533.");
  assert.deepEqual(billing.line.filter((part) => part.href).map((part) => part.href), ["https://github.com/acme/api/pull/533"]);
  assert.equal(billing.who, "No other task works on it");
  assert.equal(text(search.line), "api#548 is ready to review, top of a stack of 2.");
  assert.equal(search.word, "Your turn");
  assert.equal(inventory.who, "cli:inventory-1 at build, on b");
  assert.equal(text(shipping.line), "api#560 is a draft.", "a draft is never ready to review");
  assert.equal(text(admin.line), "No task yet.");
  assert.equal(text(accounts.line), "All 10 merged.");
  assert.deepEqual([unknown.number, unknown.numbers, unknown.word], ["?", "0", ""]);
  assert.equal(text(unknown.line), "Operations the map gives no group show here, so a gap is seen.");
  assert.equal(billing.numbers, "4 of 10");
});

test("the banner names the first stopped group and how many more are stuck, and none shows without one", () => {
  const more = [...groups.slice(0, 1), { ...groups[0], key: "orders", title: "Orders" }, ...groups.slice(1)];

  assert.equal(groupsView({ ...count, groups: more }).banner.more, "and 1 more stuck");
  assert.deepEqual({ ...groupsView({ ...count, groups }).banner, line: null }, { key: "billing", head: "Billing is stopped.", line: null, more: null });
  assert.equal(groupsView({ ...count, groups: groups.slice(1) }).banner, null);
  assert.equal(groupsView(count), null, "a count with no groups draws none");
});

test("on a failed count the numbers are old and the states live, so the head says so", () => {
  const view = groupsView({ ...count, groups, failed: { started: "2027-01-21T16:05:00Z", reason: "It timed out after 120 s." } });

  assert.equal(view.failed, true);
  assert.equal(view.head, `Counts from ${clock(count.started)}, states live`);
  assert.equal(view.rows[0].word, "Stopped");
});

test("a blocked task says so, a task that waits on the person makes the turn yours, and a replaced failure names no task", (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: NOW });
  const blocked = group("billing", "stopped", { tasks: [{ key: "cli:billing-2", state: "blocked", role: "stopped", stops: true, step: "build", since: "2027-01-21T11:17:00Z" }] });
  const asking = group("search", "yours", { tasks: [{ key: "cli:search-3", state: "asleep", role: "yours", step: "plan" }] });
  const held = group("admin", "next", { tasks: [{ key: "cli:admin-1", state: "held", role: "held", step: "build" }, { key: "cli:admin-0", state: "failed", role: "stopped", stops: false, step: "build" }] });
  const [first, second, third] = groupsView({ ...count, groups: [blocked, asking, held] }).rows;

  assert.equal(text(first.line), "cli:billing-2 is blocked at build 3 h ago.");
  assert.equal(text(second.line), "cli:search-3 waits on you.");
  assert.equal(second.who, "cli:search-3 waits on you");
  assert.equal(third.who, "cli:admin-1 is held");
  assert.equal(text(third.line), "No task now.", "a failure a newer task replaced stops nothing");
});
