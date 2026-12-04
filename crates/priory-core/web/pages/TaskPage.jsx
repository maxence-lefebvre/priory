// The task page (DESIGN.md, Task detail): a pinned head of state, title and section tabs, then the
// reason, asks, actions, a box to say something to its agent, its brief, plan, pull request, trace and terminal.
import { memo, useEffect, useMemo } from "react";
import { ENDED, acts, draft, writeTask } from "../acts.js";
import { answeredAsks, askHeading, confidenceNote, courseNote, openAsksOf } from "../asks.js";
import { Icon, StateWord, Tile } from "../components/Icon.jsx";
import { TaskActs } from "../components/TaskActs.jsx";
import { Section, TaskSections, sectionsOf } from "../components/TaskSections.jsx";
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
import { listClass, usePlace } from "./place.js";

// The task's open asks, each with a way to answer it.
const OpenAsks = memo(function OpenAsks({ asks }) {
  if (!asks.length) return null;
  return (
    <ul className="taskasks" id="asks" aria-label="Open asks">{asks.map((ask) => (
      <li key={ask.id}><Tile state="ask" size="sm" /><span>{askHeading(ask)}<span className="age"><Time iso={ask.since} /></span></span><a className="btn primary" href={`/asks/${encodeURIComponent(ask.id)}`}>Answer…</a></li>
    ))}</ul>
  );
});

// Who answered, as the answered row's icon and what a screen reader reads of it.
const ANSWERERS = { auto: ["cog", "Answered by auto"], autopilot: ["cog", "Answered by autopilot"], agent: ["cog", "Answered by an agent"], session: ["terminal", "Answered from a session"], person: ["user", "Answered by a person"] };

const Confidence = memo(function Confidence({ level, bars }) {
  return <span className="bars" role="img" aria-label={`Confidence ${level}`}>{[1, 2, 3].map((n) => <i key={n} className={n <= bars ? "on" : undefined} />)}</span>;
});

const By = memo(function By({ ask }) {
  if (!ask.by) return null;
  if (ask.answerer === "session") return <> by session <span className="mono">{ask.by.slice(8)}</span></>;
  return ask.answerer === "person" ? ` by ${ask.by}` : <> by <b>{ask.by}</b></>;
});

// An auto answer opens to its confidence, rationale and trade-off, and says how to change course.
const Answered = memo(function Answered({ ask, live, level }) {
  const [name, label] = ANSWERERS[ask.answerer] || ["check", "Answered"];
  const alone = ask.answerer === "auto" || ask.answerer === "autopilot";
  const head = <><p className="aq">{ask.title}</p><p className="said">Answered <b>{ask.answer}</b><By ask={ask} />{ask.recommended == null ? "" : `. Recommended ${ask.recommended}.`}</p></>;
  if (!alone) {
    return (
      <li><Icon name={name} size="who" label={label} />
        <div>{head}{ask.confidence ? <p className="sure dim"><Confidence level={ask.confidence} bars={ask.bars} />{`${ask.confidence}${ask.rationale ? `: ${ask.rationale}` : ""}`}</p> : null}</div><Time iso={ask.at} /></li>
    );
  }
  const why = [["Why", ask.rationale], ["Autopilot", ask.why], ["Trade-off", ask.tradeoff], ["The ask", ask.question !== ask.title ? ask.question : null]].filter(([, text]) => text);
  return (
    <li className="auto"><Icon name={name} size="who" label={label} />
      <div>{head}
        {ask.confidence ? <p className="sure"><Confidence level={ask.confidence} bars={ask.bars} /><span><b>{ask.confidence}</b> {confidenceNote(ask.answerer === "auto" ? level : null)}</span></p> : null}
        {why.length ? <dl className="why">{why.map(([term, text]) => <Reason key={term} term={term} text={text} />)}</dl> : null}
        <p className="course"><span>{courseNote(ask.answerer, ask.confidence)}</span>{live ? <a href="#say">Say to the agent</a> : null}<a href={`/asks/${encodeURIComponent(ask.id)}`}>{`Open ask ${ask.id}`}</a></p></div><Time iso={ask.at} /></li>
  );
});

const Reason = memo(function Reason({ term, text }) {
  return <><dt>{term}</dt><dd>{text}</dd></>;
});

