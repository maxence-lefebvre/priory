import { after, test } from "node:test";
import assert from "node:assert/strict";
import { Worker as Thread } from "node:worker_threads";
import { cpu } from "./fixtures/cpu.js";

// A browser Worker on a Node thread that runs the committed dist/md-worker.js, which has no document.
// Its postMessage copies first, so a tree too deep to copy throws there as it does in a browser.
const SCRIPT = new URL("./dist/md-worker.js", import.meta.url);
const PRELUDE = `const { parentPort } = require("node:worker_threads");
globalThis.self = { postMessage: (data) => parentPort.postMessage(structuredClone(data)), set onmessage(handle) { parentPort.on("message", (data) => handle({ data })); } };
require("node:vm").runInThisContext(require("node:fs").readFileSync(${JSON.stringify(SCRIPT.pathname)}, "utf8"));`;
let started = 0;
// The texts posted to a worker, so a test moves the mocked clock only once a text's deadline runs.
const sent = new Set();
const awaited = new Map();
const posted = (text) => new Promise((resolve) => (sent.has(text) ? resolve() : awaited.set(text, resolve)));
// How many of the next workers fail to load, as when the daemon restarts.
let unloadable = 0;
const threads = new Set();
after(() => threads.forEach((thread) => thread.terminate()));
globalThis.Worker = class {
  constructor() {
    started += 1;
    if (unloadable > 0) {
      unloadable -= 1;
      this.thread = { postMessage() {}, terminate() {} };
      setImmediate(() => this.onerror?.(new Error("404")));
      return;
    }
    this.thread = new Thread(PRELUDE, { eval: true });
    threads.add(this.thread);
    this.thread.on("exit", () => threads.delete(this.thread));
    this.thread.on("message", (data) => this.onmessage?.({ data }));
    this.thread.on("error", (error) => this.onerror?.(error));
  }
  postMessage(data) {
    this.thread.postMessage(data);
    sent.add(data);
    awaited.get(data)?.();
  }
  terminate() {
    this.thread.terminate();
  }
};
const { LIMITS, holder, parse, subscribe, treeOf, visible } = await import("./md.js");

const settled = (text) => new Promise((resolve) => {
  if (parse(text) !== undefined) return resolve(parse(text));
  const off = subscribe(() => {
    if (parse(text) === undefined) return;
    off();
    resolve(parse(text));
  });
});

// The mocked clock never stops a worker that does not answer, so this ends such a test.
const HUNG = { timeout: 60_000 };

// The shapes whose parse time grows with the square of their size.
const nasty = (n) => "*a ".repeat(n) + "b" + " a*".repeat(n);
const to = (size, head, unit) => head + unit.repeat(Math.ceil((size - head.length) / unit.length));
const SHAPES = {
  "nested emphasis after an HTML block": (size) => "<div>\n```\n\n" + nasty(Math.floor((size - 12) / 6)),
  "nested emphasis after a fence closed by an indented close": (size) => "```\n    ```\n```\n" + nasty(Math.floor((size - 16) / 6)),
  "setext headings": (size) => to(size, "", "a\n=\n"),
  "lazy lines of a quote": (size) => to(size, "> a\n", "b\n"),
  "lazy lines of a list item": (size) => to(size, "- a\n", "b\n"),
  "lazy lines of an ordered item": (size) => to(size, "1. a\n", "b\n"),
  "nested emphasis across a no-break space line": (size) => { const n = Math.floor((size - 4) / 6); return "*a ".repeat(n) + "\n\u00a0\n" + "b" + " a*".repeat(n); },
  "nested emphasis across an empty item": (size) => { const n = Math.floor((size - 5) / 6); return "*a ".repeat(n) + "\n2.\n" + "b" + " a*".repeat(n); },
  "nested quotes": (size) => ">".repeat(size - 2) + " x",
};

// The worst shape takes 57 ms beside 16 busy processes, and each takes 250 ms or more at 4 KiB.
const PARSE_MS = 150;

test("a text of up to 1 KiB parses on the page's thread in under 150 ms of CPU, whatever its shape", async () => {
  for (const [name, make] of Object.entries(SHAPES)) {
    const text = make(LIMITS.now).slice(0, LIMITS.now);
    const best = await cpu(() => treeOf(text), 5);
    assert.ok(best < PARSE_MS, `${name}: ${best.toFixed(1)} ms`);
  }
});

test("a longer text leaves the page's thread at once, and the worker is stopped at its deadline", HUNG, async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  for (const [name, make] of Object.entries(SHAPES)) {
    const text = make(65_000);
    let parsed = null;
    const took = await cpu(() => (parsed = parse(text)));
    assert.equal(parsed, undefined, name);
    assert.ok(took < 20, `${name} took ${took.toFixed(1)} ms of the page's thread`);
    await posted(text);
    t.mock.timers.tick(LIMITS.ms - 1);
    assert.equal(parse(text), undefined, `${name} before its deadline`);
    t.mock.timers.tick(1);
    assert.equal(parse(text), null, `${name} at its deadline`);
  }
});

