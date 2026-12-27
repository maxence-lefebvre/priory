import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClientProvider } from "@tanstack/react-query";

Object.assign(globalThis, {
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  document: { hidden: false, addEventListener() {}, getElementById: () => null, querySelector: () => null, querySelectorAll: () => [], documentElement: { dataset: {} } },
  addEventListener() {},
  location: { origin: "http://localhost" },
  matchMedia: () => ({ matches: false, addEventListener() {} }),
});
const { client, keyOf } = await import("../queries.js");
const { Markdown } = await import("./Md.jsx");
const { CommentedPart } = await import("./PlanComments.jsx");
const { PicturesOf, lengthOf, sizeOf } = await import("./Pictures.jsx");
const { answerWithout, broken, failedPictures, fetching, fetchingPictures, markBroken, picture, unloaded } = await import("../reads/pictures.js");

const BEFORE = { path: ".priory/before.png", alt: "Before: 12 results", kind: "image", media: "image/png", bytes: 84_000, width: 640, height: 400, duration_ms: null, url: `/api/asks/7/pictures/0?v=${"1".repeat(64)}`, reason: null };
const AFTER = { ...BEFORE, path: ".priory/after.png", alt: "After: 24 results", url: `/api/asks/7/pictures/1?v=${"2".repeat(64)}` };
const WALK = { path: ".priory/walk.mp4", alt: "Paging forward", kind: "video", media: "video/mp4", bytes: 5_000_000, width: null, height: null, duration_ms: 126_000, url: "/api/asks/7/pictures/2", reason: null };
const SVG = { path: ".priory/draw.svg", alt: "The icon", kind: null, media: null, bytes: null, width: null, height: null, duration_ms: null, url: null, reason: "an SVG or HTML file is refused: it can carry script" };

const cacheOf = (loaded = {}) => {
  const cache = client({ api: async () => ({}) });
  cache.setQueryData(keyOf("links"), []);
  for (const [url, blob] of Object.entries(loaded)) cache.setQueryData(picture(url).queryKey, blob);
  return cache;
};
const draw = (text, pictures, { strict = false, loaded = {} } = {}) => renderToStaticMarkup(
  <QueryClientProvider client={cacheOf(loaded)}><PicturesOf pictures={pictures}><Markdown text={text} strict={strict} /></PicturesOf></QueryClientProvider>,
);

test("a stored picture keeps the box of its measured size until it loads, with its alt text as the caption", () => {
  const html = draw("See the grid:\n![Before: 12 results](.priory/before.png)", [BEFORE]);
  assert.match(html, /^<div class="md"><p>See the grid:<\/p><figure class="pic"><div class="picbox wait" role="img" aria-label="Before: 12 results" aria-busy="true" style="max-width:640px;aspect-ratio:640 \/ 400"><\/div>/);
  assert.match(html, /<figcaption class="piccap"><span>Before: 12 results<\/span><span class="path">.priory\/before.png<\/span><\/figcaption><\/figure><\/div>$/);
});

test("a loaded picture opens large from itself and its button, and two in a paragraph draw as a pair", () => {
  const html = draw("![Before: 12 results](.priory/before.png) ![After: 24 results](.priory/after.png)", [BEFORE, AFTER], { loaded: { [BEFORE.url]: "blob:b", [AFTER.url]: "blob:a" } });
  assert.match(html, /<div class="md"><div class="bapair"><figure class="pic"><button type="button" class="picbox" aria-label="Open large: Before: 12 results"><img src="blob:b" alt="Before: 12 results" width="640" height="400"/);
  assert.match(html, /<button type="button" class="openlarge"><svg[^]*?<\/svg>Open large<\/button><figcaption/);
  assert.equal(html.match(/<figure class="pic">/g).length, 2);
  assert.ok(!html.includes("<dialog"), "the viewer mounts only once it opens");
  assert.ok(!html.includes("<p>"), "the space between the pair is no paragraph");
});

