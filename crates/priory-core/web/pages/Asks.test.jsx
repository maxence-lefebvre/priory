import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";

// The data modules read the device's storage and the page as they load.
const sheet = { addEventListener() {}, scrollIntoView() {}, open: false };
Object.assign(globalThis, {
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  document: { hidden: false, addEventListener() {}, getElementById: () => sheet, querySelector: () => null, querySelectorAll: () => [], documentElement: { dataset: {} } },
  addEventListener() {},
  location: { origin: "http://localhost" },
  matchMedia: () => ({ matches: false, addEventListener() {} }),
});
const { client, keyOf } = await import("../queries.js");
const { AskDrawer, AskPage, AsksList, AsksPage, answered, answers, asksKey, listedOpen } = await import("./Asks.jsx");
const { Place } = await import("./place.js");
const { holdKeys, keepDraft, planDrafts, releaseKeys } = await import("../plandrafts.js");
const { asks: asksEntry } = await import("../entries/asks.js");

const LINKS = [{ pattern: String.raw`\b([A-Z]{2,5}-\d+)\b`, url: "https://linear.app/acme/issue/$1" }];
const ask = (id, more = {}) => ({
  id, task: id, key: `ENG-${id}`, step: "implement", state: "open", revision: 2, since: "2026-11-25T10:00:00Z", question: `Which cluster for ENG-${id}?`,
  options: ["staging-b", "skip"], recommendation: "staging-b", dismissable: true, ...more,
});
const ASKS = [ask(3, { tradeoff: "<b>older</b> index" }), ask(5, { since: "2026-11-25T11:00:00Z" }), ask(7, { state: "answered", answer: "skip", answered_at: "2026-11-25T09:00:00Z", answered_by: "serve" })];
const TASK = { id: 3, key: "ENG-3", repo: "acme/shop", brief: { request: "Run the search tests." }, runs: [{ id: 9, step: "implement", started: "2026-11-25T09:00:00Z" }] };

function draw(t, Part, { size = "wide", ask: at = null, list = "asks", listUrl = "/asks", props = {}, task = TASK, asks = ASKS } = {}) {
  const cache = client({ api: async () => ({}) });
  cache.setQueryData(keyOf("links"), LINKS);
  cache.setQueryData(keyOf("desk"), { revision: 4, items: ASKS.filter((each) => each.state === "open").map((each) => ({ kind: "ask", id: each.id, what: each.question })), counts: {} });
  cache.setQueryData(keyOf("asks"), { asks, bands: [], older: { answered: 0, withdrawn: 0 } });
  cache.setQueryData(keyOf("tasks"), { tasks: [], older: 0 });
  cache.setQueryData(["task", 3], task);
  t.after(() => cache.clear());
  const place = { size, href: at ? `/asks/${at}` : "/asks", at: { here: "asks", ask: at }, trail: { list, listUrl }, entry: {} };
  return renderToStaticMarkup(<QueryClientProvider client={cache}><Place.Provider value={place}><Part {...props} /></Place.Provider></QueryClientProvider>);
}

test("an ask opened from History goes back to History at its filter, and says so", (t) => {
  const html = draw(t, AskPage, { size: "compact", ask: "3", list: "desk", listUrl: "/history?kind=answered", props: { id: "3" } });
  assert.match(html, /<a class="back" href="\/history\?kind=answered" aria-label="History"><svg[^>]*>.*?<\/svg><span>History<\/span><\/a>/);
});

test("the asks list draws its views, a table of groups and the selected row", (t) => {
  const html = draw(t, AsksList, { ask: "5" });
  assert.match(html, /^<div class="list" role="region" aria-label="Asks"><div class="lhead"><h1>Asks<\/h1><\/div><nav class="views" aria-label="Saved views"><a href="\/asks\?view=open" aria-current="true">Open<span class="num">2<\/span><\/a>/);
  assert.match(html, /<tr class="grp"><td colSpan="6">Open<span>2, oldest first<\/span><\/td><\/tr><tr data-href="\/asks\/3" aria-current="false">.*<tr data-href="\/asks\/5" aria-current="true">/);
  assert.doesNotMatch(html, /\/asks\/7/, "an answered ask stays in its own view");
  assert.match(html, /<div class="keys">/);
});

test("the Asks table breaks a long key into parts that wrap whole, with its step again under it", (t) => {
  const html = draw(t, AsksList, { asks: ASKS.map((ask) => (ask.id === 3 ? { ...ask, key: "schedule:mutation-cleanup@2026-12-25T01:00:00Z", step: "approve-implementation" } : ask)) });
  assert.match(html, /<table class="tbl asks">/);
  assert.match(html, /<td class="mono"><span class="part">schedule:<\/span><span class="part">mutation-cleanup@<\/span><span class="part">2026-12-25T<\/span><span class="part">01:00:00Z<\/span><span class="third part">approve-implementation<\/span><\/td><td class="wf">approve-implementation<\/td>/);
});

