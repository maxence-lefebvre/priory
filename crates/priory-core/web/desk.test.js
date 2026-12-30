import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { noteView, nextLink, onRoom, progressView, sectionInView, dueText, rowAction, actionNote, batchParts, memoryNote, memoryTag, deskBanners, autopilotView, plural, taskRepo, cardKey, deckOf, jamsOf, othersOf, cardIn, cardAfter, steadied, bandsOf, listNamed, seeable, seenBy, pipsOf, turnKind, TURN_KINDS, agentOf, landing, quietWords, commentWords, stoppedView } from "./desk.js";
import { autolink } from "./links.js";

const why = "work stopped and waits on a person";

test("the next thing opens the page that answers it", () => {
  assert.equal(nextLink({ kind: "ask", id: 42, task: 7 }), "/asks/42");
  assert.equal(nextLink({ kind: "ask", id: "deploy-check", task: null }), "/asks/deploy-check");
  for (const kind of ["blocked", "failed", "prompt", "command"]) assert.equal(nextLink({ kind, id: 3, task: 7, why }), "/tasks/7");
  assert.equal(nextLink({ kind: "report", id: 12, task: null, what: "intake: github: 502 Bad Gateway", why }), "#intake");
  assert.equal(nextLink({ kind: "report", id: 13, task: null, what: "backup: done" }), null);
  assert.equal(nextLink(null), null);
});

test("a task's progress shows its goal, each criterion as required or optional, its latest change and next action", () => {
  const progress = {
    goal: "Ship the export",
    acceptanceCriteria: [{ id: "AC1", description: "CSV opens in Excel", required: true }, { id: "AC2", description: "A progress bar", required: false }],
    latestChange: "Added the CSV writer",
    nextAction: "Wait for CI",
  };
  assert.deepEqual(progressView(progress), {
    goal: "Ship the export",
    criteria: [{ id: "AC1", description: "CSV opens in Excel", state: "Required" }, { id: "AC2", description: "A progress bar", state: "Optional" }],
    latestChange: "Added the CSV writer",
    nextAction: "Wait for CI",
  });
  assert.deepEqual(progressView({ nextAction: "Wait for CI" }), { goal: null, criteria: [], latestChange: null, nextAction: "Wait for CI" });
  assert.equal(progressView(null), null);
  assert.equal(progressView({}), null);
});

test("the chip in view is the last section whose top passed under the chip bar, or the last one at the end", () => {
  // Section tops in the scroller, a 844 px tall view of 4000 px, and a 48 px chip bar.
  const at = (scrollTop) => sectionInView({ tops: [0, 900, 1500, 2600], scrollTop, height: 844, scrollHeight: 4000, bar: 48 });
  assert.equal(at(0), 0);
  assert.equal(at(851), 0);
  assert.equal(at(852), 1);
  // Scrolled to the third section: the second's tail is still on screen, the third is lit.
  assert.equal(at(1452), 2);
  assert.equal(at(2000), 2);
  assert.equal(at(3156), 3);
  assert.equal(sectionInView({ tops: [0, 300, 500], scrollTop: 200, height: 600, scrollHeight: 800, bar: 48 }), 2);
  assert.equal(sectionInView({ tops: [], scrollTop: 0, height: 600, scrollHeight: 600, bar: 48 }), -1);
});

test("a to-do's due time reads in local time with a relative hint, and other text stays as it is", () => {
  process.env.TZ = "America/New_York";
  const now = Date.parse("2026-11-20T12:00:00Z");
  const due = (iso) => dueText(`Renew the TLS cert, due ${iso}`, now);
  assert.equal(due("2026-11-20T20:00:00Z"), "Renew the TLS cert, due today 15:00");
  assert.equal(due("2026-11-21T14:00:00Z"), "Renew the TLS cert, due tomorrow 09:00");
  assert.equal(due("2026-11-19T14:00:00Z"), "Renew the TLS cert, due yesterday 09:00");
  assert.equal(due("2026-12-01T14:00:00Z"), "Renew the TLS cert, due Dec 1, 09:00 (in 11 days)");
  assert.equal(due("2026-11-17T14:00:00Z"), "Renew the TLS cert, due Nov 17, 09:00 (3 days ago)");
  assert.equal(dueText("Renew the cert", now), "Renew the cert");
  assert.equal(dueText("Fix it, due soon", now), "Fix it, due soon");
  assert.equal(dueText("Fix it, due 2026-13-20T20:00:00Z", now), "Fix it, due 2026-13-20T20:00:00Z");
});

