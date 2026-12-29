import { test } from "node:test";
import assert from "node:assert/strict";
import { parse } from "./md.js";
import { ASK_VIEWS, answerComments, lostComments, moveSelection, planLines, answeredBy, askGroups, commentsNote, lineAnchor, ownAskId, partComments, pickLine, pickSource, pickSpan, planBlocks, rowOf, writeComment, routedMark, routedNote, runnerOf, submitted, seenAgo, sentNote, shownGroups, snoozeShortcut, stillArmed, press, optionKey, dismissable, openAsksOf, planCut, planElsewhere, planParts, planName, planUnread, planWait, plansFirst, writeLock, writeNote, writeShown, shrunkHead, answeredAsks, confidenceNote, courseNote, askHeading, askBody, cutAt, HEADING_MAX, cardOptions, CARD_MAX, heldOf, heldUntil, holdable, threadOfAsk, twoPresses, typedOption } from "./asks.js";

const now = Date.parse("2026-11-20T12:00:00Z");
const ask = (id, fields) => ({ id, state: "open", snoozed_until: null, ...fields });

test("an ask snoozed past now leaves Open and its count, and an expired snooze does not", () => {
  const asks = [
    ask(1),
    ask(2, { snoozed_until: "2026-11-20T13:00:00Z" }),
    ask(3, { snoozed_until: "2026-11-20T11:00:00Z" }),
    ask(4, { state: "answered", answered_at: "2026-11-20T10:00:00Z" }),
    ask(5, { state: "withdrawn" }),
  ];

  const groups = askGroups(asks, now);

  assert.deepEqual(groups.open.map((each) => each.id), [1, 3]);
  assert.deepEqual(groups.snoozed.map((each) => each.id), [2]);
  assert.deepEqual(groups.answered.map((each) => each.id), [4]);
  assert.deepEqual(groups.withdrawn.map((each) => each.id), [5]);
});

test("Open and Snoozed list their asks oldest first, as the Desk does", () => {
  const asks = [
    ask(1, { since: "2026-11-20T11:20:00Z" }),
    ask(2, { since: "2026-11-20T10:00:00+01:00" }),
    ask(3, { since: "2026-11-20T11:47:00Z" }),
    ask(4, { since: "2026-11-20T11:00:00Z", snoozed_until: "2026-11-20T13:00:00Z" }),
    ask(5, { since: "2026-11-20T09:00:00Z", snoozed_until: "2026-11-20T14:00:00Z" }),
  ];

  const groups = askGroups(asks, now);

  assert.deepEqual(groups.open.map((each) => each.id), [2, 1, 3]);
  assert.deepEqual(groups.snoozed.map((each) => each.id), [5, 4]);
});

test("an open ask routed to a lead is marked with the lead, and an unrouted or answered ask is not", () => {
  assert.equal(routedMark(ask(1, { routed_to: "lead" })), "with lead");
  assert.equal(routedMark(ask(2, { routed_to: null })), null);
  assert.equal(routedMark(ask(3, { routed_to: "lead", state: "answered" })), null);
  assert.equal(routedMark({ kind: "ask", routed_to: "lead" }), "with lead");
});

test("the detail says the lead is answering and that the first answer stands", () => {
  assert.equal(routedNote(ask(1, { routed_to: "lead" })), "lead is answering. You can still answer first: the first answer stands.");
  assert.equal(routedNote(ask(2)), null);
});

test("answeredBy names a person for the CLI and the server, the lead as agent:<lead>, auto, autopilot, a session by its name, and nobody when unrecorded", () => {
  assert.deepEqual(
    ["cli", "serve", "agent:lead", "auto", "autopilot", "session:t9 8f3c2a10", null].map(answeredBy),
    ["a person", "a person", "agent:lead", "auto", "autopilot", "session t9 8f3c2a10", null],
  );
});

test("an armed command option runs on the second tap only at the revision and within the window it was armed in", () => {
  const asked = { id: 12, revision: 3 };
  const armed = { id: 12, revision: 3, text: "approve", at: now };

  assert.equal(stillArmed(armed, asked, "approve", now + 1000), true);
  assert.equal(stillArmed(armed, { ...asked, revision: 4 }, "approve", now + 1000), false);
  assert.equal(stillArmed(armed, asked, "approve", now + 4000), false);
  assert.equal(stillArmed(armed, asked, "reject", now + 1000), false);
  assert.equal(stillArmed(null, asked, "approve", now), false);
});

test("every option arms on its first tap and sends on a second tap within ARM_MS, at the revision it was armed at", () => {
  const asked = { id: 27, revision: 2, options: ["Merge", "End the task"], command: { argv: ["gh", "pr", "merge"], runs: ["Merge"] } };

  const first = press(null, asked, "End the task", now);
  assert.deepEqual(first, { arm: { id: 27, revision: 2, text: "End the task", at: now } }, "the first tap arms and sends nothing");
  assert.deepEqual(press(first.arm, asked, "End the task", now + 249), {}, "a second tap within SETTLE_MS does nothing");
  assert.deepEqual(press(first.arm, asked, "End the task", now + 250), { send: { text: "End the task", run: false } }, "a second tap after it sends at once");
  assert.deepEqual(press(first.arm, asked, "End the task", now + 3_999), { send: { text: "End the task", run: false } }, "the second tap sends at once");
  assert.deepEqual(press(first.arm, asked, "End the task", now + 4_000), { arm: { id: 27, revision: 2, text: "End the task", at: now + 4_000 } }, "a tap after ARM_MS arms again");
  assert.deepEqual(press(first.arm, asked, "Merge", now + 1_000), { arm: { id: 27, revision: 2, text: "Merge", at: now + 1_000 } }, "a tap on another option moves the arm");
  assert.deepEqual(press(first.arm, { ...asked, revision: 3 }, "End the task", now + 10), { arm: { id: 27, revision: 3, text: "End the task", at: now + 10 } }, "a new revision drops the arm");

  const merge = press(null, asked, "Merge", now);
  assert.deepEqual(press(merge.arm, asked, "Merge", now + 500), { send: { text: "Merge", run: true } }, "a command option runs its command on the second tap");
  const outside = { ...asked, command: "gh pr merge 7" };
  assert.deepEqual(press(press(null, outside, "Merge", now).arm, outside, "Merge", now + 300), { send: { text: "Merge", run: false } }, "an outside ask's command never runs");
});

