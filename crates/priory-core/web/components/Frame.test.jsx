import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider, QueryObserver } from "@tanstack/react-query";
import { SHIPPED_LAYOUT, placed, shellOf, where } from "../frame.js";
import { client, moved } from "../queries.js";
import { setFailed } from "../session.js";
import { Frame } from "./Frame.jsx";
import { Icon } from "./Icon.jsx";
import { Linked } from "./Text.jsx";

const layout = placed({ tabs: ["desk", "asks", "tasks", "runs", "queue", "inbox"].map((panel) => ({ panel })) });
const draw = (t, element) => {
  const cache = client({ api: async () => ({}) });
  t.after(() => cache.clear());
  return renderToStaticMarkup(<QueryClientProvider client={cache}>{element}</QueryClientProvider>);
};
const frame = (t, href, size, open = 2, bottom = size !== "wide") => draw(t, <Frame shell={shellOf(where(href), { size, list: "desk", layout })} size={size} factory="shop" layout={layout} open={open} bottom={bottom} onRetry={() => {}}><p /></Frame>);
const places = (html) => [...html.matchAll(/<a href="([^"]+)" aria-current="(\w+)">/g)].map(([, href, current]) => `${href} ${current}`);
const BRAND = '<header class="wtop"><span class="brand"><svg class="mark"[^]*?</svg>Priory</span>';

test("from 761 px the top bar holds the factory, the places, Search, Add, the mode and Settings, then the page", (t) => {
  const html = frame(t, "/", "wide");
  assert.match(html, new RegExp(`^${BRAND}<a class="fac" href="/menu\\?group=factory">shop</a><nav class="places" aria-label="Places">`));
  assert.match(html, /<\/nav><span class="sp"><\/span><button type="button" class="srchbtn"[^]*?<span>Search or run<\/span><kbd>Ctrl K<\/kbd><\/button><button type="button" class="add" data-action="add-open" aria-keyshortcuts="N" aria-haspopup="dialog">[^]*?<span>Add task<\/span><\/button><button type="button" class="iconbtn" data-action="mode" aria-label="Use dark mode"[^]*?<\/button><a class="iconbtn" href="\/menu" aria-label="Settings" title="Settings" aria-current="false">[^]*?<\/a><\/header><main class="wide"><p><\/p><\/main>$/);
  assert.match(html, /<span class="badge num" aria-label="2 turns yours">2<\/span>/);
  assert.deepEqual(places(html), ["/ page", "/work false", "/history?kind=unrouted false", "/reports false"], "a view file's inbox opens History on Unrouted, Tasks, Runs and Queue draw Work once, and Reports comes last");
  assert.ok(!html.includes("tabbar"));
});

test("the page sits in the main landmark at every size, with the top bar and the bottom bar outside it", (t) => {
  for (const [href, size] of [["/", "wide"], ["/", "medium"], ["/work", "compact"], ["/asks/4", "compact"]]) {
    const html = frame(t, href, size);
    assert.equal(html.match(/<main[ >]/g)?.length, 1, `${size} ${href}`);
    assert.match(html, /<p><\/p><\/main>/, `${size} ${href}`);
    assert.doesNotMatch(html.match(/<main[^]*<\/main>/)[0], /<header class="wtop"|<nav class="tabbar"/, `${size} ${href}`);
  }
});

test("a phone draws the page, then Desk, Work, History, Abbots and Reports, with no Add and no Menu", (t) => {
  const html = draw(t, <Frame shell={shellOf(where("/work"), { size: "compact", list: "desk", layout })} size="compact" factory="shop" layout={layout} open={0} tab onRetry={() => {}}><p /></Frame>);
  assert.match(html, /^<main class="flat"><p><\/p><\/main><nav class="tabbar" aria-label="Places"><a href="\/" aria-current="false">[^]*?<\/a><a href="\/work" aria-current="page">[^]*?<\/a><a href="\/history\?kind=unrouted"/);
  assert.ok(!html.includes("add-open"), "Add sits on the page's top");
  assert.deepEqual(places(html), ["/ false", "/work page", "/history?kind=unrouted false", "/abbots false", "/reports false"]);
  assert.ok(!html.includes("badge"));
});

test("from 600 to 760 px the top bar keeps the factory and Search, and the places sit in the bottom bar", (t) => {
  const html = frame(t, "/history", "medium", 3, true);
  assert.match(html, new RegExp(`^${BRAND}<a class="fac"[^]*?</a><span class="sp"></span>`));
  assert.ok(!html.includes('class="places"'));
  assert.match(html, /<\/main><nav class="tabbar" aria-label="Places">/);
  assert.deepEqual(places(html), ["/ false", "/work false", "/history?kind=unrouted page", "/reports false"]);
  assert.match(html, /<button type="button" class="add" data-action="add-open"/, "Add stays in the top bar");
  assert.match(frame(t, "/history", "medium", 3, false), /<nav class="places" aria-label="Places">[^]*<\/main>$/, "at 761 px the medium layout takes the top bar's places");
});

test("an ask takes the phone's whole screen", (t) => {
  assert.equal(frame(t, "/asks/4", "compact"), '<main class="flat"><p></p></main>');
});

