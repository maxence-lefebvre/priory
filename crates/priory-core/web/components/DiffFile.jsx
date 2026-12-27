// One file of the review's diff (DESIGN.md, Review): our header, then its lines as @pierre/diffs draws
// them, read once the file nears the screen. A file with no lines to draw says what it is instead.
import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { endingsOnly, joined, marked } from "../diffs.js";
import { useHunks } from "../hooks/useReview.js";
import { failureWords } from "../session.js";
import { kindOf, linesOf } from "../reading.js";
import { loadDiffs } from "../review.js";
import { windowOf } from "../steps.js";
import { Icon } from "./Icon.jsx";

// About a line's height, for the room a file keeps before its lines arrive: little moves as they do.
const LINE = 20;
const MOST_ROOM = 2400;

/**
 * A file's head: its path, what it is, its lines, the viewed box and its notes: a change of mode, a
 * change of line endings alone, hidden characters, cut lines and colours it went without.
 */
export const DiffHead = memo(function DiffHead({ file, kind, viewed, onViewed, hidden = 0, cut = 0, endings = false, plain = false, guided = null }) {
  const slash = file.path.lastIndexOf("/");
  const shown = marked(file.path);
  return (
    <header className="dfhead">
      <h3 className="dfpath mono" title={shown.text}>{slash >= 0 ? <span className="dir">{marked(file.path.slice(0, slash + 1)).text}</span> : null}<span>{marked(file.path.slice(slash + 1)).text}</span></h3>
      {kind.tag ? <span className="tag">{kind.tag}</span> : null}
      {guided ? <span className={`tag dfguide${guided.outside ? " out" : ""}`}>{guided.text}</span> : null}
      <span className="rvlines num">{file.added ? <span className="add">{`+${file.added}`}</span> : null}{file.deleted ? <span className="del">{`-${file.deleted}`}</span> : null}</span>
      <label className="dfviewed"><input type="checkbox" checked={viewed} onChange={(event) => onViewed(file, event.target.checked)} /><span>Viewed</span><kbd aria-hidden="true">V</kbd></label>
      {file.old_path && file.old_path !== file.path ? <p className="dfnote">{`Renamed from ${marked(file.old_path).text}.`}</p> : null}
      {kind.mode ? <p className="dfnote">{kind.mode}</p> : null}
      {endings ? <p className="dfnote">Only its line endings changed, between CRLF and LF: the lines read the same.</p> : null}
      {shown.hidden || hidden ? <p className="dfnote warn"><Icon name="triangle-alert" size="s13" />{shown.hidden + hidden === 1 ? "A hidden character shows as its code in «»: it can make text read as other text." : `${shown.hidden + hidden} hidden characters show as their codes in «»: each can make text read as other text.`}</p> : null}
      {cut ? <p className="dfnote">{`${cut} ${cut === 1 ? "line is" : "lines are"} longer than 4 KB and cut there.`}</p> : null}
      {plain ? <p className="dfnote">Colouring this file took too long, so it shows without colours.</p> : null}
    </header>
  );
});

/** Why a read of the file did not land, in a person's words. */
const unread = (error) => (error ? failureWords(error) : "the server did not answer");

/**
 * `file` from the files read, `fileKey` its key in the tree, `label` its name for a screen reader, `at` the commits on screen, `root` the
 * element that scrolls, `style` split or unified, `wrap` whether long lines wrap, `mark` the line the
 * address names in this file, and `seek` whether the page scrolls to it once it draws, after `onSeek`.
 * `step` is a guide's step on this file: `range` and `side`, the lines it shows, which draw as a window
 * of the file with bars that say what it leaves out, and `marks`, the lines it marks. `guided` is the
 * tag the head shows: its step, or that no step shows it.
 */