test("keys 1 to 9 pick an option, and a held key's repeats pick nothing", () => {
  assert.equal(optionKey({ key: "2", repeat: false }), 1);
  assert.equal(optionKey({ key: "9" }), 8);
  assert.equal(optionKey({ key: "2", repeat: true }), null, "the OS key repeat must not send the armed option");
  assert.equal(optionKey({ key: "0" }), null);
  assert.equal(optionKey({ key: "j" }), null);
});

test("each saved view lists its own groups: Open leaves snoozed asks out and Snoozed lists only them", () => {
  assert.deepEqual(ASK_VIEWS, ["open", "snoozed", "answered", "all"]);
  assert.deepEqual(shownGroups("open"), ["open"]);
  assert.deepEqual(shownGroups("snoozed"), ["snoozed"]);
  assert.deepEqual(shownGroups("answered"), ["answered"]);
  assert.deepEqual(shownGroups("all"), ["open", "snoozed", "answered", "withdrawn"]);
});

test("the S key snoozes an open ask of a task for 1 h, and nothing else", () => {
  const open = ask(1, { task: 7 });
  assert.deepEqual(snoozeShortcut(open, now), { kind: "ask", id: 1, for: "1h" });
  assert.equal(snoozeShortcut(ask(2, { task: null }), now), null);
  assert.equal(snoozeShortcut(ask(3, { task: 7, snoozed_until: "2026-11-20T13:00:00Z" }), now), null);
  assert.deepEqual(snoozeShortcut(ask(4, { task: 7, snoozed_until: "2026-11-20T11:00:00Z" }), now), { kind: "ask", id: 4, for: "1h" });
  assert.equal(snoozeShortcut(ask(5, { task: 7, state: "answered" }), now), null);
  assert.equal(snoozeShortcut(undefined, now), null);
});

test("a refused ask write says why, and a 504 or a dropped connection says to check the ask before sending again", () => {
  const ago = () => "5 min";
  const fresh = (fields) => ({ ask: { id: 1, revision: 3, ...fields } });
  assert.equal(writeNote(409, fresh({ state: "open" }), ago), "The question changed. Read revision 3 and answer again.");
  assert.equal(writeNote(409, fresh({ state: "answered", answer: "left", answered_at: "x" }), ago), "Already answered 5 min ago: left.");
  assert.equal(writeNote(409, fresh({ state: "withdrawn", withdrawn_why: "done" }), ago), "Withdrawn: done.");
  assert.match(writeNote(503, {}, ago), /no priory daemon runs beside this server/);
  for (const status of [504, 0]) assert.equal(writeNote(status, {}, ago), "The connection dropped before Priory confirmed this. It may be stored: send it again, and it is stored once.");
  assert.equal(writeNote(422, { error: "no such option" }, ago), "Could not send: no such option.");
  assert.equal(writeNote(500, {}, ago), "Could not send: the server answered 500.");
});

test("a step's ask offers no dismissal; an agent's ask does", () => {
  assert.equal(dismissable(ask(1, { dismissable: false })), false);
  assert.equal(dismissable(ask(2, { dismissable: true })), true);
  assert.equal(dismissable(ask(3)), true);
});

test("another runner's ask names its runner, and this runner's ask names none", () => {
  assert.equal(runnerOf(ask("desktop:12", { runner: "desktop", last_seen: null, submissions: [] })), "desktop");
  assert.equal(runnerOf(ask(7, { runner: "workstation" })), null);
  assert.equal(runnerOf(ask(8)), null);
});

test("another runner's ask says when its runner was last seen once that is over 3 minutes ago", () => {
  const ago = (iso) => `${Math.round((now - Date.parse(iso)) / 60000)} min`;
  const remote = (last_seen) => ask("desktop:12", { runner: "desktop", last_seen, submissions: [] });
  assert.equal(seenAgo(remote("2026-11-20T11:20:00Z"), now, ago), "last seen 40 min ago");
  assert.equal(seenAgo(remote("2026-11-20T11:58:00Z"), now, ago), null);
  assert.equal(seenAgo(remote(null), now, ago), "never seen");
  assert.equal(seenAgo(ask(7, { runner: "workstation" }), now, ago), null);
});

test("another runner's ask says what became of its latest submission until its runner applies it", () => {
  const sent = (submission) => ask("laptop:3", { runner: "laptop", last_seen: null, submissions: [{ verb: "answer", text: "rejected", outcome: "refused", why: "stale" }, submission] });
  const pending = { verb: "answer", text: "approved", outcome: null, why: null };
  assert.deepEqual(sentNote(sent(pending)), { text: "Sent to laptop: approved", refused: false });
  assert.deepEqual(sentNote(sent({ ...pending, verb: "dismiss", text: null })), { text: "Dismiss sent to laptop", refused: false });
  assert.deepEqual(sentNote(sent({ ...pending, outcome: "refused", why: "ask 3 is answered" })), { text: "laptop refused approved: ask 3 is answered", refused: true });
  assert.deepEqual(sentNote(sent({ ...pending, verb: "dismiss", text: null, outcome: "refused", why: "ask 3 is answered" })), { text: "laptop refused the dismiss: ask 3 is answered", refused: true });
  assert.equal(sentNote(sent({ ...pending, outcome: "answered" })), null);
  assert.equal(sentNote(ask("laptop:4", { runner: "laptop", submissions: [] })), null);
  assert.equal(sentNote(ask(7)), null);
});

test("a write to another runner's ask that could not reach the log says nothing was sent, in the server's words", () => {
  const remote = ask("desktop:12", { runner: "desktop", submissions: [] });
  const body = { error: "the log is unreachable: connection refused. Nothing was sent: try again" };
  assert.equal(writeNote(503, body, () => "", remote), "Could not send: the log is unreachable: connection refused. Nothing was sent: try again.");
  assert.match(writeNote(503, body, () => "", ask(7)), /no priory daemon runs beside this server/);
});

test("the S key snoozes no ask of another runner, whose task is a task of that runner", () => {
  assert.equal(snoozeShortcut(ask("desktop:12", { task: 4, runner: "desktop", submissions: [] }), now), null);
});

