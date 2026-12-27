// Draws a file's hunks with @pierre/diffs. The review page imports this module on demand, so no other
// page loads a byte of the library.
import { Virtualizer, VirtualizedFileDiff, registerCustomCSSVariableTheme, registerCustomLanguage } from "@pierre/diffs";
import { WorkerPoolManager } from "@pierre/diffs/worker";
import { LANGUAGES, toFileDiff } from "../diffs.js";

const here = new URL(".", import.meta.url).pathname;
for (const lang of LANGUAGES) registerCustomLanguage(lang, () => import(`${here}${lang}.js`));
registerCustomCSSVariableTheme("priory", {});

// The policy refuses each style attribute the library writes as HTML; the CSSOM may set them.
const sheet = new CSSStyleSheet();
// Each side of the lines is a tab stop that scrolls sideways, with the page's focus ring.
// A guide's step marks its lines with an ink rail, a line new since the guide with a diamond, and the
// line a quiz cites with an outline.
sheet.replaceSync(`${TOKEN_CSS}\n[data-code]:focus-visible { outline: 2px solid var(--action); outline-offset: -2px; }
[data-line][data-step] { box-shadow: inset 3px 0 0 var(--text); }
[data-line][data-fresh]::after { content: "\\25C6"; position: absolute; left: 0; font-size: 9px; line-height: inherit; color: var(--text); }
[data-line][data-fresh] { position: relative; }
[data-line][data-cite] { outline: 2px solid var(--text); outline-offset: -2px; }`);
const KIND = { "change-addition": "added", "change-deletion": "removed", context: "unchanged" };
const SIDES = { additions: "the new side of ", deletions: "the old side of ", unified: "" };

// Each side of the lines takes the focus, so the keyboard scrolls it sideways, and is read as lines.
function sides(root, label) {
  for (const code of root.querySelectorAll("code[data-code]")) {
    const side = Object.keys(SIDES).find((one) => one in code.dataset) ?? "unified";
    code.tabIndex = 0;
    code.setAttribute("role", "textbox");
    code.setAttribute("aria-readonly", "true");
    code.setAttribute("aria-multiline", "true");
    code.setAttribute("aria-label", `Lines of ${SIDES[side]}${label}. Up and Down move, one line at a time.`);
  }
}

// The marks a step gives its lines, each a set of `old:N` and `new:N`.
const MARKS = { step: "step", fresh: "fresh", cite: "cite" };
const keyOf = (line) => `${line.closest("[data-deletions]") || line.dataset.lineType === "change-deletion" ? "old" : "new"}:${line.dataset.line}`;
function marked(root, marks) {
  for (const line of root.querySelectorAll("[data-code] [data-line]")) {
    const key = keyOf(line);
    for (const [name, attribute] of Object.entries(MARKS)) line.toggleAttribute(`data-${attribute}`, Boolean(marks?.[name]?.has(key)));
  }
}

function repaired(host, label, marks) {
  const root = host.shadowRoot;
  if (!root) return;
  marked(root, marks);
  if (!root.adoptedStyleSheets.includes(sheet)) root.adoptedStyleSheets = [...root.adoptedStyleSheets, sheet];
  for (const element of root.querySelectorAll("[style*='grid-row']")) if (!element.style.length) element.style.cssText = element.getAttribute("style");
  // The numbers are read with their line, so a screen reader hears each line once, whole.
  for (const gutter of root.querySelectorAll("[data-gutter]")) gutter.setAttribute("aria-hidden", "true");
  sides(root, label);
  for (const line of root.querySelectorAll("[data-code] [data-line]:not([data-said])")) {
    const kind = KIND[line.dataset.lineType] ?? "unchanged";
    const said = document.createElement("span");
    said.className = "said";
    said.textContent = `${kind} line ${line.dataset.line}: `;
    line.prepend(said);
    line.dataset.said = "";
  }
}

// One worker colours the files. A file it has not coloured after `DEADLINE` holds it, so the page ends
// that worker, starts another and draws the file as text. With no file left on the page, the worker ends.
const DEADLINE = 8000;
let pool;
const workers = () => (pool ??= new WorkerPoolManager(
  { workerFactory: () => new Worker(`${here}worker.js`), poolSize: 1 },
  { theme: "priory", langs: [], tokenizeMaxLineLength: 1000 },
));
const live = new Set();
const slow = new Set();
const started = new Map();
let watch = 0;

