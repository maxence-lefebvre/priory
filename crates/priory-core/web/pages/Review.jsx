// The review page (DESIGN.md, Review): a task's pull request read inside Priory. A wide screen shows
// the task and its description, the files as a tree and the diff side by side; a smaller one shows
// one place at a time, each keeping its own scroll. Its address names the file and the line.
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Description } from "../components/Description.jsx";
import { DiffFile } from "../components/DiffFile.jsx";
import { FileTree } from "../components/FileTree.jsx";
import { Icon } from "../components/Icon.jsx";
import { PageState } from "../components/PageState.jsx";
import { Segmented } from "../components/Segmented.jsx";
import { Time } from "../components/Text.jsx";
import { marked } from "../diffs.js";
import { filesOf, keysOf, orderOf, treeOf } from "../filetree.js";
import { searchOf } from "../frame.js";
import { useTask } from "../hooks/useData.js";
import { useDescription, useReviewFiles } from "../hooks/useReview.js";
import { keepStyle, pushed, reviewOf, styleOf } from "../reading.js";
import { keysOn } from "../components/KeysSheet.jsx";
import { ownPull, reviewHeld, reviewHref, reviewKeys } from "../review.js";
import { EMPTY, folded, isViewed, load, save, viewed } from "../reviewed.js";
import { go, replace } from "../router.js";
import { checkSum } from "../stack.js";
import { taskLabel } from "../tasks.js";
import { ago } from "../times.js";
import { usePlace } from "./place.js";

const NO_FILES = [];
const PLACES = [["diff", "Diff"], ["files", "Files"], ["description", "Description"]];
const STYLES = [["split", "Split"], ["unified", "Unified"]];
const SCROLL_KEYS = new Set(["ArrowDown", "ArrowUp", "PageDown", "PageUp", "Home", "End", " ", "j", "k"]);


const openAsk = (task) => (task?.asks ?? []).find((ask) => ask.state === "open") ?? null;

/** The task, its pull request and the totals of the diff on screen, `shown`: its files and its head. */
const Head = memo(function Head({ task, shown, viewedCount, total, back }) {
  const pr = ownPull(task);
  const sum = checkSum(pr?.checks);
  const ask = openAsk(task);
  return (
    <div className="rvhead">
      <p className="ctx">{back ? <a className="back" href={`/tasks/${task.id}`}><Icon name="chevron-left" size="s15" />Task</a> : null}<span className="mono">{taskLabel(task.key)}</span><span>{task.step}</span></p>
      <h1 className="question">{ask?.question ?? ask?.title ?? pr?.title ?? taskLabel(task.key)}</h1>
      {pr ? <a className="prpin" href={pr.url} rel="noopener noreferrer" target="_blank"><Icon name="workflow" size="s15" /><span><span className="mono">{`${pr.repo}#${pr.number}`}</span>{` ${pr.title ?? ""}`}</span><Icon name="external-link" size="s15" /></a> : null}
      <p className="rvchips">
        {sum ? <span className={`tag ${sum.state === "failed" ? "t-danger" : sum.state === "passed" ? "t-ok" : ""}`}>{sum.head}</span> : null}
        <span className="tag num"><span className="add">{`+${shown.added}`}</span> <span className="del">{`-${shown.deleted}`}</span></span>
        {shown.head ? <span className="tag mono">{shown.head.slice(0, 7)}</span> : null}
      </p>
      <p className="rvcount"><b>{`${viewedCount} of ${total}`}</b>{` ${total === 1 ? "file" : "files"} viewed`}</p>
    </div>
  );
});

/**
 * Where the diff comes from: the commits GitHub names for the pull request, or for the branch when
 * there is none, as the daemon last fetched them, and what failed when GitHub could not be read.
 */