test("a wide ask row links its question, so Tab reaches every ask", (t) => {
  assert.match(draw(t, AsksList), /<tr data-href="\/asks\/3" aria-current="false">.*<td class="q"><span><a href="\/asks\/3">Which cluster for ENG-3\?<\/a><\/span>/);
});

test("an ask whose answer is held shows the strip with Undo in place of its options", (t) => {
  const pending = { call: "8a3c1f6e-0000-4000-8000-0000000000fd", answer: "skip", by: "serve", due: "2026-11-25T10:00:04Z", left_ms: 4000 };
  const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, asks: ASKS.map((each) => (each.id === 3 ? { ...each, pending } : each)) });
  assert.match(html, /<p class="sr" role="status">Answered skip\. Undo before it sends\.<\/p><div class="sent"><span><b>Answered<\/b> skip\. .*Undo<\/button><\/div>/);
  assert.doesNotMatch(html, /<div class="opts" role="group" aria-label="Options">/, "no live options while it holds");
  assert.doesNotMatch(html, /class="abar"/, "the phone's answer bar offers no option while it holds");
  assert.match(draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" } }), /<div class="abar" hidden="">/, "and comes back once it does not");
});

test("the first ask's Previous is a disabled link that keeps its name", (t) => {
  const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" } });
  assert.match(html, /<span class="iconbtn" role="link" aria-disabled="true" aria-label="Previous ask">/);
  assert.match(html, /<a class="iconbtn" href="\/asks\/5" aria-label="Next ask">/);
});

test("an ask whose task changed since the visit has a dot and a bold question, in the table and on a phone", (t) => {
  const asks = ASKS.map((one) => ({ ...one, changed: one.id === 5 ? "2026-11-25T11:00:00Z" : null }));
  assert.match(draw(t, AsksList, { asks }), /<tr data-href="\/asks\/3" aria-current="false">.*<tr class="changed" data-href="\/asks\/5" aria-current="false" ?><td><span class="sr">Changed\. <\/span>/);
  assert.match(draw(t, AsksPage, { size: "compact", asks }), /<a class="row  changed" href="\/asks\/5"[^>]*><span class="sr">Changed\. <\/span><span class="tile/);
});

test("an ask reads top to bottom: title, recommendation, options, the action row with Snooze, then Why and its history, and leaves its task to the task's thread", (t) => {
  const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" } });
  const at = (part) => html.indexOf(part);
  const order = ['<h1 class="question">', '<div class="rec"><span><b>Recommended: staging-b.</b>', '<div class="opts" role="group" aria-label="Options">', "Snooze 1 h", '<section class="sect" id="why">', '<section class="sect" id="history">'];
  assert.ok(order.every((part) => at(part) >= 0), order.filter((part) => at(part) < 0).join(", "));
  assert.deepEqual(order.map(at), [...order.map(at)].sort((a, b) => a - b));
  assert.match(html, /^<div class="flat"><h1 class="sr">Ask #3<\/h1><div class="ahead">/);
  assert.match(html, /<a class="autolink" href="https:\/\/linear.app\/acme\/issue\/ENG-3"[^>]*>ENG-3<\/a>/, "the question links its keys");
  assert.match(html, /<b>Trade-off.<\/b> &lt;b&gt;older&lt;\/b&gt; index/, "agent text stays escaped");
  assert.doesNotMatch(html, /class="jump"|id="brief"|id="trace"/, "no section chips, and the task's own parts are in its thread");
  assert.match(html, /<div class="abar" hidden="">/, "the bar waits for the options to scroll away");
  assert.match(html, /<button type="button" id="bar-answer" class="btn primary " data-answer="0" aria-disabled="false"><span>staging-b<\/span><small>Recommended<\/small><\/button>/);
});

test("Why leads, then the plan, then the history, and the plan reads as Markdown paragraphs", (t) => {
  const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, task: { ...TASK, plan: { step: "plan", run: 8, summary: "Adds one file.\n\n- infra/readonly.tf" } } });
  const at = (part) => html.indexOf(part);
  assert.ok(at('<section class="sect" id="why">') < at('id="plan"') && at('id="plan"') < at('<section class="sect" id="history">'));
  assert.match(html, /<p>Adds one file\.<\/p><ul><li>infra\/readonly\.tf<\/li><\/ul>/);
});

test("an armed option says what its second press does, and only for the revision it armed", (t) => {
  t.after(() => answers.set({ ...answers.get(), armed: null }));
  answers.set({ ...answers.get(), armed: { id: 3, revision: 2, text: "staging-b", at: 0 } });
  const html = draw(t, AskDrawer, { ask: "3", props: { id: "3", panels: ["asks"] } });
  assert.match(html, /<button type="button" class="opt rec-opt  armed" data-option="0" data-answer="0"><span><small>Tap again to send<\/small>Confirm: staging-b<small>Cancels in 4 s<\/small><\/span><svg class="drain"/);
  assert.match(html, /<kbd>2<\/kbd>/, "a wide drawer names each option's key");
  answers.set({ ...answers.get(), armed: { id: 3, revision: 1, text: "staging-b", at: 0 } });
  assert.doesNotMatch(draw(t, AskDrawer, { ask: "3", props: { id: "3", panels: ["asks"] } }), /Confirm:/);
});

