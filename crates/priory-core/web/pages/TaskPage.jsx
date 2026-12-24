// The task page (DESIGN.md, Task detail): a pinned head of state, title and section tabs, then the
// reason, asks, actions, a box to say something to its agent, its brief, plan, links, pull request, activity and terminal.
import { memo, useEffect, useMemo } from "react";
import { ENDED, acts, draft, writeTask } from "../acts.js";
import { activityOf, queuedPrompts } from "../activity.js";
import { answeredAsks, askHeading, cardOptions, openAsksOf } from "../asks.js";
import { Activity } from "../components/Activity.jsx";
import { Icon, StateWord, Tile } from "../components/Icon.jsx";
import { PageState } from "../components/PageState.jsx";
import { RemoteActs } from "../components/RemoteActs.jsx";
import { TaskActs } from "../components/TaskActs.jsx";
import { IssueTitle, Section, TaskSections, hasLinks, linkCount, sectionsOf } from "../components/TaskSections.jsx";
import { Linked, Time } from "../components/Text.jsx";
import { useAsks, useStore, useTask, useTasks } from "../hooks/useData.js";
import { useKeptScroll } from "../hooks/useKeptScroll.js";
import { useLit } from "../hooks/useLit.js";
import { TerminalPane, terminalRun } from "../components/TerminalPane.jsx";
import { STATES, role } from "../icons.js";
import { backTo, visitDue, visitSince } from "../pages.js";
import { toHash } from "../router.js";
import { post } from "../session.js";
import { shown } from "../shown.js";
import { checkState, checkSum } from "../stack.js";
import { taskLabel, workStep } from "../tasks.js";
import { CardOptions } from "./Asks.jsx";
import { listClass, usePlace } from "./place.js";

// The task's open asks, each with a way to answer it: its options when they fit, else Answer….
const OpenAsks = memo(function OpenAsks({ asks }) {
  if (!asks.length) return null;
  return (
    <ul className="taskasks" id="asks" aria-label="Open asks">{asks.map((ask) => (
      <li key={ask.id} className={cardOptions(ask) ? "with-opts" : undefined}><Tile state="ask" size="sm" /><span>{askHeading(ask)}<span className="age"><Time iso={ask.since} /></span></span>
        {cardOptions(ask) ? <div className="row-opts"><CardOptions ask={ask} label={`Options for ${askHeading(ask)}`} /></div> : <a className="btn primary" href={`/asks/${encodeURIComponent(ask.id)}`}>Answer…</a>}</li>
    ))}</ul>
  );
});

// React keeps the textarea across refreshes, so its focus, caret and selection need no care.
const Say = memo(function Say({ task }) {
  const { busy, drafts } = useStore(acts);
  const text = drafts.get(task) ?? "";
  const submit = (event) => {
    event.preventDefault();
    if (text.trim() && busy === null) writeTask(task, "say", { text: text.trim() });
  };
  return (
    <form className="writeform" onSubmit={submit}>
      <label className="sr" htmlFor="say">Say to the agent</label>
      <textarea id="say" name="text" rows="2" placeholder="Say to the agent" value={text} onChange={(event) => draft(task, event.target.value)} />
      <button type="submit" className="btn primary" aria-disabled={busy === task ? "true" : undefined}>Say</button>
    </form>
  );
});

// What the agent has not been typed yet, oldest first, under the Say box.
const Queued = memo(function Queued({ task }) {
  const rows = queuedPrompts(task);
  if (!rows.length) return null;
  return (
    <ol className="hist" aria-label="Prompts waiting for the agent, oldest first">{rows.map((row) => (
      <li key={row.id}><Tile state={row.tile} size="sm" /><span><b>{row.words}</b><span className="meta">{row.note}</span></span><Time iso={row.created} /></li>
    ))}</ol>
  );
});