test("a report row reads and a held task's row releases at the revision the page drew, other rows have no action", () => {
  assert.deepEqual(rowAction({ kind: "report", id: 12, task: null, what: "backup: done" }, 40), { label: "Read", pending: "Reading…", path: "/api/inbox/12/read", body: {} });
  assert.deepEqual(rowAction({ kind: "held", id: 3, task: 7, what: "held until 2026-11-21T09:00:00Z" }, 40), { label: "Release", pending: "Releasing…", path: "/api/tasks/7/release", body: { revision: 40 } });
  for (const kind of ["blocked", "failed", "ask", "todo", "sweep"]) assert.equal(rowAction({ kind, id: 1, task: 7 }, 40), null);
});

test("a refused row action says why, and a stale revision says to read again", () => {
  assert.equal(actionNote("Release", 409, {}), "The state changed since this page loaded. Read the task again, then tap again.");
  assert.equal(actionNote("Read", 422, { error: "inbox 5 is not a report" }), "Could not read it: inbox 5 is not a report.");
  assert.equal(actionNote("Release", 500, {}), "Could not release it: the server answered 500.");
  assert.match(actionNote("Read", 503, {}), /no priory daemon runs beside this server/);
  assert.match(actionNote("Read", 504, {}), /may have applied this/);
  assert.match(actionNote("Read", 0, {}), /may have applied this/);
});

test("a batch line splits into its counts and what starts next, or keeps a line with no next whole", () => {
  assert.deepEqual(batchParts("Invoice exports: 1 merged, 2 planned. Next: task 36 starts when task 34 merges."), {
    line: "Invoice exports: 1 merged, 2 planned.",
    next: "Next: task 36 starts when task 34 merges.",
  });
  assert.deepEqual(batchParts("Invoice exports: 2 started."), { line: "Invoice exports: 2 started.", next: null });
  assert.deepEqual(batchParts("Ship Next: exports: 1 merged. Next: task 36 starts when task 34 merges."), {
    line: "Ship Next: exports: 1 merged.",
    next: "Next: task 36 starts when task 34 merges.",
  });
});

test("Up next says a queued task starts on room only while it waits for its place, not for its own reason", () => {
  for (const why of ["first in the queue", "a band above it", "queue position 4"]) assert.equal(onRoom({ kind: "queued", why }), true, why);
  assert.equal(onRoom({ kind: "queued", why: "waits for its claim to reach the log" }), false);
  assert.equal(onRoom({ kind: "held", why: "held until 2026-11-22T10:00:00Z" }), false);
});

// A `memories` desk item's candidates as `/api/desk` sends them.
const remember = { id: "c-1", name: "release-day", forget: false, text: "Wednesdays.", replaces: true, current_text: "Tuesdays." };
const fresh = { id: "c-2", name: "search-staging", forget: false, text: "Use staging-b.", replaces: false, current_text: null };
const tombstone = { id: "c-3", name: "kit-fact", forget: true, text: null, replaces: true, current_text: "In git." };

test("a memory candidate's tag says whether it replaces or forgets a memory runs get", () => {
  assert.deepEqual(
    [remember, fresh, tombstone, { ...tombstone, replaces: false }, { ...fresh, replaces: null }].map(memoryTag),
    [
      { label: "replaces a memory runs get", warn: true },
      { label: "new", warn: false },
      { label: "forgets a memory runs get", warn: true },
      { label: "forget", warn: false },
      // Unknown where the kit is not checked out: never "new".
      { label: "may replace a memory runs get", warn: true },
    ],
  );
});

