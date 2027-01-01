import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";

// The data modules read the device's storage and the page as they load.
const sheet = { addEventListener() {}, open: false };
let clicked = [];
// The listener the Desk keeps for a sheet that closes.
let sheetClosed = () => {};
Object.assign(globalThis, {
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  document: { hidden: false, addEventListener: (name, listener) => { if (name === "close") sheetClosed = listener; }, getElementById: () => sheet, querySelector: (selector) => ({ click: () => clicked.push(selector), getAttribute: (name) => (name === "href" ? `/?card=ask%3A${selector.includes("Next") ? 4 : 2}` : null) }), querySelectorAll: () => [], documentElement: { dataset: {} } },
  addEventListener() {},
  location: { origin: "http://localhost" },
  matchMedia: () => ({ matches: false, addEventListener() {} }),
});
const { client, keyOf } = await import("../queries.js");
const { DeskDrawer, DeskList, DeskPage, ACTIVE_MS, activeLook, deskKey, watchLooks } = await import("./Desk.jsx");
const { moveOn, resort } = await import("./deck.js");
const { LEAVE_MS, markDone, rowAct } = await import("./DeskActs.jsx");
const { cache: liveCache } = await import("../data.js");
const { Place } = await import("./place.js");
const { SHOWN_MS, optionsShown, takesTap } = await import("./Asks.jsx");
const { history, hrefOf } = await import("../router.js");
const { keepDraft, planDrafts } = await import("../plandrafts.js");

const LINKS = [{ pattern: String.raw`\B#(\d+)\b`, url: "https://github.com/{repo}/issues/$1" }];
const you = { party: "you", why: "an ask waits" };
const DESK = {
  revision: 4, counts: { asleep: 1, unrouted: 2 },
  items: [
    { kind: "ask", id: 3, task: 3, key: "ENG-3", step: "implement", what: "Which cluster?", since: "2026-11-25T10:00:00Z", priority: "warning", mark: "m3", turn: you },
    { kind: "blocked", id: 7, task: 7, key: "ENG-7", step: "implement", what: "Fix #12 first", since: "2026-11-25T09:00:00Z", priority: "alarm", mark: "m7", why: "work stopped and waits on a person", turn: { party: "you", why: "blocked" } },
    { kind: "batch", id: 2, key: "batch:2026-11-25-1", what: "Invoice exports: 2 of 4 merged", since: "2026-11-25T08:00:00Z", priority: "info", turn: { party: "agent", why: "2 run" } },
    { kind: "todo", id: 5, what: "Call <the> bank", since: "2026-11-25T08:00:00Z", priority: "info", turn: { party: "you", why: "a to-do" } },
  ],
  next: { kind: "ask", id: 3, task: 3, key: "ENG-3", why: "oldest ask", since: "2026-11-25T10:00:00Z" },
};
DESK.ranked = [DESK.items[1], DESK.items[0], DESK.items[3], DESK.items[2]];
const ASKS = [{ id: 3, task: 3, key: "ENG-3", step: "implement", state: "open", revision: 2, since: "2026-11-25T10:00:00Z", question: "Which cluster?", options: ["a", "b"], recommendation: "a", confidence: "high", why: "The default one refused." }];
const QUEUE = { running: [], waiting: [], asleep: [], up_next: [{ kind: "queued", task: 8, key: "ENG-8", why: "first in the queue", at: "2026-11-25T10:00:00Z" }] };
const TASKS = [{ id: 7, key: "ENG-7", title: "Split the invoice model", state: "blocked", repo: "acme/shop", reason: "Fix #12 first" }];
const QUIET = { revision: 4, counts: { asleep: 1 }, items: [], ranked: [], next: null };

// Each draw is a new visit, whose order is the server's, unless `kept` keeps the order the visit before saw.
function draw(t, Part, { size = "compact", search = "", desk = DESK, asks = ASKS, queue = QUEUE, ask = null, inbox = null, task = null, kept = false } = {}) {
  if (!kept) resort();
  const cache = client({ api: async () => ({}) });
  cache.setQueryData(keyOf("links"), LINKS);
  cache.setQueryData(keyOf("views"), { factory: "shop", views: { default: { layout: { tabs: [] } } } });
  cache.setQueryData(keyOf("desk"), desk);
  cache.setQueryData(keyOf("asks"), { asks, bands: [], older: { answered: 0, withdrawn: 0 } });
  cache.setQueryData(keyOf("queue"), queue);
  cache.setQueryData(keyOf("tasks"), { tasks: TASKS, older: 0 });
  if (inbox) cache.setQueryData(["inbox"], inbox);
  if (task) cache.setQueryData(["task", task.id], task);
  t.after(() => cache.clear());
  const place = { size, href: `/${search}`, at: { here: "desk", ask }, trail: { list: "desk", listUrl: `/${search}` }, entry: {} };
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={place}><Part /></Place.Provider></QueryClientProvider>);
}

