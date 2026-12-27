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
// How far, in pixels, the scroll may move and still keep the chosen file.
const KEPT = 4;
// The keys the page takes from the tree, which handles the others.
const FROM_TREE = new Set(["/", "Escape", "]", "[", "v", "V"]);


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
  // The clone's head is not GitHub's, or GitHub could not be read: each sentence shows.
  const differs = diff.github?.compared ? (diff.github.differs ?? []) : [];
  const from = diff.source === "branch" ? "the branch on GitHub" : "the pull request on GitHub";
  if (differs.length || fetched.error) {
    const said = [
      ...(fetched.error ? [`GitHub could not be read: ${fetched.error}.`] : []),
      ...differs.map((one) => `${one[0].toUpperCase()}${one.slice(1)}.`),
    ].join(" ");
    const tail = differs.length ? " Fetched " : ` This is ${from} as fetched `;
    return <p className="rvsource warn" role="status"><Icon name="triangle-alert" size="s13" /><span>{`${said}${tail}`}<Time iso={fetched.at} text={ago(fetched.at)} />.</span></p>;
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
    ? [["↓ ↑", "move"], ["→ ←", "unfold, fold"], ["Shift ←", "fold all"], ["Enter", "open in the diff"], ["V", "mark the bar's file viewed"], ["/", "filter"]]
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
  // The file V, ], the bar, the tree and "Next file" act on (DESIGN.md, Review). A file is chosen by
  // a click, ], [, the tree or the address. The page aligns to it and keeps the scroll position where
  // the align ended, also when the end of the diff stops it short. The choice holds while the file
  // stays within a few pixels of where the align left it on screen. A layout change, such as a file
  // above that draws, moves the file's place in the content too: the page realigns and keeps the
  // choice. When only the scroll moved the file, the current file is the one at the top of the diff.
  const chosen = useRef(null);
  const [shownKey, setShownKey] = useState(null);
  const byKey = useMemo(() => new Map([...keyOf].map(([file, key]) => [key, file])), [keyOf]);
  const live = useRef({});
  live.current = { root, byKey, shown: shownKey };
  const sectionAt = (key) => live.current.root?.querySelector(`[data-file="${CSS.escape(key)}"]`);
  const offsetOf = (element) => element.getBoundingClientRect().top - live.current.root.getBoundingClientRect().top;
  // Whether the choice holds, realigning it when the content moved under a kept scroll position.
  const holds = useCallback(() => {
    const choice = chosen.current;
    const scroller = live.current.root;
    // A hidden diff, behind another place on a phone, measures nothing: the choice stays as it was.
    if (!choice || !scroller || !scroller.getClientRects().length) return Boolean(choice);
    const element = sectionAt(choice.key);
    if (!element) return true;
    const top = scroller.scrollTop;
    const off = offsetOf(element);
    const most = scroller.scrollHeight - scroller.clientHeight;
    const here = { top, off, at: top + off, most };
    if (performance.now() < choice.seeking) {
      // A line the address names is being scrolled to: the choice keeps wherever that ends.
      choice.target = off;
      choice.kept = here;
      return true;
    }
    const kept = choice.kept;
    if (kept) {
      // The file moved on screen. Unless the content moved under it, the scroll moved it: a file
      // above drew, or a file below changed height at the end of the diff, which moves the end.
      const shown = Math.abs(off - kept.off) > KEPT;
      const ended = (one) => one.top >= one.most - 1;
      const laidOut = Math.abs(here.at - kept.at) > KEPT || (Math.abs(most - kept.most) > KEPT && (ended(kept) || ended(here)));
      if (shown && !laidOut) {
        chosen.current = null;
        return false;
      }
    }
    choice.target ??= off;
    const want = Math.min(Math.max(top + off - choice.target, 0), most);
    // The first align writes the position even where it stands, which ends a wheel's smooth scroll.
    if (choice.aligned == null || Math.abs(want - top) > 1) scroller.scrollTo({ top: want, behavior: "instant" });
    const now = scroller.scrollTop;
    const after = offsetOf(element);
    choice.kept = { top: now, off: after, at: now + after, most };
    choice.aligned ??= performance.now();
    return true;
  }, []);
  // The current file's key at this moment: the choice while it holds, else the file at the top. A
  // hidden diff keeps the file it last showed.
  const currentKey = useCallback(() => {
    if (holds()) return chosen.current.key;
    const scroller = live.current.root;
    if (!scroller) return null;
    if (!scroller.getClientRects().length) return live.current.shown;
    const edge = scroller.getBoundingClientRect().top + 1;
    return [...scroller.querySelectorAll("[data-file]")].find((one) => one.getBoundingClientRect().bottom > edge)?.dataset.file ?? null;
  }, [holds]);
  const refresh = useCallback(() => setShownKey(currentKey()), [currentKey]);
  // A choice aligns at once, and again on each frame for 3 s after its first align.
  const choose = useCallback((key, { align = true } = {}) => {
    chosen.current = { key, target: align ? 0 : null, kept: null, aligned: null, seeking: 0 };
    const choice = chosen.current;
    const step = () => {
      if (chosen.current !== choice) return;
      const held = holds();
      setShownKey(held ? choice.key : currentKey());
      if (held && (choice.aligned == null || performance.now() < choice.aligned + 3000)) requestAnimationFrame(step);
    };
    step();
  }, [holds, currentKey]);
  const fileAt = (key) => (key ? byKey.get(key) : null);
  const current = (shownKey && fileAt(shownKey) && entries.includes(fileAt(shownKey)) ? fileAt(shownKey) : null) ?? named ?? entries[0] ?? null;
  const currentAt = entries.indexOf(current);
  // At a press, the current file as it is now, which the bar names after the same reading.
  const currentNow = () => {
    const key = currentKey();
    if (key !== shownKey) setShownKey(key);
    return fileAt(key) ?? current;
  };
  const twins = useMemo(() => {
    const seen = new Set();
    const both = new Set();
    for (const one of entries) {
      const shown = marked(one.path).text;
      if (seen.has(shown)) both.add(shown);
      seen.add(shown);
    }
    return both;
  }, [entries]);
  const viewedCount = files.filter(viewedOf).length;

  // A line the person clicked or moved to: its file stays where it is, and the page seeks no line.
  const clicked = useRef(null);
  const open = useCallback((file) => {
    if (!file) return;
    clicked.current = null;
    setOpened(file);
    choose(keyOf.get(file));
    go(reviewHref(id, { file: file.path }));
  }, [id, keyOf, choose]);
  const openPath = useCallback((path) => open(entries.find((one) => one.path === path)), [open, entries]);
  const onLine = useCallback((file, line, side) => {
    clicked.current = `${keyOf.get(file)}:${line}:${side}`;
    setOpened(file);
    choose(keyOf.get(file), { align: false });
    replace(reviewHref(id, { file: file.path, line, side, place: address.place }));
  }, [id, address.place, keyOf, choose]);
  const toPlace = (next) => replace(reviewHref(id, { file: address.file, line: address.line, side: address.side, place: next }));
  const step = (by) => {
    const at = entries.indexOf(currentNow());
    open(entries[at < 0 ? 0 : at + by]);
  };

  // The address chooses its file, at load and on Back, once the file is listed.
  const namedKey = named ? keyOf.get(named) : null;
  useEffect(() => {
    if (!namedKey || !root || chosen.current?.key === namedKey) return;
    choose(namedKey);
  }, [namedKey, root, choose]);
  // The line an address names takes over the scroll while its file seeks it.
  const onSeek = useCallback(() => {
    if (chosen.current) chosen.current.seeking = performance.now() + 600;
  }, []);

  // A scroll and a change of a file's height read the current file again: no event says who moved.
  useEffect(() => {
    if (!root) return undefined;
    let frame = 0;
    const read = () => {
      frame = 0;
      refresh();
    };
    const onScroll = () => {
      frame ||= requestAnimationFrame(read);
    };
    root.addEventListener("scroll", onScroll, { passive: true });
    const sized = new ResizeObserver(() => (frame ||= requestAnimationFrame(read)));
    for (const section of root.querySelectorAll("[data-file]")) sized.observe(section);
    return () => {
      cancelAnimationFrame(frame);
      root.removeEventListener("scroll", onScroll);
      sized.disconnect();
    };
  }, [root, entries, refresh]);

  const keys = (event) => {
    const ask = openAsk(task);
    const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
    if (key === "]") step(1);
    else if (key === "[") step(-1);
    else if (key === "v") {
      // A held V marks once, and marks the file current at the press.
      const now = currentNow();
      if (now && !event.repeat) onViewed(now, !viewedOf(now));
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
      // In the tree, its own keys stay its own: V, ] and [ act on the page's current file.
      if (event.target.closest?.(".ftlist") && !FROM_TREE.has(event.key)) return;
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
      {entries.map((file, index) => {
        const key = keyOf.get(file);
        const shown = marked(file.path).text;
        // Two files whose names read the same get names a screen reader tells apart.
        const label = twins.has(shown) ? `${shown}, file ${index + 1} of ${entries.length}` : shown;
        return <DiffFile key={`${at.head}:${key}`} task={id} file={file} fileKey={key} label={label} at={at} root={root} style={wide ? style : "unified"} wrap={!wide}
          viewed={viewedOf(file)} onViewed={onViewed} mark={file === named && address.line ? { line: address.line, side: address.side } : null} onLine={onLine}
          seek={file === named && clicked.current !== `${key}:${address.line}:${address.side}`} onSeek={onSeek} />;
      })}
    </>
  );
  const treeBox = listed ? <FileTree tree={tree} current={current} folded={marks.folded} isViewed={viewedOf} onOpen={open} onFold={onFold} onViewed={onViewed} filterRef={filter} /> : filesState;
  const nextFile = entries[currentAt + 1] ?? null;
  const nextButton = nextFile ? <button type="button" className="btn primary" aria-keyshortcuts="]" onClick={() => step(1)}><span>{`Next file: ${marked(nextFile.path.split("/").pop()).text}`}</span><kbd>]</kbd></button> : null;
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