test("each answer and dismiss sent to another runner's ask is a history row with its runner, its outcome and when it was sent", () => {
  const remote = ask("laptop:3", { runner: "laptop", submissions: [
    { submission: "s1", verb: "answer", revision: 1, text: "rejected", sent: "2026-11-20T11:00:00Z", outcome: "refused", why: "ask 3 is at revision 2", applied: "2026-11-20T11:01:00Z" },
    { submission: "s2", verb: "answer", revision: 2, text: "approved", sent: "2026-11-20T11:10:00Z", outcome: "answered", why: null, applied: "2026-11-20T11:11:00Z" },
    { submission: "s3", verb: "dismiss", revision: 2, text: null, sent: "2026-11-20T11:20:00Z", outcome: "dismissed", why: null, applied: "2026-11-20T11:21:00Z" },
    { submission: "s4", verb: "answer", revision: 2, text: "merge", sent: "2026-11-20T11:30:00Z", outcome: null, why: null, applied: null },
  ] });
  assert.deepEqual(submitted(remote), [
    { tile: "refused", text: "Sent rejected to laptop for revision 1. laptop refused it: ask 3 is at revision 2", at: "2026-11-20T11:00:00Z" },
    { tile: "answered", text: "Sent approved to laptop for revision 2. laptop applied it", at: "2026-11-20T11:10:00Z" },
    { tile: "withdrawn", text: "Sent the dismiss to laptop for revision 2. laptop applied it", at: "2026-11-20T11:20:00Z" },
    { tile: "queued", text: "Sent merge to laptop for revision 2. Not applied yet", at: "2026-11-20T11:30:00Z" },
  ]);
  assert.deepEqual(submitted(ask(7)), []);
});

test("a task page lists its task's open asks, snoozed ones too, oldest first", () => {
  const asks = [
    { id: 4, task: 7, state: "open", since: "2026-11-20T11:00:00Z" },
    { id: 3, task: 7, state: "open", since: "2026-11-20T09:00:00Z", snoozed_until: "2026-11-21T09:00:00Z" },
    { id: 2, task: 7, state: "answered", since: "2026-11-20T08:00:00Z" },
    { id: 1, task: 8, state: "open", since: "2026-11-20T07:00:00Z" },
  ];
  assert.deepEqual(openAsksOf(asks, { id: 7 }).map((ask) => ask.id), [3, 4]);
  assert.deepEqual(openAsksOf(asks, { id: 9 }), []);
});

test("a task page lists the open ask its task's held result shares with another task", () => {
  const asks = [{ id: "gate-1-1", task: 1, state: "open", since: "2026-11-20T09:00:00Z" }];
  assert.deepEqual(openAsksOf(asks, { id: 2, asks: [{ id: "gate-1-1" }] }).map((ask) => ask.id), ["gate-1-1"]);
});

test("a task page leaves out another runner's ask on a task of the same id", () => {
  const asks = [
    { id: 5, task: 4, runner: "desk", state: "open", since: "2026-11-20T10:00:00Z" },
    { id: "laptop:2", task: 4, runner: "laptop", state: "open", since: "2026-11-20T09:00:00Z", submissions: [] },
  ];
  assert.deepEqual(openAsksOf(asks, { id: 4 }).map((ask) => ask.id), [5]);
});

test("the shrunk header names the heading, the title before the question, over the task key, step and revision", () => {
  assert.deepEqual(shrunkHead({ key: "linear:ENG-212", step: "approve-pr", revision: 2, title: "Open the pull request", question: "Open the pull request for ENG-212?" }), { question: "Open the pull request", place: "ENG-212, approve-pr, revision 2" });
  assert.deepEqual(shrunkHead({ key: null, step: "deploy", revision: 1, title: "Deploy", question: null }), { question: "Deploy", place: "deploy, revision 1" });
});

// Three answered asks of task 4 as `/api/tasks/4` lists them, oldest first, and one of task 5.
const answered = [
  { id: 41, task: 4, state: "answered", title: "Keep the full response for clients without a cursor", question: "When a client sends no cursor, should GET /orders return every order, as today, or the first page?",
    answer: "every order, as today", recommendation: "every order, as today", answered_by: "auto", answered_at: "2026-11-20T11:22:00Z", confidence: "high",
    rationale: "The brief asks for it in so many words.", tradeoff: "Large merchants keep timing out." },
  { id: 42, task: 4, state: "answered", title: "Name the cursor parameter", question: "after or cursor?", answer: "after", recommendation: "after",
    answered_by: "session:7f3c2a", answered_at: "2026-11-20T11:00:00Z", confidence: "medium", rationale: "The invoices endpoint already uses after.", tradeoff: null },
  { id: 43, task: 4, state: "answered", title: null, question: "Pick the default page size", answer: "40", recommendation: "50",
    answered_by: "serve", answered_at: "2026-11-20T10:00:00Z", confidence: null, rationale: null, tradeoff: null },
  { id: 44, task: 4, state: "open", question: "Choose the pagination cursor", since: "2026-11-20T11:20:00Z" },
  { id: 45, task: 5, state: "answered", question: "Other task", answer: "yes", answered_by: "cli", answered_at: "2026-11-20T11:50:00Z" },
];

test("a task page lists its task's answered asks, newest answer first, and leaves out open ones and other tasks'", () => {
  assert.deepEqual(answeredAsks([...answered].reverse(), 4).map((row) => row.id), [41, 42, 43]);
  assert.deepEqual(answeredAsks(answered, 9), []);
  assert.deepEqual(answeredAsks([{ ...answered[0], runner: "laptop", submissions: [] }], 4), []);
});

test("each answered ask says who answered: auto, a session by its name, an agent, or a person", () => {
  const rows = answeredAsks([...answered, { ...answered[2], id: 46, answered_by: "agent:lead", answered_at: "2026-11-20T09:00:00Z" },
    { ...answered[2], id: 47, answered_by: null, answered_at: "2026-11-20T08:00:00Z" }], 4);
  assert.deepEqual(rows.map((row) => [row.id, row.answerer, row.by]), [
    [41, "auto", "auto"], [42, "session", "session 7f3c2a"], [43, "person", "a person"], [46, "agent", "agent:lead"], [47, null, null],
  ]);
});