test("a pressed option shows its answer sending on itself, keeps its label, and the others take no press", (t) => {
  t.after(() => answers.set({ ...answers.get(), pending: null }));
  answers.set({ ...answers.get(), pending: { id: 3, text: "skip" } });
  const html = draw(t, AskDrawer, { ask: "3", props: { id: "3", panels: ["asks"] } });
  assert.match(html, /<button type="button" class="opt  chosen " data-option="1" data-answer="1" aria-disabled="true" aria-busy="true"><span class="busy" aria-hidden="true"><\/span><span>skip<small>Sending…<\/small><\/span>/);
  assert.match(html, /<button type="button" class="opt rec-opt  " data-option="0" data-answer="0" aria-disabled="true">/);
  assert.doesNotMatch(html, /class="sending"/, "nothing else on the page says it is sending");
  const phone = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" } });
  assert.doesNotMatch(phone, /id="bar-answer"/, "the bar hides when another option is sending");
  answers.set({ ...answers.get(), pending: { id: 3, text: "staging-b" } });
  const bar = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" } });
  assert.match(bar, /id="bar-answer" class="btn primary " data-answer="0" aria-disabled="true" aria-busy="true"><span class="busy" aria-hidden="true"><\/span><span>staging-b<\/span><small>Sending…<\/small>/);
});

test("a drawer with no ask says what to select, and an unknown ask says where to look", (t) => {
  assert.equal(draw(t, AskDrawer, { props: { id: null, panels: ["asks"] } }), '<aside class="drawer" aria-label="Ask"><p class="empty">Select an ask to read it here.</p></aside>');
  assert.match(draw(t, AskDrawer, { ask: "99", props: { id: "99", panels: ["asks"] } }), /No ask 99 here\. It may belong to another factory\. Check <code>priory asks --all<\/code>\./);
});

test("an ask answered before the desk reads again leaves the list, so the next answer never reopens it", () => {
  const desk = { revision: 4, items: [3, 5].map((id) => ({ kind: "ask", id, what: `ENG-${id}` })), counts: {} };
  const answered = (id) => ask(id, { state: "answered", answer: "skip", answered_at: "2026-11-25T12:00:00Z" });

  assert.deepEqual(listedOpen(desk, [answered(3), ask(5)], new Map()).map((each) => each.id), [5]);
  assert.deepEqual(listedOpen(desk, [answered(3), answered(5)], new Map()), []);
  assert.deepEqual(listedOpen({ ...desk, items: [{ kind: "ask", id: 9, what: "ENG-9" }] }, [], new Map()).map((each) => each.id), [9], "an ask the listing has not read yet stays");
});

test("answering a middle ask opens the one after it, the last opens the first left, and the only one opens the list", async (t) => {
  const { cache: live, asked } = await import("../data.js");
  const { go, history, hrefOf } = await import("../router.js");
  const done = (id) => ask(id, { state: "answered", answer: "skip", answered_at: "2026-11-25T12:00:00Z" });
  const seed = (open) => {
    live.setQueryData(keyOf("desk"), { revision: 4, items: open.map((id) => ({ kind: "ask", id, what: `ENG-${id}` })), counts: {} });
    live.setQueryData(keyOf("asks", asked.get()), { asks: open.map((id) => ask(id)), bands: [], older: { answered: 0, withdrawn: 0 } });
  };
  t.after(() => live.clear());

  seed([3, 5, 9]);
  go("/asks/5");
  await answered(ask(5), done(5));
  assert.equal(hrefOf(history.location), "/asks/9");

  seed([3, 5, 9]);
  go("/asks/9");
  await answered(ask(9), done(9));
  assert.equal(hrefOf(history.location), "/asks/3");

  seed([5]);
  go("/asks/5");
  await answered(ask(5), done(5));
  assert.equal(hrefOf(history.location), "/");
});

test("an open plan ask draws its plan as rendered blocks with their comments, and says the comments go with the answer", (t) => {
  ASKS[0].approves_plan = true;
  t.after(() => delete ASKS[0].approves_plan);
  const path = "/w/3/.priory/plan.md";
  const comment = { id: 1, revision: 2, file: path, first: 2, last: 2, quote: "- a table", body: "Why a <b>table</b>?", at: "2026-11-25T10:00:00Z" };
  const plan_file = { ask: 3, revision: 2, step: "plan", run: 8, files: [{ path, text: "# Plan\n- a table", truncated: false }], comments: [comment] };
  const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, task: { ...TASK, plan_file } });
  assert.match(html, /<ol class="pblocks" aria-label="Blocks of .priory\/plan.md"><li class=""><button type="button" class="bpick" data-pick="1" aria-pressed="false" aria-label="Line 1"><\/button><div class="md"><h3>Plan<\/h3><\/div><\/li>/);
  assert.match(html, /aria-label="Line 2"><\/button><div class="md"><ul><li>a table<\/li><\/ul><\/div><div class="remark">.*<span class="typed">Why a &lt;b&gt;table&lt;\/b&gt;\?<\/span><\/div><\/li><\/ol>/, "a comment sits under its block, escaped");
  assert.match(html, /<button type="button" class="ghost" aria-pressed="false"><svg[^>]*>.*?<\/svg>Source lines<\/button>/);
  assert.match(html, /<span>1 comment goes with your answer, whichever option you pick.<\/span>/);
});