test("an accept or a drop says what happened, or why it was not sent", () => {
  const ok = { ok: "release-day accepted: every runner applies it as it reads the log" };
  assert.equal(memoryNote("accept", 200, ok), "Release-day accepted: every runner applies it as it reads the log, then it leaves this list.");
  assert.equal(memoryNote("drop", 409, { error: "candidate c-1 is accepted" }), "Not sent: candidate c-1 is accepted. The list reads it again.");
  assert.equal(memoryNote("drop", 404, { error: "no memory candidate c-9" }), "Not sent: no memory candidate c-9. The list reads it again.");
  assert.equal(memoryNote("accept", 503, { error: "the log is unreachable since 10:00: try again when it is back. Nothing was sent: try again" }), "Could not send: the log is unreachable since 10:00: try again when it is back. Nothing was sent: try again.");
  assert.equal(memoryNote("accept", 0, { error: "the connection dropped" }), "The server may have sent this but did not confirm it. Check the list before you send again.");
});

test("the desk's banners say why runs wait: the pause first, then intake, reclaim and each cap reached, loud when nothing starts", () => {
  const cap = "spend cap reached: factory spent $50.10 of its day cap of $50.00; its new runs wait for the next day";
  const lane = "spend cap reached: lane core/intake spent $12.40 of its day cap of $10.00; its new runs wait for the next day";
  const reclaim = "reclaimed 14.2 GB of build output from 2 folders in the last 24 hours, last at 2026-11-23T19:00:00Z";
  const ago = () => "1 h ago";
  assert.deepEqual(deskBanners({ paused: "paused since 2026-11-22T21:40:00Z: freeze", banner: "waits for room", intake: "the intake fails", reclaim, caps: [cap, lane] }, ago), [
    { text: "paused 1 h ago: freeze", icon: "pause", intake: false, loud: true },
    { text: "the intake fails", icon: "unplug", intake: true, loud: true },
    { text: reclaim, icon: "hard-drive", intake: false, loud: false },
    { text: cap, icon: "hourglass", intake: false, loud: true },
    { text: lane, icon: "hourglass", intake: false, loud: true },
  ]);
  assert.deepEqual(deskBanners({ paused: null, banner: null, intake: null, caps: [] }, ago), []);
  const trust = "Green labels are trusted from any setter.";
  assert.deepEqual(deskBanners({ caps: [cap], keep_busy: { green: "any", lines: [] } }, ago), [
    { text: cap, icon: "hourglass", intake: false, loud: true },
    { text: trust, icon: "shield", intake: false, loud: false },
  ]);
  for (const keep_busy of [{ green: "person", lines: [] }, { green: null, lines: [] }, null]) assert.deepEqual(deskBanners({ keep_busy }, ago), []);
  // A desk cached before the fields existed has neither.
  assert.deepEqual(deskBanners({ intake: "the intake fails" }, ago), [{ text: "the intake fails", icon: "unplug", intake: true, loud: true }]);
});

test("the pause banner says when in the page's relative words, not a raw time", () => {
  const ago = (/** @type {string} */ iso) => ({ "2026-11-22T14:34:03Z": "12 min ago", "2026-11-20T08:00:00Z": "on Nov 20, 08:00" })[iso];
  const desk = {
    paused: "paused since 2026-11-20T08:00:00Z: freeze since 2026-11-19T00:00:00Z",
  };
  assert.deepEqual(deskBanners(desk, ago).map((banner) => banner.text), [
    "paused on Nov 20, 08:00: freeze since 2026-11-19T00:00:00Z",
  ]);
  // A pause without a reason ends at its time.
  assert.equal(deskBanners({ paused: "paused since 2026-11-22T14:34:03Z" }, ago)[0].text, "paused 12 min ago");
});

test("a stalled queue with no sweeper at work shows once on the Desk, as its alarm card first, with no stall banner", () => {
  const stall = { kind: "stall", id: 3, priority: "alarm", turn: { party: "you" }, what: "short of memory by 2 GB; task 4 waits for room", since: "2026-11-22T14:34:03Z" };
  const ask = { kind: "ask", id: 1, priority: "warning", turn: { party: "you" } };
  const desk = { items: [stall, ask], ranked: [stall, ask], banner: "stalled since 2026-11-22T14:34:03Z: short of memory by 2 GB; task 4 waits for room" };
  assert.deepEqual(deskBanners(desk, () => "12 min ago"), []);
  assert.deepEqual(deckOf(desk), [stall, ask]);
});