test("an answered ask carries its answer, confidence as bars, rationale, trade-off, question, and the recommendation only when another option won", () => {
  const [auto, session, person] = answeredAsks(answered, 4);
  assert.deepEqual(auto, {
    id: 41, title: "Keep the full response for clients without a cursor", question: answered[0].question, answer: "every order, as today", redirected: false,
    at: "2026-11-20T11:22:00Z", answerer: "auto", by: "auto", confidence: "high", bars: 3,
    rationale: "The brief asks for it in so many words.", why: null, tradeoff: "Large merchants keep timing out.", recommended: null,
  });
  assert.deepEqual([session.title, session.bars, session.rationale], ["Name the cursor parameter", 2, "The invoices endpoint already uses after."]);
  assert.deepEqual([person.title, person.confidence, person.bars, person.recommended], ["Pick the default page size", null, 0, "50"]);
});

test("an auto answer's confidence says it is the agent's own, and the level the task answers at", () => {
  assert.equal(confidenceNote("high"), "confidence, the agent's own. The task answers at high and above.");
  assert.equal(confidenceNote("medium"), "confidence, the agent's own. The task answers at medium and above.");
  assert.equal(confidenceNote(null), "confidence, the agent's own.");
  assert.equal(courseNote("auto", "high"), "The first answer stands. To change course, tell the agent.");
  assert.equal(courseNote("autopilot", "high"), "Until the agent gets it, priory answer replaces it. After that, tell the agent.");
  assert.equal(courseNote("autopilot", null), "To change course, cancel the task, then revive it at the plan's step.");
});

// An approval step's ask as a person's desk showed it on 2026-11-23: no title, and a 12-line question.
const LONG = [
  "approve-implementation: Plan: /home/sam/factory/plans/ENG-2434-plan.md. Only apps/admin-api/src/mcp/routes.ts changes.",
  "The route table gains one entry for the export tool, behind the existing admin guard.",
  "No migration: the export reads the tables the list tools already read.",
  "Tests: apps/admin-api/test/mcp/routes.test.ts adds a case for the guard and one for the export.",
  "The plan leaves the client untouched; the next step regenerates its types.",
  "Risk: the guard is shared with the list tools, so a mistake there would expose them too.",
  "I checked https://github.com/acme/app/pull/812, which added the guard, for its tests.",
  "They cover an admin and a viewer; the export adds a third case for a revoked token.",
  "The change is about 40 lines with tests.",
  "Approve to start the implementation run, or revise to send the plan back.",
  "Reject drops the task.",
  "Nothing else waits on this answer.",
].join("\n");
const untitled = { id: 9, key: "linear:ENG-2434", step: "approve-implementation", revision: 1, title: null, question: LONG };

test("an untitled ask with a 12-line question takes a short heading, and its body keeps the whole question", () => {
  assert.equal(LONG.split("\n").length, 12);
  assert.equal(askHeading(untitled), "ENG-2434 asks at approve-implementation");
  assert.equal(askBody(untitled), LONG);
  assert.equal(shrunkHead(untitled).question, "ENG-2434 asks at approve-implementation");
  const answered = { ...untitled, task: 4, state: "answered", answer: "Approve", answered_at: "2026-11-23T09:00:00Z" };
  assert.equal(answeredAsks([answered], 4)[0].title, "ENG-2434 asks at approve-implementation");
});

test("an ask without a task takes its question's first sentence, cut at a word to about 80 characters", () => {
  const outside = { id: 10, key: null, step: null, title: null, question: LONG.replace(/^[^\n]*/, "The plan at /home/sam/factory/plans/ENG-2434-plan.md changes only apps/admin-api/src/mcp/routes.ts and its test.") };
  const heading = askHeading(outside);
  assert.equal(heading, "The plan at /home/sam/factory/plans/ENG-2434-plan.md changes only…");
  assert.ok(heading.length <= HEADING_MAX + 1);
  assert.equal(askHeading({ ...outside, step: "review" }).startsWith("review: The plan at "), true);
  assert.equal(cutAt("one two three", 9), "one two…");
  assert.equal(cutAt("short", 9), "short");
});

test("a title, or a question of one short line, is the heading itself, and the body adds no copy of it", () => {
  assert.equal(askHeading({ ...untitled, title: "Approve the ENG-2434 plan?" }), "Approve the ENG-2434 plan?");
  assert.equal(askBody({ ...untitled, title: "Approve the ENG-2434 plan?" }), LONG);
  const short = { ...untitled, question: "Merge #212 into main? Checks are green at a1f3c9e." };
  assert.equal(askHeading(short), short.question);
  assert.equal(askBody(short), null);
});

test("only an open ask that approves a plan leads with it", () => {
  const ask = { id: 4, state: "open", kind: "step", approves_plan: true };
  assert.equal(plansFirst(ask), true);
  assert.equal(plansFirst({ ...ask, approves_plan: false }), false, "a merge, deploy or debate ask");
  assert.equal(plansFirst({ ...ask, state: "answered" }), false);
  assert.equal(plansFirst({ ...ask, runner: "desktop", submissions: [] }), false, "an older runner posted no plan");
  assert.equal(plansFirst({ ...ask, runner: "desktop", submissions: [], plan_file: { revision: 1 } }), true, "a plan posted with the ask");
});

test("another runner's approval ask is locked until it carries the plan of its own revision", () => {
  const ask = { id: "desktop:4", revision: 2, state: "open", approves_plan: true, runner: "desktop", submissions: [] };
  const posted = (revision) => ({ ...ask, plan_file: { ask: 4, revision, step: "plan", run: 9, files: [{ path: "/w/.priory/plan.md", text: "P", truncated: false }] } });
  assert.equal(planUnread(posted(2), undefined), false);
  assert.equal(planUnread(posted(1), undefined), true, "a plan of an earlier revision");
  assert.equal(planUnread(ask, undefined), false, "an older runner's ask is not held for a plan it cannot send");
  const cut = posted(2);
  cut.plan_file.files[0].truncated = true;
  assert.equal(planCut(cut, undefined), "The plan is cut at 64 KB. Read the rest at /w/.priory/plan.md before you answer.", "a view with no task reads the ask's own plan");
});

