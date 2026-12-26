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
sheet.replaceSync(TOKEN_CSS);
const KIND = { "change-addition": "added", "change-deletion": "removed", context: "unchanged" };

function repaired(host) {
  const root = host.shadowRoot;
  if (!root) return;
  if (!root.adoptedStyleSheets.includes(sheet)) root.adoptedStyleSheets = [...root.adoptedStyleSheets, sheet];
  for (const element of root.querySelectorAll("[style*='grid-row']")) if (!element.style.length) element.style.cssText = element.getAttribute("style");
  // The numbers are read with their line, so a screen reader hears each line once, whole.
  for (const gutter of root.querySelectorAll("[data-gutter]")) gutter.setAttribute("aria-hidden", "true");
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

let virtualizer;
let scroller;

/**
 * Draws `served`, one file of `GET /api/tasks/{id}/diff`, into `host`, inside the scrolling `root`.
 * `cacheKey` names this version of it. It returns the view, with `hidden` and `cut` counts, and calls
 * `onPlain` once the file draws without colours.
 */
export function drawFile(host, root, served, cacheKey, { style, wrap, onLine, onPlain }) {
  if (scroller !== root) {
    virtualizer?.cleanUp();
    (virtualizer = new Virtualizer()).setup(root);
    scroller = root;
  }
  const file = toFileDiff(served, cacheKey);
  let options = {
    theme: "priory",
    diffStyle: style,
    overflow: wrap ? "wrap" : "scroll",
    lineDiffType: "word",
    diffIndicators: "bars",
    hunkSeparators: "line-info",
    disableFileHeader: true,
    onLineClick: ({ lineNumber, annotationSide }) => onLine?.(lineNumber, annotationSide === "deletions" ? "old" : "new"),
    onLineNumberClick: ({ lineNumber, annotationSide }) => onLine?.(lineNumber, annotationSide === "deletions" ? "old" : "new"),
    onPostRender: (element, _instance, phase) => phase === "unmount" || repaired(element),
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
    mark: (line, side) => view?.setSelectedLines(line ? { start: line, end: line, side: side === "old" ? "deletions" : "additions" } : null),
    scrollTo: (line) => new Promise((done) => (view ? view.scrollToLine(line, "center", done) : done())),
    destroy: () => {
      entry.drop();
      live.delete(entry);
    },
  };
}