test("a count names its noun in the singular for one, else in the plural", () => {
  assert.equal(plural(1, "task"), "1 task");
  assert.equal(plural(0, "task"), "0 tasks");
  assert.equal(plural(2, "entry", "entries"), "2 entries");
});

test("a stopped row's #n links in its task's repository, and a row with no task links no #n", () => {
  const tasks = [{ id: 4, repo: "acme/shop" }, { id: 5, repo: null }];
  const rule = [{ pattern: String.raw`\B#(\d+)\b`, url: "https://github.com/{repo}/issues/$1" }];

  assert.equal(taskRepo(tasks, 4), "acme/shop");
  assert.equal(taskRepo(tasks, 5), null);
  assert.equal(taskRepo(tasks, null), null);
  assert.equal(taskRepo(undefined, 4), null);
  assert.deepEqual(autolink("checks red on #12", rule, taskRepo(tasks, 4)), [{ text: "checks red on " }, { text: "#12", url: "https://github.com/acme/shop/issues/12" }]);
  assert.deepEqual(autolink("checks red on #12", rule, taskRepo(tasks, 5)), [{ text: "checks red on #12" }]);
});

test("the ask that ranks first is the desk's first ranked ask, else its oldest, and none with no open ask", async () => {
  const { firstAsk } = await import("./desk.js");
  const items = [{ kind: "blocked", id: 3 }, { kind: "ask", id: 1 }, { kind: "ask", id: "laptop:2" }];
  assert.equal(firstAsk({ items, ranked: [{ kind: "blocked", id: 3 }, { kind: "ask", id: "laptop:2" }, { kind: "ask", id: 1 }] }), "laptop:2");
  assert.equal(firstAsk({ items, ranked: [{ kind: "blocked", id: 3 }] }), 1);
  assert.equal(firstAsk({ items }), 1);
  assert.equal(firstAsk({ items: [{ kind: "todo", id: 5 }], ranked: [{ kind: "todo", id: 5 }] }), null);
  assert.equal(firstAsk(undefined), null);
});

const PILOT = { window: 4, since: "2026-11-25T22:00:00Z", until: "2026-11-26T08:00:00Z", level: "high", lanes: [], answered: 3, left: 1 };
const TIMES = { clock: () => "08:00", ago: () => "4 min ago" };
const IDLE = { window: null, sending: false, untold: null };

test("the autopilot banner says until when, at what level and lanes, and what it did, with Turn off", () => {
  assert.deepEqual(autopilotView(PILOT, IDLE, null, TIMES), {
    words: "Autopilot is on until 08:00 (high, every lane). It answered 3 and left 1.", label: "Turn off", busy: false, error: false,
  });
  assert.equal(autopilotView({ ...PILOT, lanes: ["core/intake", "web"] }, IDLE, null, TIMES).words,
    "Autopilot is on until 08:00 (high, core/intake, web). It answered 3 and left 1.");
  assert.equal(autopilotView(null, IDLE, null, TIMES), null, "no banner while autopilot is off");
});

test("the autopilot banner waits while its off is in flight, then goes once the runners were told", () => {
  assert.deepEqual(autopilotView(PILOT, { window: null, sending: true, untold: null }, null, TIMES),
    { words: "Autopilot is on until 08:00 (high, every lane). It answered 3 and left 1.", label: "Turning off", busy: true, error: false });
  const told = { window: 4, sending: false, untold: null };
  assert.equal(autopilotView(PILOT, told, null, TIMES), null, "the window it ended hides before the desk is read again");
  assert.equal(autopilotView(null, told, null, TIMES), null);
  assert.equal(autopilotView({ ...PILOT, window: 5 }, told, null, TIMES).label, "Turn off", "a later window shows again");
});

test("an off that told no other runner keeps the banner, as an error, with Tell them again", () => {
  const untold = { window: 4, sending: false, untold: "the log is unreachable." };
  const view = { words: "Autopilot is off here, and no other runner was told: the log is unreachable.", label: "Tell them again", busy: false, error: true };
  assert.deepEqual(autopilotView(PILOT, untold, null, TIMES), view);
  assert.deepEqual(autopilotView(null, untold, null, TIMES), view);
  assert.equal(autopilotView({ ...PILOT, window: 5 }, untold, null, TIMES).label, "Turn off", "a later window replaces the error");
});

