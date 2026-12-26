// The Desk (DESIGN.md, Desk): what needs a person, the one next thing and Up next,
// by saved view. A wide Desk draws a table; a phone's ends with the Answer capsule.
import { memo, useEffect, useRef, useState } from "react";
import { askHeading, cardOptions, routedMark, runnerOf } from "../asks.js";
import { asked, cache, deskShownAt, refresh } from "../data.js";
import { actionNote, autopilotView, batchParts, capsuleWords, countHead, countWords, deskModel, dueParts, nextLink, noteView, onRoom, plural, rowAction, taskRepo } from "../desk.js";
import { DESK_VIEWS } from "../frame.js";
import { role } from "../icons.js";
import { droppedNote, unheardNote, unroutedNote } from "../inbox.js";
import { selecting } from "../router.js";
import { post, refuse, session, writeRefusal } from "../session.js";
import { prStack } from "../stack.js";
import { store } from "../store.js";
import { rowKey, runKey, taskHref, taskLabel, workStep } from "../tasks.js";
import { age, ago, clock, today } from "../times.js";
import { openAdd } from "../components/AddSheet.jsx";
import { Connection } from "../components/Frame.jsx";
import { Icon, StateWord, Tile } from "../components/Icon.jsx";
import { PageState, readError } from "../components/PageState.jsx";
import { PageTop, Panel } from "../components/PhonePage.jsx";
import { SavedViews } from "../components/SavedViews.jsx";
import { TaskActs } from "../components/TaskActs.jsx";
import { Markdown } from "../components/Md.jsx";
import { Linked, Time } from "../components/Text.jsx";
import { useAsks, useDesk, useQueue, useStore, useTasks, useViews } from "../hooks/useData.js";
import { useKeptFocus } from "../hooks/useKeptFocus.js";
import { useKeptScroll } from "../hooks/useKeptScroll.js";
import { useOlder } from "../hooks/useOlder.js";
import { useMinute } from "../hooks/useScreen.js";
import { AskRow, AskTableRow, CardOptions, Fold, KeyHints, OlderRow, RunnerTag, SentLine, StepFold, useListSearch } from "./Asks.jsx";
import { usePlace } from "./place.js";
import { Line1 } from "../components/Lists.jsx";
import { Hit } from "../components/TaskRows.jsx";

// What the page holds beyond the reads: the row or to-do whose action is in flight, each one's last
// refusal, and the rows leaving, as `report-9` or `todo-5`. A row folds away as the person presses,
// since the live read can drop it before the answer lands, and comes back with its refusal (DESIGN.md, Motion).
const acts = store({ rowBusy: null, rowNotices: new Map(), todoBusy: null, todoNotices: new Map(), leaving: new Set() });
const set = (part) => acts.set({ ...acts.get(), ...part });
const leaves = (key, on) => {
  const leaving = new Set(acts.get().leaving);
  if (on) leaving.add(key);
  else leaving.delete(key);
  set({ leaving });
};
// How long a row the server took stays folded while a read still lists it.
export const LEAVE_MS = 10_000;
// A row the server took stays folded until a desk read no longer lists it, or until LEAVE_MS, when it
// unfolds with `stuck`.
function leaveOnRead(key, stuck) {
  const listed = () => cache.getQueryData(["desk"])?.items.some((item) => `${item.kind}-${item.id}` === key);
  const done = () => { clearTimeout(timer); stop(); leaves(key, false); };
  const timer = setTimeout(() => { done(); stuck(); }, LEAVE_MS);
  const stop = cache.getQueryCache().subscribe(() => { if (!listed()) done(); });
  if (!listed()) done();
}
const STUCK = "The desk still lists it. Refresh, or try again.";

// Before a row folds, the focus moves to the next row that is not leaving, to the row itself when it is a
// link, else to its first control; else to the previous row's, else to the Desk heading.
const control = (row) => (row.matches("a, button") ? row : row.querySelector(".note-open, a, button"));
export function focusPast(row, heading) {
  if (!row) return null;
  const rows = [...row.parentElement.children].filter((each) => each === row || (!each.querySelector("[data-left]") && control(each)));
  const at = rows.indexOf(row);
  return noteFocus(null, at, rows.filter((each) => each !== row).map(control), heading);
}
// A leaving row leaves the Tab order too.
const useLeft = (key) => useStore(acts).leaving.has(key);
const handFocus = () => focusPast(document.activeElement?.closest(".row, tr"), document.querySelector("[aria-label=Desk] h1"))?.focus();

/** How long after a key or pointer input a look still has a person behind it. */
export const ACTIVE_MS = 5 * 60_000;
/** Whether a person is behind a look: the Desk just came into view, or an input came within ACTIVE_MS. */
export const activeLook = (cameIntoView, input, now) => cameIntoView || now - input < ACTIVE_MS;

// Records a visit as of the last desk read, which each task's and ask's changed mark counts from. A visit
// bumps the revision, so the read it starts must not send it again, unless this look is a person's and
// that one was not: only a person's look moves History's Since I looked.
let sent = { at: null, active: false };
let input = -Infinity;
async function seen(cameIntoView) {
  const at = deskShownAt();
  const active = activeLook(cameIntoView, input, Date.now());
  if (!at || (at === sent.at && (sent.active || !active)) || session.get().failed) return;
  sent = { at, active };
  // One try. A visit not recorded keeps the changed marks until the next one.
  const { status, body } = await post("/api/seen", { at, active }).catch((error) => ({ status: 0, body: { error: error.message } }));
  if (status !== 200) console.warn(`priory: could not record the visit: ${body.error || status}`);
}