test("a plan comment shows as the person typed it, with its keys linked", (t) => {
  ASKS[0].approves_plan = true;
  t.after(() => delete ASKS[0].approves_plan);
  const path = "/w/3/.priory/plan.md";
  const comment = { id: 1, revision: 2, file: path, first: 2, last: 2, quote: "- a table", body: "Rename __init__.py and src/**/*.ts\nfor ENG-3", at: "2026-11-25T10:00:00Z" };
  const plan_file = { ask: 3, revision: 2, step: "plan", run: 8, files: [{ path, text: "# Plan\n- a table", truncated: false }], comments: [comment] };
  const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, task: { ...TASK, plan_file } });
  assert.match(html, /<span class="typed">Rename __init__.py and src\/\*\*\/\*.ts\nfor <a class="autolink" href="https:\/\/linear.app\/acme\/issue\/ENG-3"/);
});

test("each block, item and table row of a plan has a number named by its lines, and comments sit under the block of their last line", (t) => {
  ASKS[0].approves_plan = true;
  t.after(() => delete ASKS[0].approves_plan);
  const path = "/w/3/.priory/plan.md";
  const text = "# Plan\n\n- D1. A cursor,\n  not an offset.\n- D2. 24 a page\n\n| File | Change |\n| --- | --- |\n| a.rs | add |\n\nRisk: a rebuild.";
  const lines = text.split("\n");
  const on = (id, revision, first, last) => ({ id, revision, file: path, first, last, quote: lines.slice(first - 1, last).join("\n"), body: `c${id}`, at: "2026-11-25T10:00:00Z" });
  // Made on source lines before blocks rendered: one inside an item, one on a table row and the blank line after it.
  const comments = [on(1, 2, 4, 4), on(2, 2, 9, 10), { ...on(3, 1, 5, 5), first: 4, last: 4 }];
  const plan_file = { ask: 3, revision: 2, step: "plan", run: 8, files: [{ path, text, truncated: false }], comments };
  const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, task: { ...TASK, plan_file } });
  assert.deepEqual([...html.matchAll(/class="bpick"[^>]*aria-label="([^"]+)"/g)].map(([, label]) => label), ["Line 1", "Lines 3-4", "Line 5", "Line 7", "Line 9", "Line 11"]);
  assert.match(html, /<tr data-line="9"><td><button type="button" class="bpick" data-pick="9" aria-pressed="false" aria-label="Line 9"><\/button>a.rs<\/td>/);
  assert.doesNotMatch(html.slice(html.indexOf('<ol class="pblocks"')), /class="ln"|class="rn"/, "no line number beside the rendered plan");
  const blocks = html.slice(html.indexOf('<ol class="pblocks"')).split(/<li class="">(?=<(?:button|div) )/).slice(1);
  const held = blocks.map((block) => [...block.matchAll(/<span class="typed">(c\d)<\/span>/g)].map(([, body]) => body));
  assert.deepEqual(held, [[], ["c1"], ["c3"], ["c2"], []], "an item's line, a carried comment that moved to its quote, a table row's comment under the table");
  assert.match(html, /From revision 1, line 4\. /, "a carried comment names the lines it was written on");
});

test("a plan whose chart never draws still takes an approval, and shows the chart as code", (t) => {
  const text = "# Plan\n\n```mermaid\nflowchart TD\n  A --> B\n```";
  const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, asks: [{ ...ASKS[0], approves_plan: true, revision: 3 }, ...ASKS.slice(1)], task: { ...TASK, plan_file: planOf(3, 3, "/w/3/.priory/plan.md", text) } });
  assert.match(html, /<p class="info">mermaid<\/p><pre><code>flowchart TD\n {2}A --&gt; B<\/code><\/pre>/);
  assert.match(html, /id="bar-answer" class="btn primary " data-answer="0" aria-disabled="false"/);
});

// A comment typed on line 3 of revision 2, as the composer keeps it, then the reads of revision 3.
const TYPED = "Why a bump?";
const typedOn = (t, id, path) => {
  const key = `${id}\n${path}`;
  keepDraft(key, { selected: { from: 3, to: 3 }, quote: "- a bump", revision: 2, text: TYPED });
  t.after(() => planDrafts.set(new Map()));
};
const planOf = (ask, revision, path, text) => ({ ask, revision, step: "plan", run: 8, files: [{ path, text, truncated: false }], comments: [] });
const composer = /<label for="comment-.priory\/plan.md">Comment on line (\d+)<\/label><textarea id="comment-.priory\/plan.md" rows="2">([^<]*)<\/textarea>/;
const MOVED = "# Plan\n\n- a cache\n- a bump";

