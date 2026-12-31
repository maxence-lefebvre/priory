import { test } from "node:test";
import assert from "node:assert/strict";
import { bandsOf } from "./desk.js";
import { awayOf, causeLine, causesOf, drawnOf, groupsOf, handedWords, leadOf, rowsOf } from "./folds.js";

const ask = (id, fields = {}) => ({ kind: "ask", id, priority: "warning", since: `2026-12-28T0${id}:00:00Z`, ...fields });
const DESK = { aggregates: [{ workflow: "implement", step: "approve-plan", title: "3 plans wait at approve-plan", since: "2026-12-28T01:00:00Z", members: [1, 2, 3], questions: ["One?", "Two?", "Three?"] }] };
const clock = (iso) => iso.slice(11, 16);

test("a group stands in its first member's place, unfolds its members under it, and a member left alone in its band is a row", () => {
  const groups = groupsOf(DESK);
  const items = [ask(1), ask(4), ask(2), ask(3)];
  const keys = (rows) => rows.map(({ item, inside }) => `${item.kind}:${item.id}${inside ? " in" : ""}`);
  assert.deepEqual(keys(rowsOf(items, groups, new Set())), ["group:implement/approve-plan", "ask:4"]);
  assert.deepEqual(keys(rowsOf(items, groups, new Set(["group:implement/approve-plan"]))), ["group:implement/approve-plan", "ask:1 in", "ask:2 in", "ask:3 in", "ask:4"]);
  assert.equal(rowsOf(items, groups, new Set())[0].item.members.length, 3);
  assert.deepEqual(keys(rowsOf([ask(2), ask(4)], groups, new Set())), ["ask:2", "ask:4"], "one member answered elsewhere and one put off leave a single ask, which is no group");
});

test("each cause says what holds work, what waits under it and what clears it, and a cleared one what came back", () => {
  const folded = [{ kind: "queue", id: 7, task: 7 }];
  const desk = {
    pause: { line: "paused since 2026-12-28T10:25:00Z until 2026-12-28T14:00:00Z: moving the till database", until: "2026-12-28T14:00:00Z", folded },
    spend_caps: [{ cap: "lane:shop/orders.day", line: "spend cap reached: lane shop/orders spent $12.40 of its day cap of $10.00; its new runs wait for the next day", folded: [] }, { cap: "usage.seven_day", line: "usage cap: seven_day at 41% of its ceiling of 40%", folded }],
    log: null,
    returned: [{ cause: "intake:9", line: "the intake fails to poll github", at: "2026-12-28T11:00:00Z", items: [{ kind: "ask", id: 5, task: 5 }, { kind: "ask", id: 6, task: 6 }] }, { cause: "pause", line: "paused", at: "2026-12-28T09:00:00Z", items: [] }],
  };
  const causes = causesOf(desk, clock);
  assert.deepEqual(causes.map((cause) => [cause.id, cause.title]), [
    ["pause", "Paused until 14:00: moving the till database"],
    ["cap:lane:shop/orders.day", "Spend cap reached: lane shop/orders spent $12.40 of its day cap of $10.00"],
    ["cap:usage.seven_day", "New runs wait at the 7-day cap"],
    ["intake:9", "Cleared: The intake fails to poll github"],
  ], "a return whose cause holds again is the cause, not a second row");
  assert.equal(causes[2].line, "Plan usage shows the 7-day window's reading, its cap, its pace and when it resets.", "the reading and the ceiling are the meters' to say");
  assert.equal(causesOf({ returned: [{ cause: "cap:usage.five_hour", line: "usage cap: five_hour at 81% of its ceiling of 80%", at: "2026-12-28T11:00:00Z", items: [] }] }, clock)[0].title, "Cleared: the 5-hour cap");
  assert.deepEqual(causes.map((cause) => cause.clears), ["The pause ends at 14:00.", "It clears when the next day begins, or once the cap is raised in the factory's files.", "It clears with a higher ceiling (`priory budget set`), a lower reading, or the end of its window.", null]);
  assert.deepEqual(causes.map(causeLine), ["1 task waits under it", "0 tasks wait under it", "1 task waits under it", "2 came back to the desk"]);
  assert.equal(causesOf({ pause: { line: "paused since 2026-12-28T10:25:00Z: budget", until: null, folded: [] } }, clock)[0].clears, "It clears with `priory unpause`.");
  assert.deepEqual(causes.map((cause) => cause.line).slice(0, 2), ["Paused since 10:25 until 14:00: moving the till database.", "Spend cap reached: lane shop/orders spent $12.40 of its day cap of $10.00; its new runs wait for the next day."], "the page says the daemon's line in its own clock, never a raw timestamp");
});