test("a video loads nothing until it plays, and says its length and size", () => {
  const html = draw("![Paging forward](.priory/walk.mp4)", [WALK]);
  assert.match(html, /<button type="button" class="vidbox"><span class="playbtn"><svg[^]*?<\/svg>Play video<span class="visually-hidden"> Paging forward<\/span><\/span><span class="vmeta">2 min 6 s, 5.0 MB<\/span>/);
  assert.match(html, /<span class="vnote">Loads when you play it<\/span>/);
  assert.ok(!html.includes("<video"), html);
  assert.deepEqual([lengthOf(45_000), lengthOf(126_000), lengthOf(3_720_000), sizeOf(84_000)], ["45 s", "2 min 6 s", "1 h 2 min", "0.1 MB"]);
});

test("a refused picture keeps its caption and says why, and a picture Priory did not store stays as its source", () => {
  const html = draw("![The icon](.priory/draw.svg)\n\n![Other](.priory/other.png) and ![Web](https://example.com/w.png)", [SVG]);
  assert.match(html, /<figure class="pic refused"><div class="refbox"><p class="why" role="note"><svg[^]*?<\/svg><span>Not shown: an SVG or HTML file is refused: it can carry script\.<\/span><\/p><\/div><figcaption class="piccap"><span>The icon<\/span>/);
  assert.match(html, /<p>!\[Other\]\(.priory\/other.png\) and <span class="img">Web<\/span> <span class="host">example.com<\/span><\/p>/);
});

test("a hostile alt or path stays text, and a picture with a title stays as its source", () => {
  const alt = '<img src=x onerror="alert(1)">';
  const html = draw(`![${alt}](.priory/before.png)\n\n![t](.priory/before.png "hidden words")`, [{ ...BEFORE, alt }], { strict: true });
  assert.ok(!html.includes("<img src=x"), html);
  assert.match(html, /<span>&lt;img src=x onerror=&quot;alert\(1\)&quot;&gt;<\/span>/);
  assert.match(html, /<p>!\[t\]\(.priory\/before.png &quot;hidden words&quot;\)<\/p>/);
});

test("a plan's block that holds a picture draws it in its commented row", () => {
  const ask = { id: 7, revision: 1, state: "open", approves_plan: true };
  const part = { text: "Page the results.\n\n![Before: 12 results](.priory/before.png)", from: "plan, run 9", path: ".priory/plan.md", truncated: false };
  const html = renderToStaticMarkup(
    <QueryClientProvider client={cacheOf()}><PicturesOf pictures={[BEFORE]}><CommentedPart part={part} plan={{ comments: [] }} ask={ask} /></PicturesOf></QueryClientProvider>,
  );
  assert.match(html, /<li class=""><button type="button" class="bpick" data-pick="3"[^>]*>[^]*?<div class="md"><figure class="pic"><div class="picbox wait" role="img" aria-label="Before: 12 results"/);
});

test("revision 2's picture has an address of its own, so the view reads it rather than revision 1's bytes", () => {
  const changed = { ...BEFORE, url: `/api/asks/7/pictures/0?v=${"3".repeat(64)}` };
  const html = draw("![Before: 12 results](.priory/before.png)", [changed], { loaded: { [BEFORE.url]: "blob:revision-1" } });
  assert.ok(!html.includes("blob:revision-1"), html);
  assert.match(html, /<div class="picbox wait" role="img" aria-label="Before: 12 results" aria-busy="true"/);
});

test("a failed picture locks its open ask's answer until the person answers without it, for that revision only", () => {
  const ask = { id: 7, revision: 1, state: "open", pictures: [BEFORE, AFTER] };
  const task = { plan_file: { ask: 7, pictures: [AFTER] } };
  assert.equal(failedPictures(ask, task), 0);
  markBroken(BEFORE.url, "Could not draw it.");
  markBroken(AFTER.url, "Could not load it.");
  assert.equal(failedPictures(ask, null), 2);
  assert.equal(failedPictures({ ...ask, state: "answered" }, null), 0, "a closed ask waits for nothing");
  markBroken(AFTER.url);
  assert.equal(failedPictures(ask, task), 1, "a retried picture that loads opens its part");
  answerWithout(ask);
  assert.equal(failedPictures(ask, task), 0);
  assert.equal(failedPictures({ ...ask, revision: 2 }, task), 1, "revision 2 asks again");
  broken.set(new Map());
});