test("an ask whose asker attached a plan is locked until it carries the plan of its own revision, whatever its task shows", () => {
  const attached = (revision) => ({ ask: "cache.ship", revision, step: null, run: null, files: [{ path: "/work/plan.md", text: "P", truncated: false }] });
  const outside = { id: "cache.ship", task: null, revision: 2, state: "open", approves_plan: true, plan_file: attached(2) };
  assert.equal(planUnread(outside, undefined), false);
  assert.equal(planUnread({ ...outside, plan_file: attached(1) }, undefined), true, "a plan of an earlier revision");
  const run = { id: 7, task: 3, revision: 1, state: "open", approves_plan: true, plan_file: { ...attached(1), ask: 7 } };
  const stepPlan = { plan_file: { ask: 5, revision: 1, step: "plan", run: 2, files: [] } };
  assert.equal(planUnread(run, stepPlan), false, "a run's ask waits for its own plan, not its task's");
  assert.equal(planUnread({ ...run, plan_file: { ...run.plan_file, revision: 0 } }, { plan_file: { ...stepPlan.plan_file, ask: 7 } }), true);
  const cut = { ...outside, plan_file: attached(2) };
  cut.plan_file.files[0].truncated = true;
  assert.equal(planCut(cut, undefined), "The plan is cut at 64 KB. Read the rest at /work/plan.md before you answer.");
});

test("an older runner's approval ask says its plan is on that runner's view", () => {
  const ask = { id: "desktop:4", revision: 1, state: "open", approves_plan: true, runner: "desktop", submissions: [] };
  assert.equal(planElsewhere(ask), "The plan this ask approves is on desktop's view.");
  assert.equal(planElsewhere({ ...ask, plan_file: null }), null, "a runner that posts plans");
  assert.equal(planElsewhere({ ...ask, state: "answered" }), null);
  assert.equal(planElsewhere({ ...ask, runner: undefined, submissions: undefined }), null, "this runner's own ask");
});

test("an approving ask is locked until its task was read with the plan of its own revision", () => {
  const ask = { id: 4, revision: 2, state: "open", approves_plan: true };
  const plan = (ask, revision) => ({ plan_file: { ask, revision, step: "groom", run: 9, files: [{ path: null, text: "D1", truncated: false }] } });
  assert.equal(planUnread(ask, null), true);
  assert.equal(planUnread(ask, { plan_file: null }), true);
  assert.equal(planUnread(ask, plan(3, 2)), true, "an earlier ask's plan");
  assert.equal(planUnread(ask, plan(4, 2)), false);
  assert.equal(planUnread({ ...ask, revision: 3 }, plan(4, 2)), true, "the kept body of a re-raised ask");
  assert.equal(planUnread({ ...ask, approves_plan: false }, null), false);
  const folded = plan(4, 2);
  folded.plan_file.files[0].text = ":::details[Why not an offset]\nRows move.\n:::";
  assert.equal(planUnread(ask, folded), false, "a closed details part never holds the answer");
});

test("a plan lists each file it holds, else its result", () => {
  const files = [{ path: "/w/7/.priory/plan.md", text: "P", truncated: false }, { path: "/w/7/.priory/brief.md", text: "B", truncated: false }];
  assert.deepEqual(planParts({ files }).map(({ from, text }) => [from, text]), [[".priory/plan.md", "P"], [".priory/brief.md", "B"]]);
  assert.equal(planParts({ step: "groom", run: 9, files: [{ path: null, text: "S" }] })[0].from, "groom, run 9");
});

test("a cut plan says so beside the options, with each cut file", () => {
  const ask = { id: 4, revision: 2, state: "open", approves_plan: true };
  const read = (...truncated) => ({ plan_file: { ask: 4, revision: 2, files: truncated.map((cut, i) => ({ path: `/w/${i}`, text: "", truncated: cut })) } });
  assert.equal(planCut(ask, read(false, true)), "The plan is cut at 64 KB. Read the rest at /w/1 before you answer.");
  assert.equal(planCut(ask, read(true, true)), "The plan is cut at 64 KB. Read the rest at /w/0 and /w/1 before you answer.");
  assert.equal(planCut(ask, read(false)), null);
  assert.equal(planCut(ask, null), null);
});

test("an ask's locked options say why", () => {
  assert.equal(planWait({ revision: 2 }, null), "Reading the plan of revision 2 before you answer.");
  assert.equal(planWait({ revision: 2 }, "timed out"), "Could not read the plan: timed out. It must load before you answer.");
});

test("a plan file is named from its worktree", () => {
  assert.equal(planName("/home/me/worktrees/acme/shop/7/.priory/brief.md"), ".priory/brief.md");
  assert.equal(planName("/srv/work/cache/docs/plan.md"), "plan.md", "an attached file outside .priory");
});

test("Write waits for the plan as the options do, and a form opened before a new revision neither shows nor sends", () => {
  const ask = { id: 4, revision: 2, state: "open", approves_plan: true };
  const lock = (task) => (planUnread(ask, task) ? "plan" : null);
  const read = (revision) => ({ plan_file: { ask: 4, revision, step: "groom", run: 9, files: [] } });
  assert.equal(writeShown(false, lock(null), false), "disabled");
  assert.equal(writeShown(true, lock(read(1)), false), "disabled", "the form opened on revision 1");
  assert.equal(writeShown(true, "offline", false), "disabled");
  assert.equal(writeShown(false, lock(read(2)), false), "button");
  assert.equal(writeShown(true, lock(read(2)), false), "form");
  assert.equal(writeShown(false, null, true), "disabled", "an answer is on its way");
});

test("Write is disabled on an ask that takes only a choice, and shows on one that takes text or does not say", () => {
  const choice = ask(5, { takes_text: false });
  assert.equal(writeLock(choice, null), "choice");
  assert.equal(writeShown(false, writeLock(choice, null), false), "disabled");
  assert.equal(writeShown(true, writeLock(choice, null), false), "disabled", "a form opened before the field came neither shows nor sends");
  assert.equal(writeLock(choice, "offline"), "offline", "the options' lock says why first");
  assert.equal(writeShown(false, writeLock(ask(6, { takes_text: true }), null), false), "button");
  assert.equal(writeShown(true, writeLock(ask(7), null), false), "form", "an older daemon lists no field");
});

const PART = { path: "/w/7/.priory/plan.md", text: "# Plan\n- a table\n- a bump\nRun tests locally." };

test("a source line picked while the plan parses keeps the source lines once its tree is ready", () => {
  assert.deepEqual(pickSource({ selected: null, raw: false }, 4, true), { selected: { from: 4, to: 4 }, raw: true });
  assert.deepEqual(pickSource({ selected: null, raw: false }, 4, false), { selected: { from: 4, to: 4 }, raw: false }, "Source lines chosen after the parse stay a choice");
  assert.deepEqual(pickSource({ selected: { from: 4, to: 4 }, raw: true }, 4, false), { selected: null, raw: true });
});