test("a plan comment being typed waits out a new revision read in either order, and moves to its quote", (t) => {
  const path = "/w/3/.priory/plan.md";
  typedOn(t, 3, path);
  const here = (revision) => [{ ...ASKS[0], approves_plan: true, revision }, ...ASKS.slice(1)];
  const at = (revision, plan) => draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, asks: here(revision), task: { ...TASK, plan_file: plan } });
  const before = planOf(3, 2, path, "# Plan\n- a table\n- a bump");
  const after = planOf(3, 3, path, MOVED);
  for (const [first, name] of [[at(3, before), "the ask first"], [at(2, after), "the plan first"]]) {
    assert.doesNotMatch(first, /class="pblocks"|class="cform"/, `${name}: the plan waits for its revision`);
    const html = at(3, after);
    assert.deepEqual(html.match(composer)?.slice(1), ["4", TYPED], `${name}: the text stays, on the line that now holds its quote`);
    assert.match(html, /aria-pressed="true" aria-label="Line 4"><\/button><div class="md"><ul><li>a bump<\/li>/);
  }
});

test("keys typed while a plan comment's field is away press no option, in either read order and on the changed-lines note", async (t) => {
  const { go } = await import("../router.js");
  const { shortcut } = await import("../shortcuts.js");
  const path = "/w/3/.priory/plan.md";
  const key = `3\n${path}`;
  typedOn(t, 3, path);
  holdKeys(key, [11, 11, "none"]);
  t.after(() => releaseKeys(key));
  const { querySelector, activeElement } = document;
  t.after(() => Object.assign(document, { querySelector, activeElement }));
  const pressed = [];
  document.querySelector = (selector) => {
    const option = /data-answer="(\d)"/.exec(selector);
    return option ? { click: () => pressed.push(Number(option[1])) } : null;
  };
  // As useShortcuts does: the entry's held hook first, then the shortcut.
  const type = (keys) => [...keys].forEach((one) => {
    const event = { key: one, target: { closest: () => null }, preventDefault() {} };
    if (!asksEntry.held(event)) shortcut(event, { at: { ask: "3" }, rows: [], onBody: true, go() {}, add() {}, find: () => false, help() {}, keys: asksKey });
  });
  const here = (revision) => [{ ...ASKS[0], approves_plan: true, revision }, ...ASKS.slice(1)];
  const at = (revision, plan) => draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, asks: here(revision), task: { ...TASK, plan_file: plan } });
  go("/asks/3");
  // The section closes, so the focus falls to the body.
  document.activeElement = undefined;
  at(3, planOf(3, 2, path, "# Plan\n- a table\n- a bump"));
  type("11");
  at(2, planOf(3, 3, path, MOVED));
  type("11s");
  assert.deepEqual(pressed, [], "no option is pressed while the comment's field is away");
  const gone = at(3, planOf(3, 3, path, "# Plan\n- a table\n- a ramp"));
  assert.match(gone, /<p class="warnline" role="status" tabindex="-1" data-plan-keys="">The lines you chose changed/);
  document.activeElement = { closest: (selector) => (selector === "[data-plan-keys]" ? {} : null) };
  type("11");
  assert.deepEqual(pressed, [], "nor while the changed-lines note has the focus");
  releaseKeys(key);
  document.activeElement = undefined;
  type("1");
  assert.deepEqual(pressed, [], "nor once the person leaves a comment that holds unsent words");
  planDrafts.set(new Map());
  type("1");
  assert.deepEqual(pressed, [0], "once the comment is sent or cancelled, 1 presses the first option");
});