// Answers the reads of one address with `replies` in turn, each a status and a body, the last repeating.
function serving(replies) {
  const sent = [];
  globalThis.fetch = async (url) => {
    sent.push(url);
    const [status, body] = replies[Math.min(sent.length, replies.length) - 1];
    return body instanceof Blob ? new Response(body, { status }) : new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });
  };
  return sent;
}

const REMOTE = `/api/asks/server:4/pictures/0?v=${"4".repeat(64)}`;
const read = (url = REMOTE) => picture(url).queryFn({ signal: new AbortController().signal });
const settled = () => new Promise((done) => setImmediate(done));

test("another runner's picture waits while its machine fetches it, then loads", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const sent = serving([[202, { fetching: "server" }], [202, { fetching: "server" }], [200, new Blob(["png"], { type: "image/png" })]]);
  const loading = read();
  await settled();
  t.mock.timers.tick(1000);
  await settled();
  t.mock.timers.tick(2000);
  assert.match(await loading, /^blob:/);
  assert.equal(sent.length, 3);
});

test("another runner's picture locks its ask's answer from the first 202 until it loads", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const ask = { id: 4, revision: 1, state: "open", pictures: [{ ...BEFORE, url: REMOTE }] };
  serving([[202, { fetching: "server" }], [200, new Blob(["png"], { type: "image/png" })]]);
  assert.equal(fetchingPictures(ask, null), 0);
  const loading = read();
  await settled();
  assert.equal(fetchingPictures(ask, null), 1, "the answer waits from the first 202");
  assert.equal(fetchingPictures({ ...ask, state: "answered" }, null), 0);
  answerWithout(ask);
  assert.equal(fetchingPictures(ask, null), 0, "Answer without it opens it");
  t.mock.timers.tick(1000);
  await loading;
  assert.equal(fetching.get().size, 0, "a picture that loaded holds nothing");
});

test("a minute counts from the last part that arrived, so a large file loads", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const parts = (held) => [202, { fetching: "server", held, parts: 9 }];
  serving([parts(0), ...[1, 2, 3, 4, 5, 6, 7, 8].flatMap((held) => [parts(held), parts(held)]), [200, new Blob(["png"], { type: "image/png" })]]);
  const loading = read();
  for (let wait = 0; wait < 40; wait += 1) {
    await settled();
    t.mock.timers.tick(30000);
  }
  assert.match(await loading, /^blob:/);
});

test("a picture its runner never sends within a minute says so", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  serving([[202, { fetching: "server" }]]);
  const loading = read().catch((error) => error);
  for (const wait of [1000, 2000, 4000, 8000, 15000, 30000]) {
    await settled();
    t.mock.timers.tick(wait);
  }
  assert.equal(unloaded(await loading), "This picture is on server. It did not arrive within a minute.");
});

test("bytes that do not match the post, and a runner away, say why in plain words", async () => {
  serving([[422, { error: "what server sent is not the picture this ask named" }]]);
  assert.equal(unloaded(await read().catch((error) => error)), "Not shown: what server sent is not the picture this ask named.");
  const seen = new Date(Date.now() - 12 * 60000).toISOString();
  serving([[503, { error: `the picture is on server, last seen ${seen}: it cannot be read now`, runner: "server", last_seen: seen }]]);
  assert.equal(unloaded(await read().catch((error) => error)), "This picture is on server, last seen 12 min ago. It cannot be read now.");
  serving([[503, { error: "the picture is on server, last seen never: it cannot be read now", runner: "server", last_seen: null }]]);
  assert.equal(unloaded(await read().catch((error) => error)), "This picture is on server, last seen never. It cannot be read now.");
  serving([[500, { error: "disk I/O error" }]]);
  assert.equal(unloaded(await read().catch((error) => error)), "Could not load it: /api/asks/server:4/pictures/0 answered 500.");
});
