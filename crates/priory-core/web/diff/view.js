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

let pool;
const workers = () => (pool ??= new WorkerPoolManager(
  { workerFactory: () => new Worker(`${here}worker.js`), poolSize: 1 },
  { theme: "priory", langs: [], tokenizeMaxLineLength: 1000 },
));

let virtualizer;
let scroller;

/**
 * Draws `served`, one file of `GET /api/tasks/{id}/diff`, into `host`, inside the scrolling `root`.
 * `cacheKey` names this version of it. It returns the view, with `hidden` and `cut` counts.
 */
export function drawFile(host, root, served, cacheKey, { style, wrap, onLine }) {
  if (scroller !== root) {
    virtualizer?.cleanUp();
    (virtualizer = new Virtualizer()).setup(root);
    scroller = root;
  }
  const file = toFileDiff(served, cacheKey);
  const options = {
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
  const view = new VirtualizedFileDiff(options, virtualizer, undefined, workers());
  view.render({ fileDiff: file, containerWrapper: host });
  return {
    hidden: file.hidden,
    cut: file.cut,
    restyle: (next) => (view.setOptions({ ...options, diffStyle: next.style, overflow: next.wrap ? "wrap" : "scroll" }), view.render({ fileDiff: file, containerWrapper: host, forceRender: true })),
    mark: (line, side) => view.setSelectedLines(line ? { start: line, end: line, side: side === "old" ? "deletions" : "additions" } : null),
    scrollTo: (line) => new Promise((done) => view.scrollToLine(line, "center", done)),
    destroy: () => view.cleanUp(),
  };
}

/** The scroll position the virtualizer keeps, for a draw that must not move the page. */
export const releaseAll = () => {
  virtualizer?.cleanUp();
  virtualizer = undefined;
  scroller = undefined;
};