test("selecting plan lines starts, extends and clears a range, and anchors it with its quote", () => {
  let selected = pickLine(null, 3);
  assert.deepEqual(selected, { from: 3, to: 3 });
  selected = pickLine(selected, 2);
  assert.deepEqual(lineAnchor(PART, selected.from, selected.to), { file: "/w/7/.priory/plan.md", first: 2, last: 3, quote: "- a table\n- a bump" });
  assert.equal(pickLine(selected, 2), null, "a tap on a selected line clears it");
  assert.deepEqual(lineAnchor({ path: null, text: "only" }, 1, 1), { file: null, first: 1, last: 1, quote: "only" });
});

const PLAN = { path: "/w/7/.priory/plan.md", text: "# Plan\n\n- [ ] D1. A cursor\n  - nested\n- [ ] D2. 24 a page\n\n| File | Change |\n| --- | --- |\n| a.rs | add |\n| b.rs | drop |\n\nRisk: a rebuild.\n" };

test("a rendered plan is one row per block and per top-level item, each with its source lines", () => {
  const rows = planBlocks(parse(PLAN.text).tree);
  assert.deepEqual(rows.map(({ node, at, first, last }) => [node.type, at, first, last]), [
    ["heading", undefined, 1, 1],
    ["listItem", 0, 3, 4],
    ["listItem", 1, 5, 5],
    ["table", undefined, 7, 10],
    ["paragraph", undefined, 12, 12],
  ]);
  assert.deepEqual([1, 2, 4, 6, 9, 11, 12, 13].map((line) => rowOf(rows, line)), [0, 0, 1, 2, 3, 3, 4, 4], "a blank line belongs to the row above");
});

test("a comment on a heading, an item or a table row anchors to the same lines as one on those source lines", () => {
  const table = planBlocks(parse(PLAN.text).tree)[3].node;
  for (const [first, last] of [[1, 1], [3, 4], [table.children[1].position.start.line, table.children[1].position.end.line]]) {
    const block = pickSpan(null, first, last);
    const lines = first === last ? pickLine(null, first) : pickLine(pickLine(null, first), last);
    assert.deepEqual(lineAnchor(PLAN, block.from, block.to), lineAnchor(PLAN, lines.from, lines.to));
  }
  assert.deepEqual(lineAnchor(PLAN, 9, 9), { file: PLAN.path, first: 9, last: 9, quote: "| a.rs | add |" });
});

test("a tap on a block's number selects its lines, another extends the range, and one inside clears it", () => {
  let selected = pickSpan(null, 3, 4);
  assert.deepEqual(selected, { from: 3, to: 4 });
  selected = pickSpan(selected, 9, 9);
  assert.deepEqual(selected, { from: 3, to: 9 });
  assert.deepEqual(pickSpan(selected, 1, 1), { from: 1, to: 9 });
  assert.equal(pickSpan(selected, 5, 5), null);
  assert.deepEqual(pickSpan(pickLine(null, 4), 5, 5), { from: 4, to: 5 }, "a range of source lines extends to a block");
});

test("a selection held over a new revision follows its quote, and is dropped when the quote is gone or repeats", () => {
  const held = { from: 3, to: 4, quote: "- [ ] D1. A cursor\n  - nested" };
  assert.deepEqual(moveSelection(PLAN, held), { from: 3, to: 4 }, "its lines still hold the quote");
  assert.deepEqual(moveSelection({ ...PLAN, text: `# Intro\n\n${PLAN.text}` }, held), { from: 5, to: 6 }, "the quote moved two lines down");
  assert.equal(moveSelection({ ...PLAN, text: PLAN.text.replace("A cursor", "An offset") }, held), null, "the quote is gone");
  assert.equal(moveSelection({ ...PLAN, text: `- [ ] D1. A cursor\n  - nested\n${PLAN.text.slice(7)}` }, held), null, "the quote now repeats");
  assert.deepEqual(moveSelection({ ...PLAN, text: PLAN.text.replace("# Plan", "# Plan, revised") }, { from: 1, to: 1, quote: "# Plan" }), null);
  const payments = "# Plan\n\n## Payments\n\n- [ ] add a cache\n- [ ] add a log\n- [ ] add a test";
  const added = payments.replace("## Payments", "## Orders\n\n- [ ] add a cache\n- [ ] add a log\n- [ ] add a test\n\n## Payments");
  assert.equal(planLines({ text: payments })[6], "- [ ] add a test");
  assert.equal(planLines({ text: added })[6], "- [ ] add a test", "line 7 now holds the same text under Orders");
  assert.equal(moveSelection({ text: added }, { from: 7, to: 7, quote: "- [ ] add a test" }), null, "its old line holding the text is not enough while the text repeats");
});

test("posting a comment sends the anchor on the ask's revision, and a 409 names the new revision", async () => {
  const sent = [];
  const ask = { id: 4, revision: 2, state: "open" };
  const anchor = lineAnchor(PART, 2, 3);
  const ok = async (path, body) => (sent.push([path, body]), { status: 200, body: { ok: "comment 1" } });
  assert.equal(await writeComment(ok, ask, { anchor, body: "Why a table?" }, String), null);
  assert.equal(await writeComment(ok, ask, { remove: 1 }, String), null);
  assert.deepEqual(sent.map(([path, { call, ...body }]) => [path, body, typeof call]), [
    ["/api/asks/4/comments", { revision: 2, file: "/w/7/.priory/plan.md", first: 2, last: 3, quote: "- a table\n- a bump", body: "Why a table?" }, "string"],
    ["/api/asks/4/comments/1/delete", { revision: 2 }, "string"],
  ]);
  const moved = async () => ({ status: 409, body: { error: "ask 4 is at revision 3, not 2", ask: { ...ask, revision: 3 } } });
  assert.equal(await writeComment(moved, ask, { anchor, body: "x" }, String), "The plan changed. Read revision 3; your comment was not sent.");
  const answered = async () => ({ status: 409, body: { ask: { ...ask, state: "answered", answer: "approved", answered_at: "t" } } });
  assert.equal(await writeComment(answered, ask, { anchor, body: "x" }, () => "2 min"), "Already answered 2 min ago: approved.");
});