test("a phone Desk reads the turn its address names: its bar, its kind and wait, the question once, then one row of All, the options and More", (t) => {
  const html = draw(t, DeskPage, { search: "?card=ask:3" });
  assert.match(html, /<div class="rbar"><h1 class="sr">Your turn<\/h1><a class="rkey" data-action="open-task" aria-keyshortcuts="T" href="\/tasks\/3#ask-3"><span class="mono">ENG-3<\/span>.*?<span>Task<\/span><\/a><span class="pos num">2 of 3<\/span>/, "the stopped task ranks first, so the ask is 2 of 3, and the key opens its task");
  assert.match(html, /<a class="iconbtn" href="\/\?card=blocked%3A7" aria-label="Previous turn \(K\)"/);
  assert.match(html, /<a class="iconbtn" href="\/\?card=todo%3A5" aria-label="Next turn \(J\)"/);
  assert.match(html, /<button type="button" class="ghost listbtn" data-action="list-open" aria-haspopup="dialog">.*?<span>All<\/span><\/button>/, "every turn is one tap away");
  assert.match(html, /<p class="ctx"><span class="kchip t-warn"><svg[^>]*>.*?<\/svg>Quick<\/span><span>Waiting for you<\/span><time[^>]*>[^<]*<\/time><span>revision 2<\/span><\/p>/, "its kind on a tinted chip, then how long it waits");
  assert.match(html, /<h2 class="q" id="card-q" tabindex="-1">Which cluster\?<\/h2>/, "a phone's page heading is the bar's, and the question is the turn's");
  assert.match(html, /<div id="card-why"><div class="confline">(?:(?!Which cluster\?|I recommend).)*?<\/div><\/div>/,"no line repeats the starred option, and no second copy of the question the title already is: only how sure the agent is");
  assert.doesNotMatch(html, /What the agent asks/);
  assert.match(html, /<div class="optrow"><div class="opts card-opts fit" role="group" aria-label="Options for Which cluster\?" data-ask="3"><button type="button" class="opt rec-opt[^"]* filled" data-option="0" data-answer="0"[^>]*><span class="star">.*?<span>a<span class="sr"> Recommended<\/span><\/span><kbd>1<\/kbd><\/button>/, "one row, the recommended option filled, starred, with its digit");
  assert.match(html, /<span>Then<\/span>.*?<span>Call &lt;the&gt; bank<\/span><\/p>/, "the turn after it, by its title");
  assert.match(html, /<div class="tdock"><div class="drow"><button type="button" class="ghost listbtn"[^]*?<\/button><p class="sr" role="status"><\/p><div class="optrow">[^]*?<\/div><\/div><span class="cmore"><button type="button" tabindex="0" aria-haspopup="menu" aria-expanded="false" id="[^"]+" aria-label="More" class="ghost iconbtn"><svg/, "one row: All, the options, then More, a menu drawn only once open");
  assert.doesNotMatch(html, />Write an answer<|data-action="later"/, "a phone keeps Write an answer and Later behind More");
  assert.doesNotMatch(html, /Answer with a note…/, "the card's More names its own way to a note");
  assert.match(html, /<div class="top"><a class="fac" href="\/menu\?group=factory">shop<\/a>/, "the phone's top names the factory, which opens Settings at it");
});