const Source = memo(function Source({ diff }) {
  const fetched = diff.fetched;
  if (!diff.source || !fetched?.at) return null;
  // The clone's head is not GitHub's: the sentence says which commit.
  const differs = diff.github?.compared ? (diff.github.differs ?? []) : [];
  if (differs.length) {
    return <p className="rvsource warn" role="status"><Icon name="triangle-alert" size="s13" /><span>{`${differs.map((one) => `${one[0].toUpperCase()}${one.slice(1)}.`).join(" ")} Fetched `}<Time iso={fetched.at} text={ago(fetched.at)} />.</span></p>;
  }
  const from = diff.source === "branch" ? "the branch on GitHub" : "the pull request on GitHub";
  if (fetched.error) {
    return <p className="rvsource warn" role="status"><Icon name="triangle-alert" size="s13" /><span>{`GitHub could not be read: ${fetched.error}. This is ${from} as fetched `}<Time iso={fetched.at} text={ago(fetched.at)} />.</span></p>;
  }
  return <p className="rvsource"><span>{`From ${from}, fetched `}<Time iso={fetched.at} text={ago(fetched.at)} />.</span></p>;
});

/** What came while the person reads: a push, shown only when they ask, and where the diff comes from. */
const Bars = memo(function Bars({ push, onShow, diff }) {
  return (
    <>
      {push ? <div className="rvpush" role="status"><Icon name="arrow-up" size="s15" /><span>{"A new push came: head "}<span className="mono">{push.head.slice(0, 7)}</span>{". The diff on screen stays until you show it."}</span><button type="button" className="ghost" onClick={onShow}>Show the new push</button></div> : null}
      <Source diff={diff} />
    </>
  );
});

const Hints = memo(function Hints({ tree }) {
  const keys = tree
    ? [["↓ ↑", "move"], ["→ ←", "unfold, fold"], ["Shift ←", "fold all"], ["Enter", "open in the diff"], ["V", "mark viewed"], ["/", "filter"]]
    : [["] [", "next, previous file"], ["↓ ↑", "lines"], ["V", "mark viewed"], ["D", "description"], ["T", "files"], ["A", "answer"], ["Esc", "your turns"]];
  return <p className="rvhints" aria-hidden="true">{keys.map(([key, words]) => <span key={key}><kbd>{key}</kbd>{words}</span>)}</p>;
});

