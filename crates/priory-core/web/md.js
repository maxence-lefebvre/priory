// Agent markdown as an mdast tree, with GFM and directives. Agent text is untrusted: a text that
// could keep the parser busy for seconds, or that makes it throw, has no tree.
import { fromMarkdown } from "mdast-util-from-markdown";
import { gfmFromMarkdown } from "mdast-util-gfm";
import { gfm } from "micromark-extension-gfm";
import { directive } from "micromark-extension-directive";
import { directiveFromMarkdown } from "mdast-util-directive";

// micromark's time grows with the square of nested emphasis and brackets in one paragraph, and of
// quotes and nested list items in one text, so these bound it before it starts.
export const LIMITS = { chars: 64 * 1024, levels: 8, marks: 256, nests: 2048 };

const PREFIX = /^(?:[ \t]*(?:>|(?:[-*+]|\d{1,9}[.)])(?=[ \t]|$)))+/;
const LEVEL = />|[-*+]|\d[.)]/g;
const FENCE = /^ {0,3}(`{3,}(?!.*`)|~{3,})/;
const CLOSE = /^[ \t]*(`{3,}|~{3,})[ \t]*$/;
// A `_` between two letters or digits opens no emphasis, so snake_case costs nothing.
const MARK = /[*~]+|(?<![\p{L}\p{N}])_+|_+(?![\p{L}\p{N}])|\[/gu;

// Skips only a fence the parser also opens, outside quotes and list markers: a less indented line
// ends it, as it ends the list item that holds it.
function bounded(source) {
  if (source.length > LIMITS.chars) return false;
  let fence = null;
  let marks = 0;
  let nests = 0;
  for (const line of source.split("\n")) {
    const prefix = line.match(PREFIX)?.[0] ?? "";
    const indent = line.length - line.trimStart().length;
    if (fence && line.trim() && indent < fence.indent) fence = null;
    if (fence) {
      const close = line.match(CLOSE)?.[1];
      if (close?.[0] === fence.mark[0] && close.length >= fence.mark.length) fence = null;
      continue;
    }
    const open = prefix ? null : line.match(FENCE)?.[1];
    if (open) {
      fence = { mark: open, indent };
      continue;
    }
    const levels = prefix.match(LEVEL) ?? [];
    if (levels.length > LIMITS.levels) return false;
    // A top-level list item is cheap; a quote and a nested item each count.
    if (levels.length) nests += levels.length + (/^[ \t]/.test(prefix) ? 1 : 0) - (levels[0] === ">" ? 0 : 1);
    if (nests > LIMITS.nests) return false;
    const rest = line.slice(prefix.length);
    if (!rest.trim()) marks = 0;
    marks += rest.match(MARK)?.length ?? 0;
    if (marks > LIMITS.marks) return false;
  }
  return true;
}

const options = { extensions: [gfm(), directive()], mdastExtensions: [gfmFromMarkdown(), directiveFromMarkdown()] };
const cache = new Map();

/** `text` as `{ tree, source }`, or null when it is over a limit or does not parse. */
export function parse(text) {
  const source = String(text ?? "").replace(/\r\n?/g, "\n");
  if (cache.has(source)) return cache.get(source);
  let parsed = null;
  if (bounded(source)) {
    try {
      parsed = { tree: fromMarkdown(source, options), source };
    } catch {
      parsed = null;
    }
  }
  if (cache.size >= 200) cache.clear();
  cache.set(source, parsed);
  return parsed;
}

/** The source text of a node, for what this view shows as written. */
export const sourceOf = (source, node) => source.slice(node.position.start.offset, node.position.end.offset);