test("before the views and the desk are read, the frame draws the shipped places with no factory and no count", (t) => {
  const wide = draw(t, <Frame shell={shellOf(where("/history"), { size: "wide", list: "desk", layout: SHIPPED_LAYOUT })} size="wide" layout={SHIPPED_LAYOUT} bottom={false} onRetry={() => {}}><p /></Frame>);
  assert.match(wide, new RegExp(`^${BRAND}<a class="fac" href="/menu\\?group=factory">Factory</a>`));
  assert.deepEqual(places(wide), ["/ false", "/work false", "/history page", "/reports false"], "Flows is a row of Settings");
  assert.ok(!wide.includes("badge"));
  const phone = draw(t, <Frame shell={shellOf(where("/menu/workflows"), { size: "compact", list: "desk", layout: SHIPPED_LAYOUT })} size="compact" layout={SHIPPED_LAYOUT} onRetry={() => {}}><p /></Frame>);
  assert.deepEqual(places(phone), ["/ false", "/work false", "/history false", "/reports false"], "no place is current on a page of Settings");
  const reports = draw(t, <Frame shell={shellOf(where("/reports/21"), { size: "compact", list: "desk", layout: SHIPPED_LAYOUT })} size="compact" layout={SHIPPED_LAYOUT} tab onRetry={() => {}}><p /></Frame>);
  assert.deepEqual(places(reports), ["/ false", "/work false", "/history false", "/abbots false", "/reports page"], "a report keeps Reports current, after Abbots");
});

test("Work is current on the runbooks, and Settings on its own pages, Flows and the journals", (t) => {
  const at = (href) => draw(t, <Frame shell={shellOf(where(href), { size: "wide", list: "desk", layout })} size="wide" factory="shop" layout={layout} bottom={false} onRetry={() => {}}><p /></Frame>);
  assert.deepEqual(places(at("/work/runbooks")), ["/ false", "/work page", "/history?kind=unrouted false", "/reports false"]);
  for (const href of ["/menu", "/menu/workflows", "/menu/journals", "/menu/appearance"]) {
    assert.match(at(href), /<a class="iconbtn" href="\/menu" aria-label="Settings" title="Settings" aria-current="page">/, href);
  }
});

test("a lost connection says reconnecting beside the factory; a live one says nothing", (t) => {
  assert.ok(!frame(t, "/", "wide").includes('class="conn'));
  t.after(() => setFailed(null));
  setFailed("the connection dropped");
  assert.match(frame(t, "/", "wide"), /<a class="fac"[^]*?<\/a><span class="conn off">reconnecting<\/span><nav class="places"/);
});

test("a failed read over data on screen shows the strip, with a Retry", (t) => {
  const cache = client({ api: async () => ({}) });
  t.after(() => cache.clear());
  cache.setQueryData(["desk"], { items: [] });
  t.after(new QueryObserver(cache, { queryKey: ["desk"], staleTime: Infinity }).subscribe(() => {}));
  t.after(() => setFailed(null));
  setFailed("the connection dropped");
  const html = renderToStaticMarkup(<QueryClientProvider client={cache}><Frame shell={shellOf(where("/"), { size: "compact", list: "desk", layout })} size="compact" factory="shop" layout={layout} open={0} onRetry={() => {}} /></QueryClientProvider>);
  assert.match(html, /^<div class="stale" role="status"><svg class="ico s15".*<span>Reconnecting: the connection dropped. Last update .*<\/span><button type="button" class="ghost" data-retry="true">Retry<\/button><\/div>/);
});

test("a first load that fails draws the frame with no strip: the page says why", (t) => {
  t.after(() => setFailed(null));
  setFailed("/api/desk answered 503");
  const html = frame(t, "/history", "compact");
  assert.match(html, /^<main class="flat"><p><\/p><\/main><nav class="tabbar" aria-label="Places">/);
});

test("a page's own listing that fails says so, and the app stays live", async (t) => {
  const cache = client({ api: async () => { throw new Error("/api/queue answered 500"); } });
  t.after(() => cache.clear());
  cache.setQueryData(["queue"], { waiting: [] });
  t.after(new QueryObserver(cache, { queryKey: ["queue"], retry: false }).subscribe(() => {}));
  await moved(cache);
  const html = renderToStaticMarkup(<QueryClientProvider client={cache}><Frame shell={shellOf(where("/queue"), { size: "wide", list: "desk", layout })} size="wide" factory="shop" layout={layout} open={0} onRetry={() => {}} /></QueryClientProvider>);
  assert.match(html, /^<div class="stale" role="status"><svg.*<span>Could not read the queue again: \/api\/queue answered 500. This is its last read.<\/span><button type="button" class="ghost" data-retry="true">Retry<\/button><\/div><header class="wtop"><span class="brand">/);
  assert.ok(!html.includes('class="conn'));
});

test("a listing never read leaves the strip away: its page says why", async (t) => {
  const cache = client({ api: async () => { throw new TypeError("no network"); } });
  t.after(() => cache.clear());
  t.after(new QueryObserver(cache, { queryKey: ["queue"] }).subscribe(() => {}));
  await moved(cache);
  const html = renderToStaticMarkup(<QueryClientProvider client={cache}><Frame shell={shellOf(where("/queue"), { size: "wide", list: "desk", layout })} size="wide" factory="shop" layout={layout} open={0} onRetry={() => {}} /></QueryClientProvider>);
  assert.ok(!html.includes('class="stale"'));
});

test("an icon draws its strokes", () => {
  assert.equal(renderToStaticMarkup(<Icon name="plus" size="s20" />), '<svg class="ico s20" viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12h14"></path><path d="M12 5v14"></path></svg>');
});

test("agent text stays text", (t) => {
  assert.equal(draw(t, <Linked text={'<img src=x onerror="a()"> https://example.com/1'} />), '&lt;img src=x onerror=&quot;a()&quot;&gt; <a class="autolink" href="https://example.com/1" rel="noopener noreferrer" target="_blank">https://example.com/1</a>');
});