// Where the terminal is when the page cannot show it: on another runner, or gone with the last run.
const NoTerminal = memo(function NoTerminal({ task }) {
  const last = (task.runs || []).at(-1);
  if (task.id == null) {
    const live = last && !last.ended;
    return (
      <Section id="terminal" icon="terminal" title="Terminal" meta={live ? <StateWord state="running" /> : ""}>
        <p className="note"><span>{`This terminal runs on ${task.runner}. Its screen is not on the log, so this machine cannot show it. Open the task on ${task.runner}'s web view, or run `}<code>{"priory attach TASK --read-only"}</code>{` on ${task.runner}.`}</span></p>
      </Section>
    );
  }
  if (!last?.ended || !ENDED.includes(task.state)) return null;
  return (
    <Section id="terminal" icon="terminal" title="Terminal" meta="">
      <p className="note">{`No live terminal: the task is ${task.state} and its last run, run ${last.id}, ended `}<Time iso={last.ended} />{"."}</p>
    </Section>
  );
});

export const Terminal = memo(function Terminal({ task }) {
  const run = task.id == null ? null : terminalRun(task);
  const end = run?.ended ? run.end || "moved" : "";
  if (!run) return <NoTerminal task={task} />;
  return (
    <Section id="terminal" icon="terminal" title="Terminal" meta={<StateWord state={end || "running"} />}>
      <TerminalPane run={run.id} task={task.id} tmux={run.tmux} end={end} />
    </Section>
  );
});

/**
 * The task page's section tabs, each [key, label, count, tone, name]: the Task tab, then one per
 * part the page draws. Asks counts open asks, PR its passed checks of those that ran, Activity its rows.
 * Runs jumps to the newest run in the Activity timeline, and Asks to the newest answered ask when none is open.
 * `name` is what a screen reader reads when the count alone says too little.
 */
export function taskTabs(task, tasks, open, wide) {
  const pr = sectionsOf(task, tasks).find(([key]) => key === "pr");
  const sum = checkSum(task.pull_request?.checks);
  const ran = (task.pull_request?.checks || []).filter((check) => checkState(check.conclusion) !== "skipped");
  const passed = ran.filter((check) => checkState(check.conclusion) === "passed").length;
  const activity = activityOf(task).length;
  return [
    ["task", "Task"],
    (task.brief?.description || task.brief?.issue_state) && ["issue", "Issue"],
    (open || answeredAsks(task.asks || [], task.id).length) && ["asks", "Asks", open || null, "t-wait"],
    hasLinks(task) && ["links", "Links", linkCount(task) || null, "t-dim"],
    pr && ["pr", pr[1], ran.length ? `${passed}/${ran.length}` : null, sum && `t-${STATES[sum.state][0]}`, ran.length ? `${pr[1]}, ${passed} of ${ran.length} checks passed` : null],
    activity > 0 && ["activity", "Activity", activity, "t-dim"],
    task.runs?.length > 0 && [`run-${task.runs.at(-1).id}`, "Runs", task.runs.length, "t-dim"],
    wide && (task.id == null || terminalRun(task)) && ["terminal", "Terminal"],
  ].filter(Boolean);
}

// Another runner's task holds its claim's `title` until its runner posts its story.
const taskHeading = (task) => task.tldr || task.brief?.title || task.brief?.request?.split("\n")[0] || task.title || taskLabel(task.key);

// The pinned head: state, key, step and title, then the tabs, which are in-page links.
export const TaskHead = memo(function TaskHead({ task, tabs, lit }) {
  return (
    <div className="pinned taskhead">
      <div className="ask task">
        <p className="ctx"><Tile state={task.state ?? "elsewhere"} size="sm" /><span className="mono">{taskLabel(task.key)}</span><span>{task.state ?? task.hold}</span>{task.id == null ? <span>{`on ${task.runner}`}</span> : null}<span>{workStep(task)}</span><span>{task.lane || ""}</span><span>{task.band || ""}</span>{task.batch == null ? null : <a href={`/batches/${task.batch}`}>{`batch ${task.batch}`}</a>}{task.auto_answer ? <span>Answers asks itself at <b>{task.auto_answer}</b></span> : null}</p>
        <h1 className="question"><Linked text={taskHeading(task)} repo={task.repo} /></h1>
        <IssueTitle title={task.brief?.title} heading={taskHeading(task)} />
      </div>
      <nav className="jump" aria-label="Task sections">{tabs.map(([key, label, count, tone, name]) => (
        <a key={key} href={`#${key}`} aria-label={name || undefined} aria-current={(lit ?? "task") === key ? "true" : "false"}>{label}{count == null ? null : <span className={`num ${tone}`}>{count}</span>}</a>
      ))}</nav>
    </div>
  );
});