/**
 * Calls `look` while `node` is on screen in a visible page: with true when it comes on screen or the
 * page turns visible, with false after each desk read that succeeds. Notes each key and pointer input
 * meanwhile, for the next look. Returns the cleanup.
 */
export function watchLooks(node, look) {
  let onScreen = false;
  const check = (cameIntoView) => { if (onScreen && document.visibilityState === "visible") look(cameIntoView); };
  const shown = () => check(true);
  const noted = () => { input = Date.now(); };
  const observer = new IntersectionObserver(([entry]) => { onScreen = entry.isIntersecting; check(true); });
  observer.observe(node);
  const listens = [["visibilitychange", shown], ["pointerdown", noted], ["keydown", noted]];
  for (const [name, listener] of listens) document.addEventListener(name, listener);
  const unsubscribe = cache.getQueryCache().subscribe((event) => {
    if (event.type === "updated" && event.action.type === "success" && event.query.queryKey[0] === "desk") check(false);
  });
  return () => {
    observer.disconnect();
    for (const [name, listener] of listens) document.removeEventListener(name, listener);
    unsubscribe();
  };
}

/** The saved view of the Desk on screen. */
export const deskViewOf = (search) => {
  const name = new URLSearchParams(search).get("view");
  return DESK_VIEWS.includes(name) ? name : "needs";
};

// The Desk's four listings, and whether all of them are read.
function useDeskData() {
  const wanted = useStore(asked);
  const desk = useDesk();
  const asks = useAsks(wanted);
  const queue = useQueue();
  const tasks = useTasks(wanted);
  const results = [desk, asks, queue, tasks];
  if (results.some((result) => !result.data)) return { results };
  const data = { desk: desk.data, asks: asks.data.asks, queue: queue.data, tasks: tasks.data.tasks };
  return { results, data, model: deskModel(data, ago), olderTasks: tasks.data.older };
}

// "3 PRs" for a task with a stack of two or more. The queue and desk carry no stacks; the tasks listing does.
const PrsTag = ({ task, id = task.id, tasks }) => {
  const { label } = prStack(task.stack ?? tasks.find((each) => each.id === id)?.stack);
  return label ? <span className="tag">{label}</span> : null;
};

// Read on a report and Release on a held task, the twins of `priory inbox read` and `priory release`.
export async function rowAct(item, revision) {
  const action = rowAction(item, revision);
  const id = `${item.kind}-${item.id}`;
  handFocus();
  set({ rowBusy: id });
  leaves(id, true);
  let reply;
  try {
    reply = await post(action.path, action.body);
  } catch {
    reply = { status: 0, body: { error: "the connection dropped" } };
  }
  const { status, body } = reply;
  if (status === 401) {
    set({ rowBusy: null });
    leaves(id, false);
    return refuse();
  }
  const rowNotices = new Map(acts.get().rowNotices);
  if (status === 200) rowNotices.delete(id);
  else rowNotices.set(id, actionNote(action.label, status, body));
  set({ rowBusy: null, rowNotices });
  if (status === 200) leaveOnRead(id, () => set({ rowNotices: new Map(acts.get().rowNotices).set(id, STUCK) }));
  else leaves(id, false);
  // A Read that succeeds closes its note's modal at once: on a view-only machine the row leaves a tick later.
  const open = opened.get();
  if (status === 200 && item.kind === "report" && open?.id === item.id) opened.set({ gone: open.from });
  await refresh();
}

const RowActs = memo(function RowActs({ item, revision, prefix = "" }) {
  const { rowBusy, rowNotices, leaving } = useStore(acts);
  const { failed } = useStore(session);
  const action = rowAction(item, revision);
  const id = `${item.kind}-${item.id}`;
  // A cached desk has no revision yet: Release waits for the live read, or it would skip the 409 check.
  const left = leaving.has(id);
  const busy = rowBusy !== null || left || Boolean(failed) || Object.values(action.body).includes(undefined);
  const pending = rowBusy === id;
  const notice = rowNotices.get(id);
  return (
    <>
      <span className="task-acts"><button type="button" id={`${prefix}row-${id}`} className="btn secondary act" aria-disabled={busy ? "true" : "false"} aria-busy={pending ? "true" : undefined} data-left={left ? "" : undefined} onClick={() => { if (!busy) rowAct(item, revision); }}>{pending ? action.pending : action.label}</button></span>
      {notice ? <p className="note acts-note" role="status">{notice}</p> : null}
    </>
  );
});

export async function markDone(id) {
  handFocus();
  set({ todoBusy: id });
  leaves(`todo-${id}`, true);
  let reply;
  try {
    reply = await post(`/api/todos/${id}/done`, {});
  } catch {
    reply = { status: 0, body: { error: "the connection dropped" } };
  }
  const { status, body } = reply;
  if (status === 401) {
    set({ todoBusy: null });
    leaves(`todo-${id}`, false);
    return refuse();
  }
  const todoNotices = new Map(acts.get().todoNotices);
  if (status === 200) todoNotices.delete(id);
  else todoNotices.set(id, status === 503 ? "Could not send: no priory daemon runs beside this server. Start priory daemon, then send again."
    : status === 504 || status === 0 ? "The daemon may have applied this but did not confirm it. Check the desk before you send again."
      : `Could not mark it done: ${body.error || `the server answered ${status}`}.`);
  set({ todoBusy: null, todoNotices });
  if (status === 200) leaveOnRead(`todo-${id}`, () => set({ todoNotices: new Map(acts.get().todoNotices).set(id, STUCK) }));
  else leaves(`todo-${id}`, false);
  await refresh();
}

