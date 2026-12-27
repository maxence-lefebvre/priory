// The review page (DESIGN.md, Review): a task's pull request read inside Priory. A wide screen shows
// the task and its description, the files as a tree and the diff side by side; a smaller one shows
// one place at a time, each keeping its own scroll. Its address names the file and the line. The
// person comments on lines and screenshots, and sends the comments with the answer in one act.
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Description } from "../components/Description.jsx";
import { DiffFile } from "../components/DiffFile.jsx";
import { FileTree } from "../components/FileTree.jsx";
import { GuidePanel, GuideStrip, GuideWalk, startOf, stationName } from "../components/Guide.jsx";
import { Icon } from "../components/Icon.jsx";
import { PageState } from "../components/PageState.jsx";
import { Quiz } from "../components/Quiz.jsx";
import { ReviewEnd, UndoBar, useReviewSend } from "../components/ReviewEnd.jsx";
import { Composer, DraftCard, DraftList } from "../components/ReviewNotes.jsx";
import { Segmented } from "../components/Segmented.jsx";
import { Shots } from "../components/Shots.jsx";
import { Time } from "../components/Text.jsx";
import { marked } from "../diffs.js";
import { filesOf, keysOf, orderOf, treeOf } from "../filetree.js";
import { searchOf } from "../frame.js";
import { useTask } from "../hooks/useData.js";
import { useOtherTab } from "../hooks/useOtherTab.js";
import { useWidth } from "../hooks/useScreen.js";
import { useComments, useDescription, useReviewFiles, useReviewWrites } from "../hooks/useReview.js";
import { useWalk } from "../hooks/useWalk.js";
import { SPLIT_WIDTH, keepStyle, layoutOf, pushed, reviewOf, styleOf } from "../reading.js";
import { keysOn } from "../components/KeysSheet.jsx";
import { ownPull, reviewHeld, reviewHref, reviewKeys } from "../review.js";
import { EMPTY, folded, isViewed, load, save, viewed } from "../reviewed.js";
import { asideWords, countsOf, linesWords, pinsOf, rangeOf, screenName, screensOf, selectionOf, shownAt } from "../reviewdrafts.js";
import { go, replace } from "../router.js";
import { checkSum } from "../stack.js";
import { taskLabel } from "../tasks.js";
import { ago } from "../times.js";
import { usePlace } from "./place.js";

const NO_FILES = [];
const PLACES = [["guide", "Guide"], ["diff", "Diff"], ["files", "Files"], ["description", "Description"]];
const SHOTS_PLACE = ["shots", "Shots"];
const NO_DRAFTS = [];
// The most pixels of picked lines the writing box keeps in sight above itself.
const MOST_ABOVE = 200;
const STYLES = [["split", "Split"], ["unified", "Unified"]];
// What sits beside the diff on a wide screen: the rail, the first column and the tree. Until the diff is
// measured, the window's width less these guesses its room, so a file seldom draws twice.
const BESIDE = 64 + 376 + 264;
// How far, in pixels, the scroll may move and still keep the chosen file.
const KEPT = 4;
// The keys the page takes from the tree, which handles the others.
const FROM_TREE = new Set(["/", "Escape", "]", "[", "v", "V"]);
const coarse = () => globalThis.matchMedia?.("(pointer: coarse)").matches ?? false;
const sideOf = (range) => ((range.endSide ?? range.side) === "deletions" ? "old" : "new");
const writingKey = (pull) => `priory.review.writing.${pull}`;
// The end's summary, kept per task and pull request, and its written answer, kept per task and ask
// with the revision it was written for: a revised question keeps the words, and the end says so.
const summaryKey = (task, pull) => `priory.review.summary.${task}.${pull}`;
const answerKey = (task, ask) => `priory.review.answer.${task}.${ask}`;
// What the last send carried, kept beside the summary: a send that applies while the page is away
// still clears its words when the page comes back.
const carriedKey = (task, pull) => `priory.review.carried.${task}.${pull}`;
const NO_END = { summary: null, answer: null, revision: null };
const readKept = (key) => {
  try {
    return JSON.parse(localStorage.getItem(key) ?? "null");
  } catch {
    localStorage.removeItem(key);
    return null;
  }
};
const keep = (key, value) => (value == null ? localStorage.removeItem(key) : localStorage.setItem(key, JSON.stringify(value)));
// Whether the served hunks show `line` on `side`, or null before they are read.
const shows = (hunks, side, line) => (hunks ? hunks.some((hunk) => hunk.lines.some((one) => (side === "LEFT" ? one.old : one.new) === line)) : null);
const BUSY = "Save or cancel the comment you are writing first.";


const openAsk = (task) => (task?.asks ?? []).find((ask) => ask.state === "open") ?? null;