test("a comment on lines over 4 KB is not sent, and the note points to Source lines", async () => {
  const big = { path: "/w/7/.priory/plan.md", text: `${"word ".repeat(900)}\n${"more ".repeat(100)}` };
  let posts = 0;
  const post = async () => (posts += 1, { status: 200, body: {} });
  const note = await writeComment(post, { id: 4, revision: 2, state: "open" }, { anchor: lineAnchor(big, 1, 2), body: "x" }, String);
  assert.equal(note, "These lines are over 4 KB, more than a comment can quote. Open Source lines and pick fewer lines.");
  assert.equal(posts, 0);
  assert.equal(await writeComment(post, { id: 4, revision: 2, state: "open" }, { anchor: lineAnchor(big, 2, 2), body: "x" }, String), null);
});

test("comments of the ask's revision sit under their lines, earlier ones carry or resolve by their quote", () => {
  const comment = (id, revision, first, last, quote) => ({ id, revision, file: PART.path, first, last, quote, body: `c${id}` });
  const plan = { ask: 4, comments: [comment(1, 2, 2, 3, "- a table\n- a bump"), comment(2, 1, 1, 1, "- a bump"), comment(3, 1, 5, 5, "gone"), comment(4, 3, 1, 1, "later")] };
  const { under, resolved } = partComments(plan, PART, 2);
  assert.deepEqual([...under].map(([line, all]) => [line, all.map((each) => [each.id, each.carried])]), [[3, [[1, false], [2, true]]]]);
  assert.deepEqual(resolved.map((each) => each.id), [3]);
  const task = { plan_file: plan };
  assert.equal(answerComments({ id: 4, revision: 2 }, task), 1);
  assert.equal(answerComments({ id: 5, revision: 2 }, task), 0, "another ask's plan");
  assert.equal(commentsNote(2), "2 comments go with your answer, whichever option you pick.");
  assert.equal(commentsNote(0), null);
});

test("a carried comment keeps its lines while they still hold its quote, even when the quote repeats elsewhere", () => {
  const part = { path: "p", text: "Run tests\nBuild\nRun tests" };
  const plan = { comments: [{ id: 1, revision: 1, file: "p", first: 3, last: 3, quote: "Run tests", body: "on 3" }] };
  const { under, resolved } = partComments(plan, part, 2);
  assert.deepEqual([...under].map(([line, all]) => [line, all.map((each) => each.id)]), [[3, [1]]]);
  assert.deepEqual(resolved, []);
});

test("a carried comment moves to the one place its quote now matches, and resolves as repeated when it matches more than one", () => {
  const plan = { comments: [{ id: 1, revision: 1, file: "p", first: 1, last: 1, quote: "Run tests", body: "x" }] };
  const moved = partComments(plan, { path: "p", text: "Build\nRun tests" }, 2);
  assert.deepEqual([...moved.under.keys()], [2]);
  const repeated = partComments(plan, { path: "p", text: "Build\nRun tests\nRun tests" }, 2);
  assert.deepEqual([...repeated.under.keys()], [], "no silent pick among two matches");
  assert.deepEqual(repeated.resolved.map((each) => [each.id, each.why]), [[1, "repeated"]]);
  const gone = partComments(plan, { path: "p", text: "Build" }, 2);
  assert.deepEqual(gone.resolved.map((each) => [each.id, each.why]), [[1, "gone"]]);
});

test("a carried comment on a blank line resolves as gone once the plan drops that line", () => {
  const plan = { comments: [{ id: 1, revision: 1, file: "p", first: 3, last: 3, quote: "", body: "on the blank line" }] };
  const kept = partComments(plan, { path: "p", text: "Title\nBody\n" }, 2);
  assert.deepEqual([...kept.under.keys()], [3]);
  assert.deepEqual(kept.resolved, []);
  const dropped = partComments(plan, { path: "p", text: "Title" }, 2);
  assert.deepEqual([...dropped.under.keys()], [], "no comment under a line that is not drawn");
  assert.deepEqual(dropped.resolved.map((each) => [each.id, each.why]), [[1, "gone"]]);
});

test("comments on a part the plan no longer holds are lost to every part, and listed once for the plan", () => {
  const plan = { files: [{ path: null, text: "summary" }], comments: [
    { id: 1, revision: 1, file: "/w/3/.priory/plan.md", first: 1, last: 1, quote: "a", body: "x" },
    { id: 2, revision: 1, file: null, first: 1, last: 1, quote: "summary", body: "y" },
    { id: 3, revision: 3, file: "/w/3/.priory/old.md", first: 1, last: 1, quote: "a", body: "later" },
  ] };
  assert.deepEqual(partComments(plan, plan.files[0], 2).resolved, []);
  assert.deepEqual(lostComments(plan, 2).map((each) => [each.id, each.why]), [[1, "lost"]]);
});

test("a comment whose write dropped is sent again with the same call id, and a new one with another", async () => {
  const ask = { id: "1", revision: 2 };
  const calls = [];
  const dropped = async (_, body) => (calls.push(body.call), { status: 504, body: {} });
  const note = "The connection dropped before Priory confirmed this comment. It may be stored: send it again, and it is stored once.";
  assert.equal(await writeComment(dropped, ask, { anchor: { first: 1 }, body: "z" }, String), note);
  assert.equal(await writeComment(async (path, body) => { calls.push(body.call); throw new TypeError("Failed to fetch"); }, ask, { anchor: { first: 1 }, body: "z" }, String), note);
  assert.equal(await writeComment(async (_, body) => (calls.push(body.call), { status: 200, body: {} }), ask, { anchor: { first: 1 }, body: "z" }, String), null);
  assert.equal(await writeComment(dropped, ask, { anchor: { first: 1 }, body: "z" }, String), note);
  assert.equal(calls[0], calls[1]);
  assert.equal(calls[1], calls[2]);
  assert.notEqual(calls[2], calls[3]);
});