// `place` keeps the next thing card's button apart from the row's, so focus returns to the one tapped.
const TodoDone = memo(function TodoDone({ id, place = "row", prefix = "" }) {
  const { todoBusy, todoNotices, leaving } = useStore(acts);
  const { failed } = useStore(session);
  const left = leaving.has(`todo-${id}`);
  const busy = todoBusy !== null || left || Boolean(failed);
  const notice = todoNotices.get(id);
  return (
    <>
      <span className="task-acts"><button type="button" id={`${prefix}todo-${place}-${id}`} className="btn secondary act" aria-disabled={busy ? "true" : "false"} aria-busy={todoBusy === id ? "true" : undefined} data-left={left ? "" : undefined} onClick={() => { if (!busy) markDone(id); }}>Done</button></span>
      {notice ? <p className="note acts-note" role="status">{notice}</p> : null}
    </>
  );
});

// Autopilot's off (DESIGN.md, Desk): the window it turned off, whether it is in flight, why no other
// runner was told, and why the last one did not go.
const pilot = store({ window: null, sending: false, untold: null, notice: null });

async function turnOff(window) {
  const focused = document.activeElement?.id === "autopilot-off";
  pilot.set({ ...pilot.get(), sending: true, notice: null });
  let reply;
  try {
    reply = await post("/api/autopilot/off", {});
  } catch {
    reply = { status: 0, body: {} };
  }
  const { status, body } = reply;
  if (status === 401) {
    pilot.set({ window: null, sending: false, untold: null, notice: null });
    return refuse();
  }
  pilot.set(status === 200 ? { window, sending: false, untold: body.untold ?? null, notice: null }
    : { ...pilot.get(), sending: false, notice: writeRefusal(status, body) });
  await refresh();
  // The banner goes with the window: hand focus to the Desk's heading rather than the page body.
  if (focused && !document.getElementById("autopilot-off")) document.querySelector('[aria-label="Desk"] h1')?.focus();
}

const Autopilot = memo(function Autopilot({ autopilot }) {
  const off = useStore(pilot);
  const failed = Boolean(useStore(session).failed);
  const readAt = useDesk().dataUpdatedAt;
  const view = autopilotView(autopilot, off, failed && readAt ? new Date(readAt).toISOString() : null, { clock, ago });
  if (!view) return null;
  return (
    <div className="banner pilot" role="status"><Icon name="bot" size="s20" /><div><span className={view.error ? "t-danger" : undefined}>{view.words}</span><br />
      <button type="button" id="autopilot-off" className="btn secondary" aria-disabled={view.busy ? "true" : "false"} onClick={() => { if (!view.busy) turnOff(autopilot?.window ?? off.window); }}>{view.label}</button>
      {off.notice ? <p className="note acts-note" role="status">{off.notice}</p> : null}</div></div>
  );
});

// A to-do's text with its due time in local time; the `<time>` keeps the UTC time (DESIGN.md, Copy).
const TodoText = ({ item }) => {
  const due = dueParts(item.what, now());
  return due ? <><Linked text={`${due.text}, due `} /><Time iso={due.iso} text={due.label} /></> : <Linked text={item.what} />;
};

// The time a draw compares due times with; useMinute draws the Desk again each minute.
const now = () => Date.now();

const stoppedKind = (item) => ["blocked", "failed"].includes(item.kind);

// The actions of a waiting item, or null when it has none.
function itemActs(item, revision, prefix) {
  if (stoppedKind(item)) return <TaskActs task={item.task} state={item.kind} revision={revision} prefix={prefix} />;
  return rowAction(item, revision) ? <RowActs item={item} revision={revision} prefix={prefix} /> : null;
}

// The note a Notes row opens, by inbox seq, and the title that opened it, which takes the focus back.
// Once read, `gone` is that title, which the focus skips.
const opened = store(null);
export const openNote = (item, from) => opened.set({ id: item.id, from });
// A click anywhere on a note's row opens it, as on an ask's row; Read and the key's link act on their own,
// and a click that ends a text selection opens nothing.
export const noteClick = (item) => (event) => {
  if (selecting() || event.currentTarget.querySelector("[data-left]")) return;
  const title = event.currentTarget.querySelector(".note-open");
  const on = event.target.closest("a, button, details");
  if (!on || on === title) openNote(item, title);
};
// Where the focus goes once a note closes: its opener, else the note now in its place, else the Desk heading.
export const noteFocus = (from, at, rows, heading) => (from?.isConnected ? from : rows[Math.min(at, rows.length - 1)] ?? heading);

// A note's task key, or its source, and its runner, for its row and its modal.
const NoteFrom = ({ item, note, Key = item.task ? "a" : "span" }) => <>{note.key ? <Key className="mono" href={item.task && `/tasks/${item.task}`}><Hit text={taskLabel(note.key)} breaks /></Key> : null}
  {note.runner ? <span>{`on ${note.runner}`}</span> : null}{note.from ? <span>{note.from}</span> : null}</>;