test("offline, the autopilot banner says what the last read showed and how old it is, and cannot turn it off", () => {
  assert.deepEqual(autopilotView(PILOT, IDLE, "2026-11-26T07:00:00Z", TIMES), {
    words: "Autopilot was on 4 min ago, until 08:00 (high, every lane).", label: "Turn off", busy: true, error: false,
  });
});

test("noteView gives a note's title and its text, and an older report's line as both", () => {
  const note = { kind: "report", id: 4, key: null, what: "linear-sync: x", note: { title: "3 issues moved.", text: "3 issues moved.\n\n  ENG-12 lost its assignee.\n\n\n", source: "linear-sync", key: "cli:b", runner: "runner-b" } };
  assert.deepEqual(noteView(note), { title: "3 issues moved.", text: note.note.text, key: "cli:b", runner: "runner-b", from: "from linear-sync" });
  assert.deepEqual(noteView({ kind: "report", id: 5, key: "ENG-5", what: "backup: done" }), { title: "backup: done", text: "backup: done", key: "ENG-5", runner: null, from: null });
});

test("a chain of planned holds is one Also waiting line in its oldest member's place, outside the deck", () => {
  const held = (id, task, planned) => ({ kind: "held", id, task, what: `held: until task ${task - 1} ends`, planned, turn: { party: "world" } });
  const chain = [2, 3, 4, 5, 6].map((task) => held(task, task, "cli:base"));
  const person = held(7, 7, undefined);
  const batch = { kind: "batch", id: 1, what: "Invoices: 1 planned." };
  const queue = { kind: "queue", id: 9 };
  const desk = {
    items: [batch, ...chain.slice(0, 2), person, ...chain.slice(2), queue], ranked: [person],
    planned: [{ root: "cli:base", task: 1, line: "5 tasks wait on cli:base", since: "2026-11-17T10:02:00Z", tasks: [2, 3, 4, 5, 6] }],
  };
  const others = othersOf(desk, deckOf(desk));
  assert.deepEqual(deckOf(desk), [], "a hold waits on the world, not the person");
  assert.deepEqual(others.map((item) => [item.kind, item.id]), [["batch", 1], ["planned", "cli:base"], ["held", 7]]);
  assert.deepEqual(others[1].items, chain);
  assert.deepEqual(othersOf({ items: [person] }, []), [person], "a desk with no planned field lists its held items as before");
});

const turn = (kind, id, party = "you", priority = "info") => ({ kind, id, priority, turn: { party } });

test("the deck holds every ranked turn of the person once, and an alarm unless the room clears it", () => {
  const ranked = [turn("stall", 1, "you", "alarm"), turn("ask", 4, "you", "warning"), turn("held", 5, "world"), turn("report", 6, "nobody"), turn("todo", 2), turn("ask", 4, "you", "warning"), turn("unrouted", "events"), turn("base", 8, "world", "alarm")];
  const deck = deckOf({ ranked, items: [] });
  assert.deepEqual(deck.map(cardKey), ["stall:1", "ask:4", "todo:2", "unrouted:events", "base:8"], "the server's order");
  assert.deepEqual(bandsOf(deck).all.map(cardKey), ["stall:1", "base:8", "ask:4", "todo:2", "unrouted:events"], "the bands draw it by priority");
  assert.deepEqual(deckOf(undefined), []);
  assert.equal(landing({ ranked }), "stall:1");
  assert.equal(landing({ ranked: [turn("held", 5, "world")] }), null, "a Desk with no turn of the person lands on no card");
});

test("a jam and a stall whose sweeper works are the room's: out of the deck, its count and the badge, and in what waits on others", () => {
  for (const runner of [undefined, "desktop"]) {
    const jam = { ...turn("jam", 3, "room", "alarm"), runner, title: "The queue on desktop is full: ENG-12 has waited 51 min for 4.2 GB" };
    const swept = turn("stall", 1, "room", "alarm");
    const ask = turn("ask", 4, "you", "warning");
    const desk = { ranked: [jam, swept, ask], items: [jam, swept, ask] };
    const deck = deckOf(desk);
    assert.deepEqual(deck.map(cardKey), ["ask:4"], "Shell's badge and the app icon count the deck");
    assert.deepEqual(othersOf(desk, deck).map(cardKey), ["jam:3", "stall:1"]);
    assert.deepEqual(jamsOf(desk), [jam], "Work shows it above the queue");
  }
});