export const ReviewPage = memo(function ReviewPage({ id }) {
  const { size, href } = usePlace();
  const wide = size === "wide";
  // While the first fetch from GitHub runs, the task is read again until its diff is ready.
  const taskRead = useTask(id, { refetchInterval: (query) => (query.state.data?.diff?.state === "busy" ? 2000 : false) });
  const task = taskRead.data;
  const address = useMemo(() => reviewOf(searchOf(href)), [href]);
  const [at, setAt] = useState(null);
  useEffect(() => {
    if (!at && task?.diff?.state === "ready") setAt({ base: task.diff.base, head: task.diff.head });
  }, [at, task]);
  const push = pushed(task, at);
  const filesRead = useReviewFiles(id, at);
  const listed = filesRead.data?.state === "ready" ? filesRead.data : null;
  const files = listed?.files ?? NO_FILES;
  const tree = useMemo(() => treeOf(files), [files]);
  // The files in the tree's order, each by itself: two names that are not UTF-8 can read as one path.
  const entries = useMemo(() => filesOf(tree), [tree]);
  const keyOf = useMemo(() => keysOf(tree), [tree]);
  const order = useMemo(() => orderOf(tree), [tree]);
  const own = ownPull(task);
  const pull = own ? `${own.repo}#${own.number}` : null;
  // The totals of the diff on screen, which stay while a push waits to be shown.
  const shown = useMemo(() => ({
    head: at?.head ?? null,
    added: files.reduce((sum, one) => sum + (one.added ?? 0), 0),
    deleted: files.reduce((sum, one) => sum + (one.deleted ?? 0), 0),
  }), [at, files]);
  const [marks, setMarks] = useState(EMPTY);
  useEffect(() => {
    setMarks(pull ? load(localStorage, pull) : EMPTY);
  }, [pull]);
  const change = useCallback((next) => {
    setMarks(next);
    if (pull) save(localStorage, pull, next);
  }, [pull]);
  const viewedOf = useCallback((file) => isViewed(marks, file), [marks]);
  const onViewed = useCallback((file, on) => change(viewed(marks, file, on)), [change, marks]);
  const onFold = useCallback((paths, on) => change(folded(marks, paths, on)), [change, marks]);
  const [style, setStyle] = useState(() => styleOf(localStorage));
  const pickStyle = (next) => (setStyle(next), keepStyle(localStorage, next));
  const [full, setFull] = useState(false);
  const description = useDescription(id, Boolean(task));
  const scroller = useRef(null);
  const [root, setRoot] = useState(null);
  const filter = useRef(null);
  const tree0 = useRef(null);
  const place = address.place ?? (address.file || wide ? "diff" : "description");
  // The file the address names: the one last opened when two read as its path, else the first.
  const [opened, setOpened] = useState(null);
  const named = address.file ? (opened?.path === address.file && entries.includes(opened) ? opened : entries.find((one) => one.path === address.file) ?? null) : null;
  // The file at the top of the diff, which V, ] and "file N of M" act on once the person scrolls.
  const [onScreen, setOnScreen] = useState(null);
  const current = (onScreen && entries.includes(onScreen) ? onScreen : null) ?? named ?? entries[0] ?? null;
  const currentAt = entries.indexOf(current);
  const viewedCount = files.filter(viewedOf).length;

  // A line the person clicked or moved to: its file stays where it is, and the page seeks no line.
  const clicked = useRef(null);
  const open = useCallback((file) => {
    if (!file) return;
    clicked.current = null;
    setOpened(file);
    setOnScreen(null);
    go(reviewHref(id, { file: file.path }));
  }, [id]);
  const openPath = useCallback((path) => open(entries.find((one) => one.path === path)), [open, entries]);
  const onLine = useCallback((file, line, side) => {
    clicked.current = `${keyOf.get(file)}:${line}:${side}`;
    setOpened(file);
    replace(reviewHref(id, { file: file.path, line, side, place: address.place }));
  }, [id, address.place, keyOf]);
  const toPlace = (next) => replace(reviewHref(id, { file: address.file, line: address.line, side: address.side, place: next }));
  const step = (by) => open(entries[currentAt < 0 ? 0 : currentAt + by]);

  // The file on screen follows a scroll the person makes, with the wheel, a finger, a key or the
  // scrollbar: the first whose bottom is below the top of the diff. The page's own scroll to a file
  // never moves it, since the last files cannot reach the top and an earlier one would win.
  useEffect(() => {
    if (!root) return undefined;
    const byKey = new Map([...keyOf].map(([file, key]) => [key, file]));
    let frame = 0;
    let until = 0;
    let dragging = false;
    const seen = () => {
      frame = 0;
      const top = root.getBoundingClientRect().top + 1;
      const first = [...root.querySelectorAll("[data-file]")].find((one) => one.getBoundingClientRect().bottom > top);
      const file = first ? byKey.get(first.dataset.file) : null;
      if (file) setOnScreen(file);
    };
    const onScroll = () => {
      if (dragging || performance.now() < until) frame ||= requestAnimationFrame(seen);
    };
    const moved = () => (until = performance.now() + 800);
    const onKey = (event) => SCROLL_KEYS.has(event.key) && moved();
    // A press on the scrollbar, beside the content, drags until the button comes up.
    const onPress = (event) => {
      if (event.target === root && event.offsetX >= root.clientWidth) dragging = true;
    };
    const onRelease = () => {
      if (dragging) moved();
      dragging = false;
    };
    const kinds = [["wheel", moved], ["touchmove", moved], ["keydown", onKey], ["pointerdown", onPress], ["scroll", onScroll]];
    for (const [kind, listener] of kinds) root.addEventListener(kind, listener, { passive: true });
    addEventListener("pointerup", onRelease);
    return () => {
      cancelAnimationFrame(frame);
      for (const [kind, listener] of kinds) root.removeEventListener(kind, listener);
      removeEventListener("pointerup", onRelease);
    };
  }, [root, keyOf]);

  // A file the address names comes into view, and stays there while the files above it draw and
  // change height, until the person scrolls. A line in it, once it draws, comes in DiffFile.
  const namedKey = named ? keyOf.get(named) : null;
  const alignStop = useRef(null);
  const stopAlign = useCallback(() => alignStop.current?.(), []);
  useEffect(() => {
    if (!namedKey || !root || clicked.current?.startsWith(`${namedKey}:`)) return undefined;
    let frame = 0;
    const until = performance.now() + 3000;
    const align = () => {
      const file = root.querySelector(`[data-file="${CSS.escape(namedKey)}"]`);
      const off = file ? file.getBoundingClientRect().top - root.getBoundingClientRect().top : 0;
      if (Math.abs(off) > 1) root.scrollTop += off;
      if (performance.now() < until) frame = requestAnimationFrame(align);
    };
    const stop = () => cancelAnimationFrame(frame);
    alignStop.current = stop;
    align();
    for (const kind of ["wheel", "touchstart", "keydown", "pointerdown"]) root.addEventListener(kind, stop, { passive: true });
    return () => {
      stop();
      for (const kind of ["wheel", "touchstart", "keydown", "pointerdown"]) root.removeEventListener(kind, stop);
    };
  }, [namedKey, root]);

  const keys = (event) => {
    const ask = openAsk(task);
    const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
    if (key === "]") step(1);
    else if (key === "[") step(-1);
    else if (key === "v") {
      // A held V marks once.
      if (current && !event.repeat) onViewed(current, !viewedOf(current));
    } else if (key === "d") {
      if (wide) setFull(!full);
      else toPlace(place === "description" ? "diff" : "description");
    } else if (key === "t") {
      if (wide) tree0.current?.querySelector('[role="treeitem"][tabindex="0"]')?.focus();
      else toPlace("files");
    } else if (key === "/") {
      if (!wide) toPlace("files");
      setTimeout(() => filter.current?.focus());
    } else if (key === "a" && ask) go(`/asks/${encodeURIComponent(ask.id)}`);
    else if (key === "Escape") go("/");
    else return false;
    event.preventDefault();
    return true;
  };
  const keysRef = useRef(keys);
  keysRef.current = keys;
  useEffect(() => {
    const press = (event) => {
      if (document.querySelector("dialog[open]") || !reviewHeld(event, keysOn())) return;
      if (event.target.closest?.(".ftlist") && event.key !== "/" && event.key !== "Escape") return;
      keysRef.current(event);
    };
    reviewKeys.press = press;
    document.addEventListener("keydown", press);
    return () => {
      document.removeEventListener("keydown", press);
      reviewKeys.press = null;
    };
  }, []);
  const setScroller = useCallback((element) => {
    scroller.current = element;
    setRoot(element);
  }, []);

  if (!task) return <div className="review"><PageState what={`the review of task ${id}`} error={taskRead.error} shape="detail" onRetry={() => taskRead.refetch()} /></div>;
  if (!at && task.diff?.state === "busy") {
    return <div className="review"><p className="note pad" role="status">{`The diff is being fetched from GitHub: ${task.diff.reason ?? "read it again in a moment"}. This page reads it again until it ends. `}<a href={`/tasks/${task.id}`}>Back to the task</a></p></div>;
  }
  // Once a diff is on screen it stays: a busy or failed read of the task's detail does not take it away.
  if (!at && task.diff?.state !== "ready") {
    return <div className="review"><p className="note pad">{`There is no diff to review: ${task.diff?.reason ?? "the task has no branch yet"}. `}<a href={`/tasks/${task.id}`}>Back to the task</a></p></div>;
  }
  const ask = openAsk(task);
  const filesState = listed ? null : filesRead.isError || filesRead.data ? (
    <p className="note pad fail" role="status">{`Could not read the files: ${filesRead.data?.reason ?? filesRead.error?.message ?? "no answer"}. `}<button type="button" className="ghost" onClick={() => filesRead.refetch()}>Retry</button></p>
  ) : <div className="dfwait pad" aria-busy="true"><i /><i /><i /></div>;
  // A phone goes back with its header's arrow alone.
  const head = <Head task={task} shown={shown} viewedCount={viewedCount} total={files.length} back={wide} />;
  const bars = <Bars push={push} onShow={() => setAt(push)} diff={task.diff} />;
  const list = filesState ?? (
    <>
      {listed.cut ? <p className="note pad">{`The diff has ${listed.total} files: these are its first ${files.length}.`}</p> : null}
      {entries.map((file) => {
        const key = keyOf.get(file);
        return <DiffFile key={`${at.head}:${key}`} task={id} file={file} fileKey={key} at={at} root={root} style={wide ? style : "unified"} wrap={!wide}
          viewed={viewedOf(file)} onViewed={onViewed} mark={file === named && address.line ? { line: address.line, side: address.side } : null} onLine={onLine}
          seek={file === named && clicked.current !== `${key}:${address.line}:${address.side}`} onSeek={stopAlign} />;
      })}
    </>
  );
  const treeBox = listed ? <FileTree tree={tree} current={current} folded={marks.folded} isViewed={viewedOf} onOpen={open} onFold={onFold} onViewed={onViewed} filterRef={filter} /> : filesState;
  const nextFile = entries[currentAt + 1] ?? null;
  const nextButton = nextFile ? <button type="button" className="btn primary" aria-keyshortcuts="]" onClick={() => open(nextFile)}><span>{`Next file: ${marked(nextFile.path.split("/").pop()).text}`}</span><kbd>]</kbd></button> : null;
  const answer = ask ? <a className="btn" href={`/asks/${encodeURIComponent(ask.id)}`} aria-keyshortcuts="A">Answer <kbd>A</kbd></a> : null;

  if (wide) {
    return (
      <div className="review wide3">
        <aside className="rvside" aria-label="The task and its description">
          <div className="rvsidescroll">{head}<Description read={description} order={order} onOpen={openPath} summary={!full} onAll={() => setFull(true)} onBack={() => setFull(false)} repo={task.repo} /></div>
          <div className="rvacts">{nextButton}{answer}</div>
        </aside>
        <nav className="rvtree" aria-label="Files" ref={tree0}>
          <p className="rvtreehead"><b>Files</b><span>{`${viewedCount} of ${files.length} viewed`}</span></p>
          {treeBox}
        </nav>
        <section className="rvdiff" aria-label="The diff">
          <div className="rvbar">
            <Segmented options={STYLES} value={style} onPick={pickStyle} label="Layout of the diff" />
            {current ? <span className="rvwhere mono">{`${marked(current.path).text}, file ${currentAt + 1} of ${entries.length}`}</span> : null}
          </div>
          {bars}
          <div className="rvfiles" ref={setScroller}>{list}</div>
        </section>
        <Hints tree={false} />
      </div>
    );
  }
  return (
    <div className="review places">
      <header className="rvtop">
        <a className="back" href={`/tasks/${task.id}`} aria-label="Back to the task"><Icon name="chevron-left" size="s22" /></a>
        <Segmented options={PLACES} value={place} onPick={toPlace} label="Places of the review" />
      </header>
      <div className="rvplace" hidden={place !== "diff"} ref={setScroller}>{bars}{list}</div>
      <div className="rvplace" hidden={place !== "files"}>
        <p className="rvcount pad"><b>Files</b>{`, ${viewedCount} of ${files.length} viewed`}</p>
        {treeBox}
      </div>
      <div className="rvplace" hidden={place !== "description"}>{head}<Description read={description} order={order} onOpen={openPath} repo={task.repo} /></div>
      <div className="rvacts">
        {place === "diff" ? nextButton : <button type="button" className="btn primary" onClick={() => toPlace("diff")}>{`Read the diff, ${files.length} ${files.length === 1 ? "file" : "files"}`}<Icon name="chevron-right" size="s15" /></button>}
        {answer}
      </div>
    </div>
  );
});
