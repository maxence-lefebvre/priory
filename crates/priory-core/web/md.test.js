import { after, test } from "node:test";
import assert from "node:assert/strict";
import { Worker as Thread } from "node:worker_threads";

// A browser Worker on a Node thread that runs the committed dist/md-worker.js, which has no document.
// Its postMessage copies first, so a tree too deep to copy throws there as it does in a browser.
const SCRIPT = new URL("./dist/md-worker.js", import.meta.url);
const PRELUDE = `const { parentPort } = require("node:worker_threads");
globalThis.self = { postMessage: (data) => parentPort.postMessage(structuredClone(data)), set onmessage(handle) { parentPort.on("message", (data) => handle({ data })); } };
require("node:vm").runInThisContext(require("node:fs").readFileSync(${JSON.stringify(SCRIPT.pathname)}, "utf8"));`;
let started = 0;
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
      setTimeout(() => this.onerror?.(new Error("404")), 0);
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

test("a text of up to 1 KiB parses on the page's thread in under 50 ms, whatever its shape", () => {
  for (const [name, make] of Object.entries(SHAPES)) {
    const text = make(LIMITS.now).slice(0, LIMITS.now);
    let best = Infinity;
    for (let round = 0; round < 3; round += 1) {
      const start = performance.now();
      treeOf(text);
      best = Math.min(best, performance.now() - start);
    }
    assert.ok(best < 50, `${name}: ${best.toFixed(1)} ms`);
  }
});

test("a longer text leaves the page's thread at once, and the worker is stopped at its deadline", async () => {
  for (const [name, make] of Object.entries(SHAPES)) {
    const text = make(65_000);
    const start = performance.now();
    assert.equal(parse(text), undefined, name);
    assert.ok(performance.now() - start < 20, `${name} took the page's thread`);
    const parsed = await settled(text);
    const took = performance.now() - start;
    assert.equal(parsed, null, name);
    // The deadline, plus the restarted worker loading its parser.
    assert.ok(took < LIMITS.ms + 1500, `${name}: ${took.toFixed(0)} ms`);
  }
});

// A 64 KB plan dense with tables and links parses in about 1.25 s on a server, past the deadline.
test("long plans parse in the worker, and texts after a stopped one still parse", async () => {
  const unit = "## Step\n\n- a **b** `c` [d](https://e.f)\n  - [ ] g\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n> why\n\n";
  const dense = unit.repeat(Math.floor(16_000 / unit.length));
  const prose = "## Step\n\nA paragraph of plain words about the change, with `code` and **bold** in it.\n\n- one item\n- two items\n\n".repeat(580);
  const stopped = SHAPES["setext headings"](65_000) + "\nb";
  const before = started;
  const [first, ...plans] = await Promise.all([settled(stopped), settled(dense), settled(prose)]);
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

test("with keep, a new text that parses in the worker gives the last tree until its own is ready", async () => {
  const kept = holder(true);
  const plain = holder();
  const first = kept("# Plan\n\n- one");
  assert.equal(first.tree.children[0].type, "heading");
  const revised = "# Plan\n\n" + "- two\n".repeat(300);
  assert.equal(plain(revised), undefined);
  assert.equal(kept(revised), first, "the old blocks stay drawn while the new revision parses");
  const ready = await settled(revised);
  assert.equal(kept(revised), ready);
  // Its own text: a later test reads "- three" lines and counts on them being parsed fresh.
  const fresh = "- a first text\n".repeat(300);
  assert.equal(holder(true)(fresh), undefined, "a first text has no tree to keep");
  await settled(fresh);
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

test("a tree too deep to copy from the worker shows as plain, and later texts still parse", async () => {
  const deep = ">".repeat(2000) + " x\n\n" + "A paragraph of words.\n\n".repeat(20);
  const start = performance.now();
  assert.equal(await settled(deep), null);
  assert.ok(performance.now() - start < LIMITS.ms, "the worker sent null before its deadline");
  const later = "- item\n".repeat(300);
  assert.equal((await settled(later)).tree.children[0].type, "list");
});

// Last: it leaves the module with no worker.
test("a worker that fails to load is tried again for a later text, three times at most", async () => {
  // A text stopped at its deadline leaves no worker, so the next text starts one.
  let stops = 0;
  const stop = async () => assert.equal(await settled(SHAPES["setext headings"](65_000) + `\n${(stops += 1)}`), null);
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