export const DiffFile = memo(function DiffFile({ task, file, fileKey, label, at, root, style, wrap, viewed, onViewed, mark, onLine, onKeys, seek = false, onSeek, step = null, guided = null }) {
  const box = useRef(null);
  const body = useRef(null);
  const host = useRef(null);
  const view = useRef(null);
  const [near, setNear] = useState(false);
  const [asked, setAsked] = useState(false);
  const [module, setModule] = useState({ state: "idle" });
  const first = kindOf(file);
  const wanted = near && !first.says && (!first.hold || asked);
  const read = useHunks(task, file.path, at, wanted);
  const pages = read.data?.pages;
  const whole = useMemo(() => pages?.reduce((all, page) => joined(all, page), null) ?? null, [pages]);
  const range = step?.range ?? null;
  const windowKey = range ? `${step.side ?? "new"}:${range.start}-${range.end}` : "";
  const [all, setAll] = useState("");
  const cutOut = useMemo(() => (whole?.hunks && range && all !== windowKey ? windowOf(whole.hunks, range, { side: step.side ?? "new" }) : null), [whole, range, step?.side, all, windowKey]);
  const served = useMemo(() => (whole && cutOut ? { ...whole, hunks: cutOut.hunks } : whole), [whole, cutOut]);
  const kind = served ? kindOf(file, served) : first;
  const failed = served && served.state && served.state !== "ready" ? served.reason ?? served.state : null;
  const lines = useMemo(() => (served?.hunks ? linesOf(served.hunks) : []), [served]);
  const endings = useMemo(() => Boolean(served?.hunks && endingsOnly(served.hunks)), [served]);
  const [drawn, setDrawn] = useState({ hidden: 0, cut: 0, plain: false });

  useEffect(() => {
    const element = box.current;
    if (!element || near) return undefined;
    const seen = new IntersectionObserver((entries) => entries.some((entry) => entry.isIntersecting) && setNear(true), { root, rootMargin: "1200px 0px" });
    seen.observe(element);
    return () => seen.disconnect();
  }, [root, near]);

  useLayoutEffect(() => {
    // The room the file keeps until its lines draw, set through the CSSOM, which the page's policy allows.
    const element = box.current;
    if (!element) return;
    const guess = Math.min(((file.added ?? 0) + (file.deleted ?? 0)) * 1.3 + 6, MOST_ROOM / LINE) * LINE;
    element.style.minHeight = view.current || kind.says || kind.hold ? "" : `${guess}px`;
  });

  useEffect(() => {
    if (!wanted || module.state !== "idle") return;
    setModule({ state: "loading" });
    loadDiffs().then((loaded) => setModule({ state: "ready", loaded }), (error) => setModule({ state: "failed", error }));
  }, [wanted, module.state]);

  const ready = module.state === "ready" && served?.hunks && !failed && !kind.says;
  const cacheKey = `${at?.base}:${at?.head}:${file.path}:${pages?.length ?? 0}:${cutOut ? windowKey : "all"}`;
  // What a draw takes besides its lines: a new layout restyles the drawn view, and the rest never changes for a file.
  const given = useRef(null);
  given.current = { drawFile: module.loaded?.drawFile, root, served, style, wrap, windowed: Boolean(cutOut), marks: step?.marks ?? null, label: label ?? marked(file.path).text, onLine: (line, side) => onLine(file, line, side), onPlain: () => setDrawn((now) => ({ ...now, plain: true })) };
  useEffect(() => {
    if (!ready || !host.current) return undefined;
    const { drawFile, root: scrolls, served: lines, ...options } = given.current;
    const drawnView = drawFile(host.current, scrolls, lines, cacheKey, options);
    view.current = drawnView;
    setDrawn((now) => ({ ...now, hidden: drawnView.hidden, cut: drawnView.cut }));
    return () => {
      drawnView.destroy();
      view.current = null;
    };
    // A new layout redraws through `restyle`, so only new lines draw the file again.
  }, [ready, cacheKey]);

  useEffect(() => {
    view.current?.restyle({ style, wrap });
  }, [style, wrap]);
  useEffect(() => {
    view.current?.decorate(step?.marks ?? null);
  }, [step?.marks, ready]);
  useEffect(() => {
    view.current?.mark(mark?.line, mark?.side);
  }, [mark?.line, mark?.side, ready]);
  // The line an address names comes into view once, when its file has drawn.
  const sought = useRef(null);
  useEffect(() => {
    const wantedLine = seek && ready && mark?.line ? `${cacheKey}:${mark.line}:${mark.side}` : null;
    if (!wantedLine || sought.current === wantedLine || !view.current) return;
    sought.current = wantedLine;
    onSeek?.();
    view.current.scrollTo(mark.line);
  }, [seek, ready, mark?.line, mark?.side, cacheKey, onSeek]);

  const at0 = mark ? lines.findIndex((one) => one.line === mark.line && one.side === mark.side) : -1;
  const said = at0 >= 0 ? lines[at0] : null;
  const onKeyDown = (event) => {
    if (!lines.length || !["ArrowDown", "ArrowUp", "j", "k", "Home", "End"].includes(event.key)) return onKeys?.(event);
    event.preventDefault();
    event.stopPropagation();
    const step = event.key === "ArrowDown" || event.key === "j" ? 1 : event.key === "ArrowUp" || event.key === "k" ? -1 : 0;
    const next = event.key === "Home" ? 0 : event.key === "End" ? lines.length - 1 : Math.min(Math.max(at0 + step, 0), lines.length - 1);
    const to = lines[at0 < 0 && step ? 0 : next];
    onLine(file, to.line, to.side);
    view.current?.scrollTo(to.line);
  };

  const keyed = useRef(onKeyDown);
  keyed.current = onKeyDown;
  useEffect(() => {
    const element = body.current;
    if (!element) return undefined;
    const press = (event) => keyed.current(event);
    element.addEventListener("keydown", press);
    return () => element.removeEventListener("keydown", press);
  });

  let says;
  if (kind.says) says = <p className="dfsays">{kind.says}</p>;
  else if (kind.hold && !asked) says = <p className="dfsays">{"A generated file, which a tool writes. "}<button type="button" className="ghost" onClick={() => setAsked(true)}>{(file.added ?? 0) + (file.deleted ?? 0) === 1 ? "Show its changed line" : `Show its ${(file.added ?? 0) + (file.deleted ?? 0)} changed lines`}</button></p>;
  else if (read.isError || failed) says = <p className="dfsays fail" role="status">{`Could not read this file: ${failed ?? unread(read.error)}. `}<button type="button" className="ghost" onClick={() => read.refetch()}>Retry</button></p>;
  else if (module.state === "failed") says = <p className="dfsays fail" role="status">{navigator.onLine ? "The code that draws diffs did not load. " : "You are offline, and this device has not saved the code that draws diffs yet. "}<button type="button" className="ghost" onClick={() => setModule({ state: "idle" })}>Retry</button></p>;
  else says = null;

  return (
    <section ref={box} className="dfile" data-file={fileKey} aria-label={label ?? marked(file.path).text}>
      <DiffHead file={file} kind={kind} viewed={viewed} onViewed={onViewed} hidden={drawn.hidden} cut={drawn.cut} endings={endings} plain={drawn.plain} guided={guided} />
      {says ?? (
        // The library's sides of the lines take the focus and the textbox role (diff/view.js), and
        // their keys come up to this group's listener.
        <div ref={body} className="dfbody" role="group" aria-label={`The lines of ${label ?? marked(file.path).text}`} aria-busy={!view.current}>
          {cutOut?.above ? <p className="dfout"><span>{`${cutOut.above} ${cutOut.above === 1 ? "line" : "lines"} of the diff above, outside this step.`}</span><button type="button" className="ghost" onClick={() => setAll(windowKey)}>Show</button></p> : null}
          <div ref={host} className="dfhost" />
          {cutOut?.below ? <p className="dfout"><span>{`${cutOut.below} ${cutOut.below === 1 ? "line" : "lines"} of the diff below, outside this step.`}</span><button type="button" className="ghost" onClick={() => setAll(windowKey)}>Show</button></p> : null}
          {!ready ? <div className="dfwait" aria-hidden="true"><i /><i /><i /></div> : null}
        </div>
      )}
      {ready && read.hasNextPage ? (
        <p className="dfmore"><button type="button" className="ghost" disabled={read.isFetchingNextPage} onClick={() => read.fetchNextPage()}>{read.isFetchingNextPage ? "Reading on" : "Read on: the next 2,000 lines"}</button>
          {mark?.line && at0 < 0 ? <span role="status">{` Line ${mark.line} is past the lines drawn: read on to reach it.`}</span> : null}
          {read.isFetchNextPageError ? <span className="fail">{` Could not read on: ${unread(read.error)}.`}</span> : null}</p>
      ) : null}
      <p className="visually-hidden" aria-live="polite">{said ? `${said.kind === "add" ? "Added" : said.kind === "delete" ? "Removed" : "Unchanged"}, ${said.side} line ${said.line}: ${marked(said.text).text}` : ""}</p>
    </section>
  );
});