// The title a note's row shows on one line; its click, or Enter on it, reaches the row's noteClick.
const NoteTitle = ({ note }) => <button type="button" className="note-open" aria-haspopup="dialog">{note.title}</button>;

const NoteRow = memo(function NoteRow({ item, revision }) {
  const note = noteView(item);
  return (
    // oxlint-disable-next-line jsx-a11y/click-events-have-key-events, jsx-a11y/no-static-element-interactions -- Enter on the title opens it
    <div className="row note-row" inert={useLeft(`report-${item.id}`)} onClick={noteClick(item)}>
      <Tile state="queued" />
      <Line1 age={<span className="age"><Time iso={item.since} /></span>}><NoteFrom item={item} note={note} /><span>note</span></Line1>
      <span className="l2"><NoteTitle note={note} /></span>{itemActs(item, revision, "")}</div>
  );
});

// The note open (DESIGN.md, Desk): its whole text as markdown, Open task and Read. It closes once its
// Read succeeds, or once the note leaves the desk, read anywhere else.
const NoteSheet = memo(function NoteSheet({ reports, revision, tasks }) {
  const open = useStore(opened);
  const dialog = useRef(null);
  const found = reports.findIndex((report) => report.id === open?.id);
  const live = reports[found];
  // The open note's place, kept once it leaves, so the note after it takes the focus. The note itself
  // stays drawn while the sheet closes, so it does not empty as it goes down.
  const at = useRef(0);
  const [kept, keep] = useState(null);
  if (live && live !== kept) keep(live);
  const item = live ?? kept;
  useEffect(() => {
    const sheet = dialog.current;
    if (live) at.current = found;
    if (live && !sheet.open) sheet.showModal();
    if (!live && sheet.open) sheet.close();
  });
  // A tap on the scrim, outside the sheet's box, closes it; closing hands focus back to the row.
  const closed = () => {
    opened.set(null);
    noteFocus(open?.from, at.current, [...document.querySelectorAll(".note-open")].filter((title) => title !== open?.gone), document.querySelector("[aria-label=Desk] h1"))?.focus();
  };
  const note = item ? noteView(item) : null;
  return (
    // oxlint-disable-next-line jsx-a11y/click-events-have-key-events, jsx-a11y/no-noninteractive-element-interactions -- Esc and Close do the same by keyboard
    <dialog ref={dialog} className="sheet note-sheet" aria-labelledby="note-title" onClose={closed} onClick={(event) => { if (event.target === dialog.current) dialog.current.close(); }}>{note ? <>
      <div className="shead"><h2 id="note-title">{note.title}</h2><button type="button" className="ghost" aria-label="Close" onClick={() => dialog.current.close()}><Icon name="x" size="s20" /></button></div>
      <p className="l1"><NoteFrom item={item} note={note} /><Time iso={item.since} /></p>
      <div className="note-body"><Markdown text={note.text} repo={taskRepo(tasks, item.task)} /></div>
      <div className="acts">{item.task ? <a className="btn secondary" href={`/tasks/${item.task}`}>Open task</a> : null}<RowActs item={item} revision={revision} prefix="note-" /></div></> : null}</dialog>
  );
});

export const ItemRow = memo(function ItemRow({ item, tasks, revision }) {
  const left = useLeft(`${item.kind}-${item.id}`);
  if (item.kind === "memories") return <MemoriesRow item={item} />;
  // An uncertain command, like an uncertain prompt, waits on a person to check what happened.
  const kind = ["prompt", "command"].includes(item.kind) ? "prompt" : ["blocked", "failed", "held", "batch"].includes(item.kind) ? item.kind : "queued";
  const key = item.kind === "batch" ? <a className="mono" href={`/batches/${item.id}`}>{taskLabel(item.key)}</a>
    : stoppedKind(item) ? <a className="mono" href={`/tasks/${item.task}`} title={`task ${item.task}`}>{taskLabel(item.key)}</a> : <span className="mono">{taskLabel(item.key)}</span>;
  const { line, next } = item.kind === "batch" ? batchParts(item.what) : { line: item.what, next: null };
  const repo = taskRepo(tasks, item.task);
  return (
    <div className="row" inert={left}>
      <Tile state={kind} />
      <Line1 age={<span className="age"><Time iso={item.since} /></span>}>{key}<span>{item.step || ""}</span><span>{item.kind}</span>{item.task && item.kind !== "batch" ? <PrsTag task={{}} id={item.task} tasks={tasks} /> : null}</Line1>
      <span className={`l2 r t-${role(kind)}`}><Linked text={line} repo={repo} /></span>{next ? <span className="l3"><Linked text={next} repo={repo} /></span> : null}
      {itemActs(item, revision, "")}</div>
  );
});

// The one row of every memory candidate that waits, which opens their review list.
const MemoriesRow = memo(function MemoriesRow({ item }) {
  const count = item.candidates?.length ?? 0;
  return (
    <a className="row" href="/memories">
      <Tile state="memories" />
      <Line1 age={<span className="age"><Time iso={item.since} /></span>}><span>memories</span><span>{plural(count, "candidate")}</span></Line1>
      <span className="l2 r">{(item.candidates || []).map((candidate) => candidate.name).join(", ")}</span>
      <span className="l3"><span>Accept or drop each before other tasks get it</span></span>
      <span className="chev"><Icon name="chevron-right" size="s15" /></span></a>
  );
});