test("the next card and a task row draw an open ask's options only for 1 to 4 options, with no command or plan to read", () => {
  const options = (n) => Array.from({ length: n }, (_, at) => `option ${at + 1}`);
  assert.equal(CARD_MAX, 4);
  assert.equal(cardOptions(ask(1, { options: options(1) })), true);
  assert.equal(cardOptions(ask(1, { options: options(4) })), true);
  assert.equal(cardOptions(ask(1, { options: options(0) })), false, "no option leaves Answer… only");
  assert.equal(cardOptions(ask(1, {})), false, "an ask with no options list leaves Answer… only");
  assert.equal(cardOptions(ask(1, { options: options(5) })), false, "5 options do not fit the card");
  assert.equal(cardOptions(ask(1, { options: options(2), command: { argv: ["make", "deploy"], runs: ["option 1"] } })), false, "a command needs reading");
  assert.equal(cardOptions(ask(1, { options: options(2), command: "make deploy" })), false, "an outside ask's command too");
  assert.equal(cardOptions(ask(1, { options: options(2), approves_plan: true })), false, "a plan must be read first");
  assert.equal(cardOptions(ask(1, { key: "batch:2026-11-25-1", options: options(2) })), false, "a batch's plan too");
  assert.equal(cardOptions(ask(1, { state: "answered", options: options(2) })), false, "an answered ask has nothing to answer");
  assert.equal(cardOptions({ id: 1, options: options(2) }), true, "a desk ask with no state is open");
  assert.equal(cardOptions(null), false);
});

test("an ask's own number is its id here, and the number after the runner for another runner's", () => {
  assert.equal(ownAskId({ id: 4 }), 4);
  assert.equal(ownAskId({ id: "laptop:4", runner: "laptop", submissions: [] }), 4);
  assert.equal(ownAskId({ id: "lap:top:12", runner: "lap:top", submissions: [] }), 12);
});

test("an answer goes out on one tap, held for Undo, unless it is irreversible, runs a command, answers a review ask or another runner's ask", () => {
  const open = ask(3, { revision: 2, options: ["go", "stop"], risk: [] });
  assert.equal(holdable(open, "go"), true);
  assert.equal(holdable({ ...open, risk: ["irreversible"] }, "go"), false);
  assert.equal(holdable({ ...open, risk: ["high"] }, "go"), true, "only irreversible risk keeps two taps");
  assert.equal(holdable({ ...open, command: { argv: ["make"], runs: ["go"] } }, "go"), false);
  assert.equal(holdable({ ...open, command: { argv: ["make"], runs: ["go"] } }, "stop"), true, "an option the command does not run");
  assert.equal(holdable({ ...open, review: true }, "go"), false);
  assert.equal(holdable({ ...open, id: "laptop:3", runner: "laptop", submissions: [] }, "go"), false);
});

test("on an irreversible ask, only the options the server lists in undoable go out on one tap", () => {
  const merge = ask(4, { revision: 1, options: ["Merge", "Wait"], risk: ["irreversible"], undoable: ["Wait"] });
  assert.equal(holdable(merge, "Wait"), true);
  assert.equal(holdable(merge, "Merge"), false);
  assert.equal(holdable(merge, null), false, "a written answer");
  const { undoable: _, ...older } = merge;
  assert.equal(holdable(older, "Wait"), false, "an older server lists none");
});

test("written words that answer an option a tap arms first take two presses of Send, and other words one", () => {
  const merge = ask(4, { revision: 1, options: ["Merge", "Wait"], risk: ["irreversible"], undoable: ["Wait"] });
  assert.equal(typedOption(merge, " merge "), "Merge");
  assert.equal(typedOption(merge, "Merge: after the release"), "Merge");
  assert.equal(typedOption(merge, "Merge:  "), null, "a colon with no note");
  assert.equal(typedOption(merge, "Merge it after the release"), null);
  assert.equal(twoPresses(merge, "merge"), true);
  assert.equal(twoPresses(merge, "Merge: after the release"), true);
  assert.equal(twoPresses(merge, "wait"), false, "an option the server holds");
  assert.equal(twoPresses(merge, "Rename the limit first."), false);
  assert.equal(twoPresses({ ...merge, risk: [] }, "merge"), false);
});

test("an ask holds its pending answer only while it is open", () => {
  const pending = { call: "c", answer: "go", by: "serve", due: "2026-11-20T12:00:05.000Z" };
  assert.equal(heldOf(ask(3, { pending })), pending);
  assert.equal(heldOf(ask(3, { pending: null })), null);
  assert.equal(heldOf(ask(3, { state: "answered", pending })), null);
});

test("an ask of a task opened from outside the app opens in its task's thread, and one opened from a list keeps its page", () => {
  assert.equal(threadOfAsk(ask(3, { task: 7 }), {}), "/tasks/7#ask-3");
  assert.equal(threadOfAsk(ask("gate-1-1", { task: 7 }), {}), "/tasks/7#ask-gate-1-1");
  assert.equal(threadOfAsk(ask(3, { task: 7 }), { list: "desk" }), null);
  assert.equal(threadOfAsk(ask("notify.go", { task: null }), {}), null, "an outside ask keeps its page");
  assert.equal(threadOfAsk(ask("laptop:3", { task: 4, runner: "laptop", submissions: [] }), {}), null, "another runner's ask keeps its page");
  assert.equal(threadOfAsk(null, {}), null);
});

test("an ask whose title is its question without the question mark is headed by the question alone", () => {
  const same = ask(3, { title: "Deploy to staging", question: "Deploy to staging?" });
  assert.equal(askHeading(same), "Deploy to staging?");
  assert.equal(askBody(same), null, "so the body does not say it again");
  const other = ask(3, { title: "Deploy?", question: "Deploy ENG-250 to staging?" });
  assert.equal(askHeading(other), "Deploy?");
  assert.equal(askBody(other), "Deploy ENG-250 to staging?");
});

test("a 304 during a hold keeps the deadline of the first read, on a list and on one ask", () => {
  const held = { ...ask(7, { revision: 1 }), pending: { call: "c", answer: "yes", left_ms: 4000 } };
  const body = { revision: 3, asks: [held] };
  const first = heldUntil(body, 10_000);
  // A 304 brings the same rows back, under a new revision, 3 s later.
  const kept = heldUntil({ ...body, revision: 4 }, 13_000);
  assert.equal(first.asks[0].pending.until, 14_000);
  assert.equal(kept.asks[0].pending.until, 14_000);
  assert.equal(heldUntil({ ...held, revision: 1 }, 13_000).pending.until, 14_000);
  const fresh = { ...held, pending: { ...held.pending, left_ms: 1000 } };
  assert.equal(heldUntil(fresh, 13_000).pending.until, 14_000, "a new read counts from its own time");
});