/** The task, its pull request and the totals of the diff on screen, `shown`: its files and its head. */
const Head = memo(function Head({ task, shown, viewedCount, total, back, strip = null, count = true }) {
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
      {strip ?? (count ? <p className="rvcount"><b>{`${viewedCount} of ${total}`}</b>{` ${total === 1 ? "file" : "files"} viewed`}</p> : null)}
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

const HINTS = {
  files: [["] [", "next, previous file"], ["↓ ↑", "lines"], ["Shift ↓ ↑", "more, fewer lines"], ["C", "comment"], ["V", "mark viewed"], ["D", "description"], ["T", "files"], ["A", "answer"], ["Esc", "your turns"]],
  guide: [["] [", "next, previous file"], ["J", "walk the guide"], ["C", "comment"], ["V", "mark viewed"], ["D", "description"], ["T", "files"], ["A", "answer"], ["Esc", "your turns"]],
  walk: [["J K", "next, previous station"], ["0", "back to the step"], ["C", "comment"], ["V", "mark viewed"], ["D", "description"], ["T", "files"], ["A", "answer"], ["Esc", "your turns"]],
  quiz: [["1 to 4", "pick, while the quiz has the focus"], ["Enter", "check"], ["S", "skip the quiz"], ["0", "back in the diff"], ["J K", "next, previous station"], ["A", "answer"], ["Esc", "your turns"]],
};
const SHOT_HINTS = [["] [", "next, previous screenshot"], ["Enter", "pin a note"], ["F", "show the diff"], ["A", "answer"], ["Esc", "the diff"]];

const Hints = memo(function Hints({ mode, place, shots }) {
  // S opens the screenshots, except while the quiz holds it.
  const keys = place === "shots" ? SHOT_HINTS : shots && mode !== "quiz" ? [...HINTS[mode].slice(0, -2), ["S", "screenshots"], ...HINTS[mode].slice(-2)] : HINTS[mode];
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
  const walk = useWalk(id, { at, files: listed ? files : null, lines: shown.added + shown.deleted, pull: own, wanted: Boolean(own && at) });
  const [kept, setKept] = useState(false);
  const [treeShows, setTreeShows] = useState("all");
  const outsideSet = useMemo(() => new Set(walk.outside.files), [walk.outside.files]);
  // One choice says which files the tree and the diff list: entering "Outside the guide" sets it, and
  // "All", a draft or a file opened elsewhere clears it.
  const only = walk.ready && treeShows === "outside" ? outsideSet : null;
  const walked = walk.ready && walk.station && walk.station !== "outside" && walk.station !== "quiz" ? walk.steps.find((one) => String(one.n) === walk.station) ?? null : null;
  // The line a wrong answer moved the diff to, and the file it moved from, until Back.
  const [cited, setCited] = useState(null);
  const [guideRoot, setGuideRoot] = useState(null);
  // The foot's slot for the quiz's buttons (Quiz.jsx).
  const [quizFoot, setQuizFoot] = useState(null);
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
  // A layout the person picked holds; until then, split draws while each side has room.
  const [keptStyle, setKeptStyle] = useState(() => styleOf(localStorage));
  const pickStyle = (next) => (setKeptStyle(next), keepStyle(localStorage, next));
  const [measured, roomy] = useWidth(SPLIT_WIDTH, innerWidth - BESIDE >= SPLIT_WIDTH);
  const style = layoutOf(keptStyle, roomy);
  const [full, setFull] = useState(false);
  const description = useDescription(id, Boolean(task));

  // The person's comments: drafts kept by the server, the one being written, and the send.
  const runner = String(id).includes(":") ? String(id).split(":")[0] : null;
  const commentsRead = useComments(id, Boolean(task) && !runner);
  const review = commentsRead.data?.state === "ready" ? commentsRead.data : null;
  const drafts = review?.drafts ?? NO_DRAFTS;
  const writes = useReviewWrites(id);
  const reads = useRef(null);
  reads.current = { commentsRead, taskRead };
  // Reads the comments and the task again, and resolves to the comments read.
  // A failed read rejects: the cache's older data never stands in for it.
  const reread = useCallback(() => Promise.all([reads.current.commentsRead.refetch({ throwOnError: true }), reads.current.taskRead.refetch()]).then(([read]) => read.data), []);
  const sender = useReviewSend({ writes, held: review?.held ?? null, sent: review?.sent ?? null, reread });
  const screens = useMemo(() => screensOf(task), [task]);
  const [shotAt, setShotAt] = useState(0);
  const [picked, setPicked] = useState(null);
  const [writing, setWritingNow] = useState(null);
  const [saving, setSaving] = useState({ busy: false, error: null });
  const [busyDraft, setBusyDraft] = useState({ id: null, error: null });
  const [hint, setHint] = useState(null);
  // A box closed with words in it, which "Bring it back" opens again.
  const [closed, setClosed] = useState(null);
  const [online, setOnline] = useState(() => navigator.onLine !== false);
  useEffect(() => {
    const on = (event) => setOnline(event.type === "online");
    addEventListener("online", on);
    addEventListener("offline", on);
    return () => {
      removeEventListener("online", on);
      removeEventListener("offline", on);
    };
  }, []);
  // What the person is writing outlives a reload, kept on this device until it is saved or cancelled.
  useEffect(() => {
    if (!pull) return;
    try {
      setWritingNow(JSON.parse(localStorage.getItem(writingKey(pull)) ?? "null"));
    } catch {
      localStorage.removeItem(writingKey(pull));
    }
  }, [pull]);
  // `typing` keeps a save that runs: words typed while it saves never enable a second save.
  const setWriting = useCallback((next, { typing = false } = {}) => {
    if (!state.current?.writing && !state.current?.drafts) setServed(new Map(hunksOf.current));
    setWritingNow((now) => {
      const value = typeof next === "function" ? next(now) : next;
      if (pull) {
        if (value) localStorage.setItem(writingKey(pull), JSON.stringify(value));
        else localStorage.removeItem(writingKey(pull));
      }
      return value;
    });
    setSaving((now) => (typing ? { busy: now.busy, error: null } : { busy: false, error: null }));
  }, [pull]);
  // The box takes the focus once, when the person opened it, never when it is drawn again.
  // The person's open counts for the box drawn within a second of it, and for one box only.
  const openedBox = useRef(0);
  const claimFocus = useCallback(() => {
    const mine = performance.now() - openedBox.current < 1000;
    openedBox.current = 0;
    return mine;
  }, []);
  // Whether a box edits a draft still listed. An edit whose draft went away, sent or deleted, is a
  // new comment, with the draft's head, lines and words.
  const draftIds = useMemo(() => new Set(drafts.map((one) => one.id)), [drafts]);
  const editing = useCallback((now) => now?.edit != null && draftIds.has(now.edit), [draftIds]);
  // Whether the box holds words a person would lose: a new comment's words, or an edit's changed ones.
  const unsaved = useCallback((now) => Boolean(now?.text.trim()) && !(editing(now) && now.text.trim() === (now.from ?? "").trim()), [editing]);
  const state = useRef(null);
  state.current = { writing, editing, unsaved, head: at?.head, drafts: drafts.length > 0 };
  // The files the diff lists: the tree's, so "Outside the guide" shows the same files in both, and
  // the file of an open box, new or edited, which never leaves the page.
  const boxPath = writing?.kind === "line" ? writing.path : null;
  const seen = useMemo(() => (only ? entries.filter((file) => only.has(file) || file.path === boxPath) : entries), [only, entries, boxPath]);
  // The summary and the written answer outlive the end, a visit to the diff, an Undo, a revised
  // question and an ask that arrives, until the review that carried them applies.
  const ask0 = openAsk(task);
  const keyOfSummary = task && pull ? summaryKey(id, pull) : null;
  const keyOfAnswer = task && ask0 ? answerKey(id, ask0.id) : null;
  const keyOfCarried = task && pull ? carriedKey(id, pull) : null;
  const [ending, setEndingNow] = useState(NO_END);
  const [carried, setCarriedNow] = useState(null);
  const readEnding = useCallback(() => {
    const answer = keyOfAnswer ? readKept(keyOfAnswer) : null;
    setEndingNow({ summary: keyOfSummary ? readKept(keyOfSummary) : null, answer: answer?.text ?? null, revision: answer?.revision ?? null });
    setCarriedNow(keyOfCarried ? readKept(keyOfCarried) : null);
  }, [keyOfSummary, keyOfAnswer, keyOfCarried]);
  useEffect(readEnding, [readEnding]);
  // Another tab's words replace this tab's, so the next keystroke builds on them, never over them.
  useOtherTab([pull ? writingKey(pull) : null, keyOfSummary, keyOfAnswer, keyOfCarried], (key) => {
    if (key !== writingKey(pull)) return readEnding();
    const value = readKept(key);
    if (value && !state.current?.writing && !state.current?.drafts) setServed(new Map(hunksOf.current));
    setWritingNow(value);
  });
  const setCarried = useCallback((value) => {
    if (keyOfCarried) keep(keyOfCarried, value);
    setCarriedNow(value);
  }, [keyOfCarried]);
  const revisionNow = ask0?.revision ?? null;
  const setEnding = useCallback((next) => {
    setEndingNow((now) => {
      const value = typeof next === "function" ? next(now) : next;
      // An answer keeps the revision it was first written for.
      const revision = value.answer == null ? null : value.revision ?? now.revision ?? revisionNow;
      if (keyOfSummary) keep(keyOfSummary, value.summary);
      if (keyOfAnswer) keep(keyOfAnswer, value.answer == null ? null : { text: value.answer, revision });
      return { ...value, revision };
    });
  }, [keyOfSummary, keyOfAnswer, revisionNow]);
  // What the last send carried. Once it applies, a field clears only while it still holds those
  // words: an answer the send left out, an answer to another ask, or words added during the hold, stay.
  const applied = carried != null && (review?.sent ?? []).some((one) => one.call === carried.call && one.outcome === "applied");
  useEffect(() => {
    if (!applied) return;
    setEnding((now) => ({
      ...now,
      summary: carried.summary != null && now.summary === carried.summary ? null : now.summary,
      answer: carried.answer != null && carried.ask === ask0?.id && now.answer === carried.answer ? null : now.answer,
    }));
    setCarried(null);
  }, [applied, carried, setEnding, setCarried, ask0?.id]);
  // The hunks each file served, which C reads. While a box is open, the page draws from a copy: a
  // box whose lines they do not show sits above the file's lines. With no box, hunks that arrive
  // draw nothing again.
  // The person's drafts draw from them too, so a step's window that leaves a draft's lines out puts
  // it above the file's lines. `wholeOf` holds each file's hunks before a step's window cut them.
  const hunksOf = useRef(new Map());
  const wholeOf = useRef(new Map());
  const [served, setServed] = useState(() => new Map());
  const onHunks = useCallback((key, hunks, whole) => {
    hunksOf.current.set(key, hunks);
    wholeOf.current.set(key, whole ?? hunks);
    if (state.current.writing || state.current.drafts) setServed((now) => (now.get(key) === hunks ? now : new Map(now).set(key, hunks)));
  }, []);
  const anyDrafts = drafts.length > 0;
  useEffect(() => {
    if (anyDrafts) setServed(new Map(hunksOf.current));
  }, [anyDrafts]);
  const drafted = useMemo(() => countsOf(drafts), [drafts]);
  const screenOf = useCallback((evidence) => {
    const at = screens.findIndex((one) => one.after.id === evidence || one.before?.id === evidence);
    return at < 0 ? `Screenshot ${evidence}` : `Screenshot ${at + 1}, ${screenName(screens[at].after)}`;
  }, [screens]);
  // Why a comment cannot be written here, or null.
  const cannot = runner ? `This task runs on runner ${runner}: its drafts and its diff stay there. Comment in that runner's web view.`
    : commentsRead.data?.state === "none" ? `There is nothing to comment on: ${commentsRead.data.reason}.` : null;
  const scroller = useRef(null);
  const [root, setRoot] = useState(null);
  const filter = useRef(null);
  const tree0 = useRef(null);
  const place = address.place ?? (address.file || wide ? "diff" : "guide");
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
  const current = (shownKey && fileAt(shownKey) && seen.includes(fileAt(shownKey)) ? fileAt(shownKey) : null) ?? (named && seen.includes(named) ? named : null) ?? seen[0] ?? null;
  const currentAt = seen.indexOf(current);
  // At a press, the current file as it is now, which the bar names after the same reading.
  const currentNow = () => {
    const key = currentKey();
    if (key !== shownKey) setShownKey(key);
    const file = fileAt(key);
    return file && seen.includes(file) ? file : current;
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
    if (only && !only.has(file)) setTreeShows("all");
    clicked.current = null;
    setOpened(file);
    choose(keyOf.get(file));
    go(reviewHref(id, { file: file.path }));
  }, [id, keyOf, choose, only]);
  const openPath = useCallback((path) => open(entries.find((one) => one.path === path)), [open, entries]);
  const onLine = useCallback((file, line, side) => {
    clicked.current = `${keyOf.get(file)}:${line}:${side}`;
    setOpened(file);
    setPicked({ key: keyOf.get(file), range: { start: line, end: line, side: side === "old" ? "deletions" : "additions" } });
    choose(keyOf.get(file), { align: false });
    replace(reviewHref(id, { file: file.path, line, side, place: address.place }));
  }, [id, address.place, keyOf, choose]);
  // A pick of lines, by mouse, touch or Shift and the arrows. While a new comment is being written
  // in the same file, its box moves to the lines picked.
  const onPick = useCallback((file, range, hunks) => {
    const key = keyOf.get(file);
    clicked.current = `${key}:${range.end}:${sideOf(range)}`;
    setOpened(file);
    setPicked({ key, range });
    setWriting((now) => {
      if (now?.kind !== "line" || state.current.editing(now) || now.key !== key) return now;
      const lines = rangeOf(hunks, range);
      return lines ? { ...now, range: lines, head: state.current.head, edit: null } : now;
    });
    choose(key, { align: false });
    replace(reviewHref(id, { file: file.path, line: range.end, side: sideOf(range), place: address.place }));
  }, [id, address.place, keyOf, choose, setWriting]);
  const comment = useCallback((file, range, hunks) => {
    if (cannot) return setHint(cannot);
    const lines = rangeOf(hunks, range);
    if (!lines) return setHint("Those lines are not in the diff on screen: pick lines it shows.");
    // The words of a new comment move to the lines picked; any other box with words stays open.
    const { writing: open, editing: isLive, unsaved: holds, head } = state.current;
    const carries = open?.kind === "line" && !isLive(open);
    if (holds(open) && !carries) return setHint(BUSY);
    setHint(null);
    const key = keyOf.get(file);
    setPicked({ key, range: selectionOf(lines) });
    // The box keeps the head its lines were picked on: a push shown later does not move them.
    openedBox.current = performance.now();
    setWriting((now) => ({ kind: "line", key, path: file.path, range: lines, head, text: carries ? now.text : "", edit: null }));
    return undefined;
  }, [cannot, keyOf, setWriting]);
  const saveWriting = async () => {
    const now = writing;
    // One save at a time: a second press, or Ctrl Enter again while it runs, sends nothing.
    if (!now || !at || saving.busy) return;
    setSaving({ busy: true, error: null });
    const kept = now.edit ? drafts.find((one) => one.id === now.edit) : null;
    let draft;
    // An edit keeps the draft's commit and place: only its words change.
    if (kept?.kind === "line") draft = { head: kept.head, path: kept.path, side: kept.side, first: kept.first, last: kept.last, quote: kept.quote, body: now.text };
    else if (kept) draft = { head: kept.head, evidence: kept.evidence, x: kept.x, y: kept.y, body: now.text };
    // A new comment goes with the head its box was opened on; the server places it by its quote.
    else if (now.kind === "line") draft = { head: now.head ?? at.head, path: now.path, side: now.range.side, first: now.range.first, last: now.range.last, quote: now.range.quote, body: now.text };
    else draft = { head: now.head ?? at.head, evidence: now.evidence, x: now.x, y: now.y, body: now.text };
    let made = null;
    const failed = await writes.saveDraft(draft, (id) => (made = id));
    if (failed) return setSaving({ busy: false, error: `Not saved: ${failed.words} Your words stay here.` });
    if (kept) {
      const gone = await writes.deleteDraft(kept.id);
      if (gone) setHint(`Saved. The draft as it was stays too: ${gone.words}`);
    }
    // Words typed while it saved stay in the box, which then edits the draft the save made.
    setWriting((current) => {
      if (!current || current === now || current.text === now.text) return null;
      return current.edit === now.edit && made ? { ...current, edit: made, from: now.text, head: draft.head } : current;
    });
    return undefined;
  };
  const editDraft = (draft) => {
    if (writing?.edit === draft.id) return undefined;
    if (unsaved(writing)) return setHint(BUSY);
    setHint(null);
    const file = draft.kind === "line" ? entries.find((one) => one.path === draft.path) : null;
    openedBox.current = performance.now();
    setWriting(draft.kind === "line"
      ? { kind: "line", key: file ? keyOf.get(file) : null, path: draft.path, range: { side: draft.side, first: draft.first, last: draft.last, quote: draft.quote }, head: draft.head, text: draft.body, from: draft.body, edit: draft.id }
      : { kind: "shot", evidence: draft.evidence, x: draft.x, y: draft.y, head: draft.head, text: draft.body, from: draft.body, edit: draft.id });
    return undefined;
  };
  const bringBack = () => {
    if (unsaved(writing)) return setHint(BUSY);
    openedBox.current = performance.now();
    setWriting(closed);
    setClosed(null);
    return undefined;
  };
  const deleteDraft = async (draft) => {
    setBusyDraft({ id: draft.id, error: null });
    const failed = await writes.deleteDraft(draft.id);
    setBusyDraft(failed ? { id: draft.id, error: `Not deleted: ${failed.words}` } : { id: null, error: null });
  };
  const pin = useCallback((item, point) => {
    if (cannot) return setHint(cannot);
    const { writing: open, editing: isLive, unsaved: holds, head } = state.current;
    const carries = open?.kind === "shot" && !isLive(open);
    if (holds(open) && !carries) return setHint(BUSY);
    setHint(null);
    openedBox.current = performance.now();
    setWriting((now) => ({ kind: "shot", evidence: item.id, x: point.x, y: point.y, head, text: carries ? now.text : "", edit: null }));
    return undefined;
  }, [cannot, setWriting]);
  const toPlace = (next) => replace(reviewHref(id, { file: address.file, line: address.line, side: address.side, place: next }));
  const openDraft = (draft) => {
    if (draft.kind === "shot") {
      const index = screens.findIndex((one) => one.after.id === draft.evidence || one.before?.id === draft.evidence);
      if (index >= 0) setShotAt(index);
      return toPlace("shots");
    }
    const file = entries.find((one) => one.path === draft.path);
    if (!file) return setHint(`${marked(draft.path).text} is not in the diff on screen.`);
    if (only && !only.has(file)) setTreeShows("all");
    const lines = shownAt(draft, at?.head, review?.head).lines ?? draft;
    const key = keyOf.get(file);
    setOpened(file);
    setPicked({ key, range: selectionOf(lines) });
    clicked.current = null;
    choose(key);
    replace(reviewHref(id, { file: file.path, line: lines.last, side: lines.side === "LEFT" ? "old" : "new", place: wide ? null : "diff" }));
    return undefined;
  };
  const step = (by) => {
    const at = seen.indexOf(currentNow());
    open(seen[at < 0 ? 0 : at + by]);
  };
  // A file at a line: on a wide screen the diff goes there; on a phone, so does the Diff place.
  const openAt = (file, line, side = "new") => {
    if (!file) return;
    // A file outside the list on screen brings back every file.
    if (only && !only.has(file)) setTreeShows("all");
    clicked.current = null;
    setOpened(file);
    choose(keyOf.get(file));
    go(reviewHref(id, { file: file.path, line, side, place: wide ? null : "diff" }));
  };
  const toStep = (one) => openAt(one?.file, one?.range?.start ?? null, one?.side);
  // A station of the walk: a step takes the diff to its lines; on a phone the Guide place shows it.
  const openStation = (next) => {
    walk.go(next);
    setCited(null);
    // A station of lines alone, with no file outside every step, keeps every file listed.
    if (next === "outside" && outsideSet.size) setTreeShows("outside");
    else if (walk.station === "outside") setTreeShows("all");
    const target = walk.steps.find((one) => String(one.n) === next);
    if (wide && target?.file) toStep(target);
    // Outside the guide opens its first file, in the tree's order, unless the diff shows one already.
    if (wide && next === "outside" && !outsideSet.has(currentNow())) {
      const first = entries.find((file) => outsideSet.has(file));
      if (first) {
        // The filter is set in this same press, so `open` must not clear it.
        clicked.current = null;
        setOpened(first);
        choose(keyOf.get(first));
        go(reviewHref(id, { file: first.path }));
      }
    }
    if (!wide && next) replace(reviewHref(id, { file: address.file, line: address.line, side: address.side, place: "guide" }));
    if (next === "quiz") setTimeout(() => document.querySelector(".qz")?.focus({ preventScroll: true }));
  };
  const walkBy = (by) => {
    if (!walk.ready || !walk.stations.length) return false;
    const at = walk.stations.indexOf(walk.station);
    const next = at < 0 ? startOf(walk, currentNow()) : walk.stations[Math.min(Math.max(at + by, 0), walk.stations.length - 1)];
    if (next && next !== walk.station) openStation(next);
    return true;
  };
  const back = () => {
    if (cited) {
      openAt(cited.back, null);
      setCited(null);
      return true;
    }
    if (!walked?.file) return false;
    toStep(walked);
    return true;
  };
  const showCite = (cite) => {
    const from = currentNow();
    openAt(cite.file, cite.range?.start ?? null);
    if (wide) setCited({ line: cite.range?.start ?? null, file: cite.file, back: from });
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
  }, [root, seen, refresh]);

  const keys = (event) => {
    const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
    if (place === "shots" && (key === "]" || key === "[")) setShotAt((now) => Math.min(Math.max(now + (key === "]" ? 1 : -1), 0), screens.length - 1));
    else if (key === "]") step(1);
    else if (key === "[") step(-1);
    else if (key === "c") {
      // The lines picked last, else the line the address names.
      const fileKey = picked?.key ?? (named && address.line ? keyOf.get(named) : null);
      const range = picked?.range ?? (fileKey ? { start: address.line, end: address.line, side: address.side === "old" ? "deletions" : "additions" } : null);
      if (!range || !hunksOf.current.get(fileKey)) setHint("Pick lines first: click a line number, or move to a line with J or K.");
      else comment(byKey.get(fileKey), range, hunksOf.current.get(fileKey));
    } else if (key === "s" && screens.length) toPlace(place === "shots" ? "diff" : "shots");
    else if (key === "f" && place === "shots") toPlace("diff");
    else if (key === "z" && sender.pending) sender.undo();
    else if (key === "v") {
      // A held V marks once, and marks the file current at the press.
      const now = currentNow();
      if (now && !event.repeat) onViewed(now, !viewedOf(now));
    } else if (key === "d") {
      if (wide && place === "send") {
        toPlace(null);
        setFull(true);
      } else if (wide) setFull(!full);
      else toPlace(place === "description" ? "diff" : "description");
    } else if (key === "t") {
      if (wide) tree0.current?.querySelector('[role="treeitem"][tabindex="0"]')?.focus();
      else toPlace("files");
    } else if (key === "/") {
      if (!wide) toPlace("files");
      setTimeout(() => filter.current?.focus());
    } else if (key === "a") toPlace("send");
    else if (key === "j" || key === "k") {
      if (!walkBy(key === "j" ? 1 : -1)) return false;
    } else if (key === "0") {
      if (!back()) return false;
    } else if (key === "Escape") {
      if (place === "send" || place === "shots") toPlace(wide ? null : "diff");
      else go("/");
    }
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
  // A wide screen's head holds the guide's strip; a phone's strip sits under its header, in every place.
  const headOf = (strip) => <Head task={task} shown={shown} viewedCount={viewedCount} total={files.length} back={wide} strip={wide ? strip : null} count={!strip} />;
  // What the head of each file says of the guide: its steps, or that no step shows it.
  const guidedOf = (file) => {
    if (!walk.ready) return null;
    const numbers = walk.byFile.get(file);
    if (numbers) return { text: `${numbers.length === 1 ? "step" : "steps"} ${numbers.join(", ")}${walk.steps.some((one) => one.file === file && one.changed) ? (walk.behind ? ", differs" : ", changed") : ""}` };
    return outsideSet.has(file) ? { text: "not in the guide", outside: true } : null;
  };
  // The lines of a file a step shows, a wrong answer cites, or that a push made new.
  const stepOn = (file) => {
    if (walked?.file === file && walked.range) return walked;
    if (cited?.file === file && cited.line) return { range: null, marks: { cite: new Set([`new:${cited.line}`]) } };
    return null;
  };
  const head = <Head task={task} shown={shown} viewedCount={viewedCount} total={files.length} back={wide} />;
  // A push shown drops the lines picked on the old diff: C reads only the new diff's hunks.
  const onShow = () => {
    hunksOf.current.clear();
    setServed(new Map());
    setPicked(null);
    setAt(push);
  };
  const bars = <Bars push={push} onShow={onShow} diff={task.diff} />;

  const waits = review?.waits && ask?.id === review.waits.ask;
  const foot = writing?.kind === "shot" ? "Kept as a draft. A note on a screenshot goes to the agent only."
    : `Kept as a draft until you send. ${waits ? "It goes with your answer, and" : "The agent gets it, and"} GitHub gets it as ${review?.login ?? "the runner's gh login"}.`;
  const composer = (title, quote, above) => (
    <Composer title={title} hint={editing(writing) ? null : writing.kind === "shot" ? null : coarse() ? "Drag on the line numbers to change the lines." : "Shift and the arrows change the lines."}
      foot={foot} text={writing.text} onText={(text) => setWriting((now) => (now ? { ...now, text } : now), { typing: true })} claim={claimFocus} onSave={saveWriting}
      onCancel={() => {
        if (unsaved(writing)) setClosed(writing);
        setWriting(null);
      }} saving={saving.busy} error={saving.error} quote={quote} above={above}
      blocked={!editing(writing) && review && drafts.length >= review.caps.drafts ? `A pull request keeps at most ${review.caps.drafts} drafts: send or delete some first.` : null} />
  );
  const card = (draft, where, said, extra = null) => (
    writing?.edit === draft.id ? <div key={draft.id}>{composer(`Edit your draft on ${where}`, "", 0)}</div>
      : <DraftCard key={draft.id} where={where} said={said} body={draft.body} busy={busyDraft.id === draft.id} error={busyDraft.id === draft.id ? busyDraft.error : null}
        onEdit={() => editDraft(draft)} onDelete={() => deleteDraft(draft)}>{extra}</DraftCard>
  );
  // Each line draft on the file, where it sits on the diff on screen or beside its lines.
  const placedOn = new Map();
  for (const draft of drafts) {
    if (draft.kind !== "line") continue;
    if (!placedOn.has(draft.path)) placedOn.set(draft.path, []);
    placedOn.get(draft.path).push({ draft, ...shownAt(draft, at?.head, review?.head) });
  }
  const boxOn = (file, key) => writing?.kind === "line" && !editing(writing) && (writing.key === key || (writing.key == null && writing.path === file.path));
  // A box on a file the diff no longer lists draws above the list.
  const boxGone = writing?.kind === "line" && !editing(writing) && !entries.some((file) => boxOn(file, keyOf.get(file)));
  // Whether the diff on screen leaves out a line of file `key`: null when it draws it, "window" when a
  // step's window folds it away, "diff" when the diff does not hold it.
  const leftOutOf = (file, key, side, line) => {
    if (shows(served.get(key), side, line) !== false) return null;
    return shows(wholeOf.current.get(key), side, line) ? "window" : "diff";
  };
  const windowWords = (file) => {
    const range = stepOn(file)?.range;
    const lines = !range ? "some lines" : range.start === range.end ? `line ${range.start}` : `lines ${range.start} to ${range.end}`;
    return `Step ${walked?.n ?? ""} shows ${lines} of this file, so these lines are folded away. Show, above or below the step's lines, brings them back.`;
  };
  const notesOf = (file, key) => {
    const notes = (placedOn.get(file.path) ?? []).filter((one) => one.lines && !leftOutOf(file, key, one.lines.side, one.lines.last)).map(({ draft, lines, moved }) => ({
      key: `d${draft.id}`, side: lines.side === "LEFT" ? "deletions" : "additions", line: lines.last,
      node: card(draft, linesWords(lines), moved ? `A push moved it here from ${linesWords(draft)}.` : null),
    }));
    // A new comment, or an edit whose draft went away, draws below its lines while the diff shows them.
    if (boxOn(file, key) && !leftOutOf(file, key, writing.range.side, writing.range.last)) {
      const range = writing.range;
      notes.push({ key: "writing", side: range.side === "LEFT" ? "deletions" : "additions", line: range.last,
        node: composer(`Comment on ${linesWords(range)}`, range.quote, Math.min((range.last - range.first + 1) * 20, MOST_ABOVE)) });
    }
    return notes;
  };
  // An open box is always on the page: on lines the diff does not show, it sits above the file's
  // lines with its quote, as a draft on an older commit does.
  const boxAside = (why = "These lines are not in the diff on screen. GitHub gets the comment in the review's text, with its file and lines.") => (
    <div className="dfbox" key="writing">
      <p className="note">{why}</p>
      <pre className="draftquote mono">{writing.range.quote}</pre>
      {composer(`Comment on ${linesWords(writing.range)}`, writing.range.quote, 0)}
    </div>
  );
  const asideOf = (file, key) => {
    const aside = (placedOn.get(file.path) ?? []).filter((one) => one.aside);
    // Drafts on lines the diff on screen leaves out, such as a step's window: above the lines, saying why.
    const cut = (placedOn.get(file.path) ?? []).filter((one) => one.lines).map((one) => ({ ...one, why: leftOutOf(file, key, one.lines.side, one.lines.last) })).filter((one) => one.why);
    const box = boxOn(file, key) ? leftOutOf(file, key, writing.range.side, writing.range.last) : null;
    if (!aside.length && !cut.length && !box) return null;
    return (
      <div className="dfaside">
        {box ? boxAside(box === "window" ? windowWords(file) : undefined) : null}
        {cut.map(({ draft, lines, why }) => {
          const said = why === "window" ? windowWords(file) : asideWords(draft, "outside");
          return writing?.edit === draft.id
            ? <div className="dfbox" key={draft.id}><p className="note">{said}</p>{card(draft, linesWords(lines), said)}</div>
            : card(draft, linesWords(lines), said, <pre className="draftquote mono">{draft.quote}</pre>);
        })}
        {aside.map(({ draft, aside: why }) => card(draft, linesWords(draft), asideWords(draft, why), <pre className="draftquote mono">{draft.quote}</pre>))}
      </div>
    );
  };
  const list = filesState ?? (
    <>
      {boxGone ? <div className="dfaside pad">{boxAside()}</div> : null}
      {listed.cut ? <p className="note pad">{`The diff has ${listed.total} files: these are its first ${files.length}.`}</p> : null}
      {seen.map((file, index) => {
        const key = keyOf.get(file);
        const shown = marked(file.path).text;
        // Two files whose names read the same get names a screen reader tells apart.
        const label = twins.has(shown) ? `${shown}, file ${index + 1} of ${seen.length}` : shown;
        return <DiffFile key={`${at.head}:${key}`} task={id} file={file} fileKey={key} label={label} at={at} root={root} style={wide ? style : "unified"}
          viewed={viewedOf(file)} onViewed={onViewed} mark={file === named && address.line ? { line: address.line, side: address.side } : null} onLine={onLine}
          seek={file === named && clicked.current !== `${key}:${address.line}:${address.side}`} onSeek={onSeek}
          pick={picked?.key === key ? picked.range : null} onPick={onPick} onPlus={runner ? null : comment} onHunks={onHunks} notes={notesOf(file, key)} aside={asideOf(file, key)} step={stepOn(file)} guided={guidedOf(file)} />;
      })}
    </>
  );
  const outsideCount = walk.outside.files.length;
  const treeChoice = walk.ready ? <Segmented className="seg ftshow" options={[["all", `All ${files.length}`], ["outside", `Outside ${outsideCount}`]]} value={only ? "outside" : "all"} onPick={setTreeShows} label="Files the tree shows" /> : null;
  const treeBox = listed ? <FileTree tree={tree} current={current} folded={marks.folded} isViewed={viewedOf} onOpen={open} onFold={onFold} onViewed={onViewed} filterRef={filter} drafts={drafted}
    steps={walk.ready ? walk.byFile : null} step={walked?.n ?? null} only={only} above={treeChoice} /> : filesState;
  const nextFile = seen[currentAt + 1] ?? null;
  const nextButton = nextFile ? <button type="button" className="btn primary" aria-keyshortcuts="]" onClick={() => step(1)}><span>{`Next file: ${marked(nextFile.path.split("/").pop()).text}`}</span><kbd>]</kbd></button> : null;
  const answer = <button type="button" className={`btn${ask ? " turn" : ""}`} aria-keyshortcuts="A" onClick={() => toPlace("send")}>{ask ? "Answer" : drafts.length ? "Send" : "Your review"}<kbd>A</kbd></button>;
  const nextStation = walk.station ? walk.stations[walk.stations.indexOf(walk.station) + 1] ?? null : null;
  const nextStep = nextStation ? <button type="button" className="btn primary" aria-keyshortcuts="J" onClick={() => openStation(nextStation)}><span>{`Next: ${stationName(walk, nextStation)}`}</span><kbd>J</kbd></button> : null;
  const outsideViewed = walk.outside.files.filter(viewedOf).length;
  const strip = own ? <GuideStrip walk={walk} onGo={openStation} viewed={outsideViewed} files={entries} viewedOf={viewedOf} /> : null;
  const quiz = walk.ready && walk.questions.length ? (
    <Quiz key={`${walk.ready.id}:${walk.ready.head}`} questions={walk.questions} answers={walk.ready.answers} first={walk.firstTries} cited={walk.cited} score={walk.score} head={walk.ready.head}
      stepOf={(cite) => walk.byFile.get(cite.file)?.[0]} onAnswer={walk.answer} onCite={showCite} onSkip={() => walk.go(null)} onRetake={walk.retake} wide={wide} foot={walk.station === "quiz" && (wide || place === "guide") ? quizFoot : null} />
  ) : null;
  const guideWalk = (diffOf) => <GuideWalk walk={walk} files={files} viewedOf={viewedOf} onGo={openStation} onOpenFile={openAt} wide={wide} quiz={quiz} diffOf={diffOf} onShow={push ? onShow : null} />;
  const panel = own ? <GuidePanel walk={walk} current={current} lines={shown.added + shown.deleted} commit={at?.head} onWalk={openStation} kept={kept} onKeep={() => setKept(true)} onShow={push ? onShow : null} /> : null;
  const awayFromStep = walked?.file && current !== walked.file;
  const backButton = (text) => <button type="button" className="btn primary" aria-keyshortcuts="0" onClick={back}><span>{text}</span><kbd>0</kbd></button>;
  const mode = walk.station === "quiz" ? "quiz" : walk.station ? "walk" : walk.ready ? "guide" : "files";

  const pins = pinsOf(drafts);
  const screen = screens[shotAt] ?? screens[0] ?? null;
  const onScreen = screen ? [screen.before?.id, screen.after.id].filter((one) => one != null) : [];
  const shotNotes = (
    <div className="shotnotes">
      {onScreen.flatMap((evidence) => (pins.get(evidence) ?? []).map((one) => card(one.draft, `pin ${one.number}`, null)))}
      {writing?.kind === "shot" && !editing(writing) && onScreen.includes(writing.evidence) ? composer("A note on this point", "", 0) : null}
    </div>
  );
  const shots = screens.length ? (
    <div className="rvshotscroll">
      <Shots screens={screens} at={Math.min(shotAt, screens.length - 1)} onAt={setShotAt} pins={pins} writing={writing?.kind === "shot" && !editing(writing) ? writing : null} onPoint={pin}
        notes={shotNotes} wide={wide} onDiff={wide ? () => toPlace(null) : null} />
    </div>
  ) : null;
  const status = (
    <>
      {!online ? <p className="rvsource warn" role="status"><Icon name="triangle-alert" size="s13" /><span>You are offline. What you write stays in its box: save it once you are back.</span></p> : null}
      {hint ? <p className="rvhint" role="status"><span>{hint}</span><button type="button" className="ghost" onClick={() => setHint(null)}>Dismiss</button></p> : null}
      {closed ? <p className="rvhint" role="status"><span>Comment closed.</span><button type="button" className="ghost" onClick={bringBack}>Bring it back</button><button type="button" className="ghost" onClick={() => setClosed(null)}>Dismiss</button></p> : null}
    </>
  );
  const readNote = commentsRead.isError ? `Could not read your drafts: ${commentsRead.error.message}. They are kept: read them again.` : cannot;
  const end = (
    <ReviewEnd review={review} ask={ask} drafts={drafts} ending={ending} onEnding={setEnding} onCarried={setCarried} head={at?.head} writing={Boolean(writing)} screenOf={screenOf} pr={own} sender={sender} writes={writes}
      onOpen={openDraft} onBack={() => toPlace(wide ? null : "diff")} backTo={wide ? "description" : "diff"} readNote={readNote} top={wide ? head : null} strip={wide ? null : <UndoBar sender={sender} />} />
  );
  const whereOf = (draft) => (draft.kind === "line" ? `${marked(draft.path.split("/").pop()).text} ${linesWords(draft)}` : `${screenOf(draft.evidence)}, a pin`);
  const draftList = <DraftList drafts={drafts} writing={Boolean(writing)} onOpen={openDraft} whereOf={whereOf} />;

  if (wide) {
    const side = full ? null : walk.station ? guideWalk(null) : <>{panel}</>;
    return (
      // The end takes the Files column's width, so the whole list fits beside the diff.
      <div className={`review wide3${place === "send" ? " ending" : ""}`}>
        <aside className="rvside" aria-label={place === "send" ? "What your review sends" : "The task, its guide and its description"}>
          {place === "send" ? end : (
            <>
              <div className="rvsidescroll">{headOf(strip)}{side}{!walk.station || full ? <Description read={description} order={order} onOpen={openPath} summary={!full} onAll={() => setFull(true)} onBack={() => setFull(false)} repo={task.repo} /> : null}{walk.station ? null : draftList}</div>
              <div className="rvacts"><div className="rvquizacts" ref={setQuizFoot} />{walk.station === "quiz" ? answer : <>{walk.station ? nextStep ?? answer : nextButton}{walk.station && !nextStep ? null : answer}</>}</div>
            </>
          )}
        </aside>
        <nav className="rvtree" aria-label="Files" ref={tree0}>
          <p className="rvtreehead"><b>Files</b><span>{only ? `${outsideViewed} of ${outsideCount} viewed` : `${viewedCount} of ${files.length} viewed`}</span></p>
          {treeBox}
        </nav>
        <section className="rvdiff" ref={measured} aria-label={place === "shots" ? "The screenshots" : "The diff"}>
          <div className="rvbar" hidden={place === "shots"}>
            <Segmented options={STYLES} value={style} onPick={pickStyle} label="Layout of the diff" />
            {current ? <span className="rvwhere mono">{walked && current === walked.file && walked.range ? `${marked(current.path).text}, step ${walked.n} is ${walked.range.start === walked.range.end ? `line ${walked.range.start}` : `lines ${walked.range.start} to ${walked.range.end}`}` : `${marked(current.path).text}, file ${currentAt + 1} of ${seen.length}`}</span> : null}
            {screens.length ? <button type="button" className="ghost rvshotsbtn" aria-keyshortcuts="S" onClick={() => toPlace("shots")}><Icon name="image" size="s15" />{`Screenshots, ${screens.length}`}<kbd>S</kbd></button> : null}
            {awayFromStep && !cited ? <button type="button" className="btn secondary rvback" aria-keyshortcuts="0" onClick={back}>{`Back to step ${walked.n}`} <kbd>0</kbd></button> : null}
          </div>
          {status}
          {cited ? <p className="rvmoved" role="status"><span>{`The diff moved to ${cited.line ? `line ${cited.line} of ` : ""}${marked(cited.file.path.split("/").pop()).text}, for the quiz.`}</span>{cited.back ? <button type="button" className="btn secondary" onClick={back}>Back <kbd>0</kbd></button> : null}</p> : null}
          {place === "shots" ? shots : null}
          <div className="rvdiffbody" hidden={place === "shots"}>
            {bars}
            <div className="rvfiles" ref={setScroller}>{list}</div>
          </div>
        </section>
        <Hints mode={mode} place={place} shots={screens.length > 0} />
        <UndoBar sender={sender} />
      </div>
    );
  }
  // A phone's step shows its lines in the Guide place, in a scroll of their own.
  const inline = (one) => (one.file && guideRoot ? (
    <DiffFile key={`${at.head}:guide:${keyOf.get(one.file)}`} task={id} file={one.file} fileKey={`guide-${keyOf.get(one.file)}`} label={marked(one.file.path).text} at={at} root={guideRoot} style="unified"
      viewed={viewedOf(one.file)} onViewed={onViewed} mark={null} onLine={() => {}} step={one.range ? one : null} guided={guidedOf(one.file)} />
  ) : null);
  let acts;
  if (place === "diff" && walked?.file) acts = backButton(`Back to step ${walked.n}${walked.range ? `, at line ${walked.range.start}` : ""}`);
  else if (place === "diff") acts = nextButton;
  else if (place === "guide" && walk.station === "quiz") acts = null;
  else if (place === "guide" && walk.station) {
    acts = <><button type="button" className="btn secondary" aria-label="Previous station" onClick={() => walkBy(-1)}><Icon name="chevron-left" size="s15" /></button>{nextStep}</>;
  } else acts = <button type="button" className="btn primary" onClick={() => toPlace("diff")}>{`Read the diff, ${files.length} ${files.length === 1 ? "file" : "files"}`}<Icon name="chevron-right" size="s15" /></button>;
  const places = screens.length ? [...PLACES, SHOTS_PLACE] : PLACES;
  return (
    <div className="review places">
      <header className="rvtop">
        <a className="back" href={`/tasks/${task.id}`} aria-label="Back to the task"><Icon name="chevron-left" size="s22" /></a>
        <Segmented options={places} value={place} onPick={toPlace} label="Places of the review" />
      </header>
      {status}
      {/* The end is a screen of its own: the guide's strip leaves it the room. */}
      {strip && place !== "send" ? <div className="rvstrip">{strip}</div> : null}
      <div className="rvplace" hidden={place !== "guide"} ref={setGuideRoot}>
        {walk.station ? guideWalk(inline) : <>{headOf(strip)}{panel}<Description read={description} order={order} onOpen={openPath} summary onAll={() => toPlace("description")} repo={task.repo} /></>}
      </div>
      <div className="rvplace" hidden={place !== "diff"} ref={setScroller}>{bars}{list}</div>
      <div className="rvplace" hidden={place !== "files"}>
        <p className="rvcount pad"><b>Files</b>{`, ${viewedCount} of ${files.length} viewed`}</p>
        {treeBox}
      </div>
      <div className="rvplace" hidden={place !== "description"}>{headOf(strip)}<Description read={description} order={order} onOpen={openPath} repo={task.repo} />{draftList}</div>
      {place === "shots" ? <div className="rvplace">{shots}</div> : null}
      {place === "send" ? <div className="rvplace rvendplace">{end}</div> : <UndoBar sender={sender} />}
      {place === "send" ? null : (
        <div className="rvacts">
          <div className="rvactsrow">
            <div className="rvquizacts" ref={setQuizFoot} />
            {acts}
          </div>
          <div className="rvactsrow minor">
            <button type="button" className="ghost" onClick={() => toPlace("send")}>{`Drafts, ${drafts.length}`}</button>
            {answer}
          </div>
        </div>
      )}
    </div>
  );
});
