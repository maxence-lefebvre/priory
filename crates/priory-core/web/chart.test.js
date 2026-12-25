import { test } from "node:test";
import assert from "node:assert/strict";
import { resolveObjectURL } from "node:buffer";
import { cpu } from "./fixtures/cpu.js";

// The committed bundle, with as much of a page as it reads: an element whose colour resolves a token.
Object.assign(globalThis, {
  document: { createElement: () => ({ style: { setProperty() {} }, remove() {} }), body: { append() {} } },
  getComputedStyle: () => ({ color: "rgb(1, 2, 3)" }),
});
const { render } = await import("./dist/chart.js");
const svgOf = async ({ url }) => resolveObjectURL(url).text();

// What an image could run or fetch: a script, a handler, an embedded page, or an address outside.
const unsafe = (svg) => [
  ...svg.matchAll(/<(?:script|foreignObject|iframe|object|embed)\b[^>]*>/gi),
  ...svg.matchAll(/<[a-z][^>]*\s(?:on\w+|(?:xlink:)?href|src)\s*=\s*["']?(?:[a-z][\w+.-]*:|\/\/)[^>]*>/gi),
  ...svg.matchAll(/<[a-z][^>]*\son\w+\s*=[^>]*>/gi),
  ...svg.matchAll(/url\(\s*["']?(?!#)|@import/gi),
].map(([hit]) => hit);

test("a chart draws as an SVG image in the theme's colours, named by its title or its kind", async () => {
  const flow = await render("flowchart TD\n  accTitle: How a page loads\n  A[Page] --> B[chart.js]", 3);
  assert.equal(flow.alt, "Flowchart: How a page loads");
  assert.ok(flow.width > 0 && flow.height > 0);
  const svg = await svgOf(flow);
  assert.ok(svg.startsWith("<svg xmlns=\"http://www.w3.org/2000/svg\""), svg.slice(0, 80));
  assert.ok(svg.includes("rgb(1, 2, 3)"), "a token's colour");
  assert.equal((await render("sequenceDiagram\n  A->>B: hi", 1)).alt, "Sequence diagram, 2 lines");
});

test("a hostile chart draws with nothing that runs or loads, and keeps the page's theme and limits", async () => {
  const HOSTILE = {
    "a click handler": "flowchart TD\n  A --> B\n  click A call alert(1)\n  click B href \"javascript:alert(2)\"\n  click A \"https://evil.example/go\"",
    "an init that loosens the security level": "%%{init: {\"securityLevel\": \"loose\", \"theme\": \"dark\", \"themeCSS\": \"@import url(https://evil.example/a.css);\", \"maxTextSize\": 9000000}}%%\nflowchart TD\n  A --> B\n  click B href \"https://evil.example/go\"",
    "front matter that loosens the security level": "---\nconfig:\n  securityLevel: loose\n  theme: dark\n---\nflowchart TD\n  A --> B\n  click B href \"https://evil.example/go\"",
    "HTML in a label": "flowchart TD\n  A[\"<img src=x onerror=alert(1)>\"] --> B[\"<script>alert(2)</script>\"]\n  C[\"<a href='javascript:alert(3)'>x</a>\"]\n  D[\"<iframe src='https://evil.example'></iframe>\"]",
    "an external image": "flowchart TD\n  A@{ img: \"https://evil.example/a.png\", label: \"a\" } --> B[\"<img src='https://evil.example/b.png'>\"]",
    "a sequence's links": "sequenceDiagram\n  A->>B: <img src=https://evil.example/c.png onerror=alert(1)>\n  link A: Evil @ https://evil.example\n  links B: {\"x\": \"javascript:alert(1)\"}",
  };
  for (const [name, source] of Object.entries(HOSTILE)) {
    const drawn = await render(source, 1);
    assert.ok(drawn.url, `${name}: ${drawn.error}`);
    const svg = await svgOf(drawn);
    assert.deepEqual(unsafe(svg), [], name);
    assert.ok(svg.includes("rgb(1, 2, 3)"), `${name}: the theme stays the page's`);
  }
});

test("a chart's own config cannot change the page's theme, font or look", async () => {
  const init = "%%{init: {\"theme\": \"dark\", \"darkMode\": true, \"fontFamily\": \"EvilFont\", \"look\": \"handDrawn\", \"themeCSS\": \".node rect { fill: #ff0000 }\", \"themeVariables\": {\"fontFamily\": \"EvilFont\", \"primaryColor\": \"#ff0000\"}}}%%\nflowchart TD\n  A --> B";
  const front = "---\nconfig:\n  theme: dark\n  fontFamily: EvilFont\n  themeVariables:\n    primaryColor: '#ff0000'\n---\nflowchart TD\n  A --> B";
  const plain = await svgOf(await render("flowchart TD\n  A --> B", 1));
  for (const source of [init, front]) {
    const svg = await svgOf(await render(source, 1));
    assert.doesNotMatch(svg, /EvilFont|#ff0000|rgb\(255, 0, 0\)/i);
    assert.equal(svg.replace(/chart-\d+/g, ""), plain.replace(/chart-\d+/g, ""), "the same drawing as without its config");
  }
});

test("a chart over a limit, or that does not parse, fails at once and names the line of the text", async () => {
  const huge = "flowchart TD\n" + "  A --> B\n".repeat(110_000);
  const took = await cpu(async () => assert.deepEqual(await render(huge, 5), { error: "it has 1,100,013 characters, over the limit of 20,000" }));
  assert.ok(took < 200, `a 1 MB chart is refused before its layout, not after ${took.toFixed(0)} ms of CPU`);
  assert.deepEqual(await render("flowchart TD\n" + Array.from({ length: 501 }, (_, at) => `  A --> B${at}`).join("\n"), 5), { error: "it has more than 500 edges" });
  assert.deepEqual(await render("flowchart LR\n  A --> \n  B[[[", 16), { error: "line 19 does not parse" });
  assert.deepEqual(await render("pie\n  \"a\": 1", 1), { error: "only flowcharts and sequence diagrams draw" });
});