test("the rows a reader steps through are those drawn: the causes in Limits first, each group once, then the new turns", () => {
  const held = { kind: "held", id: 9, priority: "caution" };
  const lists = bandsOf([ask(1), ask(2), ask(3), held, ask(4)], [ask(4)]);
  const drawn = drawnOf(lists, "all", groupsOf(DESK), causesOf({ pause: { line: "paused since 2026-12-28T10:25:00Z: budget", folded: [] } }, clock), new Set());
  assert.deepEqual(drawn.order.map((item) => `${item.kind}:${item.id}`), ["group:implement/approve-plan", "cause:pause", "held:9", "ask:4"]);
  assert.deepEqual(drawn.bands.map((band) => band.key), ["decide", "limits"]);
  assert.deepEqual(drawnOf(lists, "stopped", new Map(), [], new Set()).bands.map((band) => band.key), ["stopped"], "a band picked on the ladder shows even when empty");
});

test("the lead takes the asks it would take now, and each other ask stays with the daemon's reason", () => {
  const deck = [ask(1, { lead: "foreman", lead_refusal: null }), ask(2, { lead: "foreman", lead_refusal: "its agent asked it at low confidence, so a person answers" }), ask(3, { lead: null, lead_refusal: null }), ask(4, { lead: "foreman", routed_to: null, pending_handover: { call: "c" } }), { kind: "blocked", id: 7 }];
  const lead = leadOf(deck);
  assert.deepEqual(lead.takes.map((item) => item.id), [1]);
  assert.equal(lead.lead, "foreman");
  assert.deepEqual(lead.stays.map(({ item, why }) => [item.id, why]), [[2, "its agent asked it at low confidence, so a person answers"], [3, "its task's trigger names no lead"], [4, "a hand-over of it is held"]]);
  assert.equal(leadOf([ask(1, { lead: "a" }), ask(2, { lead: "b" })]).lead, null, "two leads have no one name");
});

test("a hand-over of several asks says which went, which the daemon refused and why, which may still apply and which were not sent", () => {
  const titleOf = (id) => `Ask ${id}?`;
  assert.equal(handedWords({ handed: [{ id: 1 }, { id: 2 }], refused: [], unknown: [], unsent: [] }, titleOf, "foreman"), "Handed 2 to foreman.");
  assert.equal(handedWords({ handed: [{ id: 1 }], refused: [{ id: 2, status: 409, error: "ask 2 moved to revision 3." }], unknown: [{ id: 3 }], unsent: [4, 5] }, titleOf, "foreman"),
    "Handed 1 of 5 to foreman. Not handed: “Ask 2?”, ask 2 moved to revision 3. May still apply: “Ask 3?”. Check the desk before you send again. Not sent, since the daemon did not answer: “Ask 4?”, “Ask 5?”.");
});

test("while away lists the asks answered for the person, the merges and the failures, and is nothing when none happened", () => {
  const page = { since: Date.parse("2026-12-28T07:10:00Z"), items: [{ kind: "autopilot", ask: 1 }, { kind: "answer", ask: 2 }, { kind: "lead", ask: 3, by: "agent:foreman" }, { kind: "merge", pull_request: 7 }, { kind: "seen" }], failures: [{ kind: "failed", task: 9 }], more: false };
  const away = awayOf(page);
  assert.deepEqual(away.answered.map((item) => item.ask), [1, 3], "the person's own answer is not one made for them");
  assert.deepEqual([away.since, away.merged.length, away.failed.length], ["2026-12-28T07:10:00.000Z", 1, 1]);
  assert.equal(awayOf({ ...page, items: [{ kind: "answer" }], failures: [] }), null);
});
