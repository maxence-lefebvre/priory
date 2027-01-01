import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";
import fixture from "../fixtures/report.json";

const kept = new Map();
// The data modules read the device's storage and the page as they load.
Object.assign(globalThis, {
  document: { getElementById: () => ({ addEventListener() {} }), addEventListener() {}, querySelector: () => null, querySelectorAll: () => [], documentElement: { dataset: {} }, hidden: false },
  localStorage: { getItem: (key) => kept.get(key) ?? null, setItem: (key, value) => kept.set(key, value), removeItem: (key) => kept.delete(key) },
  addEventListener() {},
  location: { origin: "http://localhost" },
});
const { Abbot, AbbotDock } = await import("./Abbot.jsx");
const { docked } = await import("./TaskPage.jsx");
const { keyOnce } = await import("../components/AskOption.jsx");
const { cache } = await import("../data.js");
const { Place } = await import("./place.js");
const { abbot, abbotList, abbotReports } = await import("../reads/abbots.js");
const { projectView, amount, conversation, entersSend, fromLine, meter, noteText, stateLine, turnOf, wakeLine, withoutOptions } = await import("../abbots.js");
const { chat } = await import("../chat.js");
const { keyOf } = await import("../queries.js");
const { roved } = await import("../components/Segmented.jsx");

const { FULL, EMPTY, SAID, SAID_OBJECT, HEARD, LISTED, ASLEEP, NEAR_CAP, PAUSED, BUSY, VIEW_ONLY, CHIEF, PROJECTS, RAIL, STANDUP, ASK } = await import("./abbot-fixtures.js");
const { journalEntries, journals } = await import("../reads/journals.js");

const page = (entries) => ({ pages: [{ entries, next: null }], pageParams: [null] });

function draw(t, panel, said = [], { heard = [], sent = [], asks = [LISTED], read = true, href = "/abbots/bonjour", size = "wide", reports } = {}) {
  cache.setQueryData(abbot("bonjour").queryKey, panel);
  if (reports) cache.setQueryData(abbotReports("bonjour").queryKey, reports);
  if (read) {
    cache.setQueryData(journalEntries("abbot-bonjour", "said").queryKey, page(said));
    cache.setQueryData(journalEntries("abbot-bonjour", "heard").queryKey, page(heard));
  }
  cache.setQueryData(keyOf("asks"), { asks, bands: [], older: { answered: 0, withdrawn: 0 } });
  chat.set({ drafts: new Map(), sent: new Map([["bonjour", sent]]) });
  t.after(() => cache.clear());
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ size, href }}><Abbot /></Place.Provider></QueryClientProvider>);
}

test("a wide page opens on Talk, with beside it only what the head's line does not say: its plan and its last wakes", (t) => {
  const html = draw(t, CHIEF);
  assert.match(html, /<h1>Chief<\/h1><p class="t-dim">Runs the admin, billing and docs projects to done\.<\/p>/);
  assert.match(html, /role="radio" aria-checked="true" tabindex="0"><svg[^>]*>.*?<\/svg>Talk</);
  assert.match(html, /Post the summary to the team channel\?/);
  const aside = html.slice(html.indexOf('<aside class="aaside"'));
  assert.match(aside, /<h2 class="ah">Plan<\/h2><p class="abrief">Admin redesign<\/p>.*1 of 6 steps done.*Step 2, running: Shell layout behind the admin flag/);
  assert.match(aside, /<h2 class="ah">Last 5 wakes<\/h2><figure class="wakebars">.*aria-label="5 wakes, oldest first, from 04:31 to 09:12\. 3 acted, 1 wrote a note, 1 went back to sleep\.".*<figcaption>3 acted, 1 wrote a note, 1 went back to sleep\.<\/figcaption><\/figure>.*See what it watches/);
  assert.doesNotMatch(aside, /Wakes next|<h2 class="ah">Journal/, "the head's line says when it wakes, and Watching holds the journal");
  const watching = draw(t, FULL, [], { href: "/abbots/bonjour#watching" });
  assert.match(watching, /<a href="\/abbots\/bonjour\?journal=standup#journal">standup<\/a>/);
  assert.match(watching, /schedule\. Weekdays at 07:00/);
  assert.doesNotMatch(watching.slice(watching.indexOf("<aside")), /wakes?<\/h2>/i, "the aside leaves out the view it sits beside");
  assert.doesNotMatch(html, /<img src=x/, "an agent's text renders as text");
});