test("the deck keeps the server's order, which the bands draw, so the card's place and J follow the rows the person sees", () => {
  const ranked = [turn("failed", 3, "you", "alarm"), turn("ask", 5, "you", "warning"), turn("ask", 4, "you", "warning"), turn("held", 8, "you", "caution"), turn("todo", 2), turn("report", 7)];
  const deck = deckOf({ ranked, items: [] });
  const lists = bandsOf(deck);
  assert.deepEqual(deck.map(cardKey), ["failed:3", "ask:5", "ask:4", "held:8", "todo:2", "report:7"]);
  assert.deepEqual(lists.all.map(cardKey), deck.map(cardKey), "the list draws the deck's order");
  assert.equal(cardKey(cardIn(lists.all, "ask:4").next), "held:8", "J from the third row opens the fourth");
  assert.equal(landing({ ranked }), "failed:3");
});

test("the bands hold each turn by its priority: Stopped, Decide, Limits, Anytime, each in the server's order", () => {
  const deck = [turn("failed", 3, "you", "alarm"), turn("ask", 5, "you", "warning"), turn("ask", 4, "you", "warning"), turn("held", 8, "you", "caution"), turn("todo", 2), turn("report", 7)];
  const lists = bandsOf(deck);
  assert.deepEqual(lists.bands.map((band) => [band.name, band.items.map(cardKey)]), [
    ["Stopped", ["failed:3"]], ["Decide", ["ask:5", "ask:4"]], ["Limits", ["held:8"]], ["Anytime", ["todo:2", "report:7"]],
  ]);
  assert.deepEqual(lists.decide.map(cardKey), ["ask:5", "ask:4"], "a band steps through its own rows");
});

test("a turn that came in since the person looked waits below the bands, so no row moves, and its band steps to it last", () => {
  const deck = [turn("ask", 5, "you", "warning"), turn("todo", 2), turn("failed", 3, "you", "alarm")];
  const lists = bandsOf(deck, [deck[2]]);
  assert.deepEqual(lists.bands[0].items, [], "the new alarm is not drawn above the rows the person saw");
  assert.deepEqual(lists.all.map(cardKey), ["ask:5", "todo:2", "failed:3"]);
  assert.deepEqual(lists.stopped.map(cardKey), ["failed:3"]);
});

test("the old filters' addresses open a band, and an unknown list opens none", () => {
  assert.deepEqual(["all", "stopped", "decide", "limits", "anytime", "later", "quick", "read", "nope", null].map(listNamed),
    ["all", "stopped", "decide", "limits", "anytime", "later", "decide", "decide", null, null]);
});

test("Seen takes an alarm or a warning of this runner with its mark, once, and says who saw it", () => {
  const item = { kind: "failed", id: 3, priority: "alarm", mark: "m1" };
  assert.equal(seeable(item), true);
  assert.equal(seeable({ ...item, priority: "caution" }), false, "a caution needs no Seen");
  assert.equal(seeable({ ...item, mark: undefined }), false, "an item with no mark cannot be held to what the person saw");
  assert.equal(seeable({ ...item, acknowledged_by: "me" }), false);
  assert.equal(seeable({ ...item, pending_seen: { call: "c" } }), false, "a Seen held on another device keeps its own Undo");
  assert.equal(seeable({ ...item, runner: "laptop" }), false, "another runner's ask cannot be seen yet");
  assert.deepEqual([seenBy("me"), seenBy("ines")], ["you", "ines"]);
});

test("confidence draws as three pips: high 3, medium 2, low 1, none 0", () => {
  assert.deepEqual(["high", "medium", "low", null, "unsure"].map(pipsOf), [3, 2, 1, 0, 0]);
});