test("no key acts on the page while a comment on the ask's plan holds unsent words, wherever the focus is; Tab and a cancelled draft hold none", async (t) => {
  const { go } = await import("../router.js");
  const { shortcut } = await import("../shortcuts.js");
  const path = "/w/3/.priory/plan.md";
  const { querySelector, activeElement } = document;
  t.after(() => Object.assign(document, { querySelector, activeElement }));
  const pressed = [];
  const acted = [];
  document.querySelector = (selector) => {
    const option = /data-answer="(\d)"/.exec(selector);
    return option ? { click: () => pressed.push(Number(option[1])) } : null;
  };
  const rows = [{ current: true, href: "/asks/3" }, { href: "/asks/5" }];
  const context = { at: { ask: "3", listUrl: "/asks" }, rows, onBody: true, go: (to) => acted.push(`go ${to}`), add: () => acted.push("add"), find: () => acted.push("find") > 0, help: () => acted.push("help"), keys: asksKey, next: "5" };
  // As useShortcuts does: the entries' held hook first, then the shortcut.
  const type = (keys) => keys.forEach((one) => {
    const event = { key: one, target: { closest: () => null }, preventDefault() {} };
    if (!asksEntry.held(event)) shortcut(event, context, Date.now());
  });
  go("/asks/3");
  for (const raw of [false, true]) {
    typedOn(t, 3, path);
    keepDraft(`3\n${path}`, { raw, revision: 3 });
    draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, asks: [{ ...ASKS[0], approves_plan: true, revision: 3 }, ...ASKS.slice(1)], task: { ...TASK, plan_file: planOf(3, 3, path, "# Plan\n- a table\n- a bump") } });
    // The person clicked the comment box's padding: the focus went to the body. Or it sits on a block.
    for (const focus of [undefined, { closest: () => null }]) {
      document.activeElement = focus;
      type(["1", "1", "s", "j", "k", "Escape", "Enter", "n", "o", "?", "/", "g", "n", "1", "g", "d"]);
    }
    assert.deepEqual([pressed, acted], [[], []], `${raw ? "source lines" : "rendered"}: no key answers, snoozes, adds, finds, helps or leaves`);
    assert.equal(asksEntry.held({ key: "Tab" }), false, "Tab still moves the focus");
    planDrafts.set(new Map());
  }
  keepDraft(`3\n${path}`, { text: TYPED, selected: null, cancelled: { from: 3, to: 3 }, revision: 3 });
  type(["1"]);
  assert.deepEqual(pressed, [0], "a cancelled draft holds no keys: 1 presses the first option");
  planDrafts.set(new Map());
});

test("through the shortcut listener, typing a comment or another field says nothing of held keys and scrolls nothing; a key on the body still waits", async (t) => {
  const { pressed } = await import("../hooks/useShortcuts.js");
  const { entries, register } = await import("../registry.js");
  const { plansHeldNote } = await import("../plandrafts.js");
  const { go } = await import("../router.js");
  const path = "/w/3/.priory/plan.md";
  const kept = [...entries];
  const { querySelector, activeElement } = document;
  const { requestAnimationFrame: frame } = globalThis;
  t.after(() => {
    register(kept);
    Object.assign(document, { querySelector, activeElement });
    globalThis.requestAnimationFrame = frame;
    plansHeldNote.set(false);
  });
  register([asksEntry]);
  plansHeldNote.set(false);
  const moved = [];
  // The comment box sits off screen, so a held key would bring it on and say why.
  const box = { checkVisibility: () => true, getBoundingClientRect: () => ({ top: 2000, bottom: 2100, height: 100 }), scrollIntoView: () => moved.push("scroll") };
  document.querySelector = (selector) => (selector.includes(".cform") ? box : selector.includes(".jump") ? { click: () => moved.push("tab") } : null);
  globalThis.requestAnimationFrame = (run) => run();
  globalThis.innerHeight = 800;
  go("/asks/3");
  const press = pressed(undefined, "/asks", null);
  const typeIn = (target, text) => [...text].forEach((key) => press({ key, target, metaKey: false, ctrlKey: false, altKey: false, preventDefault() {} }));
  const field = (tag) => ({ closest: (selector) => (selector.split(", ").includes(tag) ? {} : null) });
  typedOn(t, 3, path);
  keepDraft(`3\n${path}`, { revision: 3 });
  typeIn(field("textarea"), "Why a bump?");
  assert.deepEqual([plansHeldNote.get(), moved], [false, []], "typing the comment itself");
  typeIn(field("input"), "staging");
  typeIn(field("[contenteditable]"), "x");
  assert.deepEqual([plansHeldNote.get(), moved], [false, []], "typing in the answer's field, with the comment unsent");
  const { setKeys } = await import("../components/KeysSheet.jsx");
  setKeys(false);
  typeIn({ closest: () => null }, "1");
  setKeys(true);
  assert.deepEqual([plansHeldNote.get(), moved], [false, []], "with single-key shortcuts off, a character says nothing");
  typeIn({ closest: () => null }, "1");
  assert.deepEqual([plansHeldNote.get(), moved], [true, ["scroll"]], "a key on the body waits for the comment and says why");
});

test("a comment on a part the new revision dropped shows its words with Discard, and Discard frees the keys", async (t) => {
  const { discard, unsent } = await import("../plandrafts.js");
  const path = "/w/3/.priory/plan.md";
  const gone = "/w/3/.priory/plan-api.md";
  typedOn(t, 3, gone);
  const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, asks: [{ ...ASKS[0], approves_plan: true, revision: 3 }, ...ASKS.slice(1)], task: { ...TASK, plan_file: planOf(3, 3, path, "# Plan\n- a table") } });
  assert.match(html, /<div class="gonedraft" role="status"><p class="warnline">Revision 3 no longer has [^<]*plan-api.md, so your comment on it was not sent:<\/p><span class="typed">Why a bump\?<\/span><button type="button" class="ghost">Discard<\/button><\/div>/);
  assert.equal(unsent("3"), true, "its words hold the keys");
  discard(`3\n${gone}`);
  assert.equal(unsent("3"), false, "Discard frees them");
});

