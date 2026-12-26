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
const frame = (t, href, size, open = 2) => draw(t, <Frame shell={shellOf(where(href), { size, list: "desk", layout })} size={size} factory="shop" layout={layout} open={open} onRetry={() => {}}><p /></Frame>);

test("a wide screen draws the top bar, the rail with Work once for its retired panels, then the page", (t) => {
  const html = frame(t, "/", "wide");
  assert.match(html, /^<header class="wtop"><button type="button" class="fac" data-action="menu-open" aria-haspopup="dialog"><span>shop<\/span><svg[^]*?<\/svg><\/button><span class="sp"><\/span><button type="button" class="srchbtn" data-action="search-open" aria-haspopup="dialog" aria-keyshortcuts="Control\+K Meta\+K"><svg[^]*?<\/svg><span>Search or run<\/span><kbd>Ctrl K<\/kbd><\/button><button type="button" class="addtop" data-action="add-open" aria-label="Add a task" aria-keyshortcuts="N" aria-haspopup="dialog">/);
  assert.match(html, /<main class="wide"><nav class="rail" aria-label="Panels"><a href="\/" aria-current="page">/);
  assert.match(html, /<span class="badge num" aria-label="2 turns yours">2<\/span>/);
  assert.ok(html.includes('<a href="/history?kind=unrouted" aria-current="false">'), "a view file's inbox opens History on Unrouted");
  assert.equal(html.match(/<a href="\/work"/g).length, 1, "Tasks, Runs and Queue draw Work once");
  assert.ok(!/href="\/(runs|queue|tasks)"/.test(html));
  assert.match(html, /<a href="\/history\?kind=unrouted" aria-current="false">.*<a class="settings" href="\/menu\/appearance" aria-current="false">.*Settings<\/a><\/nav><p><\/p><\/main>$/);
});

test("the page sits in the main landmark at every size, with the top bar and phone tabs outside it", (t) => {
  for (const [href, size] of [["/", "wide"], ["/", "medium"], ["/work", "compact"], ["/asks/4", "compact"]]) {
    const html = frame(t, href, size);
    assert.equal(html.match(/<main[ >]/g)?.length, 1, `${size} ${href}`);
    assert.match(html, /<p><\/p><\/main>/, `${size} ${href}`);
    assert.doesNotMatch(html.match(/<main[^]*<\/main>/)[0], /<header class="wtop"|<nav class="tabbar"/, `${size} ${href}`);
  }
});

test("a phone draws the page, then four tabs and the factory menu", (t) => {
  const html = frame(t, "/work", "compact", 0);
  assert.match(html, /^<main class="flat"><p><\/p><\/main><nav class="tabbar" aria-label="Panels">/);
  assert.deepEqual([...html.matchAll(/href="([^"]+)" aria-current="(\w+)"/g)].map(([, href, current]) => `${href} ${current}`), ["/ false", "/work page", "/history?kind=unrouted false", "/menu false"], "the Desk holds the asks, and Work the tasks and the queue");
  assert.ok(!html.includes("badge"));
});

test("an ask takes the phone's whole screen", (t) => {
  assert.equal(frame(t, "/asks/4", "compact"), '<main class="flat"><p></p></main>');
});

test("before the views and the desk are read, the frame draws the shipped panels with no factory and no count", (t) => {
  const wide = draw(t, <Frame shell={shellOf(where("/history"), { size: "wide", list: "desk", layout: SHIPPED_LAYOUT })} size="wide" layout={SHIPPED_LAYOUT} onRetry={() => {}}><p /></Frame>);
  assert.match(wide, /^<header class="wtop"><button type="button" class="fac" data-action="menu-open" aria-haspopup="dialog"><span>Menu<\/span>/);
  assert.deepEqual([...wide.matchAll(/<a (?:class="\w+" )?href="([^"]+)" aria-current="(\w+)"/g)].map(([, href, current]) => `${href} ${current}`), ["/ false", "/work false", "/history page", "/menu/workflows false", "/work/runbooks false", "/menu/journals false", "/menu/appearance false"]);
  assert.ok(!wide.includes("badge"));
  const phone = draw(t, <Frame shell={shellOf(where("/menu/workflows"), { size: "compact", list: "desk", layout: SHIPPED_LAYOUT })} size="compact" layout={SHIPPED_LAYOUT} onRetry={() => {}}><p /></Frame>);
  assert.match(phone, /^<main class="flat"><p><\/p><\/main><nav class="tabbar" aria-label="Panels">/);
  assert.deepEqual([...phone.matchAll(/<a href="([^"]+)" aria-current="(\w+)"/g)].map(([, href, current]) => `${href} ${current}`), ["/ false", "/work false", "/history false", "/menu page"], "Flows stays in the menu, so the Menu tab is current");
});

test("the rail marks Runbooks on /work/runbooks, and Work no more", (t) => {
  const html = draw(t, <Frame shell={shellOf(where("/work/runbooks"), { size: "wide", list: "desk", layout })} size="wide" factory="shop" layout={layout} here="runbooks" onRetry={() => {}}><p /></Frame>);
  assert.match(html, /<a href="\/work" aria-current="false">/);
  assert.match(html, /<a class="runbooks" href="\/work\/runbooks" aria-current="page">/);
});

test("a lost connection says reconnecting beside the factory; a live one says nothing", (t) => {
  assert.ok(!frame(t, "/", "wide").includes('class="conn'));
  t.after(() => setFailed(null));
  setFailed("the connection dropped");
  assert.match(frame(t, "/", "wide"), /<header class="wtop"><button type="button" class="fac"[^]*?<\/button><span class="conn off">reconnecting<\/span><span class="sp"><\/span>/);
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
  assert.match(html, /^<main class="flat"><p><\/p><\/main><nav class="tabbar" aria-label="Panels">/);
});

test("a page's own listing that fails says so, and the app stays live", async (t) => {
  const cache = client({ api: async () => { throw new Error("/api/queue answered 500"); } });
  t.after(() => cache.clear());
  cache.setQueryData(["queue"], { waiting: [] });
  t.after(new QueryObserver(cache, { queryKey: ["queue"], retry: false }).subscribe(() => {}));
  await moved(cache);
  const html = renderToStaticMarkup(<QueryClientProvider client={cache}><Frame shell={shellOf(where("/queue"), { size: "wide", list: "desk", layout })} size="wide" factory="shop" layout={layout} open={0} onRetry={() => {}} /></QueryClientProvider>);
  assert.match(html, /^<div class="stale" role="status"><svg.*<span>Could not read the queue again: \/api\/queue answered 500. This is its last read.<\/span><button type="button" class="ghost" data-retry="true">Retry<\/button><\/div><header class="wtop"><button type="button" class="fac"[^]*?<\/button><span class="sp"><\/span>/);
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