test("a card keeps its place: a new turn that ranks above the open one comes after the rows the person saw, and a key that left is gone", () => {
  const seen = ["ask:4", "todo:2"];
  const { deck, fresh } = steadied([turn("stall", 1, "you", "alarm"), turn("ask", 4), turn("todo", 2)], seen);
  assert.deepEqual(deck.map(cardKey), ["ask:4", "todo:2", "stall:1"], "the open row stays first");
  assert.deepEqual(fresh.map(cardKey), ["stall:1"]);
  const card = cardIn(deck, "ask:4");
  assert.deepEqual([card.at, cardKey(card.next), card.previous], [0, "todo:2", null]);
  assert.deepEqual(steadied([turn("ask", 4)], null).deck.map(cardKey), ["ask:4"], "a first look takes the server's order");
  const gone = cardIn(deck, "ask:9");
  assert.deepEqual([gone.gone, gone.item, cardKey(gone.next)], [true, null, "ask:4"]);
});

test("after an answer the deck moves to the turn after it in the order the person saw, else the first one left", () => {
  assert.equal(cardAfter(["ask:1", "ask:2", "todo:3"], "ask:2"), "todo:3");
  assert.equal(cardAfter(["ask:1", "ask:2", "todo:3"], "todo:3"), "ask:1");
  assert.equal(cardAfter(["ask:1"], "ask:1"), null);
  assert.equal(cardAfter(["ask:1", "ask:2"], "ask:9"), "ask:1", "a card that was not listed moves to the first");
});

test("a quiet Desk counts the tasks with agents or the world, and the last answer a person sent", () => {
  const tasks = [{ turn: { party: "agent" } }, { turn: { party: "world" } }, { turn: { party: "you" } }, {}];
  const asks = [
    { state: "answered", answered_at: "2026-11-25T09:00:00Z", answered_by: "serve" },
    { state: "answered", answered_at: "2026-11-25T10:00:00Z", answered_by: "autopilot" },
    { state: "answered", answered_at: "2026-11-25T08:00:00Z", answered_by: "cli" },
  ];
  assert.deepEqual(quietWords(tasks, asks), { elsewhere: "2 tasks are with agents or the world.", last: "2026-11-25T09:00:00Z" });
  assert.deepEqual(quietWords([], []), { elsewhere: null, last: null });
});

// Open task and Read sit in one row of `.acts`, centred: a top margin on Read's `.task-acts` drops it by half.
test("an open note's Read lines up with Open task", () => {
  const css = readFileSync(new URL("./app.css", import.meta.url), "utf8");
  const rules = [...css.matchAll(/([^{}]+)\{([^}]*)\}/g)].map(([, selector, body]) => [selector.trim(), body]);
  const last = rules.filter(([selector, body]) => /^\.note-sheet \.task-acts$/.test(selector) && /margin/.test(body)).at(-1);
  assert.ok(last, "no rule sets the margin of the note's actions");
  assert.match(last[1], /margin:\s*0;/);
  assert.ok(rules.findIndex(([selector]) => selector === ".task-acts") < rules.indexOf(last), "it comes after the rule that adds the margin");
});