// The task page draws its inbox and runs in the Activity timeline; the ask detail keeps them apart.
const PARTS = ["issue", "brief", "progress", "plan", "links", "steps", "pr"];

/**
 * The task's open asks: from the asks listing for a task here, from its post for another runner's,
 * whose asks are named `<runner>:<ask>` and answered there through the log.
 */
const openOf = (asks, task) => (task.id == null ? (task.asks || []).filter((ask) => ask.state === "open") : openAsksOf(asks, task));

export const TaskBody = memo(function TaskBody({ task, asks, tasks }) {
  const open = openOf(asks, task);
  return (
    <>
      <div className="ask task" id="task">
        {task.reason ? <p className={`text t-${role(task.state)}`}><Linked text={task.reason} repo={task.repo} /></p> : null}
        {task.id == null && task.posted ? <p className="note">{`As ${task.runner} last posted it, `}<Time iso={task.posted} />{task.dropped ? ". Its older results, asks and steps are only on its runner." : "."}</p> : null}
        <OpenAsks asks={open} />
        {task.id == null ? <RemoteActs task={task} /> : <TaskActs task={task.id} state={task.state} revision={task.revision} />}
        {ENDED.includes(task.state) || task.id == null ? null : <><Say task={task.id} /><Queued task={task} /></>}
      </div>
      <TaskSections task={task} tasks={tasks} only={PARTS} />
      <Activity task={task} tasks={tasks} askAnchor={!open.length} />
    </>
  );
});

const NONE = [];

export const TaskPage = memo(function TaskPage({ id }) {
  const { entry, href, size } = usePlace();
  const wide = size !== "compact";
  // Opening the page reads the task again, so its visit follows what the person sees.
  const { data: task, error, dataUpdatedAt } = useTask(id, { refetchOnMount: "always" });
  const visible = useStore(shown);
  const asks = useAsks().data?.asks ?? NONE;
  const tasks = useTasks().data?.tasks;
  const [back, label] = backTo(entry.from ?? null);
  const loaded = Boolean(task);
  // A link from another page may name a section, which exists once the task is read.
  const hash = /#.*/.exec(href)?.[0];
  // `#say`, from a runbook's Talk, also puts the caret in Say.
  useEffect(() => {
    if (loaded && hash && toHash(hash, "auto") && hash === "#say") document.getElementById("say").focus({ preventScroll: true });
  }, [loaded, hash]);
  // Opening a task clears its changed mark, for this person on every device, once a read from after
  // the page opened or the tab came back lands. One try, as the Desk.
  const since = useMemo(() => visitSince(id, visible), [id, visible]);
  const due = visitDue(since, dataUpdatedAt, visible) && typeof id === "number";
  useEffect(() => {
    if (due) post("/api/seen", { at: new Date().toISOString(), task: Number(id) }).catch(() => {});
  }, [due, id]);
  const scroll = useKeptScroll(href, loaded);
  const lit = useLit(scroll);
  const top = <div className="top"><a className="back" href={back}><Icon name="chevron-left" size="s22" />{label}</a></div>;
  const body = task
    ? <><TaskHead task={task} tabs={taskTabs(task, tasks, openOf(asks, task).length, wide)} lit={lit} /><div className="scroll" id="task-scroll" ref={scroll}>{error ? <p className="note" role="status">{`Could not read task ${id} again: ${error.message}. This is its last read.`}</p> : null}<TaskBody task={task} asks={asks} tasks={tasks} /><Terminal task={task} /></div></>
    : <><h1 className="sr">Task {id}</h1><PageState what={`task ${id}`} error={error} shape="detail" /></>;
  return <div className={listClass(size, "list page")}>{top}{body}</div>;
});
