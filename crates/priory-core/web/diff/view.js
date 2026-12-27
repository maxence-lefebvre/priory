// Draws a file's hunks with @pierre/diffs. The review page imports this module on demand, so no other
// page loads a byte of the library.
import { Virtualizer, VirtualizedFileDiff, registerCustomCSSVariableTheme, registerCustomLanguage } from "@pierre/diffs";
import { WorkerPoolManager } from "@pierre/diffs/worker";
import { LANGUAGES, toFileDiff } from "../diffs.js";
import { keepTop } from "./kept.js";

const here = new URL(".", import.meta.url).pathname;
for (const lang of LANGUAGES) registerCustomLanguage(lang, () => import(`${here}${lang}.js`));
registerCustomCSSVariableTheme("priory", {});

// The columns a line's leading spaces and tabs take, at the library's tab size of 2, up to `MOST_LEAD`.
const MOST_LEAD = 16;
const leadOf = (text) => {
  let columns = 0;
  for (const character of text) {
    if (character === " ") columns += 1;
    else if (character === "\t") columns += 2 - (columns % 2);
    else break;
  }
  return Math.min(columns, MOST_LEAD);
};

// The policy refuses each style attribute the library writes as HTML; the CSSOM may set them.
const sheet = new CSSStyleSheet();
// Each side of the lines is a tab stop, with the page's focus ring. A wrapped line's next rows sit
// 2 characters past its own indent, so they never read as a new line. Code shows each character as
// itself, with no ligature, which also keeps a long run of = or ~ quick to wrap.
// A guide's step marks its lines with an ink rail, a line new since the guide with a diamond, and the
// line a quiz cites with an outline.
sheet.replaceSync(`${TOKEN_CSS}\n:is([data-code], pre):focus-visible { outline: 2px solid var(--action); outline-offset: -2px; }
[data-line] { padding-inline-start: calc(3ch + var(--lead, 0ch)); text-indent: calc(-2ch - var(--lead, 0ch)); }
pre { font-variant-ligatures: none; }
${Array.from({ length: MOST_LEAD }, (_, at) => `[data-lead="${at + 1}"] { --lead: ${at + 1}ch; }`).join("\n")}
[data-line][data-step] { box-shadow: inset 3px 0 0 var(--text); }
[data-line][data-fresh]::after { content: "\\25C6"; position: absolute; left: 0; font-size: 9px; line-height: inherit; color: var(--text); }
[data-line][data-fresh] { position: relative; }
[data-line][data-cite] { outline: 2px solid var(--text); outline-offset: -2px; }`);
const KIND = { "change-addition": "added", "change-deletion": "removed", context: "unchanged" };
const SIDES = { additions: "the new side of ", deletions: "the old side of ", unified: "" };

const lines = (element, side, label) => {
  element.tabIndex = 0;
  element.setAttribute("role", "textbox");
  element.setAttribute("aria-readonly", "true");
  element.setAttribute("aria-multiline", "true");
  element.setAttribute("aria-label", `Lines of ${side}${label}. Up and Down move, one line at a time. Shift with them picks lines, and C comments on them.`);
};
const ROLE = ["tabindex", "role", "aria-readonly", "aria-multiline", "aria-label"];

// Each side of the lines takes the focus, so the keyboard moves through it, and is read as lines. A
// wrapped split lays both sides out as one grid, where a side takes no focus: the grid takes it.
function sides(root, label) {
  const pre = root.querySelector("pre");
  const grid = pre?.dataset.overflow === "wrap" && pre.dataset.diffType === "split";
  if (grid) lines(pre, "both sides of ", label);
  else for (const name of ROLE) pre?.removeAttribute(name);
  for (const code of root.querySelectorAll("code[data-code]")) {
    if (grid) for (const name of ROLE) code.removeAttribute(name);
    else lines(code, SIDES[Object.keys(SIDES).find((one) => one in code.dataset) ?? "unified"], label);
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
    // A data attribute, since the library writes each line's style attribute again.
    const lead = leadOf(line.textContent);
    if (lead) line.dataset.lead = lead;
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
    virtualizers.set(root, { made, views: 0, top: keepTop(root) });
  }
  const held = virtualizers.get(root);
  held.views += 1;
  return held;
};
const letGo = (root) => {
  const held = virtualizers.get(root);
  if (!held || --held.views > 0) return;
  held.made.cleanUp();
  held.top.stop();
  virtualizers.delete(root);
};

