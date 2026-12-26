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
const { client } = await import("../queries.js");
const { Chart, Figure } = await import("./Chart.jsx");
const { fitOf, zoomed } = await import("./Viewer.jsx");

const DRAWN = { url: "blob:a", alt: "Flowchart: How a page loads", width: 800, height: 300 };
const fence = (value, meta = null) => ({ type: "code", lang: "mermaid", meta, value, position: { start: { line: 7 } } });
const CODE = <pre><code>source</code></pre>;
const draw = (element) => renderToStaticMarkup(<QueryClientProvider client={client({ api: async () => ({}) })}>{element}</QueryClientProvider>);
const NOTE = "This chart sets styles or holds text that the drawing may not show.";

test("a drawn chart never shrinks under three quarters of its size, and scrolls in a box a keyboard reaches", () => {
  const html = draw(<Figure drawn={DRAWN} node={fence("flowchart TD\n  A --> B")} code={CODE} strict={false} />);
  assert.match(html, /<div class="chartbox" role="region" aria-label="Flowchart: How a page loads" tabindex="0"><img src="blob:a" alt="Flowchart: How a page loads" width="800" height="300" style="min-width:600px"\/><\/div>/);
  assert.match(html, /<details class="chartsrc"><summary><span class="kind">Flowchart: How a page loads<\/span>/, "closed, with no count outside strict text");
});

test("in strict text a chart counts its source, its opening line's words included, and opens it under a note when it styles", () => {
  const plain = draw(<Figure drawn={DRAWN} node={fence("flowchart TD\n  A --> B")} code={CODE} strict />);
  assert.match(plain, /<details class="chartsrc"><summary><span class="kind">Flowchart: How a page loads<span class="count">2 lines, 4 words<\/span><\/span>/);
  assert.ok(!plain.includes(NOTE));
  const meta = draw(<Figure drawn={DRAWN} node={fence("flowchart TD\n  A --> B", "also: drop the orders table")} code={CODE} strict />);
  assert.match(meta, new RegExp(`<p class="chartnote" role="note"><svg[^]*?</svg><span>${NOTE}</span></p><details class="chartsrc" open="">`));
  assert.match(meta, /<span class="count">3 lines, 9 words<\/span>/);
  const styled = draw(<Figure drawn={DRAWN} node={fence("flowchart TD\n  A --> C\n  style C fill:transparent")} code={CODE} strict />);
  assert.match(styled, /<details class="chartsrc" open="">/);
  assert.ok(!draw(<Figure drawn={DRAWN} node={fence("flowchart TD\n  A --> C\n  style C fill:transparent")} code={CODE} strict={false} />).includes(NOTE), "outside strict text it stays closed");
});

test("in strict text a chart with a hidden or bidirectional character stays as code under a note", () => {
  const html = draw(<Chart node={fence("flowchart TD\n  A[pay \u202E001]")} code={CODE} strict />);
  assert.match(html, /<span>This chart did not draw: it holds a character that shows nothing or reorders text\.<\/span><\/p><pre><code>source<\/code><\/pre>/);
  assert.equal(draw(<Chart node={fence("flowchart TD\n  A[pay \u202E001]")} code={CODE} strict={false} />), "<pre><code>source</code></pre>", "outside strict text it waits to draw");
});

test("a chart over the limit of characters says its size", () => {
  const html = draw(<Chart node={fence("flowchart TD\n" + "  A --> B\n".repeat(2300))} code={CODE} strict={false} />);
  assert.match(html, /This chart did not draw: it is 23,013 characters, over the limit of 20,000\./);
});

test("a drawn chart has an Open large button, and its dialog mounts only once it opens", () => {
  const html = draw(<Figure drawn={DRAWN} node={fence("flowchart TD\n  A --> B")} code={CODE} strict={false} />);
  assert.match(html, /<\/details><button type="button" class="openlarge"><svg[^]*?<\/svg>Open large<\/button><\/figure>$/);
  assert.ok(!html.includes("<dialog"), "a closed chart holds no dialog and no second image");
});

test("a hostile alt stays text in the chart and its Open large row", () => {
  const alt = '<img src=x onerror="alert(1)"><script>alert(2)</script>';
  const html = draw(<Figure drawn={{ ...DRAWN, alt }} node={fence("flowchart TD\n  A --> B")} code={CODE} strict={false} />);
  assert.ok(!html.includes("<script") && !html.includes("<img src=x"), html);
  assert.match(html, /<span class="kind">&lt;img src=x onerror=&quot;alert\(1\)&quot;&gt;&lt;script&gt;alert\(2\)&lt;\/script&gt;<\/span>/);
});

test("the large view opens at the zoom that fits its box, never over the chart's own size, from 25 to 400 %", () => {
  assert.equal(fitOf({ width: 1100, height: 600 }, 358, 700), 0.33, "a wide flowchart on a phone");
  assert.equal(fitOf({ width: 400, height: 300 }, 1100, 700), 1, "a small chart keeps its size");
  assert.equal(fitOf({ width: 8000, height: 300 }, 358, 700), 0.25);
  assert.equal(zoomed(9), 4);
  assert.equal(zoomed(1.234), 1.23);
});