// The task's answered asks, newest first, each with who answered.
const AnsweredAsks = memo(function AnsweredAsks({ task, first }) {
  const rows = answeredAsks(task.asks || [], task.id);
  if (!rows.length) return null;
  return (
    <section className="answered" id={first ? "asks" : undefined} aria-labelledby="answered-head">
      <div className="ah"><h2 id="answered-head">Answered asks</h2><span className="meta">{`${rows.length}${rows.length > 1 ? ", newest first" : ""}`}</span></div>
      <ol className="arows">{rows.map((ask) => <Answered key={ask.id} ask={ask} live={!ENDED.includes(task.state)} level={task.auto_answer} />)}</ol>
    </section>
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

const Terminal = memo(function Terminal({ task }) {
  const run = terminalRun(task);
  const end = run?.ended ? run.end || "moved" : "";
  if (!run) return null;
  return (
    <Section id="terminal" icon="terminal" title="Terminal" meta={<StateWord state={end || "running"} />}>
      <TerminalPane run={run.id} task={task.id} tmux={run.tmux} end={end} />
    </Section>
  );
});

/**
 * The task page's section tabs, each [key, label, count, tone, name]: the Task tab, then one per
 * part the page draws. Asks counts open asks, PR its passed checks of those that ran.
 * `name` is what a screen reader reads when the count alone says too little.
 */
export function taskTabs(task, tasks, open, wide) {
  const pr = sectionsOf(task, tasks).find(([key]) => key === "pr");
  const sum = checkSum(task.pull_request?.checks);
  const ran = (task.pull_request?.checks || []).filter((check) => checkState(check.conclusion) !== "skipped");
  const passed = ran.filter((check) => checkState(check.conclusion) === "passed").length;
  return [
    ["task", "Task"],
    (open || answeredAsks(task.asks || [], task.id).length) && ["asks", "Asks", open || null, "t-wait"],
    pr && ["pr", pr[1], ran.length ? `${passed}/${ran.length}` : null, sum && `t-${STATES[sum.state][0]}`, ran.length ? `${pr[1]}, ${passed} of ${ran.length} checks passed` : null],
    task.inbox?.length > 0 && ["inbox", "Activity", task.inbox.length, "t-dim"],
    task.runs?.length > 0 && ["trace", "Runs", task.runs.length, "t-dim"],
    wide && terminalRun(task) && ["terminal", "Terminal"],
  ].filter(Boolean);
}

// The pinned head: state, key, step and title, then the tabs, which are in-page links.
export const TaskHead = memo(function TaskHead({ task, tabs, lit }) {
  return (
    <div className="pinned taskhead">
      <div className="ask task">
        <p className="ctx"><Tile state={task.state} size="sm" /><span className="mono">{taskLabel(task.key)}</span><span>{task.state}</span><span>{workStep(task)}</span><span>{task.lane || ""}</span><span>{task.band || ""}</span>{task.batch == null ? null : <a href={`/batches/${task.batch}`}>{`batch ${task.batch}`}</a>}{task.auto_answer ? <span>Answers asks itself at <b>{task.auto_answer}</b></span> : null}</p>
        <h1 className="question"><Linked text={task.tldr || task.brief?.title || task.brief?.request?.split("\n")[0] || taskLabel(task.key)} repo={task.repo} /></h1>
      </div>
      <nav className="jump" aria-label="Task sections">{tabs.map(([key, label, count, tone, name]) => (
        <a key={key} href={`#${key}`} aria-label={name || undefined} aria-current={(lit ?? "task") === key ? "true" : "false"}>{label}{count == null ? null : <span className={`num ${tone}`}>{count}</span>}</a>
      ))}</nav>
    </div>
  );
});

export const TaskBody = memo(function TaskBody({ task, asks, tasks }) {
  const open = openAsksOf(asks, task);
  return (
    <>
      <div className="ask task" id="task">
        {task.reason ? <p className={`text t-${role(task.state)}`}><Linked text={task.reason} repo={task.repo} /></p> : null}
        <OpenAsks asks={open} />
        <TaskActs task={task.id} state={task.state} revision={task.revision} />
        {ENDED.includes(task.state) ? null : <Say task={task.id} />}
        <AnsweredAsks task={task} first={!open.length} />
      </div>
      <TaskSections task={task} tasks={tasks} />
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
  useEffect(() => {
    if (loaded && hash) toHash(hash, "auto");
  }, [loaded, hash]);
  // Opening a task clears its changed mark, for this person on every device, once a read from after
  // the page opened or the tab came back lands. One try, as the Desk.
  const since = useMemo(() => visitSince(id, visible), [id, visible]);
  const due = visitDue(since, dataUpdatedAt, visible);
  useEffect(() => {
    if (due) post("/api/seen", { at: new Date().toISOString(), task: Number(id) }).catch(() => {});
  }, [due, id]);
  const scroll = useKeptScroll(href, loaded);
  const lit = useLit(scroll);
  const top = <div className="top"><a className="back" href={back}><Icon name="chevron-left" size="s22" />{label}</a></div>;
  const body = task
    ? <><TaskHead task={task} tabs={taskTabs(task, tasks, openAsksOf(asks, task).length, wide)} lit={lit} /><div className="scroll" id="task-scroll" ref={scroll}>{error ? <p className="note" role="status">{`Could not read task ${id} again: ${error.message}. This is its last read.`}</p> : null}<TaskBody task={task} asks={asks} tasks={tasks} /><Terminal task={task} /></div></>
    : <><h1 className="sr">Task {id}</h1><p className="empty">{error ? `Could not load task ${id}: ${error.message}.` : `Loading task ${id}…`}</p></>;
  return <div className={listClass(size, "list page")}>{top}{body}</div>;
});