// The "+" that opens a comment: larger than the library's own and named, on the picked lines or the
// line under the pointer. Its press is its own, so it never starts a new pick of lines.
function plusButton(onPress) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "dfplus";
  button.setAttribute("aria-label", "Comment on these lines");
  button.title = "Comment on these lines (C)";
  button.textContent = "+";
  // It sits in the gutter, which a screen reader skips: the keyboard comments with C.
  button.tabIndex = -1;
  button.addEventListener("pointerdown", (event) => event.stopPropagation());
  button.addEventListener("click", (event) => {
    event.stopPropagation();
    onPress();
  });
  return button;
}

/**
 * Draws `served`, one file of `GET /api/tasks/{id}/diff`, into `host`, inside the scrolling `root`.
 * `cacheKey` names this version of it, and `label` the file for a screen reader. It returns the view,
 * with `hidden` and `cut` counts, and calls `onPlain` once the file draws without colours. A pick of
 * lines calls `onPick`, the "+", drawn only with an `onPlus`, calls it with the lines, and `hostOf(note)` gives the element a
 * note between the lines draws into. `windowed` says the lines are a step's window of the file, so no
 * bar between them counts unchanged lines: the page's own bars say what the window leaves out.
 * `marks` holds the lines a guide marks.
 */
export function drawFile(host, root, served, cacheKey, { style, label, onLine, onPlain, onPick, onPlus, hostOf, windowed = false, marks = null }) {
  const { made: virtualizer, top } = virtualizerOf(root);
  let kept = marks;
  const file = toFileDiff(served, cacheKey);
  let options = {
    theme: "priory",
    diffStyle: style,
    // Long lines wrap in both layouts, so no code hides past a side's edge.
    overflow: "wrap",
    lineDiffType: "word",
    diffIndicators: "bars",
    hunkSeparators: windowed ? "simple" : "line-info",
    disableFileHeader: true,
    onLineClick: ({ lineNumber, annotationSide }) => onLine?.(lineNumber, annotationSide === "deletions" ? "old" : "new"),
    onPostRender: (element, _instance, phase) => phase === "unmount" || repaired(element, label, kept),
    enableLineSelection: true,
    // No "+" where no comment can go, such as a task on another runner.
    enableGutterUtility: Boolean(onPlus),
    onLineSelected: (range) => (picked = range),
    onLineSelectionEnd: (range) => {
      picked = range;
      if (range) onPick?.(range);
    },
    renderGutterUtility: onPlus && ((hovered) => {
      lastHovered = hovered;
      return (plus ??= plusButton(() => {
        const line = lastHovered?.();
        const range = picked ?? (line ? { start: line.lineNumber, end: line.lineNumber, side: line.side ?? "additions" } : null);
        if (range) onPlus(range);
      }));
    }),
    renderAnnotation: (note) => hostOf?.(note.metadata.key),
  };
  let view = null;
  let container = null;
  let picked = null;
  let plus = null;
  let lastHovered = null;
  let notes = [];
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
      view.render({ fileDiff: file, fileContainer: container, lineAnnotations: notes });
      top.add(container, view);
    },
    drop: () => {
      top.remove(container);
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
    restyle: (style) => {
      options = { ...options, diffStyle: style };
      view?.setOptions(options);
      view?.render({ fileDiff: file, fileContainer: container, lineAnnotations: notes, forceRender: true });
      top.keep();
    },
    select: (range) => {
      picked = range;
      view?.setSelectedLines(range, { notify: false });
    },
    annotate: (next) => {
      notes = next;
      // Placing the note hosts again moves them, which blurs a field inside one: the person's next
      // letters would act as the page's keys. The focus and its selection come back once placed.
      let focused = document.activeElement;
      while (focused?.shadowRoot?.activeElement) focused = focused.shadowRoot.activeElement;
      const inNote = focused?.closest?.(".dfnotehost") ? focused : null;
      const range = inNote && "selectionStart" in inNote ? [inNote.selectionStart, inNote.selectionEnd, inNote.selectionDirection] : null;
      const restore = () => {
        // Only a blur comes back: a focus the person moved elsewhere stays there.
        const now = document.activeElement;
        if (!inNote?.isConnected || (now && now !== document.body)) return;
        inNote.focus({ preventScroll: true });
        if (range) inNote.setSelectionRange(...range);
      };
      view?.render({ fileDiff: file, fileContainer: container, lineAnnotations: notes });
      restore();
      // The library may place them a frame or two later.
      let frames = 0;
      const again = () => {
        restore();
        if (++frames < 4) requestAnimationFrame(again);
      };
      if (inNote) requestAnimationFrame(again);
    },
    decorate: (next) => {
      kept = next;
      const shadow = container?.shadowRoot;
      if (shadow) marked(shadow, kept);
    },
    scrollTo: (line) => new Promise((done) => (view ? view.scrollToLine(line, "center", done) : done())),
    destroy: () => {
      entry.drop();
      live.delete(entry);
      letGo(root);
    },
  };
}