test("each kind of turn has its reader: a stopped task's whole title, reason, time and act, a to-do's Done, and a command's options under it", (t) => {
  const stopped = draw(t, DeskPage, { search: "?card=blocked:7" });
  assert.match(stopped, /<h2 class="q" id="card-q" tabindex="-1">Split the invoice model<\/h2><p class="says">Fix <a class="autolink" href="https:\/\/github.com\/acme\/shop\/issues\/12"[^>]*>#12<\/a> first<\/p><p class="dline t2">Blocked <time[^>]*>on Nov 25, [^<]*<\/time> at implement\.<\/p>/, "its task's title, then the reason, linked in its task's repository, and when it stopped");
  assert.match(stopped, /<p class="fact">.*?Resume makes it ready: its next run resumes the agent&#x27;s session and tells it why it stopped\./, "what Resume does");
  assert.match(stopped, /id="card-act-7-resume"/);
  assert.doesNotMatch(stopped, /id="card-act-7-cancel"/, "Cancel task waits behind More");
  assert.match(draw(t, DeskDrawer, { size: "wide", search: "?card=blocked:7" }), /<div class="drow"><span class="task-acts"><button type="button" id="card-act-7-resume"[^>]*>Resume<\/button><\/span><span class="drowgap"><\/span><span class="cmore"><button type="button" class="ghost" aria-disabled="false" data-action="seen" title="Seen: it stays, stops repeating, and sorts under what no one saw \(A\)" aria-keyshortcuts="A">.*?Seen<kbd>A<\/kbd><\/button><button type="button" class="ghost" aria-disabled="false" data-action="later" aria-label="Later, back in 1 h"[^>]*>Later<\/button><button[^>]*aria-label="More"/, "a wide reader's row: Resume, then Seen, Later and More; a stopped task can wait an hour");
  const todo = draw(t, DeskPage, { search: "?card=todo:5" });
  assert.match(todo, /id="card-todo-5" class="btn secondary act" aria-disabled="false">Done</);
  assert.match(todo, /<span class="iconbtn" role="link" aria-disabled="true" aria-label="Next turn \(J\)">/, "the last turn has no Next");
  const command = [{ ...ASKS[0], options: ["run it", "skip"], command: { runs: ["run it"], argv: ["./deploy", "staging"], dir: "/srv/shop", target: "local" } }];
  const ask = draw(t, DeskPage, { search: "?card=ask:3", asks: command });
  assert.match(ask, /Command an answer runs.*?<code>\.\/deploy<\/code><\/li><li><code>staging<\/code>/, "the card shows the command its answer runs");
  assert.match(ask, /class="opt [^"]*twice" data-option="0" data-answer="0"><span>run it<small>Tap twice\. Runs a command<\/small><\/span><kbd>1<\/kbd>/, "its options answer in the dock; the command's stays outlined and says it takes two taps");
  assert.doesNotMatch(ask, /Answer…/);
});

const PLAN = "# Plan\n\n- Stream each invoice to the writer.\n- Add a month filter.";
const planFile = (ask) => ({ ask, revision: 2, step: "plan", run: 8, files: [{ path: "/w/3/.priory/plan.md", text: PLAN, truncated: false }], comments: [] });
const PLAN_TASK = { id: 3, key: "ENG-3", repo: "acme/shop", plan_file: planFile(3) };
const COMMAND = { runs: ["run it"], argv: ["./deploy", "staging"], dir: "/srv/shop", target: "local" };
// Each kind of ask, what its card must show from the ask's page, and its options.
const KINDS = [
  ["a plan approval with no text", { approves_plan: true, question: "Approve the plan?", options: ["approve", "revise"], recommendation: "approve" }, PLAN_TASK, /Stream each invoice to the writer\./],
  ["another runner's plan approval", { approves_plan: true, question: "Approve the plan?", options: ["approve", "revise"], recommendation: "approve", runner: "laptop", submissions: [], plan_file: planFile(3) }, null, /This ask belongs to laptop.*Stream each invoice to the writer\./],
  ["an outside ask with a short question and an attached plan", { task: null, approves_plan: true, question: "Ship it?", options: ["ship", "wait"], recommendation: "ship", text: "The docs follow.", plan_file: { ...planFile(3), step: null, run: null } }, null, /What the agent asks.*The docs follow\..*id="plan".*Stream each invoice to the writer\./],
  ["a command", { options: ["run it", "skip"], command: COMMAND }, null, /<code>\.\/deploy<\/code>/],
  ["a review ask with pictures", { review: true, text: "Look at the two pictures.\n\n![the card at 390 px](https://example.com/390.png)", options: ["looks right", "change it"], links: [{ title: "Screenshots", url: "https://example.com/shots", kind: "image" }] }, null, /Look at the two pictures\..*Screenshots/],
  ["an ask with five options", { text: "The default cluster refused twice.", options: ["staging-a", "staging-b", "staging-c", "skip the tests", "wait an hour"] }, null, /The default cluster refused twice\./],
];

test("every kind of ask's card shows what its page shows, and its dock answers it with no link away", (t) => {
  for (const [kind, more, task, shows] of KINDS) {
    const html = draw(t, DeskPage, { search: "?card=ask:3", asks: [{ ...ASKS[0], why: undefined, ...more }], task });
    const [, scroll, dock] = html.match(/<article class="card"[^>]*>(.*?)<div class="tdock"[^>]*>(.*)<\/article>/) ?? [];
    assert.match(scroll ?? "", shows, `${kind}: its card shows its text, plan or command`);
    for (const option of more.options) assert.match(dock ?? "", new RegExp(`<div class="opts card-opts[^"]*".*<span>${option}`), `${kind}: the dock offers ${option}`);
    assert.doesNotMatch(html, /Answer…/, `${kind}: no link stands between the turn and its answer`);
  }
});

test("a plan comment being typed stays when the person moves to another turn and back", (t) => {
  const path = "/w/3/.priory/plan.md";
  keepDraft(`3\n${path}`, { selected: { from: 3, to: 3 }, quote: "- Stream each invoice to the writer.", revision: 2, text: "Why stream?" });
  t.after(() => planDrafts.set(new Map()));
  const asks = [{ ...ASKS[0], approves_plan: true, options: ["approve", "revise"] }];
  const composer = /<textarea id="comment-.priory\/plan.md" rows="2">Why stream\?<\/textarea>/;
  assert.match(draw(t, DeskPage, { search: "?card=ask:3", asks, task: PLAN_TASK }), composer);
  assert.doesNotMatch(draw(t, DeskPage, { search: "?card=todo:5", asks, task: PLAN_TASK }), composer, "another turn holds no comment box");
  assert.match(draw(t, DeskPage, { search: "?card=ask:3", asks, task: PLAN_TASK }), composer, "back on the plan, the words wait in its box");
});

test("a plan that is still loading keeps its place, and one that failed says so with Retry", (t) => {
  const asks = [{ ...ASKS[0], approves_plan: true, options: ["approve", "revise"] }];
  const html = draw(t, DeskPage, { search: "?card=ask:3", asks });
  assert.match(html, /<section class="sect pwait" id="plan" aria-busy="true">.*Reading the plan of revision 2\./);
  assert.match(html, /data-answer="0"[^>]*aria-disabled="true"/, "no answer approves a plan the card did not show");
});

test("a new turn that ranks above the open one moves nothing: it waits under the rows the person saw, behind a bar, and a turn that left says so with Next turn", (t) => {
  // The first draw of `?card=ask:3` saw every turn there is.
  assert.doesNotMatch(draw(t, DeskPage, { search: "?card=ask:3" }), /newturn/);
  const fresh = { kind: "blocked", id: 11, task: 11, key: "ENG-11", step: "test", what: "Ship the fix", since: "2026-11-25T11:00:00Z", priority: "alarm", turn: you };
  const later = { ...DESK, items: [...DESK.items, fresh], ranked: [fresh, ...DESK.ranked] };
  const html = draw(t, DeskPage, { search: "?card=ask:3", desk: later, kept: true });
  assert.match(html, /<p class="newturn" role="status"><span>1 new turn since you looked: Task ENG-11<\/span><a href="\/\?card=blocked%3A11">Show it<\/a><\/p>/);
  assert.match(html, /<span class="pos num">2 of 4<\/span>.*Which cluster\?/, "the open turn keeps its place though the new stop ranks first");
  const list = draw(t, DeskList, { size: "wide", search: "?card=ask:3", desk: later, kept: true });
  assert.deepEqual([...list.matchAll(/class="turnrow[^"]*" href="\/\?card=([^"&]+)/g)].map(([, key]) => decodeURIComponent(key)), ["blocked:7", "ask:3", "todo:5", "blocked:11"], "the list keeps the rows where they were, the new one last");
  assert.deepEqual([...draw(t, DeskList, { size: "wide", search: "?card=ask:3", desk: later }).matchAll(/class="turnrow[^"]*" href="\/\?card=([^"&]+)/g)].map(([, key]) => decodeURIComponent(key)).slice(0, 2), ["blocked:11", "blocked:7"], "a new visit takes the server's order");

  const done = { ...later, items: later.items.filter((item) => item.kind !== "todo"), ranked: later.ranked.filter((item) => item.kind !== "todo") };
  const gone = draw(t, DeskPage, { search: "?card=todo:5", desk: done });
  assert.match(gone, /<p class="gone"><span>This turn left the Desk: Call &lt;the&gt; bank\.<\/span><a class="btn primary" href="\/\?card=blocked%3A11">Next turn<\/a><\/p>/, "the last copy stays drawn, with what became of it and the first turn left");
  const answered = [{ ...ASKS[0], state: "answered", answer: "a", answered_by: "serve", answered_at: "2026-11-25T10:05:00Z" }];
  const left = { ...DESK, items: DESK.items.slice(1), ranked: [DESK.ranked[0], DESK.ranked[2]] };
  assert.match(draw(t, DeskPage, { search: "?card=ask:3", desk: left, asks: answered }), /<p class="gone"><span><b>Answered: a\.<\/b> By a person on [^<]*<\/span><a class="btn primary" href="\/\?card=blocked%3A7">Next turn<\/a><\/p>/, "a notification's card for an ask answered meanwhile shows the answer");
});

test("a caught-up Desk says so, then what runs, Up next, Add a task and the asleep tasks, and turns that come in change its title", (t) => {
  const html = draw(t, DeskPage, { search: "?card=", desk: QUIET, asks: [] });
  assert.match(html, /<h1 class="dhero" tabindex="-1">You&#x27;re caught up\.<\/h1>/);
  assert.match(html, /<button type="button" class="btn primary add" data-action="add-open" aria-haspopup="dialog">.*?Add a task<\/button>/);
  assert.match(html, /With agents.*No run is live\./);
  assert.match(html, /<a href="\/tasks\/8" title="task 8"><span class="mono">ENG-8<\/span> first in the queue<\/a>/);
  assert.match(html, /<a href="\/work\?group=world">1 task asleep on waits<\/a>/, "Work's group of what waits on the world");
  assert.match(html, /<a class="open" href="\/work\?group=room">Open the queue<\/a>/);
  const busy = draw(t, DeskPage, { search: "?card=" });
  assert.match(busy, /<h1 class="dhero" tabindex="-1">3 turns wait on you now\.<\/h1><p class="newturn" role="status"><span>First: Split the invoice model<\/span><a href="\/\?card=blocked%3A7">Show it<\/a><\/p>/, "turns that came in later change the title, and the page stays still");
  assert.doesNotMatch(busy, /caught up/);
});

test("All lists the person's turns as 56 px rows in their bands under the ladder, stops first, then what waits on others with its acts", (t) => {
  const html = draw(t, DeskPage, { search: "?list=all" });
  assert.match(html, /<nav class="rungs" aria-label="Show one band"><a href="\/\?list=all" aria-current="true"><span>All<\/span> <b class="num">3<\/b><\/a><a href="\/\?list=stopped" aria-current="false"><span>Stopped<\/span> <b class="num">1<\/b><\/a><a href="\/\?list=decide" aria-current="false"><span>Decide<\/span> <b class="num">1<\/b><\/a><a href="\/\?list=limits" aria-current="false"><span>Limits<\/span> <b class="num">0<\/b><\/a><a href="\/\?list=anytime" aria-current="false"><span>Anytime<\/span> <b class="num">1<\/b><\/a><\/nav>/, "the ladder counts every band, an empty one too");
  assert.match(html, /<h2 class="band">Stopped<span class="num">1<\/span><small>Work halted\. Only you can move it\.<\/small><\/h2>/, "a band says what it holds");
  assert.doesNotMatch(html, /<h2 class="band">Limits/, "All leaves out an empty band");
  assert.doesNotMatch(html, /<h2 class="band">Later/, "Later shows only once something is put off");
  assert.match(html, /<h1 class="lhero" tabindex="-1">Your turn<span class="num">3<\/span><\/h1>/);
  assert.ok(html.indexOf("Split the invoice model") < html.indexOf("Which cluster?") && html.indexOf("Which cluster?") < html.indexOf("Waiting on others"));
  assert.match(html, /<a class="turnrow" href="\/\?card=ask%3A3" aria-current="false" title="Which cluster\?"><span class="kindico t-warn"><svg[^>]*aria-label="Quick">.*?<\/svg><\/span><span class="ti">Which cluster\?<\/span><span class="age"><time[^>]*>[^<]*<\/time><\/span><span class="turn"><span><span class="pips" role="img" aria-label="High confidence" title="High confidence"><i class="on"><\/i><i class="on"><\/i><i class="on"><\/i><\/span>Recommends a<\/span><\/span><\/a>/, "its kind, what and how long, then the agent's pips and the recommended answer");
  assert.match(html, /<span class="kindico t-danger"><svg[^>]*aria-label="Stopped">.*?<\/svg><\/span><span class="ti">Split the invoice model<\/span>/, "a stopped task takes the stopped icon in its colour");
  assert.match(html, /<span class="ti">Split the invoice model<\/span>.*?<span class="turn"><span>First: work stopped and waits on a person<\/span>/, "the first row says why it is first");
  assert.match(html, /<span class="ti">Call &lt;the&gt; bank<\/span>/, "a to-do's text stays escaped");
  assert.match(html, /<a class="mono" href="\/batches\/2">batch:2026-11-25-1<\/a>/, "the batch waits on others, with its key");
  const decide = draw(t, DeskPage, { search: "?list=quick" });
  assert.deepEqual([...decide.matchAll(/class="turnrow[^"]*" href="([^"]+)"/g)].map(([, href]) => href), ["/?card=ask%3A3&amp;list=decide"], "the old Quick address opens Decide, and its row opens its turn in that band");
  assert.match(decide, /<a href="\/\?list=decide" aria-current="true"/);
  assert.doesNotMatch(decide, /Waiting on others/);
  assert.match(draw(t, DeskPage, { search: "?list=stopped", desk: QUIET }), /<p class="empty">No work is stopped\.<\/p>/);
});

test("a queue jam waits on the room: it counts in no turn, and its row says its sentence, what comes next and its holders", (t) => {
  const holders = [
    { holds: "grant", name: "ENG-21", key: "linear:ENG-21", title: "Fix the login", bytes: 10 << 30, memory: "10.0 GB", since: "2026-11-25T08:12:00Z", is: null, marked: false },
    { holds: "runs", count: 7, bytes: 7 << 29, memory: "3.5 GB" },
    { holds: "grant", name: "a person", key: null, title: null, bytes: 1 << 30, memory: "1.0 GB", since: "2026-11-25T08:20:00Z", is: null, marked: false },
  ];
  const jam = { kind: "jam", id: 4, task: 0, key: null, since: "2026-11-25T09:00:00Z", priority: "alarm", runner: "desktop", title: "The queue on desktop is full: ENG-12 has waited 51 min for 4.2 GB", what: "The queue on desktop is full: ENG-12 has waited 51 min for 4.2 GB; held by ...", next: "It starts when a grant ends.", head: { name: "ENG-12", key: "linear:ENG-12", title: "Speed up the build" }, holders, turn: { party: "room", why: "the queue is full" } };
  const html = draw(t, DeskPage, { search: "?list=all", desk: { ...DESK, items: [jam, ...DESK.items], ranked: [jam, ...DESK.ranked] } });
  assert.match(html, /<h1 class="lhero" tabindex="-1">Your turn<span class="num">3<\/span><\/h1>/, "the jam is not the person's turn");
  assert.ok(html.indexOf("Waiting on others") < html.indexOf("The queue on desktop is full"));
  assert.match(html, /<span class="mono">ENG-12<\/span><span>Speed up the build<\/span><span>desktop<\/span>/);
  assert.match(html, /<span class="l2">The queue on desktop is full: ENG-12 has waited 51 min for 4.2 GB<\/span><span class="l3"><span>It starts when a grant ends\.<\/span><\/span>/);
  assert.match(html, /<li><span><span class="key">.*?ENG-.*?21.*?<\/span> Fix the login <span class="quiet">grant since \d\d:\d\d<\/span><\/span><span class="num">10\.0 GB<\/span><\/li><li><span>7 runs promise 3\.5 GB<\/span><span class="num">3\.5 GB<\/span><\/li><li><span><span>A person<\/span> <span class="quiet">grant since \d\d:\d\d<\/span><\/span>/);
  assert.doesNotMatch(html, /held by \.\.\./, "the line the CLI prints never shows");
});

test("another runner's ask shows its question, never the options its `what` ends with", (t) => {
  const remote = { kind: "ask", id: "laptop:3", task: null, key: "ENG-31", step: "plan", runner: "laptop", what: 'Split the migration? ["split it","keep one"]', question: "Split the migration?", since: "2026-11-25T10:30:00Z", priority: "ask", turn: { party: "you", why: "on laptop: Split the migration?" } };
  const desk = { ...DESK, items: [...DESK.items, remote], ranked: [...DESK.ranked, remote] };
  const html = draw(t, DeskPage, { search: "?list=all", desk }) + draw(t, DeskPage, { search: "?card=ask:laptop:3", desk });
  assert.match(html, /<span class="ti">Split the migration\?<\/span>/);
  const away = [{ id: "laptop:3", task: null, key: "ENG-31", step: "plan", state: "open", revision: 1, since: remote.since, question: "Split the migration?", options: ["split it", "keep one"], runner: "laptop", submissions: [], last_seen: "2026-11-25T09:00:00Z" }];
  assert.match(draw(t, DeskPage, { search: "?card=ask:laptop:3", desk, asks: away }), /<span class="t-warn">on laptop, last seen [^<]+ ago<\/span>/, "the reader says the runner that holds it is away");
  assert.match(html, /<h2 class="q" id="card-q" tabindex="-1">Split the migration\?<\/h2>/);
  assert.doesNotMatch(html, /split it|\[&quot;/);
});

test("another runner's ask says on its card and its row what was sent to it or refused, and a routed ask names its lead", (t) => {
  const remote = { kind: "ask", id: "laptop:3", task: null, key: "ENG-31", step: "plan", runner: "laptop", what: "Split the migration?", question: "Split the migration?", since: "2026-11-25T10:30:00Z", priority: "ask", turn: you };
  const desk = { ...DESK, items: [remote, DESK.items[0]], ranked: [remote, DESK.items[0]] };
  const sentTo = { id: "laptop:3", task: null, key: "ENG-31", step: "plan", state: "open", revision: 1, since: remote.since, question: "Split the migration?", options: ["split it", "keep one"], runner: "laptop", submissions: [{ verb: "answer", text: "split it", revision: 1, sent: "2026-11-25T10:31:00Z", outcome: null }] };
  const routed = { ...ASKS[0], routed_to: "lead" };
  const draws = (asks) => draw(t, DeskPage, { search: "?list=all", desk, asks }) + draw(t, DeskPage, { search: "?card=ask:laptop:3", desk, asks }) + draw(t, DeskPage, { search: "?card=ask:3", desk, asks });
  const html = draws([sentTo, routed]);
  assert.match(html, /<span class="ti">Split the migration\?<\/span>.*?<span class="t-action">Sent to laptop: split it<\/span><\/span><\/span><\/a>/, "the row says it was sent");
  assert.match(html, /<p class="sentline"><span class="t-action">Sent to laptop: split it<\/span><\/p>/, "and so does the card");
  assert.match(html, /<p class="routednote">.*lead is answering\. You can still answer first: the first answer stands\.<\/p>/, "and its card says the lead answers");
  const refused = { ...sentTo, submissions: [{ ...sentTo.submissions[0], outcome: "refused", why: "the revision moved" }] };
  assert.match(draws([refused, routed]), /<p class="sentline"><span class="t-warn">laptop refused split it: the revision moved<\/span><\/p>/);
});

test("a stopped task put off with Later waits in Later with Bring back, a band of its own under All's bands", (t) => {
  const putOff = { ...DESK.items[1], snoozed_until: "2026-11-26T09:00:00Z", snoozed_at: "2026-11-25T10:00:00Z" };
  const html = draw(t, DeskPage, { search: "?list=later", desk: { ...DESK, snoozed: [putOff] } });
  assert.match(html, /<h2 class="band">Later<span class="num">1<\/span><small>Put off by you<\/small><\/h2>/);
  const all = draw(t, DeskPage, { search: "?list=all", desk: { ...DESK, snoozed: [putOff] } });
  assert.ok(all.indexOf('<h2 class="band">Anytime') < all.indexOf('<h2 class="band">Later') && all.indexOf('<h2 class="band">Later') < all.indexOf("Waiting on others"), "Later comes after the bands, before what waits on others");
  assert.match(html, /Work put off.*<div class="row trow putoff">.*<span class="ti">Split the invoice model<\/span>.*Back on Nov 26, \d\d:00<\/p><button type="button" class="btn secondary">Bring back<\/button><\/div>/);
});

test("a comment that reached no agent shows who wrote it and why once, and its task's acts: Say to and Resume", (t) => {
  const comment = { kind: "comment", id: 40, task: 7, key: "ENG-7", what: "acme/shop#198: a comment, the newest by rosa, reached no agent: task 7 is blocked", since: "2026-11-25T10:40:00Z", priority: "warning", turn: you };
  const desk = { ...DESK, items: [comment], ranked: [comment] };
  const inbox = { revision: 4, unrouted: { owned: [], other: [], dropped: [], unheard: [{ task: { id: 7, key: "ENG-7", state: "blocked", workflow: "fix" }, say_text: "Read the new comments.", events: [{ type: "github.pull_request_review_comment.created", subject: "acme/shop#198", line: "Use the order id here.", time: "2026-11-25T10:40:00Z" }] }] } };
  const html = draw(t, DeskPage, { search: "?card=comment:40", desk, inbox });
  assert.match(html, /<h2 class="q" id="card-q" tabindex="-1">A comment on acme\/shop#198 reached no agent<\/h2><p class="dline">The newest by rosa: task 7 is blocked\.<\/p>/);
  assert.match(html, /Use the order id here\./, "the comment's own words");
  assert.match(html, />Say to ENG-7<\/button>.*?id="act-7-resume"/, "the acts the unrouted card has for it");
  assert.equal(html.match(/task 7 is blocked/g).length, 1, "each thing once");
});

test("Later lists the asks put off until their time, and says so when nothing is", (t) => {
  const snoozedAsk = { ...ASKS[0], id: 4, question: "Ship it?", snoozed_until: new Date(Date.now() + 3_600_000).toISOString() };
  const html = draw(t, DeskPage, { search: "?list=later", asks: [snoozedAsk] });
  assert.match(html, /Asks put off.*href="\/asks\/4"/, "an ask row opens the ask");
  assert.match(draw(t, DeskPage, { search: "?list=later", asks: [] }), /Nothing is put off\. Later puts a turn off for an hour\./);
});

test("a wide Desk lists the turns beside the card the address names", (t) => {
  const list = draw(t, DeskList, { size: "wide", search: "?card=ask:3" });
  assert.match(list, /<a class="turnrow" href="\/\?card=ask%3A3" aria-current="true"/);
  assert.match(list, /<h1 tabindex="-1">Your turn<span class="num">3<\/span><\/h1>/);
  assert.match(list, /<div class="keys"><span><kbd>J<\/kbd><kbd>K<\/kbd>Move<\/span><span><kbd>A<\/kbd>Seen<\/span><span class="x"><kbd>L<\/kbd>Later<\/span><span class="x"><kbd>Z<\/kbd>Undo<\/span><button type="button" data-action="keys-open"/, "the bar names the first keys, and the sheet the rest");
  assert.match(list, /<div class="lhead"><h1 tabindex="-1">Your turn<span class="num">3<\/span><\/h1><button type="button" class="ghost qbtn" data-action="quiet" aria-pressed="false" aria-label="Quiet 1 h: no notification for an hour, nothing hidden" aria-keyshortcuts="Q"[^>]*>.*?<span class="qt">Quiet 1 h<\/span><\/button>/, "Quiet ends the list's head, beside Quick run");
  const reader = draw(t, DeskDrawer, { size: "wide", search: "?card=ask:3" });
  assert.match(reader, /<aside class="drawer" aria-label="Your turn"><div class="deck">.*<h2 class="q" id="card-q" tabindex="-1">Which cluster\?<\/h2>/);
  assert.match(reader, /<div class="reading"><div class="rtext">.*<aside class="rail" aria-label="On this turn"><h3>Facts<\/h3><ul><li>ENG-3<\/li><li>at implement<\/li><\/ul><\/aside>/, "the facts beside the text");
  assert.doesNotMatch(draw(t, DeskDrawer, { size: "wide", search: "?card=ask:3" }), /listbtn/, "a wide screen shows the list itself");
  assert.match(reader, /<div class="optrow">[^]*?<\/div><\/div><span class="cmore"><button type="button" class="ghost" aria-disabled="false">Write an answer<\/button><button type="button" class="ghost" aria-disabled="false" data-action="later" aria-label="Later, back in 1 h" aria-keyshortcuts="L">Later<\/button><button[^>]*aria-label="More"/, "a wide reader's one row: the options, Write an answer, Later and More");
});

test("a wide Desk's reader draws the caught-up page while a list is open and no turn is selected, titled by what waits", (t) => {
  const quiet = draw(t, DeskDrawer, { size: "wide", search: "?list=quick", desk: QUIET, asks: [] });
  assert.match(quiet, /<aside class="drawer" aria-label="Your turn"><div class="deck">.*<h2 class="dhero" tabindex="-1">You&#x27;re caught up\.<\/h2>/, "a list with no turn");
  assert.doesNotMatch(quiet, /Select a turn/);
  const waits = /<h2 class="dhero" tabindex="-1">3 turns wait on you now\.<\/h2><p class="newturn" role="status"><span>First: Split the invoice model<\/span><a href="\/\?card=blocked%3A7">Show it<\/a><\/p>/;
  const all = draw(t, DeskDrawer, { size: "wide", search: "?list=all" });
  assert.match(all, waits, "a list with turns and none selected names the first turn");
  assert.doesNotMatch(all, /id="card-q"/, "no turn opens by itself");
  const empty = draw(t, DeskDrawer, { size: "wide", search: "?list=limits" });
  assert.match(empty, waits, "an empty list beside lists that hold turns counts every turn");
  assert.doesNotMatch(all + empty, /caught up/, "never caught up while a turn waits");
  assert.match(draw(t, DeskDrawer, { size: "wide", search: "?card=ask:3&list=all" }), /<h2 class="q" id="card-q" tabindex="-1">Which cluster\?<\/h2>/, "a card in the address still opens its turn");
});

test("a new card's options take no tap for 600 ms, so a double tap's second tap or a held key answers nothing", () => {
  assert.equal(SHOWN_MS, 600);
  assert.equal(takesTap(1000, 1300), false, "a double tap's second tap, 300 ms on");
  assert.equal(takesTap(1000, 1599), false);
  assert.equal(takesTap(1000, 1600), true);
});

test("options that change under the finger take no tap for 600 ms: a new revision, a new option list or options back from a held answer", () => {
  const ask = { id: 3, revision: 2, options: ["a", "b"] };
  const first = optionsShown(ask, false);
  assert.equal(optionsShown({ ...ask }, false), first, "the same options redrawn keep their time");
  assert.notEqual(optionsShown({ ...ask, revision: 3 }, false), first, "a new revision");
  assert.notEqual(optionsShown({ ...ask, options: ["b", "a"] }, false), first, "new options under the same revision");
  assert.notEqual(optionsShown({ ...ask, id: 4 }, false), first, "another ask");
  assert.notEqual(optionsShown(ask, true), first, "options back after an Undo");
});

test("1 to 9 press the reader's option, L its Later, J and K the next and previous turn, T its task and R its diff, and a key held down presses nothing", (t) => {
  t.after(() => { clicked = []; history.push("/"); });
  history.push("/?card=ask:3");
  assert.equal(deskKey({ key: "2", repeat: false }), true);
  assert.deepEqual(clicked, ['.deck .card-opts [data-answer="1"]']);
  assert.equal(deskKey({ key: "2", repeat: true }), true, "a repeat is the Desk's, and does nothing");
  assert.equal(clicked.length, 1);
  assert.equal(deskKey({ key: "z", repeat: false }), true, "Z is the Desk's, with no answer of this tab held to take back");
  deskKey({ key: "l", repeat: false });
  assert.deepEqual(clicked.slice(1), ['.deck [data-action="later"]']);
  assert.equal(deskKey({ key: "y", repeat: false }), false, "a letter the Desk does not use is left to the page");
  deskKey({ key: "j", repeat: false });
  assert.equal(history.location.search, "?card=ask%3A4", "J goes where Next turn links, and hands that turn's title the focus");
  deskKey({ key: "k", repeat: false });
  assert.equal(history.location.search, "?card=ask%3A2", "K goes where Previous turn links");
  deskKey({ key: "t", repeat: false });
  deskKey({ key: "r", repeat: false });
  assert.deepEqual(clicked.slice(2), ['.deck [data-action="open-task"]', '.deck [data-action="review"]']);
  history.push("/asks/3");
  assert.equal(deskKey({ key: "1", repeat: false }), false, "an ask's own page keeps its keys");
});

test("a digit typed just after a sheet or the search closes was the sheet's, and presses nothing for 600 ms", (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: 50_000 });
  t.after(() => { clicked = []; history.push("/"); });
  history.push("/?card=ask:3");
  sheetClosed();
  assert.equal(deskKey({ key: "1", repeat: false }), true, "the Desk takes the key, so no other shortcut acts on it");
  deskKey({ key: "l", repeat: false });
  assert.deepEqual(clicked, ['.deck [data-action="later"]'], "a letter still acts");
  t.mock.timers.tick(SHOWN_MS);
  deskKey({ key: "1", repeat: false });
  assert.deepEqual(clicked.slice(1), ['.deck .card-opts [data-answer="0"]']);
});

test("the person's own answer moves the deck to the turn after it, and a reply that lands after they moved on moves nothing", (t) => {
  t.after(() => history.push("/"));
  const order = ["blocked:7", "ask:3", "todo:5"];
  history.push("/?card=ask%3A3");
  moveOn("ask:3", order);
  assert.equal(hrefOf(history.location), "/?card=todo%3A5");
  history.push("/?card=blocked%3A7");
  moveOn("ask:3", order);
  assert.equal(hrefOf(history.location), "/?card=blocked%3A7", "a late reply leaves the card the person chose");
  history.push("/?card=todo%3A5");
  moveOn("todo:5", order);
  assert.equal(hrefOf(history.location), "/?card=blocked%3A7", "after the last turn, the first one the person skipped");
  moveOn("blocked:7", ["blocked:7"]);
  assert.equal(hrefOf(history.location), "/?card=", "after the only turn, the caught-up page");
  history.push("/?card=ask%3A3&list=quick");
  moveOn("ask:3", ["ask:3", "ask:4"]);
  assert.equal(hrefOf(history.location), "/?card=ask%3A4&list=quick", "a filter's reader moves on within its filter");
});

function serve(t) {
  const fetched = globalThis.fetch;
  const waiting = new Map();
  t.after(() => { globalThis.fetch = fetched; liveCache.removeQueries({ queryKey: ["desk"] }); });
  globalThis.fetch = (path) => new Promise((resolve) => { waiting.set(path, resolve); });
  return (path, status, body = {}) => waiting.get(path)({ status, json: async () => body });
}
const NOTE = { kind: "report", id: 9, task: 9, key: "ENG-9", what: "notify: PR 7 is green: It waits.", since: "2026-11-25T07:00:00Z", priority: "info", turn: you, note: { title: "PR 7 is green", text: "It waits.", source: "notify", key: null, runner: null } };
const TODO = DESK.items[3];
const leftOf = (html, id) => new RegExp(`id="${id}"[^>]*data-left=""`).test(html);
const only = (items) => ({ ...DESK, items, ranked: items });

test("a read card's Read stays folded while a later read still lists it, and unfolds after 10 s with a notice", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const reply = serve(t);
  const desk = only([NOTE]);
  liveCache.setQueryData(["desk"], desk);
  const read = rowAct(NOTE, 4);
  reply("/api/inbox/9/read", 200, { read: "9 read" });
  await read;
  assert.ok(leftOf(draw(t, DeskPage, { desk, search: "?card=report:9" }), "card-row-report-9"), "it stays folded while the desk lists it");
  t.mock.timers.tick(LEAVE_MS);
  const html = draw(t, DeskPage, { desk, search: "?card=report:9" });
  assert.equal(leftOf(html, "card-row-report-9"), false, "Read comes back");
  assert.match(html, /<p class="note acts-note" role="status">The desk still lists it\. Refresh, or try again\.<\/p>/);
});

test("a Read and a Done pressed together each keep their own fold until a read drops their item", async (t) => {
  const reply = serve(t);
  const desk = only([NOTE, TODO]);
  liveCache.setQueryData(["desk"], desk);
  const read = rowAct(NOTE, 4);
  const done = markDone(TODO.id);
  reply("/api/todos/5/done", 200);
  await done;
  const both = (html) => [leftOf(html, "card-row-report-9"), leftOf(html, "card-todo-5")];
  const drawBoth = () => draw(t, DeskPage, { desk, search: "?card=report:9" }) + draw(t, DeskPage, { desk, search: "?card=todo:5" });
  assert.deepEqual(both(drawBoth()), [true, true]);
  reply("/api/inbox/9/read", 200, { read: "9 read" });
  await read;
  liveCache.setQueryData(["desk"], only([NOTE]));
  assert.deepEqual(both(drawBoth()), [true, false], "a read without the to-do ends its fold only");
  liveCache.setQueryData(["desk"], only([]));
});

test("a Desk with autopilot on draws it as one line with Turn off at its end, under a banner that says nothing starts", (t) => {
  const autopilot = { window: 4, since: "2026-11-25T22:00:00Z", until: "2026-11-26T08:00:00Z", level: "high", lanes: [], answered: 3, left: 1 };
  const html = draw(t, DeskPage, { search: "?card=ask:3", desk: { ...DESK, autopilot, paused: "paused since 2026-11-25T09:00:00Z: deploy", reclaim: "Reclaimed 2 GB of build output." } });
  assert.match(html, /<div class="deck"><div class="banner" role="status"><svg[^>]*>.*?<\/svg><span>paused [^<]*: deploy<\/span><\/div><div class="blines"><div class="bline pilot" role="status"><svg[^>]*>.*?<\/svg><span title="[^"]*">Autopilot is on until \d\d:\d\d \(high, every lane\)\. It answered 3 and left 1\.<\/span><button type="button" id="autopilot-off" class="ghost" aria-disabled="false">Turn off<\/button><\/div><div class="bline" role="status"><svg[^>]*>.*?<\/svg><span title="Reclaimed 2 GB of build output\.">Reclaimed 2 GB of build output\.<\/span><\/div><\/div>/, "the pause stays loud; autopilot and the reclaim stack as lines");
  assert.doesNotMatch(draw(t, DeskPage, { search: "?card=ask:3" }), /autopilot-off/, "no banner while autopilot is off");
});

test("a look has a person behind it when the Desk just came into view or an input came in the last 5 minutes", () => {
  const now = 10 * ACTIVE_MS;
  assert.equal(activeLook(true, -Infinity, now), true);
  assert.equal(activeLook(false, now - ACTIVE_MS + 1, now), true);
  assert.equal(activeLook(false, now - ACTIVE_MS, now), false, "a Desk left on a second screen all night");
  assert.equal(activeLook(false, -Infinity, now), false);
});

test("the deck counts as a look on screen in a visible page, and after each desk read while it stays there", (t) => {
  let observed = null;
  const listeners = new Map();
  globalThis.IntersectionObserver = class {
    constructor(callback) { observed = callback; }
    observe() {}
    disconnect() { observed = null; }
  };
  const page = { visibilityState: "visible", addEventListener: (name, listener) => listeners.set(name, listener), removeEventListener: (name) => listeners.delete(name) };
  const kept = globalThis.document;
  globalThis.document = { ...kept, ...page };
  t.after(() => {
    globalThis.document = kept;
    delete globalThis.IntersectionObserver;
  });
  let looks = 0;
  const shown = [];
  const read = () => liveCache.setQueryData(keyOf("desk"), { ...DESK, revision: DESK.revision + looks + 10 });
  const stop = watchLooks({}, (cameIntoView) => { looks += 1; shown.push(cameIntoView); });

  read();
  assert.equal(looks, 0, "a read before the deck is on screen counts no look");
  observed([{ isIntersecting: true }]);
  read();
  assert.equal(looks, 2, "a read while the deck is on screen counts a look");
  globalThis.document.visibilityState = "hidden";
  listeners.get("visibilitychange")();
  read();
  assert.equal(looks, 2, "a hidden page counts no look");
  globalThis.document.visibilityState = "visible";
  listeners.get("visibilitychange")();
  observed([{ isIntersecting: false }]);
  read();
  assert.equal(looks, 3, "the deck off screen counts no look");
  assert.deepEqual(shown, [true, false, true], "coming into view is a person's look; a read alone is not");
  stop();
  assert.equal(listeners.size, 0);
  assert.equal(observed, null);
});

test("a chain of planned holds draws one folded line under what waits on others", (t) => {
  const held = (task) => ({ kind: "held", id: task, task, key: `ENG-${task}`, step: "implement", what: `held: why, until task ${task - 1} ends`, since: "2026-11-25T08:00:00Z", planned: "ENG-1", priority: "info", turn: { party: "world", why: "planned" } });
  const desk = {
    ...DESK, items: [...DESK.items, held(2), held(3)], ranked: [...DESK.ranked, held(2), held(3)],
    planned: [{ root: "ENG-1", task: 1, line: "2 tasks wait on ENG-1", since: "2026-11-25T08:00:00Z", tasks: [2, 3] }],
  };
  const html = draw(t, DeskPage, { desk, search: "?list=all" });
  assert.match(html, /<button type="button" class="row one calm planned" aria-expanded="false"><span class="tile hold " role="img" aria-label="planned">.*?<\/span><span>2 tasks wait on ENG-1<\/span><span class="num">2<\/span>/);
  assert.doesNotMatch(html, /until task 1 ends/, "the folded held rows stay closed");
});

test("an ask with a short question and an attached plan shows the plan on its card and opens its options once that revision's plan is read", (t) => {
  const attached = (revision) => ({ ...planFile(3), revision, step: null, run: null, files: [{ path: "/work/cache/plan.md", text: PLAN, truncated: false }] });
  const one = { ...ASKS[0], task: null, why: undefined, approves_plan: true, question: "Ship it?", options: ["ship", "wait"], recommendation: "ship" };
  const read = draw(t, DeskPage, { search: "?card=ask:3", asks: [{ ...one, plan_file: attached(2) }] });
  assert.match(read, /id="plan".*Stream each invoice to the writer\./);
  assert.match(read, /data-answer="0"/);
  assert.doesNotMatch(read, /data-answer="0"[^>]*aria-disabled="true"/, "its plan is read with the ask");
  const stale = draw(t, DeskPage, { search: "?card=ask:3", asks: [{ ...one, plan_file: attached(1) }] });
  assert.match(stale, /data-answer="0"[^>]*aria-disabled="true"/, "no answer approves a plan of another revision");
});

test("a phone opens the Desk on its list, whose Start opens the first turn and says why it is first, beside Quiet", (t) => {
  const html = draw(t, DeskPage, { search: "" });
  assert.match(html, /<div class="start"><a class="btn primary" href="\/\?card=blocked%3A7" data-action="start"><span>Start with Split the invoice model<\/span><small>Work stopped and waits on a person<\/small><\/a><button type="button" class="ghost qbtn pq" data-action="quiet"/);
  assert.match(html, /<h1 class="lhero" tabindex="-1">Your turn<span class="num">3<\/span><\/h1>/);
  assert.match(draw(t, DeskPage, { search: "", desk: QUIET, asks: [] }), /<div class="start"><span class="calm">Nothing waits on you\.<\/span>/);
});

test("the reader says how sure the agent is under its words, why autopilot left the ask, and fills no option at low confidence", (t) => {
  const left = { ...DESK.items[0], autopilot_left: "its confidence is low and autopilot answers at high" };
  const desk = { ...DESK, items: [left, ...DESK.items.slice(1)], ranked: [DESK.items[1], left, DESK.items[3]] };
  const sure = draw(t, DeskPage, { search: "?card=ask:3", desk, asks: [{ ...ASKS[0], rationale: "It has room." }], task: { id: 3, key: "ENG-3", state: "asked", runs: [{ id: 31, step: "implement", agent: "builder" }] } });
  assert.match(sure, /<b>builder<\/b>.*?<p class="says">I recommend <b>a<\/b>\. It has room\.<\/p><div class="confline"><p class="pri conf-says"><span class="conf"><span class="pips" role="img" aria-label="High confidence"[^>]*>.*?<\/span><span aria-hidden="true">High confidence<\/span><\/span><span>stated by [^<]+<\/span><\/p><p class="pri"><svg[^>]*>.*?<\/svg><span>Autopilot left this to you: its confidence is low and autopilot answers at high\.<\/span><\/p><\/div>/, "the line follows the agent's sentence, which keeps the rationale");
  const low = draw(t, DeskPage, { search: "?card=ask:3", asks: [{ ...ASKS[0], confidence: "low" }] });
  assert.match(low, /<span>stated by [^<]+, so no option is filled in for you<\/span>/);
  assert.doesNotMatch(low, / filled"/, "the recommended option keeps its star and loses its fill");
  assert.match(draw(t, DeskPage, { search: "?card=ask:3", asks: [{ ...ASKS[0], confidence: null }] }), /<span>[^<]+ stated no confidence, so no option is filled in for you\.<\/span>/);
});
