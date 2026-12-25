// Queue (DESIGN.md, Queue panel): collapsible sections of the live runs, the waiting tasks by band in
// admission order with why each waits and a Move menu, Up next, the held tasks and the last day's ends.
import { Fragment, memo, useEffect } from "react";
import { refresh } from "../data.js";
import { actionNote, onRoom } from "../desk.js";
import { searchOf } from "../frame.js";
import { QUEUE_SECTIONS, closedSections, idleText, keepClosed, laneCap, moveOptions, noneWaitText, queueBands, waitReason } from "../queue.js";
import { go } from "../router.js";
import { runHref } from "../runs.js";
import { post, refuse } from "../session.js";
import { store } from "../store.js";
import { elsewhere, rowKey, runKey, taskHref, taskLabel } from "../tasks.js";
import { ago, clock, today } from "../times.js";
import { Icon, StateWord, Tile } from "../components/Icon.jsx";
import { Line1, RowsList, RowsPage } from "../components/Lists.jsx";
import { PageState } from "../components/PageState.jsx";
import { Hit, TaskListRow } from "../components/TaskRows.jsx";
import { Time } from "../components/Text.jsx";
import { useQueue, useStore, useTasks } from "../hooks/useData.js";
import { usePlace } from "./place.js";

// The task whose Move is in flight, each task's last Move refusal, and the task whose Move menu is
// open. A rotation swaps the List for the Page, so they live here.
export const moving = store({ busy: null, notices: new Map(), open: null });
const change = (part) => moving.set({ ...moving.get(), ...part });

/** Sends one Move option of a task, as `priory move --expected`; a refusal shows under the row. */
export async function moveTask(task, option) {
  if (moving.get().busy !== null) return;
  change({ busy: task.id });
  let reply;
  try {
    reply = await post(`/api/tasks/${task.id}/move`, option.body);
  } catch {
    reply = { status: 0, body: { error: "the connection dropped" } };
  }
  const { status, body } = reply;
  const notices = new Map(moving.get().notices);
  if (status === 401) {
    change({ busy: null, open: null });
    return refuse();
  }
  if (status === 200) notices.delete(task.id);
  else notices.set(task.id, actionNote("Move", status, body));
  change({ busy: null, open: null, notices });
  document.getElementById(`move-${task.id}`)?.focus();
  refresh();
}

/** Esc closes an open Move menu and gives its button the focus. */
export function queueKey(event) {
  const menu = event.key === "Escape" && document.querySelector("details.move[open]");
  if (!menu) return false;
  change({ open: null });
  menu.querySelector("summary").focus();
  return true;
}

const MoveMenu = memo(function MoveMenu({ task, bands, queue }) {
  const { busy, open } = useStore(moving);
  const options = moveOptions(task, bands, queue.bands, queue.revision);
  const toggle = (event) => {
    if (event.currentTarget.open) change({ open: task.id });
    else if (moving.get().open === task.id) change({ open: null });
  };
  return (
    <details className="move" data-move={task.id} open={open === task.id} onToggle={toggle}><summary id={`move-${task.id}`} className="btn secondary" aria-label={`Move ${taskLabel(task.key)}`} aria-busy={busy === task.id ? "true" : undefined}>Move<Icon name="chevron-down" size="s13" /></summary>
      <div className="pick">{options.map((option, at) => (
        <button key={option.label} type="button" id={`move-${task.id}-${at}`} data-action="move" data-task={task.id} data-option={at} aria-disabled={busy === task.id ? "true" : undefined} onClick={() => moveTask(task, option)}>{option.label}</button>
      ))}</div></details>
  );
});

const MoveNote = memo(function MoveNote({ task }) {
  const notice = useStore(moving).notices.get(task.id);
  return notice ? <p className="note warn" role="status"><Icon name="circle-x" size="s15" /><span>{notice}</span></p> : null;
});

// A table's cell is the mono one, a list's link.
const KeyLink = ({ task, cell }) => <a className={cell ? undefined : "mono"} href={taskHref(task.id, task.key, task.runner)} title={task.id == null ? `task on ${task.runner}` : `task ${task.id}`}>{cell ? <Hit text={taskLabel(task.key)} breaks /> : taskLabel(task.key)}</a>;

// Another runner's waiting task has no place or Move here: its row says where it runs.
const place = (task) => (task.band_position == null ? "" : `#${task.band_position}`);
const why = (task, bands) => (task.id == null ? elsewhere(task, ago) : waitReason(task, bands));
const Move = ({ task, bands, queue }) => (task.id == null ? null : <MoveMenu task={task} bands={bands} queue={queue} />);