function check() {
  if (!live.size) {
    clearInterval(watch);
    watch = 0;
    started.clear();
    pool?.terminate();
    pool = undefined;
    return;
  }
  // The tasks a worker runs now: the pool's own map, which the library keeps by task id.
  const active = pool?.activeTaskById;
  if (!(active instanceof Map)) return;
  const now = performance.now();
  for (const id of started.keys()) if (!active.has(id)) started.delete(id);
  for (const [id, task] of active) {
    if (task.type !== "diff" && task.type !== "file") continue;
    if (!started.has(id)) started.set(id, now);
    else if (now - started.get(id) > DEADLINE) return restart(task.request?.diff?.cacheKey ?? task.request?.file?.cacheKey);
  }
  return undefined;
}

// Each view lets go of the old pool before it ends, so none colours on the page's own thread.
function restart(key) {
  if (key) slow.add(key);
  started.clear();
  const old = pool;
  pool = undefined;
  for (const one of live) one.drop();
  old?.terminate();
  for (const one of live) one.draw();
}

// One virtualizer per element that scrolls: a phone's guide and its diff each keep their own.
const virtualizers = new Map();
const virtualizerOf = (root) => {
  if (!virtualizers.has(root)) {
    const made = new Virtualizer();
    made.setup(root);
    virtualizers.set(root, { made, views: 0 });
  }
  const held = virtualizers.get(root);
  held.views += 1;
  return held.made;
};
const letGo = (root) => {
  const held = virtualizers.get(root);
  if (!held || --held.views > 0) return;
  held.made.cleanUp();
  virtualizers.delete(root);
};

/**
 * Draws `served`, one file of `GET /api/tasks/{id}/diff`, into `host`, inside the scrolling `root`.
 * `cacheKey` names this version of it, and `label` the file for a screen reader. It returns the view,
 * with `hidden` and `cut` counts, and calls `onPlain` once the file draws without colours.
 * `windowed` says the lines are a step's window of the file, so no bar between them counts
 * unchanged lines: the page's own bars say what the window leaves out. `marks` holds the lines a guide marks.
 */
export function drawFile(host, root, served, cacheKey, { style, wrap, label, onLine, onPlain, windowed = false, marks = null }) {
  const virtualizer = virtualizerOf(root);
  let kept = marks;
  const file = toFileDiff(served, cacheKey);
  let options = {
    theme: "priory",
    diffStyle: style,
    overflow: wrap ? "wrap" : "scroll",
    lineDiffType: "word",
    diffIndicators: "bars",
    hunkSeparators: windowed ? "simple" : "line-info",
    disableFileHeader: true,
    onLineClick: ({ lineNumber, annotationSide }) => onLine?.(lineNumber, annotationSide === "deletions" ? "old" : "new"),
    onLineNumberClick: ({ lineNumber, annotationSide }) => onLine?.(lineNumber, annotationSide === "deletions" ? "old" : "new"),
    onPostRender: (element, _instance, phase) => phase === "unmount" || repaired(element, label, kept),
  };
  let view = null;
  let container = null;
  // The view draws into a container already in the page: one measured while detached draws blank.
  const entry = {
    draw: () => {
      if (slow.has(cacheKey) && file.lang !== "text") {
        file.lang = "text";
        onPlain?.();
      }
      container = document.createElement("diffs-container");
      host.append(container);
      view = new VirtualizedFileDiff(options, virtualizer, undefined, workers());
      view.render({ fileDiff: file, fileContainer: container });
    },
    drop: () => {
      view?.cleanUp();
      container?.remove();
      view = null;
    },
  };
  live.add(entry);
  watch ||= setInterval(check, 1000);
  entry.draw();
  return {
    hidden: file.hidden,
    cut: file.cut,
    restyle: (next) => {
      options = { ...options, diffStyle: next.style, overflow: next.wrap ? "wrap" : "scroll" };
      view?.setOptions(options);
      view?.render({ fileDiff: file, fileContainer: container, forceRender: true });
    },
    decorate: (next) => {
      kept = next;
      const shadow = container?.shadowRoot;
      if (shadow) marked(shadow, kept);
    },
    mark: (line, side) => view?.setSelectedLines(line ? { start: line, end: line, side: side === "old" ? "deletions" : "additions" } : null),
    scrollTo: (line) => new Promise((done) => (view ? view.scrollToLine(line, "center", done) : done())),
    destroy: () => {
      entry.drop();
      live.delete(entry);
      letGo(root);
    },
  };
}