const TodoRow = memo(function TodoRow({ item }) {
  return (
    <div className="row" inert={useLeft(`todo-${item.id}`)}>
      <Tile state="todo" />
      <Line1 age={<span className="age"><Time iso={item.since} /></span>}><span>to-do</span></Line1>
      <span className="l2 r"><TodoText item={item} /></span><TodoDone id={item.id} /></div>
  );
});

// An asleep task with what each of its open waits waits on, and since when.
const AsleepRow = memo(function AsleepRow({ task, tasks }) {
  const waits = (task.waits || []).map((wait) => `${wait.kind} ${wait.on}, ${age(wait.since)}`).join("; ");
  return (
    <a className="row" href={taskHref(task.id, task.key, task.runner)}>
      <Tile state="asleep" />
      <Line1 age={<span className="age"><Time iso={task.since} /></span>}><span className="mono">{taskLabel(task.key)}</span><span>{workStep(task)}</span><span>asleep</span><PrsTag task={task} tasks={tasks} /></Line1>
      <span className="l2 r">{task.title || task.lane || ""}</span>
      <span className="l3"><span>{waits ? `Waits on ${waits}` : "Waits on an ask"}</span></span>
      <span className="chev"><Icon name="chevron-right" size="s15" /></span></a>
  );
});

const TaskRow = memo(function TaskRow({ task, tasks }) {
  return (
    <div className="row">
      <Tile state={task.state} />
      <Line1 age={<span className="age"><Time iso={task.since} /></span>}><span className="mono">{taskLabel(task.key)}</span><span>{workStep(task)}</span><span>{task.state}</span><PrsTag task={task} tasks={tasks} /></Line1>
      <span className={`l2 r ${task.reason ? `t-${role(task.state)}` : ""}`}><Linked text={task.reason || task.tldr || task.title || task.lane || ""} repo={task.repo} /></span></div>
  );
});

const RunRow = memo(function RunRow({ run }) {
  return (
    <div className="row">
      <Tile state="running" />
      <Line1 age={<span className="age"><Time iso={run.started} /></span>}><span className="mono">{taskLabel(run.key)}</span><span>{run.step}</span><span>running</span></Line1>
      <span className="l2 r">{`${run.agent}, run ${run.run}${run.runner && run.task == null ? ` on ${run.runner}` : ""}`}</span></div>
  );
});

const Empty = ({ children }) => <p className="empty">{children}</p>;

// Up next: the next three runs, and the queue that holds them.
// A person who sees it on a live desk has looked at the desk: that records the visit.
const UpNext = memo(function UpNext({ upNext, live }) {
  const next = (upNext || []).slice(0, 3);
  const heading = useRef(null);
  const failed = useStore(session).failed;
  useEffect(() => {
    const node = heading.current;
    if (!node || !live || failed || typeof IntersectionObserver === "undefined") return;
    return watchLooks(node, seen);
  }, [live, failed]);
  const when = (run) => {
    if (run.kind === "queued") return onRoom(run) ? "now, when a runner has room" : "now";
    const time = clock(run.at);
    return today(run.at) ? time : `${time} ${new Date(run.at).toLocaleDateString("en", { weekday: "short" })}`;
  };
  const what = (run) => <><span className="mono">{run.key ? taskLabel(run.key) : run.trigger}</span>{` ${run.why}`}</>;
  const link = <a className="open" href="/queue">Open the queue</a>;
  return (
    <>
      <div className="sec" ref={heading}>Up next<span>next 3 runs</span></div>
      {next.length
        ? <div className="strip"><ol>{next.map((run, at) => <li key={at}><Time iso={run.at} text={when(run)} />{run.task ? <a href={`/tasks/${run.task}`} title={`task ${run.task}`}>{what(run)}</a> : <span>{what(run)}</span>}</li>)}</ol>{link}</div>
        : <><p className="empty">Nothing is queued or scheduled to run next.</p>{link}</>}
    </>
  );
});

// The fifth column's content, again under the question: CSS shows it when that column folds.
const review = <span className="task-acts"><a className="btn secondary act" href="/memories">Review</a></span>;