test("each view says what fills it when it is empty, and an abbot with no project or trigger says so", (t) => {
  const plan = draw(t, EMPTY, [], { size: "compact", href: "/abbots/bonjour#plan" });
  assert.match(plan, /Bonjour has no project, so it keeps no plan\./);
  assert.match(plan, /Nothing closed in the last 7 days\./);
  const watching = draw(t, ASLEEP, [], { size: "compact", href: "/abbots/bonjour#watching" });
  assert.match(watching, /It owns no trigger yet\. A message in Talk still wakes it\./);
  assert.match(watching, /No wake is set\. A message in Talk or a trigger&#x27;s event wakes it\./);
  assert.match(watching, /It has not woken yet\./);
  assert.doesNotMatch(watching, /Wake now/, "the server has no write that wakes it");
});

test("a phone shows the open ask first, above the views, then its journal notes oldest first, with the ask's options docked", (t) => {
  const html = draw(t, FULL, SAID, { size: "compact" });
  assert.match(html, /role="radio" aria-checked="true" tabindex="0"><svg[^>]*>.*?<\/svg>Talk</, "a phone opens on Talk");
  const open = html.indexOf("Post the summary");
  const views = html.indexOf('class="seg aviews"');
  const first = html.indexOf("Yesterday&#x27;s standup went out");
  const note = html.indexOf("&lt;img src=x");
  assert.ok(open > 0 && views > open && first > views && note > first, "the ask comes before the views, and the notes oldest first");
  assert.equal(html.match(/Post the summary to the team channel\?<\/a>/g).length, 1, "the thread leaves the ask to the head");
  assert.doesNotMatch(html, /<img src=x/, "a note renders as text");
  assert.match(html, /role="group" aria-label="Options for Post the summary to the team channel\?"/, "an ask shows its options");
  assert.match(html, />post</);
  assert.doesNotMatch(html, /\[&quot;post&quot;/, "an ask's options never show as JSON");
  assert.match(html, /href="\/tasks\/3">task 3<\/a>/, "a note links the task that wrote it");
  assert.equal(draw(t, EMPTY).includes("Bonjour has said nothing yet."), true);
});

test("an ask the asks listing does not hold yet keeps Answer and drops the options JSON", (t) => {
  const html = draw(t, FULL, SAID, { asks: [] });
  assert.match(html, /<p class="aq"><a href="\/asks\/4">Post the summary to the team channel\?<\/a><\/p>/, "its question opens the ask's page");
  assert.doesNotMatch(html, /\[&quot;post&quot;/);
});

test("the head shows one ask, the one the dock answers, with its context, and one line that moves to the next", (t) => {
  const second = { ...ASK, id: 5, what: 'Move the standup? ["move","keep"]', since: "2026-12-18T06:06:00Z" };
  const third = { ...ASK, id: 6, what: 'Skip Friday? ["skip","keep"]', since: "2026-12-18T06:07:00Z" };
  const asks = [{ ...LISTED, text: "The team channel has **40** people." }, { ...LISTED, id: 5, question: "Move the standup?" }, { ...LISTED, id: 6, question: "Skip Friday?" }];
  const html = draw(t, { ...FULL, needs: [ASK, second, third] }, SAID, { asks, size: "compact" });
  assert.equal(html.match(/class="aasked"/g).length, 1, "one card, however many wait");
  assert.match(html, /<section id="ask-4" class="aasked"[^]*?<a class="amore-asks" href="\/abbots\/bonjour\?ask=5">2 more asks: show the next[^]*?<p class="aq"><a href="\/asks\/4">Post the summary to the team channel\?<\/a><\/p><div class="actx"><div class="md"><p>The team channel has <strong>40<\/strong> people\.<\/p><\/div><\/div><\/section>/);
  assert.doesNotMatch(html, /class="dfor"/, "the dock leaves the naming to the head");
  const moved = draw(t, { ...FULL, needs: [ASK, second, third] }, SAID, { asks, size: "compact", href: "/abbots/bonjour?ask=6" });
  assert.match(moved, /<section id="ask-6" class="aasked"[^]*?href="\/abbots\/bonjour\?ask=4">2 more asks[^]*?Skip Friday\?/, "the address's ask is the one shown, and the next wraps round");
});

test("the conversation is the task's thread: entries on one rail, the open ask in the head, its options docked over the message box", (t) => {
  const html = draw(t, FULL, SAID, { heard: HEARD });
  assert.match(html, /<ol class="th" aria-label="Conversation with Bonjour"><li id="m-j8" class="e said"><p class="who"><span class="face pix s" aria-hidden="true"><svg class="pface"[^]*?<\/span><span><b>Bonjour<\/b>, <a href="\/tasks\/3">task 3<\/a><\/span><time/, "its words sit under its face and name");
  assert.match(html, /<section id="ask-4" class="aasked" aria-label="Bonjour asks you"><p class="who">.*?<b>Bonjour<\/b><span class="t-dim">asks you, [^<]+<\/span><a href="\/tasks\/1">task 1<\/a><\/p>/);
  assert.ok(html.indexOf('class="tdock"') > html.indexOf("</ol>"), "the dock follows the thread");
  const dock = html.slice(html.indexOf('<div class="tdock" tabindex="-1">'));
  assert.match(dock, /role="group" aria-label="Options for Post the summary to the team channel\?" data-ask="[^"]+">.*Answer with a note….*<form class="writeform say">/, "the dock holds the options, then the message box");
  assert.doesNotMatch(html, /class="bubble"|class="thread"/, "no bubble is left");
});

test("Plan leaves an ask to the conversation, and sends its other stopped items to the Desk", (t) => {
  const html = draw(t, FULL, [], { href: "/abbots/bonjour#plan" });
  assert.doesNotMatch(html, /stopped\. The Desk holds/);
  const blocked = { kind: "blocked", id: 7, task: 7, key: "cli:fix", step: "implement", what: "The tests failed twice.", since: ASK.since };
  assert.match(draw(t, { ...FULL, needs: [ASK, blocked] }, [], { href: "/abbots/bonjour#plan" }), /<a href="\/">1 of its tasks has stopped\. The Desk holds it, with its acts\.<\/a>/);
});

test("the empty conversation shows while its journal reads are off, with the message box", (t) => {
  const html = draw(t, EMPTY, [], { read: false });
  assert.match(html, /Bonjour has said nothing yet\. Write below to start\./);
  assert.match(html, /<label class="sr" for="abbot-say">Message Bonjour<\/label><textarea id="abbot-say"/);
  assert.match(html, /<button type="submit" class="btn primary" data-sendkey="" aria-keyshortcuts="Control\+Enter Meta\+Enter" aria-disabled="true">Send<kbd class="sendkbd" aria-hidden="true">Ctrl Enter<\/kbd><\/button>/);
});

test("the person's messages sit in the exchange: confirmed, sending, or failed with a retry", (t) => {
  const sending = { key: "sent-1", text: "Move it to 08:00.", at: "2026-12-18T07:00:00Z", state: "sending" };
  const failed = { key: "sent-2", text: "Skip <b>Friday</b>.", at: "2026-12-18T07:01:00Z", state: "failed", error: "the server answered 500" };
  const html = draw(t, FULL, SAID, { heard: HEARD, sent: [sending, failed] });
  assert.match(html, /<li id="m-h2" class="e me"><p class="who"><svg class="mk you"[^>]*aria-label="You">.*?<span>You<\/span><time/);
  assert.match(html, /Keep tomorrow&#x27;s standup to three lines\./);
  assert.match(html, /Sending<\/span><\/span><\/p><p class="said"><span class="ans typed">Move it to 08:00\.<\/span><\/p>/);
  assert.match(html, /<li id="m-sent-2" class="e me failed">.*Not sent: the server answered 500\. Your text is kept\.<\/span><\/span><\/p><p class="said"><span class="ans typed">Skip &lt;b&gt;Friday&lt;\/b&gt;\.<\/span><\/p><button type="button" class="btn secondary">Retry<\/button>/);
});

test("an abbot's message renders as markdown, and the person's own shows exactly what they typed", (t) => {
  const said = [{ id: "j7", kind: "said", body: "Moved **two** runs.\nNext: [click](javascript:alert(1)) <img src=x onerror=alert(1)>", task: "", task_id: null, runner: null, count: 1, written: "2026-12-18T06:05:00Z" }];
  const typed = ["Rename snake_case_name in src/*.rs and tests/*.rs", "Fix __init__.py, then a *b* c", "line one\nline two"];
  const heard = typed.map((body, at) => ({ id: `h${at + 5}`, kind: "heard", body, task: "", task_id: null, runner: null, count: 1, written: `2026-12-18T06:1${at}:00Z` }));
  const html = draw(t, FULL, said, { heard });
  assert.match(html, /<div class="md"><p>Moved <strong>two<\/strong> runs\.<br\/>Next: \[click\]\(javascript:alert\(1\)\) &lt;img src=x onerror=alert\(1\)&gt;<\/p><\/div>/);
  assert.doesNotMatch(html, /<img|href="javascript/);
  for (const body of typed) assert.ok(html.includes(`<span class="ans typed">${body}</span>`), body);
});

test("a sent message leaves the waiting list once its heard entry arrives, and waits after the known ones", () => {
  const sent = [{ key: "sent-1", text: "Keep tomorrow's standup to three lines.", at: "2026-12-18T06:09:00Z", state: "sent", heard: "h2" }, { key: "sent-2", text: "And Friday?", at: "2026-12-17T00:00:00Z", state: "sending" }];
  assert.deepEqual(conversation(FULL, SAID, [], sent).map((message) => message.id), ["j8", "j9", "n4-ask", "sent-1", "sent-2"]);
  assert.deepEqual(conversation(FULL, SAID, HEARD, sent).map((message) => message.id), ["j8", "j9", "n4-ask", "h2", "sent-2"]);
});

test("a reply follows the message it answers: by the log's order across clocks, and by time to the millisecond", () => {
  const message = { id: "h", kind: "heard", body: "Ready?", written: "2026-12-20T09:00:00Z", seq: 10 };
  const ids = (said, heard = [message]) => conversation(EMPTY, said, heard).map((entry) => entry.id);
  assert.deepEqual(ids([{ id: "s", kind: "said", body: "Yes.", written: "2026-12-20T08:59:58Z", seq: 11 }]), ["h", "s"]);
  assert.deepEqual(ids([{ id: "s", kind: "said", body: "Yes.", written: "2026-12-20T08:59:58Z", seq: null }]), ["h", "s"]);
  const unordered = { ...message, seq: null };
  assert.deepEqual(ids([{ id: "s", kind: "said", body: "Yes.", written: "2026-12-20T09:00:00.5Z" }], [unordered]), ["h", "s"]);
  assert.deepEqual(ids([{ id: "s", kind: "said", body: "Yes.", written: "2026-12-20T09:00:00.25Z", seq: 9 }]), ["s", "h"]);
});

test("a note's text is its string, else its text or summary field, else its JSON", () => {
  assert.equal(noteText("Sent."), "Sent.");
  assert.equal(noteText(SAID_OBJECT.body), "The digest is shorter now.");
  assert.equal(noteText({ summary: "Short" }), "Short");
  assert.equal(noteText({ n: 1 }), '{"n":1}');
  assert.equal(conversation(EMPTY, [SAID_OBJECT])[0].text, "The digest is shorter now.");
  assert.equal(withoutOptions('Go? ["yes","no"]'), "Go?");
  assert.equal(withoutOptions("Use [brackets] here"), "Use [brackets] here");
});

test("the state line says each state, thinks while the person's message is the newest, and links the breaker's ask", () => {
  const mine = [{ id: "h1", mine: true }];
  assert.deepEqual(stateLine({ state: "asleep" }, mine), { state: "asleep", words: "Asleep" });
  assert.equal(stateLine({ state: "awake" }, mine).words, "Awake, thinking about your message");
  assert.equal(stateLine({ state: "awake" }, [{ id: "j1" }]).words, "Awake");
  assert.deepEqual(stateLine({ state: "paused", breaker: { ask: 9, task: 2 } }, []).link, { href: "/asks/9", words: "Answer its ask" });
  assert.equal(stateLine({ state: "paused", breaker: null }, []).link, null);
  assert.match(stateLine({ state: "capped" }, []).words, /^Capped/);
  assert.equal(stateLine({ state: "retired" }, []).words, "Retired. A message still wakes it.");
  assert.equal(stateLine({ state: null }, mine), null);
});

test("Enter sends off a touch screen, and Shift+Enter, a composition or a touch screen adds a line", () => {
  assert.equal(entersSend({ key: "Enter", shiftKey: false, isComposing: false }, true), true);
  assert.equal(entersSend({ key: "Enter", shiftKey: false, nativeEvent: { isComposing: true } }, true), false, "React's event carries the composition on its native event");
  assert.equal(entersSend({ key: "Enter", shiftKey: false, keyCode: 229, nativeEvent: {} }, true), false, "the Enter that ends a composition reports key code 229");
  assert.equal(entersSend({ key: "Enter", shiftKey: true, isComposing: false }, true), false);
  assert.equal(entersSend({ key: "Enter", shiftKey: false, isComposing: true }, true), false);
  assert.equal(entersSend({ key: "Enter", shiftKey: false, nativeEvent: { isComposing: true } }, true), false, "React's event carries the composition on nativeEvent");
  assert.equal(entersSend({ key: "Enter", shiftKey: false, isComposing: false }, false), false);
  assert.equal(entersSend({ key: "a", shiftKey: false, isComposing: false }, true), false);
});

test("the conversation sorts its notes and open asks by time, and leaves out what closed", () => {
  assert.deepEqual(conversation(FULL, SAID).map((message) => message.id), ["j8", "j9", "n4-ask"]);
  assert.equal(conversation(FULL, SAID).at(-1).text, "Post the summary to the team channel?");
  assert.deepEqual(conversation(EMPTY, []), []);
});

test("the view switch is one tab stop over Talk, Reports, Watching and Plan, and the arrow keys, Home and End move the choice", (t) => {
  const html = draw(t, FULL);
  assert.equal(html.match(/role="radio"[^>]*tabindex="0"/g).length, 1, "only the checked option is a tab stop");
  assert.deepEqual([...html.matchAll(/role="radio"[^>]*><svg[^>]*>.*?<\/svg>(\w+)</g)].map(([, name]) => name), ["Talk", "Reports", "Watching", "Plan"]);
  assert.match(draw(t, FULL, [], { href: "/abbots/bonjour#work" }), /aria-checked="true" tabindex="0"><svg[^>]*>.*?<\/svg>Plan</, "the older Work part opens Plan");
  assert.equal(roved("ArrowRight", 0, 2), 1);
  assert.equal(roved("ArrowDown", 1, 2), 0, "it wraps past the last option");
  assert.equal(roved("ArrowLeft", 0, 2), 1, "it wraps past the first option");
  assert.equal(roved("ArrowUp", 1, 2), 0);
  assert.equal(roved("Home", 1, 2), 0);
  assert.equal(roved("End", 0, 2), 1);
  assert.equal(roved("Enter", 0, 2), null, "another key moves nothing");
});

test("the head says since when the abbot sleeps, and Watching shows its spend with no bar when it has no cap", (t) => {
  const html = draw(t, ASLEEP, [], { href: "/abbots/bonjour#watching" });
  assert.match(html, /<span class="astate asleep"><span class="dot" aria-hidden="true"><\/span>Asleep since 04:31<\/span>/);
  assert.doesNotMatch(html.slice(0, html.indexOf("aviews")), /role="meter"/, "the head draws no meter without a day cap");
  assert.match(html, /\$0\.84 today, \$0\.12 in the last hour\. No caps set\./);
  assert.doesNotMatch(html, /role="progressbar"/);
});

test("the head draws today's spend against its day, and Watching's caps the last hour against its burn, ochre from 80%", (t) => {
  const html = draw(t, NEAR_CAP, [], { href: "/abbots/bonjour#watching" });
  assert.match(html, /Awake since 09:12<\/span><span>Next wake [^<]+<\/span><span class="aspend near"><span class="meter" role="meter" aria-label="Spend today against its day cap" aria-valuemin="0" aria-valuemax="100" aria-valuenow="82" aria-valuetext="\$2\.46 of \$3\.00 today">.*?<span class="num">\$2\.46 of \$3\.00 today, 82% of its day<\/span>/);
  assert.match(html, /<div class="gauge near"><span class="gl"><span>Today<\/span><span class="num"><b>\$2\.46<\/b> <span class="t-dim">of \$3\.00<\/span><\/span><\/span><div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="82" aria-label="\$2\.46 of its \$3\.00 day"><span style="width:82%"><\/span><\/div><span class="gn">82% of its day\.<\/span><\/div>/);
  assert.match(html, /<div class="gauge "><span class="gl"><span>Last hour<\/span>.*aria-valuenow="40" aria-label="\$0\.40 of its \$1\.00 an hour"/);
});

test("a paused abbot says since when, links its breaker's ask, and draws its hour red past its burn", (t) => {
  const html = draw(t, PAUSED, [], { href: "/abbots/bonjour#watching" });
  assert.match(html, /Paused by its breaker since 03:12\. <a href="\/asks\/4">Answer its ask<\/a>/);
  assert.match(html, /<div class="gauge over">.*Over its \$1\.00 an hour\./);
});

test("Plan lists the tasks no step holds with their cost, and Watching logs each wake with its cause, its triage's words and its cost", (t) => {
  const plan = draw(t, BUSY, [], { href: "/abbots/bonjour#plan" });
  assert.match(plan, /Given out<span class="t-dim">2 running<\/span>/);
  const workers = [...plan.matchAll(/<a class="row" href="\/tasks\/(\d+)">.{0,400}?<span class="aside" aria-hidden="true"><span class="age num">(\$[\d.]+)<\/span><\/span><span class="parts"><span class="mono">[^<]*<\/span><span>(implement|verify), (\w+)<\/span>/g)].map((row) => [row[1], row[4], row[2]]);
  assert.deepEqual(workers, [["21", "running", "$0.62"], ["22", "running", "$0.18"], ["19", "done", "$0.31"]]);
  cache.setQueryData(journalEntries("abbot-bonjour", "triage").queryKey, page([{ id: "t1", kind: "triage", body: { outcome: "act", summary: "The 5xx rate came from one pod", wake: 20 } }]));
  const html = draw(t, { ...BUSY, automations: [STANDUP, { ...STANDUP, trigger: "alerts", source: "slack", next: null, when: "on slack alerts" }] }, [], { href: "/abbots/bonjour#watching" });
  assert.match(html, /<h2 class="ah">Wake log<span class="t-dim">last 5<\/span><\/h2>/);
  assert.match(html, /<a href="\/tasks\/20"><span class="wtime num">09:12<\/span><span class="wbody"><span class="wcause"><svg[^>]*>.*?<\/svg><b>API 5xx rate over 2%<\/b><span class="t-dim">slack, alerts<\/span><\/span><span class="by"><span class="face pix s"[^]*?<b>Bonjour<\/b><span class="wsaid">The 5xx rate came from one pod<\/span><\/span><\/span><span class="wcost num">\$0\.21<\/span>/, "the triage's words follow the abbot's name");
  assert.match(html, /<b>Your message<\/b><\/span><span class="t-dim">It acted\.<\/span>/, "with no sentence, Priory says the outcome");
  assert.match(html, /<b>alerts-977<\/b>/, "a wake with no title shows its key");
  assert.match(html, /Woke at 09:12: API 5xx rate over 2%/, "a trigger's latest reading is its newest wake");
  assert.equal([...html.matchAll(/href="\/tasks\/(15|16|17|18|20)"/g)].length, 5);
  assert.doesNotMatch(html + plan, /<img src=x/);
});

test("a view-only daemon's panel hides the meter, workers and wakes behind one line", (t) => {
  for (const view of ["plan", "watching"]) {
    const html = draw(t, VIEW_ONLY, [], { href: `/abbots/bonjour#${view}` });
    assert.doesNotMatch(html, /class="ameter"|role="meter"/);
    assert.doesNotMatch(html, /\$0\.00/);
    assert.equal(html.match(/Spend, workers and wakes show on the machine that runs this abbot\./g)?.length, 1, view);
    assert.doesNotMatch(html, /class="astate/, "it says no state");
  }
});

test("a status another runner posted says which runner and its age, prominently once 15 minutes old", (t) => {
  const ago = (minutes) => new Date(Date.now() - minutes * 60000).toISOString();
  const fresh = draw(t, { ...BUSY, from: { runner: "desktop", at: ago(2) } }, [], { href: "/abbots/bonjour#plan" });
  assert.match(fresh, /<span class="astate awake">.*<\/span><span class="afrom t-dim">From desktop, 2 min ago<\/span>/);
  assert.match(fresh, /href="\/tasks\/desktop:cli%3Arollback-api"/, "a worker opens its runner's task");
  assert.doesNotMatch(fresh, /show on the machine that runs this abbot/);
  const stale = draw(t, { ...BUSY, from: { runner: "desktop", at: ago(15) } });
  assert.equal(stale.match(/<span class="afrom warnline"><svg[^>]*>.*?<\/svg>From desktop, 15 min ago\. It may still run there\.<\/span>/g)?.length, 1, "being offline is said once");
  assert.doesNotMatch(draw(t, BUSY), /class="afrom/, "this machine's own status names no runner");
  assert.equal(fromLine({ runner: "desktop", at: new Date().toISOString() }, Date.now(), () => "just now").words, "From desktop, just now");
  const beat = Date.parse("2026-12-20T09:00:00Z");
  const due = beat + 5.5 * 60 * 1000;
  assert.equal(fromLine({ runner: "desktop", at: new Date(beat).toISOString() }, due, () => "5 min").stale, false, "an idle abbot's runner posts again every 5 minutes, so its last post never reads stale");
});

test("the state line says until when a capped or stay-paused abbot waits, and since when it was retired", () => {
  const at = new Date();
  at.setHours(6, 0, 0, 0);
  assert.equal(stateLine({ state: "capped", state_until: at.toISOString() }, []).words, "Capped until 06:00");
  assert.equal(stateLine({ state: "paused", state_since: at.toISOString(), state_until: at.toISOString(), breaker: null }, []).words, "Paused by its breaker until 06:00");
  assert.equal(stateLine({ state: "retired", state_since: "2026-12-18T22:10:00Z" }, []).words, `Retired since ${new Date("2026-12-18T22:10:00Z").toLocaleDateString("en", { month: "short", day: "numeric" })}. A message still wakes it.`);
  const tomorrow = new Date(at.getTime() + 24 * 3600 * 1000).toISOString();
  assert.match(stateLine({ state: "capped", state_until: tomorrow }, []).words, /^Capped until \w{3} \d+, 06:00$/);
  assert.equal(meter(null), null, "a view-only machine has no spend");
  assert.equal(wakeLine({ at: at.toISOString(), source: null, trigger: "linear" }), "06:00, linear", "a trigger the abbot does not own names no source");
  assert.match(meter({ today: 0, day: 1, hour: 0, burn: null, unpriced: true }).unpriced, /percent caps hold nothing/);
});

test("Plan draws a tab per project, and the first one's issues as rungs with their state in words and their tasks under them", (t) => {
  const html = draw(t, CHIEF, [], { href: "/abbots/bonjour#plan" });
  assert.match(html, /aria-selected="true" tabindex="0"[^>]*>Admin redesign<span class="num">1\/6<\/span>/);
  assert.match(html, /aria-selected="false" tabindex="-1"[^>]*>Billing export<\/button>/, "a plan in words has no count");
  assert.match(html, /The new admin shell behind a flag by January 15\./);
  assert.match(html, /<span>1 of 6 steps done, step 2 is running<\/span>/);
  assert.match(html, /1 of 2 workers running\. Its daily wake is at \d\d:\d\d\./);
  const words = [...html.matchAll(/<span class="rtitle">([^<]*)<\/span><span class="rword">([^<]*)<\/span>/g)].map(([, title, word]) => [title, word]);
  assert.deepEqual(words.map(([, word]) => word), ["Done", "Running", "Your turn", "Stopped", "Waiting on ENG-41", "Next"]);
  assert.match(html, /<li class="rung" data-state="running" aria-current="step">/, "the first issue not done is the current step");
  assert.match(html, /<a class="given" href="\/tasks\/21"><span class="sti[^"]*"><i class="dot"><\/i>running<\/span><span class="mono">rollback-api<\/span><span class="gtitle">Build the shell layout<\/span>/);
  assert.match(html, /2 older tasks for this step/);
  assert.match(html, /href="\/abbots\/bonjour\?journal=abbot-bonjour\.admin#journal">Open its journal/);
  assert.match(html, /Given out, no step/, "a worker an issue lists shows once, under its step");
  assert.equal(html.match(/href="\/tasks\/21"/g).length, 1);
  assert.doesNotMatch(html, /<img src=x/, "an issue's title renders as text");
});

test("an abbot with no projects draws no tabs", (t) => {
  assert.doesNotMatch(draw(t, FULL), /aria-label="Projects"/);
  assert.doesNotMatch(draw(t, { ...FULL, projects: [] }), /aria-label="Projects"/);
});

test("a project's facts say its workers and daily wake, and a missing plan says so", () => {
  const [admin, billing, docs] = PROJECTS;
  assert.equal(projectView(billing).empty, null, "a plan in words is a plan");
  assert.equal(projectView(docs).empty, "No plan yet. Its daily wake writes one.");
  assert.match(projectView(docs).line, /^0 workers running\. Its daily wake is at/);
  assert.equal(projectView({ ...admin, workers: { running: null, max: 2 }, next_wake: null }).line, "");
});

const minutesAgo = (minutes) => new Date(Date.now() - minutes * 60000).toISOString();

// Midday and ten past midnight in local time, so a silence of 42 minutes stays on one day or crosses into the last.
const MIDDAY = new Date(2026, 11, 17, 12, 0).getTime();
const PAST_MIDNIGHT = new Date(2026, 11, 18, 0, 10).getTime();

test("each abbot's turn says what waits on the person, why it waits, what it does, or what it did and when it wakes", (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: MIDDAY });
  const now = Date.now();
  const asleep = { ...ASLEEP, automations: [STANDUP, { ...STANDUP, trigger: "abbot-bonjour-compact", next: "2026-12-19T04:00:00Z" }] };
  assert.equal(turnOf(asleep, now).words, `It has not woken yet. Next wake ${new Date(STANDUP.next).toLocaleDateString("en", { weekday: "short" })} ${new Date(STANDUP.next).toLocaleTimeString("en", { hour: "2-digit", minute: "2-digit", hour12: false })}.`, "its compaction is no wake");
  assert.equal(turnOf({ ...ASLEEP, wakes: [{ what: "Sent the standup.", trigger: "standup" }] }, now).words, "Last: Sent the standup. No schedule: a message or a trigger wakes it.");
  assert.deepEqual(turnOf({ ...ASLEEP, needs: [ASK] }, now), { word: "1 ask", yours: 1, words: "Post the summary to the team channel?", at: ASK.since });
  assert.equal(turnOf({ ...PAUSED, needs: [ASK] }, now).word, "paused", "a breaker's pause comes first");
  const stopped = { kind: "failed", id: 9, task: 12, what: "The link checker timed out.", since: ASK.since };
  assert.equal(turnOf({ ...BUSY, needs: [stopped] }, now).word, "awake", "a stopped task is no ask, and hides no state");
  assert.equal(turnOf({ ...ASLEEP, needs: [stopped, ASK] }, now).word, "1 ask", "only its asks are counted");
  assert.equal(turnOf({ ...BUSY, needs: [], wakes: [{ what: "Rolling back the API." }] }, now).words, "Awake: Rolling back the API.");
  assert.equal(turnOf({ ...ASLEEP, state: "capped", state_until: null }, now).words, "It spent its day.");
  assert.equal(turnOf({ ...ASLEEP, state: "retired" }, now).words, "Retired. A message still wakes it.");
  assert.equal(turnOf({ ...VIEW_ONLY, needs: [] }, now).word, "elsewhere");
  assert.equal(turnOf({ ...ASLEEP, from: { runner: "desktop", at: minutesAgo(42) } }, now).words, "desktop is silent since 11:18. It may still run there.");
  assert.equal(turnOf({ ...ASLEEP, from: { runner: "desktop", at: minutesAgo(2) } }, now).word, "asleep", "a fresh post is no silence");
});

test("a silence that began before midnight says its date, not its time", (t) => {
  t.mock.timers.enable({ apis: ["Date"], now: PAST_MIDNIGHT });
  assert.equal(turnOf({ ...ASLEEP, from: { runner: "desktop", at: minutesAgo(42) } }, Date.now()).words, "desktop is silent since Dec 17. It may still run there.");
});

test("spend is a share of the week once a usage rate prices the plan, and dollars without one", () => {
  assert.equal(amount(0.84, null), "$0.84");
  assert.equal(amount(0.84, 2), "0.42%");
  assert.equal(amount(3, 2), "1.5%");
  const shown = meter({ today: 1, day: 4, hour: 0.5, burn: null, rate: 2, workers: 0, unpriced: false });
  assert.equal(shown.bars[0].name, "0.5% of its 2% day");
  assert.equal(meter({ today: 1, day: null, hour: 0.5, burn: null, rate: 2 }).line, "0.5% of the week today, 0.25% in the last hour. No caps set.");
});

const LIST = [{ ...FULL, ...ASLEEP, id: "bonjour", name: "Bonjour", needs: [ASK] }, { ...BUSY, id: "lookout", name: "Lookout", journal: "abbot-lookout", needs: [], wakes: [{ what: "Rolling back the API." }] }, { ...ASLEEP, id: "scribe", name: "Scribe", journal: "abbot-scribe" }];

function list(t, { abbots = RAIL, panels = LIST, size = "wide" } = {}) {
  if (panels) cache.setQueryData(abbotList.queryKey, { abbots: panels });
  t.after(() => cache.clear());
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={{ size, href: "/abbots", abbots }}><Abbot /></Place.Provider></QueryClientProvider>);
}

test("the directory puts For you above the abbots in the person's order, each with its state, its last words, its next wake and its spend", (t) => {
  cache.setQueryData(journalEntries("abbot-lookout", "said").queryKey, page([{ ...SAID[1], id: "l1", body: "Rolled back the API." }]));
  const stopped = { kind: "failed", id: 9, task: 12, key: "cli:sweep", step: "implement", what: "The link checker timed out.", since: ASK.since };
  const panels = [LIST[0], { ...LIST[1], needs: [stopped] }, LIST[2]];
  const html = list(t, { abbots: [RAIL[1], RAIL[0], RAIL[2]], panels });
  assert.deepEqual([...html.matchAll(/class="aforrow[^"]*" href="([^"]+)"/g)].map(([, href]) => href), ["/tasks/12", "/abbots/bonjour?ask=4"], "a stopped task comes before an ask");
  assert.match(html, /<b>Lookout&#x27;s task failed<\/b>.*<span class="l2">The link checker timed out\.<\/span>.*<b>Bonjour asks<\/b>.*<span class="l2">Post the summary to the team channel\?<\/span>/);
  assert.ok(html.indexOf("For you") < html.indexOf('class="alist"'), "For you sits above the abbots");
  assert.deepEqual([...html.matchAll(/class="arowlink" href="\/abbots\/(\w+)"/g)].map(([, id]) => id), ["lookout", "bonjour", "scribe"]);
  assert.match(html, /<span class="l2">Rolled back the API\.<\/span>/, "its own words under its face and name");
  assert.match(html, /<span class="l2"><span class="t-dim">Scribe has said nothing yet\.<\/span><\/span>/, "Priory's line is muted");
  assert.match(html, /<b>Lookout<\/b><span class="astate-w awake">Awake<\/span><\/span>/, "its state beside its name, which its stopped task does not hide");
  assert.match(html, /<span class="l3"><span>Next wake \w{3} \d\d:\d\d<\/span><span class="aspent num">\$1\.20 of \$3\.00<\/span><span class="meter" role="meter" aria-label="Lookout&#x27;s spend today"/);
  assert.match(list(t, { panels: [LIST[0], { ...LIST[1], spend: NEAR_CAP.spend }, LIST[2]] }), /<span class="l3 near"><span>Next wake[^<]*<\/span><span class="aspent num">\$2\.46 of \$3\.00/, "from 80% of its day its meter turns ochre, as the head's does");
  assert.doesNotMatch(list(t, { panels: [{ ...LIST[0], needs: [] }, LIST[1], LIST[2]] }), /For you|Everyone/, "with nothing waiting, no group head");
  assert.match(html, /<h1>Abbots<\/h1><button type="button" class="ghost">Edit order<\/button>/);
  assert.match(html, /aria-current="page"[^>]*>.*?<b>Lookout<\/b>/, "a wide screen opens the first abbot beside its directory");
});

test("the Abbots page says how to add one when there is none, and draws its rows before their turns are read", (t) => {
  assert.match(list(t, { abbots: [] }), /No abbots yet\. An abbot is a file under <code>abbots\/<\/code> in the factory\./);
  const unread = list(t, { panels: null, size: "compact" });
  assert.equal([...unread.matchAll(/class="arowlink"/g)].length, 3);
  assert.match(unread, /Hold and drag an abbot to move it\.<\/p><button type="button" class="ghost">Edit order<\/button><\/div><\/section>/, "a phone keeps Edit order under the rows");
});

test("a phone's head says its state and today's spend, and Watching's journal opens a journal the abbot owns", (t) => {
  const header = draw(t, NEAR_CAP, [], { size: "compact" });
  assert.match(header, /<div class="avitals"><span class="astate awake">.*<\/span><span class="aspend near"><span class="meter" role="meter"/);
  assert.doesNotMatch(header, /Last hour|It spent its day/);
  assert.doesNotMatch(header, /class="aaside"/, "a phone keeps no aside");
  cache.setQueryData(journals().queryKey, { journals: [{ trigger: "abbot-bonjour", entries: 1, documents: 0, bytes: 10, limit: 8388608, written: ASK.since, keep: 200, reads: [] }, { trigger: "standup", entries: 0, documents: 0, bytes: 0, limit: 8388608, written: ASK.since, keep: 200, reads: [] }, { trigger: "nightly", entries: 0, documents: 0, bytes: 0, limit: 8388608, written: ASK.since, keep: 200, reads: [] }] });
  const journal = draw(t, FULL, [], { size: "compact", href: "/abbots/bonjour?journal=standup#journal" });
  assert.match(journal, /aria-checked="true" tabindex="0"><svg[^>]*>.*?<\/svg>Watching</, "the journal opens under Watching");
  assert.match(journal, /<p class="aback"><a href="\/abbots\/bonjour#watching">/);
  assert.match(journal, /<p class="jline"><span>Journal, [^<]+<\/span>, keeps its newest 200 entries<\/p>/);
  assert.match(journal, /<label class="chip"><span>Journal<\/span><select><option value="abbot-bonjour">abbot-bonjour<\/option><option value="standup" selected="">standup<\/option><\/select>/);
  assert.doesNotMatch(journal, /nightly/, "a journal it does not own is not its");
  assert.match(draw(t, FULL, [], { size: "compact", href: "/abbots/bonjour?journal=nightly#journal" }), /<option value="abbot-bonjour" selected="">/, "an address naming another's journal opens its own");
  cache.setQueryData(journals().queryKey, { journals: [{ trigger: "abbot-bonjour", entries: 1, documents: 0, bytes: 10, limit: 8388608, written: ASK.since, keep: 200, reads: [] }] });
  assert.doesNotMatch(draw(t, FULL, [], { size: "compact", href: "/abbots/bonjour#journal" }), /<span>Journal<\/span><select/, "one journal needs no menu");
});

test("a dock names the ask it answers once its options took the place of another, so a bare option never answers an ask the page does not name", () => {
  const first = { ...LISTED, id: 4 };
  const second = { ...LISTED, id: 5, question: "Post the digest too?" };
  assert.deepEqual(docked([first, second], "ask-5", 4), { ask: second, named: true });
  assert.deepEqual(docked([first], null, 4), { ask: first, named: false });
  assert.deepEqual(docked([second], null, 4), { ask: second, named: true }, "the first was answered on another device");
});

test("a held key presses an option once, so Enter held does not go on to press Undo", () => {
  let stopped = 0;
  keyOnce({ repeat: true, preventDefault: () => (stopped += 1) });
  keyOnce({ repeat: false, preventDefault: () => (stopped += 10) });
  assert.equal(stopped, 1);
});

test("while the person types on a short screen, the dock folds the options to one line that names the ask, and keeps the box and Send", (t) => {
  cache.setQueryData(keyOf("asks"), { asks: [LISTED], bands: [], older: { answered: 0, withdrawn: 0 } });
  t.after(() => cache.clear());
  const dock = (folded) => renderToStaticMarkup(<QueryClientProvider client={cache}><AbbotDock panel={FULL} open={[LISTED]} target="" dockTo={() => ""} folded={folded} /></QueryClientProvider>);
  const html = dock(true);
  assert.doesNotMatch(html, /data-answer/, "no option shows, so none answers");
  assert.match(html, /<button type="button" class="afold" aria-expanded="false"><span>Answer <b>Post the summary to the team channel\?<\/b><\/span>/);
  assert.match(html, /<textarea id="abbot-say"[^>]*><\/textarea><button type="submit" class="btn primary"[^>]*>Send<kbd[^>]*>Ctrl Enter<\/kbd><\/button>/);
  assert.match(dock(false), /data-answer="0"/);
});

test("a failed send says so on Talk while another view shows", (t) => {
  const failed = { key: "sent-2", text: "Skip Friday.", at: "2026-12-18T07:01:00Z", state: "failed", error: "the server answered 500" };
  const html = draw(t, FULL, SAID, { heard: HEARD, sent: [failed], size: "compact", href: "/abbots/bonjour#plan" });
  assert.match(html, /role="radio" aria-checked="false" tabindex="-1"><svg[^>]*>.*?<\/svg>Talk<span class="t-danger">, not sent<\/span><\/button>/);
  assert.doesNotMatch(draw(t, FULL, SAID, { heard: HEARD, size: "compact", href: "/abbots/bonjour#plan" }), /not sent/);
});

test("Watching's journal shows its newest entry's age apart from its words, which open that entry", (t) => {
  const note = { id: "n13", kind: "note", body: "Wake 14: tasks 212 and 219 still open, cursor 9005 seen.\n\n## Open\n\n- `ENG-212`", task: "abbot:bonjour", task_id: null, runner: null, count: 1, written: ASK.since };
  cache.setQueryData(journalEntries("abbot-bonjour", null).queryKey, page([note]));
  cache.setQueryData(journals().queryKey, { journals: [{ trigger: "abbot-bonjour", entries: 13, documents: 0, bytes: 10, limit: 8388608, written: ASK.since, keep: 200, reads: [] }] });
  const html = draw(t, ASLEEP, [], { href: "/abbots/bonjour#watching" });
  assert.match(html, /<p class="ajnewest"><time dateTime="[^"]+" title="[^"]*">[^<]+<\/time><a href="\/abbots\/bonjour#entry-n13">Wake 14: tasks 212 and 219 still open, cursor 9005 seen\.<\/a><\/p>/);
  assert.match(html, /<a href="\/abbots\/bonjour#journal">Open the journal, 13 entries/);
});

const OWN = [
  { task: "a:7", date: "2026-12-29", put: "2026-12-29T12:02:00Z", greeting: "Good morning", headline: "A calm night for orders", line: "41 orders, 14 card errors.", picks: { open: 4, total: 5 }, runner: "a" },
  ...[3, 2, 1].map((task) => ({ task, date: `2026-12-2${task}`, put: `2026-12-2${task}T12:02:00Z`, greeting: `Report ${task}`, headline: `Report ${task}`, line: null, picks: { open: 0, total: 0 }, runner: null })),
];

test("its Reports view lists only its own reports, newest first, and beside another view the newest three link to all", (t) => {
  const html = draw(t, CHIEF, [], { href: "/abbots/bonjour#reports", reports: OWN });
  assert.match(html, /role="radio" aria-checked="true" tabindex="-?\d"><svg[^>]*>.*?<\/svg>Reports</);
  const view = html.slice(html.indexOf('<ol class="areports">'), html.indexOf("<aside"));
  assert.deepEqual([...view.matchAll(/<b>([^<]+)<\/b>/g)].map((each) => each[1]), ["A calm night for orders", "Report 3", "Report 2", "Report 1"]);
  assert.match(view, /<a class="areport" href="\/abbots\/bonjour\?report=a%3A7#reports"><span class="when">Tue 29 Dec(?: 2026)?, \d\d:\d\d, on a<\/span>.*<span class="picks">4 picks open<\/span>/);
  assert.doesNotMatch(html.slice(html.indexOf("<aside")), /<h2 class="ah">Reports/, "the aside leaves out the view it sits beside");
  const talk = draw(t, CHIEF, [], { reports: OWN });
  const aside = talk.slice(talk.indexOf("<aside"));
  assert.equal((aside.match(/\?report=/g) ?? []).length, 3);
  assert.match(aside, /A calm night for orders<\/a><span>Tue 29 Dec(?: 2026)?, \d\d:\d\d\. 4 picks open<\/span>/);
  assert.match(aside, /<a href="\/abbots\/bonjour#reports">All 4 of its reports/);
});

test("an abbot that wrote no report says so in one line, with no due time the server does not send", (t) => {
  const html = draw(t, CHIEF, [], { href: "/abbots/bonjour#reports", reports: [], size: "compact" });
  assert.match(html, /<p class="abrief t-dim">Chief has written no report yet\.<\/p>/);
  assert.doesNotMatch(html, /due|Next report/);
});

test("a report opens in the reader on the abbot's page, its back link to its Reports view, and Ask its talk where no talk sits beside it", (t) => {
  cache.setQueryData(keyOf("report", { all: {}, reportShown: "a:7" }), fixture);
  const wide = draw(t, CHIEF, [], { href: "/abbots/bonjour?report=a%3A7#reports", reports: OWN });
  assert.match(wide, /<a class="back" href="\/abbots\/bonjour#reports"><svg[^>]*>.*?<\/svg>Chief<\/a>/);
  assert.match(wide, /class="panel report"/, "the reader Reports uses");
  assert.match(wide, /<a class="btn secondary rask" data-action="ask-abbot" aria-keyshortcuts="A" href="\/abbots\/bonjour\?reading=a%3A7#talk">.*?Ask Chief<\/span><\/a>/, "under 1121 px the talk has no room beside it");
  assert.doesNotMatch(wide, /class="seg aviews"|<aside/, "the report takes the place of the head and views");
  cache.setQueryData(keyOf("report", { all: {}, reportShown: "a:7" }), fixture);
  const phone = draw(t, CHIEF, [], { href: "/abbots/bonjour?report=a%3A7#reports", reports: OWN, size: "compact" });
  assert.match(phone, /<a class="back" href="\/abbots\/bonjour#reports">/);
  assert.doesNotMatch(phone, /<aside/);
});

test("a phone's talk, reached from a report, names it in a strip that leads back, and draws its card under the wake that wrote it", (t) => {
  const wakes = [{ id: 3, key: "schedule:standup", at: "2026-12-17T06:00:00Z", state: "done", trigger: "standup", source: "schedule", what: null, verdict: "act", report: 3, cost: 0.1 }];
  const reports = [{ task: 3, date: "2026-12-17", put: "2026-12-17T06:10:00Z", headline: "Standup sent", line: "Three lines, as asked.", picks: { open: 1, total: 2 }, runner: null }];
  const html = draw(t, { ...FULL, wakes }, SAID, { size: "compact", href: "/abbots/bonjour?reading=3#talk", reports });
  assert.match(html, /<div class="areading" role="note">.*You are reading <b>Standup sent<\/b>.*<a class="btn secondary" href="\/abbots\/bonjour\?report=3">Back to the report<\/a><\/div>/);
  assert.match(html, /id="m-j8".*<li class="acard" id="m-report-3"><article aria-labelledby="report-3-title">.*<span class="mono">standup<\/span>.*<h2 id="report-3-title">Standup sent<\/h2><p class="acard-line">Three lines, as asked\.<\/p>.*1 pick open.*<a href="\/abbots\/bonjour\?report=3" aria-describedby="report-3-title">Open report<\/a>.*id="m-j9"/);
  const plain = draw(t, FULL, SAID, { size: "compact", href: "/abbots/bonjour#talk", reports });
  assert.doesNotMatch(plain, /areading|acard/, "a wake that names no report draws as before, with no strip");
});