test("a plan comment being typed on another runner's ask waits for its plan, or moves with one read", (t) => {
  const path = "/w/5/.priory/plan.md";
  typedOn(t, "laptop:4", path);
  const at = (plan) => {
    const remote = ask("laptop:4", { task: 5, key: "linear:ENG-263", runner: "laptop", submissions: [], approves_plan: true, revision: 3, plan_file: plan });
    return draw(t, AskPage, { size: "compact", ask: "laptop:4", asks: [remote], props: { id: "laptop:4" } });
  };
  assert.doesNotMatch(at(planOf(4, 2, path, "# Plan\n- a table\n- a bump")), /class="cform"/, "a plan that lags its revision waits");
  assert.deepEqual(at(planOf(4, 3, path, MOVED)).match(composer)?.slice(1), ["4", TYPED], "the revision and its plan in one read");
});

test("a plan comment whose quote is gone or now repeats keeps its text, opens no composer and says its lines changed", (t) => {
  const path = "/w/3/.priory/plan.md";
  typedOn(t, 3, path);
  const asks = [{ ...ASKS[0], approves_plan: true, revision: 3 }, ...ASKS.slice(1)];
  for (const text of ["# Plan\n- a table\n- a ramp", "# Plan\n- a bump\n- a table\n- a bump"]) {
    const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, asks, task: { ...TASK, plan_file: planOf(3, 3, path, text) } });
    assert.doesNotMatch(html, /class="cform"|aria-pressed="true" aria-label="Line/, text);
    assert.match(html, /<p class="warnline" role="status" tabindex="-1" data-plan-keys="">The lines you chose changed in revision 3\. Pick them again to send your comment\.<\/p>/, text);
    assert.equal(planDrafts.get().get(`3\n${path}`).text, TYPED);
  }
});

test("another runner's plan ask takes comments on its blocks, and its plan hides nothing", (t) => {
  const text = "# Plan\n\nSee [docs](https://example.com/very/long/path \"secret\") and ![pic](https://example.com/p.png) a\u200Bb";
  const plan_file = { ask: 4, revision: 2, step: "plan", run: 8, files: [{ path: "/w/5/.priory/plan.md", text, truncated: false }], comments: [] };
  const remote = ask("laptop:4", { task: 5, key: "linear:ENG-263", runner: "laptop", submissions: [], approves_plan: true, plan_file });
  const html = draw(t, AskPage, { size: "compact", ask: "laptop:4", asks: [remote], props: { id: "laptop:4" } });
  assert.match(html, /<ol class="pblocks" aria-label="Blocks of .priory\/plan.md">/, "its id is laptop:4, its plan file's ask is 4");
  const shown = html.replace(/<[^>]*>/g, "");
  for (const part of ["[docs](https://example.com/very/long/path &quot;secret&quot;)", "![pic](https://example.com/p.png)", "a&lt;U+200B&gt;b"]) assert.ok(shown.includes(part), part);
});

test("a plan the ask does not approve, as on a task page, hides nothing either", (t) => {
  const text = "See [docs](https://example.com/very/long/path \"secret\") and a\u202Eb";
  const plan_file = { ask: 99, revision: 1, step: "plan", run: 8, files: [{ path: "/w/3/.priory/plan.md", text, truncated: false }], comments: [] };
  const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, task: { ...TASK, plan_file } });
  assert.match(html, /<div class="md strict"><p>See \[docs\]/);
  assert.ok(html.replace(/<[^>]*>/g, "").includes("a&lt;U+202E&gt;b"));
});

test("a plan part that does not parse shows its numbered source lines, with no toggle", (t) => {
  ASKS[0].approves_plan = true;
  t.after(() => delete ASKS[0].approves_plan);
  const text = `# Plan\n${"x".repeat(70 * 1024)}`;
  const plan_file = { ask: 3, revision: 2, step: "plan", run: 8, files: [{ path: "/w/3/.priory/plan.md", text, truncated: true }], comments: [] };
  const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, task: { ...TASK, plan_file } });
  assert.match(html, /<ol class="plines" aria-label="Lines of .priory\/plan.md"><li class=""><button type="button" class="ln" data-pick="1" aria-pressed="false" aria-label="Line 1">1<\/button><span class="lt h"># Plan<\/span><\/li>/);
  assert.doesNotMatch(html, /Source lines/);
});

test("source lines write a character that shows nothing as its code point, and keep emoji whole", (t) => {
  ASKS[0].approves_plan = true;
  t.after(() => delete ASKS[0].approves_plan);
  const text = `# Plan\nrm\u3164-rf and a\uFE00b and \u2800\nShip it \u{1F44D}\uFE0F \u{1F468}\u200D\u{1F469}\u200D\u{1F467}\n${"x".repeat(70 * 1024)}`;
  const plan_file = { ask: 3, revision: 2, step: "plan", run: 8, files: [{ path: "/w/3/.priory/plan.md", text, truncated: true }], comments: [] };
  const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, task: { ...TASK, plan_file } });
  assert.match(html, /<span class="lt">rm&lt;U\+3164&gt;-rf and a&lt;U\+FE00&gt;b and &lt;U\+2800&gt;<\/span>/);
  assert.ok(html.includes("<span class=\"lt\">Ship it \u{1F44D}\uFE0F \u{1F468}\u200D\u{1F469}\u200D\u{1F467}</span>"));
});