// On a phone, a press on Send moves the focus from the field to Send: the tab bar must stay hidden
// for the whole form, or it comes back under the finger and moves Send before the tap lands.
test("the tab bar gives its room to the keyboard while the card's answer form has the focus, Send included", () => {
  const css = readFileSync(new URL("./app.css", import.meta.url), "utf8");
  const rules = [...css.replace(/\/\*[^]*?\*\//g, "").matchAll(/([^{}]+)\{([^}]*)\}/g)].map(([, selector, body]) => [selector.trim(), body.trim()]);
  const hides = rules.filter(([selector, body]) => selector.endsWith(".tabbar") && selector.includes(".writeform") && body === "display: none;").map(([selector]) => selector);
  assert.deepEqual(hides, [":root:has(.card .writeform:focus-within) .tabbar"]);
});

// An inline text, in a report row, a pick note or a criterion, sits in `.mdl`, outside any `.md`.
test("inline markdown's links and code take the markdown styles", () => {
  const css = readFileSync(new URL("./app.css", import.meta.url), "utf8");
  const selectors = [...css.matchAll(/([^{}]+)\{[^}]*\}/g)].map(([, selector]) => selector.trim());
  for (const part of ["a", "code"]) assert.ok(selectors.includes(`:is(.md, .mdl) ${part}`), part);
});


test("a comment that reached no agent says each thing once: what reached no agent in its title, then who wrote it and why", () => {
  assert.deepEqual(commentWords("acme/shop#198: 2 comments, the newest by rosa, reached no agent: task 12 is blocked; https://github.com/acme/shop/pull/198#c1"), {
    title: "2 comments on acme/shop#198 reached no agent", line: "The newest by rosa: task 12 is blocked.", url: "https://github.com/acme/shop/pull/198#c1",
  });
  assert.equal(commentWords("o/r#1: a comment, the newest by sam, reached no agent: task 3 ended done").title, "A comment on o/r#1 reached no agent");
  assert.deepEqual(commentWords("something else"), { title: "something else", line: null, url: null });
});

test("a stopped task's card shows the last lines its last step left, else its last result, and what its act does", () => {
  const steps = [{ action: "test", status: "failed", stderr: Array.from({ length: 12 }, (_, at) => `line ${at + 1}`).join("\n") + "\n" }];
  const failed = stoppedView({ step: "build", steps, results: [{ summary: "older" }] }, "failed");
  assert.equal(failed.tail, Array.from({ length: 8 }, (_, at) => `line ${at + 5}`).join("\n"), "the last 8 lines");
  assert.equal(failed.tailOf, "test, failed");
  assert.equal(failed.result, null, "the lines say it; the result is left out");
  assert.match(failed.act, /^Revive starts it again as its next generation at build\./);
  const blocked = stoppedView({ step: "implement", steps: [], results: [{ summary: "first" }, { summary: "Stopped at the cluster." }] }, "blocked");
  assert.deepEqual([blocked.tail, blocked.result], [null, "Stopped at the cluster."]);
  assert.equal(blocked.act, "Resume makes it ready: its next run resumes the agent's session at implement and tells it why it stopped.");
  assert.equal(stoppedView(undefined, "blocked").act, "Resume makes it ready: its next run resumes the agent's session and tells it why it stopped.", "before the task is read");
});

test("agent text goes under the agent that wrote it: the run that asked, else the newest at its step, else none", () => {
  const task = { runs: [{ id: 1, step: "plan", agent: "scout" }, { id: 2, step: "implement", agent: "builder" }, { id: 3, step: "plan", agent: "scout-2" }] };
  assert.equal(agentOf(task, 1, "plan"), "scout");
  assert.equal(agentOf(task, null, "plan"), "scout-2");
  assert.equal(agentOf(task, null, "review"), null, "no run at the step names no one");
  assert.equal(agentOf(undefined, 2, "implement"), null, "another runner's task view is not read here");
});

test("each turn takes one kind: stopped work, a to-do, a plan, a merge, a quick ask, else read", () => {
  const ask = (more) => ({ id: 1, state: "open", options: ["yes", "no"], ...more });
  assert.equal(turnKind({ kind: "blocked", priority: "alarm" }), "stopped");
  assert.equal(turnKind({ kind: "ask", priority: "alarm" }, ask({ approves_plan: true })), "stopped");
  assert.equal(turnKind({ kind: "todo" }), "todo");
  assert.equal(turnKind({ kind: "ask" }, ask({ approves_plan: true })), "plan");
  assert.equal(turnKind({ kind: "ask" }, ask({ plan_file: { files: [] } })), "plan");
  assert.equal(turnKind({ kind: "ask" }, ask({ step: "merge" })), "merge");
  assert.equal(turnKind({ kind: "ask" }, ask({ options: ["Merge #279", "wait"] })), "merge");
  assert.equal(turnKind({ kind: "ask" }, ask({ options: ["merged elsewhere"] })), "quick");
  assert.equal(turnKind({ kind: "ask" }, ask({ command: { argv: ["x"] } })), "read");
  assert.equal(turnKind({ kind: "ask" }, null), "read");
  assert.equal(turnKind({ kind: "report" }), "read");
  for (const kind of Object.values(TURN_KINDS)) assert.ok(kind.name && kind.icon && kind.role && kind.waits);
});