const DeskTable = memo(function DeskTable({ model, tasks, revision, selected }) {
  const { leaving } = useStore(acts);
  if (!model.open.length && !model.stopped.length && !model.todos.length && !model.waiting.length && !model.reports.length) return null;
  const itemLine = (item, className) => {
    if (item.kind === "memories") {
      return (
        <tr key={`${item.kind}-${item.id}`}>
          <td><StateWord state="memories" /></td><td className="mono">{""}</td><td>{""}</td><td className="q full"><span>{`${plural(item.candidates?.length ?? 0, "memory candidate")}: ${(item.candidates || []).map((candidate) => candidate.name).join(", ")}`}</span><Fold>{review}</Fold></td>
          <td className="recw">{review}</td><td className="r"><Time iso={item.since} /></td></tr>
      );
    }
    const repo = taskRepo(tasks, item.task);
    const note = item.kind === "report" && noteView(item);
    return (
      <tr key={`${item.kind}-${item.id}`} className={note ? "note-row" : className} inert={leaving.has(`${item.kind}-${item.id}`)} onClick={note ? noteClick(item) : undefined}>
        <td><StateWord state={item.kind} /></td><td className="mono">{note ? <NoteFrom item={item} note={note} /> : item.kind === "batch" ? <a href={`/batches/${item.id}`}><Hit text={taskLabel(item.key)} breaks /></a> : stoppedKind(item) ? <a href={`/tasks/${item.task}`} title={`task ${item.task}`}><Hit text={taskLabel(item.key)} breaks /></a> : <Hit text={taskLabel(item.key)} breaks />}<StepFold step={item.step} /></td><td className="wf">{item.step || ""}</td>
        <td className={`q full t-${role(item.kind)}`}>{note ? <NoteTitle note={note} /> : <>{item.task ? <PrsTag task={{}} id={item.task} tasks={tasks} /> : null}<span><Linked text={item.what} repo={repo} /></span></>}<Fold>{itemActs(item, revision, "fold-")}</Fold></td><td className="recw">{itemActs(item, revision, "")}</td><td className="r"><Time iso={item.since} /></td></tr>
    );
  };
  const todoLine = (item) => (
    <tr key={`todo-${item.id}`} inert={leaving.has(`todo-${item.id}`)}>
      <td><StateWord state="todo" /></td><td className="mono">{""}</td><td>{""}</td><td className="q full"><span><TodoText item={item} /></span><Fold><TodoDone id={item.id} prefix="fold-" /></Fold></td><td className="recw"><TodoDone id={item.id} /></td><td className="r"><Time iso={item.since} /></td></tr>
  );
  const group = (title, count) => <tr key={title} className="grp"><td colSpan="6">{title}<span>{count}</span></td></tr>;
  return (
    <table className="tbl asks">
      <thead><tr><th>State</th><th>Task</th><th>Step</th><th>Waits on you</th><th>Recommends</th><th className="r">Age</th></tr></thead>
      <tbody>{model.open.map((ask) => <AskTableRow key={ask.id} ask={ask} selected={selected} />)}
        {model.reports.length ? [group("Notes", model.reports.length), ...model.reports.map((item) => itemLine(item))] : null}
        {model.stopped.length ? [group("Stopped", model.stopped.length), ...model.stopped.map((item) => itemLine(item))] : null}
        {model.todos.length ? [group("To-dos", model.todos.length), ...model.todos.map(todoLine)] : null}
        {model.waiting.length ? [group("Also waiting", model.other.length), ...model.waiting.map((item) => item.kind === "planned" ? <PlannedLines key={`planned-${item.id}`} chain={item} line={itemLine} /> : itemLine(item))] : null}
      </tbody></table>
  );
});

// A chain of planned holds (DESIGN.md, Desk): one line that asks for nothing, which opens to its
// held rows and their Release buttons.
export const PlannedRow = memo(function PlannedRow({ chain, tasks, revision }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" className="row one calm planned" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Tile state="planned" /><span>{chain.line}</span><span className="num">{chain.items.length}</span><span className="chev"><Icon name={open ? "chevron-up" : "chevron-down"} size="s15" /></span></button>
      {open ? <div className="planned-held">{chain.items.map((item) => <ItemRow key={`${item.kind}-${item.id}`} item={item} tasks={tasks} revision={revision} />)}</div> : null}
    </>
  );
});

const PlannedLines = memo(function PlannedLines({ chain, line }) {
  const [open, setOpen] = useState(false);
  const toggle = (prefix) => <span className="task-acts"><button type="button" id={`${prefix}planned-${chain.id}`} className="btn secondary act" aria-expanded={open} onClick={() => setOpen(!open)}>{open ? "Hide tasks" : `Show ${plural(chain.items.length, "task")}`}</button></span>;
  return (
    <>
      <tr className="planned">
        <td><StateWord state="planned" /></td><td className="mono">{chain.task ? <a href={`/tasks/${chain.task}`} title={`task ${chain.task}`}><Hit text={chain.root} breaks /></a> : <Hit text={chain.root} breaks />}</td><td>{""}</td>
        <td className="q full t-hold"><span>{`${chain.line}. None needs you yet.`}</span><Fold>{toggle("fold-")}</Fold></td><td className="recw">{toggle("")}</td><td className="r"><Time iso={chain.since} /></td></tr>
      {open ? chain.items.map((item) => line(item, "planned-held")) : null}
    </>
  );
});

const CountRow = ({ href, state, text, n }) => <a className="row one calm" href={href}><Tile state={state} /><span>{text}</span><span className="num">{n}</span><span className="chev"><Icon name="chevron-right" size="s15" /></span></a>;