test("a comment on a plan file the next revision dropped shows under the plan's Resolved, with its file", (t) => {
  ASKS[0].approves_plan = true;
  t.after(() => delete ASKS[0].approves_plan);
  const comment = { id: 1, revision: 1, file: "/w/3/.priory/plan.md", first: 2, last: 2, quote: "- a table", body: "Why a table?", at: "2026-11-25T10:00:00Z" };
  const plan_file = { ask: 3, revision: 2, step: "plan", run: 8, files: [{ path: null, text: "Done: a summary.", truncated: false }], comments: [comment] };
  const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, task: { ...TASK, plan_file } });
  assert.match(html, /<div class="resolved"><p class="meta">Resolved, 1: their lines are no longer in the plan.<\/p><div class="remark carried"><span class="meta">From revision 1, line 2 of .priory\/plan.md:<\/span><s>- a table<\/s><span class="typed">Why a table\?<\/span><\/div><\/div>/);
});

test("an ask's task key links its task page, also once answered, and another runner's to the Tasks list searched for it", (t) => {
  assert.match(draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" } }), /<p class="ctx"><span class="tile[^"]*"[^>]*>.*?<\/span><a class="mono" data-action="ask-task" href="\/tasks\/3" title="task 3">ENG-3<\/a><span>implement<\/span>/);
  const answeredHtml = draw(t, AskPage, { ask: "7", props: { id: "7" } });
  assert.match(answeredHtml, /<a class="mono" data-action="ask-task" href="\/tasks\/7" title="task 7">ENG-7<\/a>/);
  assert.match(answeredHtml, /<b>Answered: skip\.<\/b>/);
  const remote = ask("laptop:4", { task: 5, key: "linear:ENG-263", runner: "laptop", submissions: [] });
  assert.match(draw(t, AskPage, { ask: "laptop:4", asks: [remote], props: { id: "laptop:4" } }), /<a class="mono" data-action="ask-task" href="\/tasks\?q=ENG-263" title="ENG-263 on laptop">ENG-263<\/a>/);
});

test("T on an open ask opens its task, and does nothing while single-key shortcuts are off", async () => {
  const { go } = await import("../router.js");
  const { shortcut } = await import("../shortcuts.js");
  const { querySelector } = document;
  let clicks = 0;
  document.querySelector = (selector) => (selector === '.ask [data-action="ask-task"]' ? { click: () => { clicks += 1; } } : null);
  try {
    go("/asks/3");
    const press = (on) => shortcut({ key: "t", target: { closest: () => null }, preventDefault() {} }, { at: { ask: "3" }, rows: [], onBody: true, go() {}, add() {}, find: () => false, help() {}, keys: asksKey, on });
    press(true);
    assert.equal(clicks, 1);
    press(false);
    assert.equal(clicks, 1, "the off setting turns T off");
  } finally {
    document.querySelector = querySelector;
  }
});

test("an ask from an issue shows the issue's title under its heading, and leaves the issue's description to the task's thread", (t) => {
  const asks = ASKS.map((one) => (one.id === 3 ? { ...one, question: "Which cluster?\nPick one.", task_title: "Fix <i>search</i>" } : one));
  const task = { ...TASK, brief: { ...TASK.brief, title: "Fix <i>search</i>", description: "Steps <img src=x onerror=alert(1)>", url: "javascript:alert(1)" } };
  const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" }, asks, task });

  assert.match(html, />ENG-3<\/a> asks at implement<\/h1><p class="issuetitle">Fix &lt;i&gt;search&lt;\/i&gt;<\/p>/);
  assert.doesNotMatch(html, /id="issue"|Steps|<img|javascript:/);
});

test("an ask without a task title or description draws neither", (t) => {
  const html = draw(t, AskPage, { size: "compact", ask: "3", props: { id: "3" } });
  assert.doesNotMatch(html, /issuetitle|id="issue"|href="#issue"/);
});

test("an open ask with links asks to open them first, and a decided one shows them without that heading", (t) => {
  const links = [{ title: "Review", url: "https://claude.ai/artifact/a" }, { title: "Notes", url: "https://docs.example.com/n" }];
  const asks = [ask(3, { links }), ask(7, { links, state: "answered", answer: "skip", answered_at: "2026-11-25T09:00:00Z" }), ask(8, { links, state: "withdrawn", withdrawn_why: "done" })];
  assert.match(draw(t, AskPage, { ask: "3", asks, props: { id: "3" } }), /<h3 class="lhead3">Open these before you answer<\/h3>/);
  for (const id of ["7", "8"]) {
    const html = draw(t, AskPage, { ask: id, asks, props: { id } });
    assert.match(html, /<span class="ltitle">Review<\/span>/, id);
    assert.doesNotMatch(html, /Open these before you answer/, id);
  }
});