// A 64 KB plan dense with tables and links parses in about 1.25 s on a server, past the deadline.
test("long plans parse in the worker, and texts after a stopped one still parse", HUNG, async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const unit = "## Step\n\n- a **b** `c` [d](https://e.f)\n  - [ ] g\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n> why\n\n";
  const dense = unit.repeat(Math.floor(16_000 / unit.length));
  const prose = "## Step\n\nA paragraph of plain words about the change, with `code` and **bold** in it.\n\n- one item\n- two items\n\n".repeat(580);
  const stopped = SHAPES["setext headings"](65_000) + "\nb";
  const before = started;
  const all = Promise.all([settled(stopped), settled(dense), settled(prose)]);
  await posted(stopped);
  t.mock.timers.tick(LIMITS.ms);
  // The clock stays still from here, so only their parse settles the plans.
  const [first, ...plans] = await all;
  assert.equal(first, null);
  assert.ok(started > before, "a new worker took the plans");
  for (const [plan, parsed] of [[dense, plans[0]], [prose, plans[1]]]) {
    assert.equal(parsed.tree.children[0].type, "heading");
    assert.equal(parsed.tree.children.at(-1).position.end.line, plan.split("\n").length - 2);
  }
});

test("a text over 64 KiB is plain at once, and one text is parsed once", async () => {
  assert.equal(parse("a".repeat(LIMITS.chars + 1)), null);
  const text = "- a\n".repeat(400);
  const [one, two] = await Promise.all([settled(text), settled(text)]);
  assert.equal(one, two);
  assert.equal(parse(text), one);
  assert.equal(parse("a\r\nb").source, "a\nb");
  // A lone "\r" is no line end where the daemon numbers lines, so line 3 stays line 3.
  const mixed = parse("a\rb\r\nc\n\nd");
  assert.equal(mixed.source, "a b\nc\n\nd");
  assert.equal(mixed.tree.children[1].position.start.line, 4);
});

test("each of 260 texts on one page keeps its result while other texts fill the cache", () => {
  const texts = Array.from({ length: 260 }, (_, at) => `Row **${at}**`);
  const snapshots = texts.map(() => holder());
  const first = texts.map((text, at) => snapshots[at](text));
  for (let at = 0; at < 300; at += 1) parse(`Other ${at}`);
  texts.forEach((text, at) => assert.equal(snapshots[at](text), first[at], text));
  assert.equal(first[7].tree.children[0].children[1].type, "strong");
  assert.notEqual(snapshots[7]("Row 8"), first[7]);
});

test("visible writes every character that shows nothing as its code point, and keeps emoji whole", () => {
  const hidden = [0x200b, 0x202e, 0x00ad, 0x034f, 0x115f, 0x1160, 0x17b4, 0x17b5, 0x180b, 0x180f, 0x2800, 0x3164, 0xfe00, 0xfe0f, 0xffa0, 0xe0002, 0xe0100, 0xe01ef];
  for (const point of hidden) {
    const name = `<U+${point.toString(16).toUpperCase().padStart(4, "0")}>`;
    assert.equal(visible(`a${String.fromCodePoint(point)}b`), `a${name}b`, name);
  }
  for (const emoji of ["\u{1F44D}\uFE0F", "\u2764\uFE0F", "1\uFE0F\u20E3", "\u{1F468}\u200D\u{1F469}\u200D\u{1F467}", "\u{1F3F3}\uFE0F\u200D\u{1F308}", "\u{1F469}\u{1F3FD}\u200D\u{1F4BB}"]) assert.equal(visible(emoji), emoji, emoji);
  assert.equal(visible("\u{1F44D}\uFE0F\uFE0F a\u200D\u{1F44D} \u{1F44D}\u200Db"), "\u{1F44D}\uFE0F<U+FE0F> a<U+200D>\u{1F44D} \u{1F44D}<U+200D>b", "a second selector and a joiner beside a letter show");
  assert.equal(visible("a\tb\nc"), "a\tb\nc");
});

test("a tree too deep to copy from the worker shows as plain, and later texts still parse", HUNG, async (t) => {
  // The clock stays still, so the null comes from the worker and not from its deadline.
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const deep = ">".repeat(2000) + " x\n\n" + "A paragraph of words.\n\n".repeat(20);
  assert.equal(await settled(deep), null);
  const later = "- item\n".repeat(300);
  assert.equal((await settled(later)).tree.children[0].type, "list");
});

// Last: it leaves the module with no worker.
test("a worker that fails to load is tried again for a later text, three times at most", HUNG, async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  // A text stopped at its deadline leaves no worker, so the next text starts one.
  let stops = 0;
  const stop = async () => {
    const text = SHAPES["setext headings"](65_000) + `\n${(stops += 1)}`;
    const parsed = settled(text);
    await posted(text);
    t.mock.timers.tick(LIMITS.ms);
    assert.equal(await parsed, null);
  };
  await stop();
  unloadable = 1;
  assert.equal(await settled("- one\n".repeat(300)), null);
  assert.equal((await settled("- two\n".repeat(300))).tree.children[0].type, "list");
  for (const word of ["three", "four"]) {
    await stop();
    unloadable = 1;
    assert.equal(await settled(`- ${word}\n`.repeat(300)), null);
  }
  const before = started;
  assert.equal(parse("- five\n".repeat(300)), null);
  assert.equal(started, before);
});