function NeedsMe({ model, data, wide, selected }) {
  const { desk, tasks } = data;
  const counts = desk.counts ?? {};
  const unrouted = unroutedNote(counts.unrouted);
  const unheard = unheardNote(counts.unheard);
  const dropped = droppedNote(counts.dropped);
  return (
    <>
      {!model.open.length ? <Empty>No open asks. Agents ask here when they need you.</Empty> : null}
      {wide ? <DeskTable model={model} tasks={tasks} revision={desk.revision} selected={selected} /> : (
        <>
          {model.open.length ? <><div className="sec">Asks<span>oldest first</span></div>{model.open.map((ask) => <AskRow key={ask.id} ask={ask} current={String(ask.id) === selected} />)}</> : null}
          {model.reports.length ? <><div className="sec">Notes<span>{model.reports.length}</span></div>{model.reports.map((item) => <NoteRow key={`${item.kind}-${item.id}`} item={item} revision={desk.revision} />)}</> : null}
          {model.stopped.length ? <><div className="sec">Stopped<span>{model.stopped.length}</span></div>{model.stopped.map((item) => <ItemRow key={`${item.kind}-${item.id}`} item={item} tasks={tasks} revision={desk.revision} />)}</> : null}
          {model.todos.length ? <><div className="sec">To-dos<span>{model.todos.length}</span></div>{model.todos.map((item) => <TodoRow key={item.id} item={item} />)}</> : null}
          {model.waiting.length ? <><div className="sec">Also waiting<span>{model.other.length}</span></div>{model.waiting.map((item) => item.kind === "planned" ? <PlannedRow key={`planned-${item.id}`} chain={item} tasks={tasks} revision={desk.revision} /> : <ItemRow key={`${item.kind}-${item.id}`} item={item} tasks={tasks} revision={desk.revision} />)}</> : null}
        </>
      )}
      <NoteSheet reports={model.reports} revision={desk.revision} tasks={tasks} />
      <UpNext upNext={model.upNext} live={desk.revision !== undefined} />
      {model.asleep ? <><div className="sec" /><a className="row one" href="/?view=asleep"><Tile state="asleep" /><span>{`${plural(model.asleep, "task")} asleep on waits`}</span><span className="num">{model.asleep}</span><span className="chev"><Icon name="chevron-right" size="s15" /></span></a></> : null}
      {unrouted ? <CountRow href="/history?kind=unrouted" state="queued" text={unrouted} n={counts.unrouted} /> : null}
      {unheard ? <CountRow href="/history?kind=unrouted#unheard" state="asleep" text={unheard} n={counts.unheard} /> : null}
      {dropped ? <CountRow href="/history?kind=unrouted#dropped" state="dropped" text={dropped} n={counts.dropped} /> : null}
    </>
  );
}

// " settled" once a view has drawn for a second: a row it draws after that is new and washes in
// (DESIGN.md, Motion). A first draw, a page change or another view washes nothing.
function useSettled(view) {
  const [settled, settle] = useState(null);
  useEffect(() => {
    const timer = setTimeout(settle, 1000, view);
    return () => clearTimeout(timer);
  }, [view]);
  return settled === view ? " settled" : "";
}

// The Desk's parts above and in its scroll: the views, the banners and the rows of the view on screen.
function useDeskBody({ model, data, olderTasks }, wide) {
  useMinute();
  const search = useListSearch();
  const { at } = usePlace();
  const current = deskViewOf(search);
  useOlder("tasks", current === "all");
  useOlder("asks", Boolean(at.ask));
  const views = (
    <SavedViews base="/" views={[
      { key: "needs", label: "Needs me", count: model.needs, on: current === "needs" },
      { key: "running", label: "Running", count: model.running.length, on: current === "running" },
      ...(wide ? [{ key: "queue", label: "Queue", count: model.queue.length, on: current === "queue" }] : []),
      { key: "asleep", label: "Asleep", count: model.asleep, on: current === "asleep" },
      { key: "all", label: "All", count: wide ? model.tasks.length + olderTasks : null, on: current === "all" },
    ]} />
  );
  const banner = [<Autopilot key="autopilot" autopilot={data.desk.autopilot} />, ...model.banners.map(({ text, icon, intake }) => <div key={text} className="banner" role="status" id={intake ? "intake" : undefined}><Icon name={icon} size="s20" /><span>{text}</span></div>)];
  const { tasks } = data;
  let rows;
  if (current === "running") rows = model.running.length ? model.running.map((run) => <RunRow key={runKey(run)} run={run} />) : <Empty>No run is live. Runs show here while an agent works.</Empty>;
  else if (current === "queue") rows = model.queue.length ? model.queue.map((task) => <TaskRow key={rowKey(task)} task={task} tasks={tasks} />) : <Empty>The queue is empty. A task waits here for its turn; see <code>priory queue</code>.</Empty>;
  else if (current === "asleep") rows = model.asleepTasks.length ? model.asleepTasks.map((task) => <AsleepRow key={rowKey(task)} task={task} tasks={tasks} />) : <Empty>No task is asleep. A task sleeps here while it waits on an event.</Empty>;
  else if (current === "all") rows = model.tasks.length || olderTasks ? [...model.tasks.map((task) => <TaskRow key={rowKey(task)} task={task} tasks={tasks} />), <OlderRow key="older" listing="tasks" count={olderTasks} wide={false} />] : <Empty>No tasks yet. Add one with the + button, or run <code>priory add</code>.</Empty>;
  else rows = <NeedsMe model={model} data={data} wide={wide} selected={at.ask} />;
  return { views, banner, rows, current, search, settled: useSettled(search) };
}

const CountWords = ({ model }) => countWords({ oldest: model.open[0] ? age(model.open[0].since) : null, stopped: model.stopped.length, todos: model.todos.length, reports: model.reports.length, other: model.other.length });