const QueueListRow = memo(function QueueListRow({ task, bands, queue }) {
  return (
    <div className="row qrow" data-href={taskHref(task.id, task.key, task.runner)}><Tile state={task.state} />
      <Line1 age={<span className="age"><Time iso={task.since} /></span>}><span className="num">{place(task)}</span><KeyLink task={task} /><span>{task.state}</span></Line1>
      <span className="l2 r">{task.title || ""}</span><span className="l3 wrap">{why(task, bands)}</span><Move task={task} bands={bands} queue={queue} /><MoveNote task={task} /></div>
  );
});

const QueueTableRow = memo(function QueueTableRow({ task, bands, queue }) {
  return (
    <tr data-href={taskHref(task.id, task.key, task.runner)}><td className="r">{place(task)}</td><td><StateWord state={task.state} /></td><td className="mono"><KeyLink task={task} cell /></td>
      <td className="q full"><span>{task.title || ""}</span><span className="why t3">{why(task, bands)}</span><MoveNote task={task} /></td><td className="act"><Move task={task} bands={bands} queue={queue} /></td></tr>
  );
});

// The next 3 runs, queued or scheduled, as the Desk's Up next draws them, without its queue link.
const UpNext = memo(function UpNext({ runs = [] }) {
  const next = runs.slice(0, 3);
  const when = (run) => {
    if (run.kind === "queued") return onRoom(run) ? "now, when a runner has room" : "now";
    const time = clock(run.at);
    return today(run.at) ? time : `${time} ${new Date(run.at).toLocaleDateString("en", { weekday: "short" })}`;
  };
  const what = (run) => <><span className="mono">{run.key ? taskLabel(run.key) : run.trigger}</span>{` ${run.why}`}</>;
  return next.length
    ? <div className="strip"><ol>{next.map((run, at) => <li key={at}><Time iso={run.at} text={when(run)} />{run.task ? <a href={`/tasks/${run.task}`} title={`task ${run.task}`}>{what(run)}</a> : <span>{what(run)}</span>}</li>)}</ol></div>
    : <p className="empty">Nothing is queued or scheduled to run next.</p>;
});

// A daemon from before lane caps sends no `lanes`.
const LaneCaps = memo(function LaneCaps({ lanes = [] }) {
  if (!lanes.length) return null;
  return (
    <>
      <div className="sec">Lane caps<span>runs per lane on this runner</span></div>
      <ul className="strip caps">{lanes.map((each) => {
        const { lane, now, cap, full } = laneCap(each);
        return <li key={lane}><span className="mono">{lane}</span><span className={full ? "t-warn" : ""}>{now}</span><span className="cap">{cap}</span></li>;
      })}</ul>
    </>
  );
});

// Held and Last day draw task rows, which name a task's pull requests from the tasks listing.
const TaskRows = memo(function TaskRows({ tasks }) {
  const stacks = new Map((useTasks().data?.tasks ?? []).map((task) => [task.id, task.stack]));
  return tasks.map((task) => <TaskListRow key={rowKey(task)} task={task} stack={task.stack ?? stacks.get(task.id)} />);
});
// An empty section reads no tasks listing.
const TasksOr = ({ tasks, empty }) => (tasks.length ? <TaskRows tasks={tasks} /> : <p className="empty">{empty}</p>);

// A live run opens its task at the newest run, which is this one: a run has no page of its own.
// Another runner's run has no task id here, so it opens a search for its key.
const RunKey = ({ run, cell }) => <a className={cell ? undefined : "mono"} href={runHref(run)} title={run.task == null ? `run ${run.run} on ${run.runner}` : `run ${run.run}`}>{cell ? <Hit text={taskLabel(run.key)} breaks /> : taskLabel(run.key)}</a>;

const RunningRows = memo(function RunningRows({ running, wide }) {
  if (wide) {
    return <table className="tbl qrun"><thead><tr><th><span className="sr">State</span></th><th>Task</th><th>Title</th><th>Band</th><th>Step</th><th>Runner</th><th className="r">Running for</th></tr></thead><tbody>{running.map((run) => (
      <tr key={runKey(run)} data-href={runHref(run)}><td><Tile state="running" /></td><td className="mono"><RunKey run={run} cell /></td><td>{run.title || ""}</td><td>{run.band ?? ""}</td><td className="wf">{run.step}</td><td className="mono">{run.runner ?? ""}</td><td className="r"><Time iso={run.started} /></td></tr>
    ))}</tbody></table>;
  }
  return running.map((run) => (
    <div key={runKey(run)} className="row" data-href={runHref(run)}><Tile state="running" />
      <Line1 age={<span className="age"><Time iso={run.started} /></span>}><RunKey run={run} /><span>{run.step}</span>{run.band ? <span>{`band ${run.band}`}</span> : null}</Line1>
      <span className="l2 r">{run.title || ""}</span>{run.runner ? <span className="l3">{`on ${run.runner}`}</span> : null}</div>
  ));
});

