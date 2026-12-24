// Agent markdown as an mdast tree, with GFM and directives. Agent text is untrusted, and the parser's
// time grows with the square of some shapes, so only a text whose size bounds that time parses on
// the page's thread. A longer one parses in a worker that is stopped at a deadline.
import { fromMarkdown } from "mdast-util-from-markdown";
import { gfmFromMarkdown } from "mdast-util-gfm";
import { gfm } from "micromark-extension-gfm";
import { directive } from "micromark-extension-directive";
import { directiveFromMarkdown } from "mdast-util-directive";

// `now`: the worst shape measured at 1 KiB parses in 28 ms on a server, at 2 KiB in 91 ms.
export const LIMITS = { chars: 64 * 1024, now: 1024, ms: 1000, loads: 3 };
export const WORKER = "/md-worker.js";

const options = { extensions: [gfm(), directive()], mdastExtensions: [gfmFromMarkdown(), directiveFromMarkdown()] };

/** The tree of `source`, or null when the parser throws. The worker runs this too. */
export function treeOf(source) {
  try {
    return fromMarkdown(source, options);
  } catch {
    return null;
  }
}

const cache = new Map();
const listeners = new Set();
const waiting = [];
const asked = new Set();
let worker = null;
let ready = false;
let broken = false;
let failures = 0;
let busy = null;
let timer = 0;

function keep(source, tree) {
  if (cache.size >= 200) cache.clear();
  const parsed = tree ? { tree, source } : null;
  cache.set(source, parsed);
  asked.delete(source);
  return parsed;
}

function settle(source, tree) {
  clearTimeout(timer);
  busy = null;
  keep(source, tree);
  for (const listener of listeners) listener();
  next();
}

// A worker that cannot load or that throws leaves the texts it holds as plain text. A later text
// starts a new one, as when the daemon restarts, until LIMITS.loads have failed.
function fail() {
  clearTimeout(timer);
  worker?.terminate();
  worker = null;
  failures += 1;
  broken = failures >= LIMITS.loads;
  for (const source of [busy, ...waiting.splice(0)]) if (source !== null) keep(source, null);
  busy = null;
  for (const listener of listeners) listener();
}

function start() {
  ready = false;
  try {
    worker = new Worker(WORKER);
  } catch {
    fail();
    return;
  }
  worker.onmessage = ({ data }) => {
    if (data === "ready") {
      ready = true;
      next();
    } else if (busy !== null) settle(busy, data);
  };
  worker.onerror = fail;
}

// One text at a time, so the deadline counts only that text's parse.
function next() {
  if (broken || busy !== null || !waiting.length) return;
  if (!worker) start();
  if (!ready) return;
  busy = waiting.shift();
  worker.postMessage(busy);
  timer = setTimeout(() => {
    worker.terminate();
    worker = null;
    settle(busy, null);
  }, LIMITS.ms);
}

/**
 * `text` as `{ tree, source }`; null when it is over 64 KiB, does not parse or was stopped; and
 * undefined while the worker parses it. `subscribe` hears when a text is no longer undefined.
 */
export function parse(text) {
  // The daemon and asks.js number lines at "\n" only, so a lone "\r" must not start a line here.
  const source = String(text ?? "").replace(/\r\n/g, "\n").replace(/\r/g, " ");
  if (cache.has(source)) return cache.get(source);
  if (source.length > LIMITS.chars || broken) return keep(source, null);
  if (source.length <= LIMITS.now) return keep(source, treeOf(source));
  if (!asked.has(source)) {
    asked.add(source);
    waiting.push(source);
    next();
  }
  return cache.has(source) ? cache.get(source) : undefined;
}

/**
 * A snapshot of `parse` for one `Markdown`: it keeps its own result while its text is the same, so
 * the shared cache can drop that text and the component still draws once. With `keep`, a new text
 * that parses in the worker gives the last result until its own is ready.
 */
export function holder(keep = false) {
  let held = { text: undefined, parsed: undefined };
  let last;
  return (text) => {
    if (held.text !== text || held.parsed === undefined) held = { text, parsed: parse(text) };
    if (held.parsed !== undefined) last = held.parsed;
    return keep ? last : held.parsed;
  };
}

export function subscribe(listener) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The source text of a node, for what this view shows as written. GFM adds some links with no position. */
export const sourceOf = (source, node) => (node.position ? source.slice(node.position.start.offset, node.position.end.offset) : plain(node));
export const plain = (node) => node.value ?? (node.children ?? []).map(plain).join("");

// A character that shows nothing or reorders text, such as a zero-width space, a variation selector,
// a Hangul filler, a blank Braille cell or a bidirectional override. An emoji keeps its own
// presentation selector and the joiners between its parts.
const HIDDEN = /(?![\n\t])(?!(?<=\p{Emoji})\uFE0F)(?!(?<=\p{Extended_Pictographic}[\uFE0F\p{Emoji_Modifier}]?)\u200D(?=\p{Extended_Pictographic}))[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\u2800]/gu;
/** `text` with each hidden character written as its code point, such as `<U+200B>`, for a plan ask. */
export const visible = (text) => text.replace(HIDDEN, (char) => `<U+${char.codePointAt(0).toString(16).toUpperCase().padStart(4, "0")}>`);