// The one next thing (DESIGN.md, Desk): the desk's `next`, an alarm or the ask that ranks first, and why.
// An ask of up to 4 options, with no command or plan to read, shows them; any other keeps Answer….
const NextCard = memo(function NextCard({ model, data }) {
  const item = model.next;
  if (!item) return null;
  const ask = item.kind === "ask" ? data.asks.find((each) => String(each.id) === String(item.id)) : null;
  const task = data.tasks.find((each) => each.id === item.task);
  const text = ask ? askHeading(ask) : ["blocked", "failed"].includes(item.kind) && task?.reason ? task.reason : item.what;
  const kind = ["prompt", "command"].includes(item.kind) ? "prompt" : item.kind === "report" ? "lost" : item.kind;
  const href = nextLink(item);
  const verb = ask ? "Answer…" : href?.startsWith("#") ? "See the banner" : "Open task";
  const repo = ask?.repo || task?.repo;
  return (
    <section className="next" aria-label="The next thing"><Line1 as="p" age={<span className="age"><Time iso={item.since} /></span>}><Tile state={kind} size="sm" /><span className="mono">{taskLabel(item.key)}</span><span>{item.step || ""}</span></Line1>
      <p className="q">{item.kind === "todo" ? <TodoText item={item} /> : <Linked text={text} repo={repo} />}</p>{ask && routedMark(ask) ? <p className="why t-live">{routedMark(ask)}</p> : null}{runnerOf(ask) ? <p className="why"><RunnerTag ask={ask} />{" "}<SentLine ask={ask} /></p> : null}<p className={`why t-${role(kind)}`}><Linked text={item.why} repo={repo} /></p>
      {ask?.recommendation ? <p className="rec"><Icon name="corner-down-right" size="s15" /><span>{ask.recommendation}</span></p> : null}
      {item.kind === "todo" ? <TodoDone id={item.id} place="next" /> : ask && cardOptions(ask) ? <CardOptions ask={ask} /> : href ? <a className={`btn ${ask ? "primary" : "secondary"}`} href={href}>{verb}</a> : null}</section>
  );
});

// On a phone the Add button sits beside the capsule, or alone where the capsule hides.
const Capsule = memo(function Capsule({ model, current }) {
  const n = model.open.length;
  const words = capsuleWords(n, Boolean(useStore(session).failed));
  return (
    <><div className="fade" /><div className="dock">{n && current === "needs" ? <a className={`capsule ${words.off ? "off" : ""}`} href={`/asks/${model.first.id}`}><Icon name={words.icon} size="s20" />{words.text}</a> : null}
      <button type="button" className="fab" data-action="add-open" aria-label="Add a task" aria-keyshortcuts="N" aria-haspopup="dialog" onClick={openAdd}><Icon name="plus" size="s20" /></button></div></>
  );
});

const Head = ({ model }) => {
  const head = countHead(model.open.length);
  return <>{head.n ? <span className="n num">{head.n}</span> : null}<span className="w">{head.words}<span><CountWords model={model} /></span></span></>;
};

// The Desk on a phone, and in each theme's preview, which has no capsule.
const DeskPhone = memo(function DeskPhone({ read, preview }) {
  const factory = useViews().data?.factory;
  const { views, banner, rows, current, search, settled } = useDeskBody(read, false);
  const scroll = useKeptScroll(`desk phone ${preview} ${search}`);
  const { model } = read;
  return (
    <>
      <div className="top"><span className="fac">{factory}</span><Connection /></div>
      <div className="panel" role="region" aria-label="Desk"><h1 className="sr" tabIndex={-1}>Desk</h1><div className={`scroll${preview ? "" : " desk-end"}${settled}`} ref={scroll}>
        <div className={`count ${countHead(model.open.length).n ? "" : "quiet"}`}><Head model={model} /></div>
        <NextCard model={model} data={read.data} />{views}{banner}{rows}</div>{preview ? null : <Capsule model={model} current={current} />}</div>
    </>
  );
});

/** The Desk beside other panels. */
export const DeskList = memo(function DeskList() {
  const read = useDeskData();
  if (!read.data) return <div className="list" role="region" aria-label="Desk"><div className="lhead"><h1 tabIndex={-1}>Desk</h1></div><PageState what="the desk" error={readError(read.results)} desk /></div>;
  return <DeskListBody read={read} />;
});

const DeskListBody = memo(function DeskListBody({ read }) {
  const wide = usePlace().size === "wide";
  const body = useDeskBody(read, wide);
  const scroll = useKeptScroll(`desk list ${body.search}`);
  const part = useRef(null);
  useKeptFocus(part);
  const { model } = read;
  return (
    <div className="list" role="region" aria-label="Desk" ref={part}><div className="lhead"><h1 tabIndex={-1}>Desk</h1>
      <span className="cnt"><Head model={model} /></span></div>
      <NextCard model={model} data={read.data} />{body.views}{body.banner}<div className={`scroll${body.settled}`} ref={scroll}>{body.rows}</div>{wide ? <KeyHints /> : null}</div>
  );
});

/** The Desk alone on a phone. */
export const DeskPage = memo(function DeskPage() {
  const read = useDeskData();
  if (!read.data) return <div className="flat"><PageTop title="Desk" /><Panel label="Desk"><PageState what="the desk" error={readError(read.results)} desk /></Panel></div>;
  return <div className="flat"><DeskPhone read={read} preview={false} /></div>;
});

/** The Desk drawn small under a theme in Settings, once its listings are read. */
export const DeskPreview = memo(function DeskPreview() {
  const read = useDeskData();
  return <div>{read.data ? <DeskPhone read={read} preview /> : null}</div>;
});