const WaitingRows = memo(function WaitingRows({ bands, queue, wide }) {
  if (wide) {
    return <table className="tbl q"><thead><tr><th className="r">#</th><th>State</th><th>Task</th><th>Title and why it waits</th><th><span className="sr">Move</span></th></tr></thead><tbody>{bands.map((group) => (
      <Fragment key={group.band}><tr className="grp"><td colSpan={5}>{`Band ${group.band}`}<span>{group.tasks.length}</span></td></tr>{group.tasks.map((task) => <QueueTableRow key={rowKey(task)} task={task} bands={bands} queue={queue} />)}</Fragment>
    ))}</tbody></table>;
  }
  return bands.map((group) => (
    <Fragment key={group.band}><div className="sec">{`Band ${group.band}`}<span>{group.tasks.length}</span></div>{group.tasks.map((task) => <QueueListRow key={rowKey(task)} task={task} bands={bands} queue={queue} />)}</Fragment>
  ));
});

// Which sections this browser closed. `?view=` opens the section it names, as the saved views did.
const storage = () => (typeof localStorage === "undefined" ? undefined : localStorage);
export const closed = store(closedSections(storage()));

function toggle(name, open, named) {
  const next = new Set(closed.get());
  next[open ? "add" : "delete"](name);
  closed.set(next);
  keepClosed(storage(), next);
  if (open && name === named) go("/queue");
}

const Section = memo(function Section({ name, label, count, side, open, named, children }) {
  return (
    <section className="qsec" id={`queue-${name}`}>
      <h2 className="qhead"><button type="button" aria-expanded={open} aria-controls={`queue-${name}-body`} onClick={() => toggle(name, open, named)}><Icon name="chevron-right" size="s15" />{label}<span className="num">{count}</span></button>{side ? <span>{side}</span> : null}</h2>
      <div id={`queue-${name}-body`} hidden={!open}>{open ? children : null}</div>
    </section>
  );
});

const ToSection = memo(function ToSection({ name }) {
  useEffect(() => document.getElementById(`queue-${name}`)?.scrollIntoView({ block: "start" }), [name]);
  return null;
});

function body(queue, named, wide, shut) {
  const bands = queueBands(queue);
  const held = queue.waiting.filter((task) => task.state === "held");
  const waiting = bands.reduce((sum, group) => sum + group.tasks.length, 0);
  const running = queue.running ?? [];
  const upNext = (queue.up_next ?? []).slice(0, 3);
  const section = (name, label, count, children, side) => <Section name={name} label={label} count={count} side={side} open={name === named || !shut.has(name)} named={named}>{children}</Section>;
  return (
    <>
      {named ? <ToSection name={named} /> : null}
      {section("running", "Running", running.length, <>{running.length ? <RunningRows running={running} wide={wide} /> : <p className="empty">{idleText(queue)}</p>}<LaneCaps lanes={queue.lanes} /></>)}
      {section("waiting", "Waiting", waiting, bands.length ? <WaitingRows bands={bands} queue={queue} wide={wide} /> : <p className="empty">{noneWaitText(queue)}</p>)}
      {section("up_next", "Up next", upNext.length, <UpNext runs={upNext} />, "next 3 runs")}
      {section("held", "Held", held.length, <TasksOr tasks={held.map((task) => ({ ...task, reason: task.reason || "held" }))} empty="No task is held. A task waits here while a person or a condition holds it." />)}
      {section("ended", "Last day", queue.ended.length, <TasksOr tasks={queue.ended.map((task) => ({ ...task, since: task.ended }))} empty="No task ended in the last day." />)}
    </>
  );
}

function useQueuePage() {
  const { href } = usePlace();
  const named = new URLSearchParams(searchOf(href)).get("view");
  return { ...useQueue(), href, named: QUEUE_SECTIONS.includes(named) ? named : null, shut: useStore(closed) };
}

/** The Queue beside other panels. */
export const QueueList = memo(function QueueList() {
  const { data, error, href, named, shut } = useQueuePage();
  const { size } = usePlace();
  if (!data) return <RowsList label="Queue" href={href}><PageState what="the queue" error={error} /></RowsList>;
  return <RowsList label="Queue" href={href}>{body(data, named, size === "wide", shut)}</RowsList>;
});

/** The Queue alone on a phone. */
export const QueuePage = memo(function QueuePage() {
  const { data, error, href, named, shut } = useQueuePage();
  if (!data) return <RowsPage label="Queue" href={href}><PageState what="the queue" error={error} /></RowsPage>;
  return <RowsPage label="Queue" href={href}>{body(data, named, false, shut)}</RowsPage>;
});
