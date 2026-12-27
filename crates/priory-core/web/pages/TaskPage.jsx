// The task page (DESIGN.md, Task detail): one thread, oldest first, under a pinned head that says whose
// turn it is, with the pull request and the workflow's stages, and over a docked bar for the open turn.
import { BackTop } from "../components/PhonePage.jsx";
import { memo, useEffect, useMemo, useRef, useState } from "react";
import { ENDED } from "../acts.js";
import { targetOf, threadOf } from "../activity.js";
import { askHeading, heldOf, openAsksOf, snoozed } from "../asks.js";
import { Icon, StateWord, Tile } from "../components/Icon.jsx";
import { Give } from "../components/Give.jsx";
import { Mark, PARTY_MARK } from "../components/Mark.jsx";
import { PageState } from "../components/PageState.jsx";
import { Rebase } from "../components/Rebase.jsx";
import { RemoteActs, Say } from "../components/RemoteActs.jsx";
import { TaskActs } from "../components/TaskActs.jsx";
import { IssueTitle, Section } from "../components/TaskSections.jsx";
import { Thread } from "../components/Thread.jsx";
import { Linked, Time } from "../components/Text.jsx";
import { TurnSentence } from "../components/Turn.jsx";
import { useAsks, useStore, useTask, useTasks } from "../hooks/useData.js";
import { useFlows } from "../hooks/useFlows.js";
import { useKeptScroll } from "../hooks/useKeptScroll.js";
import { TerminalPane, terminalRun } from "../components/TerminalPane.jsx";
import { backTo, visitDue, visitSince } from "../pages.js";
import { where } from "../frame.js";
import { history, hrefOf, replace } from "../router.js";
import { post } from "../session.js";
import { shown } from "../shown.js";
import { openPulls, pullName } from "../rebase.js";
import { checkSum } from "../stack.js";
import { reviewHref, reviewable } from "../review.js";
import { remoteId, taskLabel, workStep } from "../tasks.js";
import { AskDock, TookBack, undoLast } from "./Asks.jsx";

/** Z on a task's page undoes this tab's last held answer. */
export function taskKey(event) {
  if (where(hrefOf(history.location)).here !== "tasks" || (event.key !== "z" && event.key !== "Z")) return false;
  if (!event.repeat) undoLast();
  return true;
}
import { listClass, usePlace } from "./place.js";

// Where the terminal is when the page cannot show it: on another runner, or gone with the last run.
const NoTerminal = memo(function NoTerminal({ task }) {
  const last = (task.runs || []).at(-1);
  const remote = task.id == null;
  if (!remote && (!last?.ended || !ENDED.includes(task.state))) return null;
  return (
    <Section id="terminal" icon="terminal" title="Terminal" meta={remote && last && !last.ended ? <StateWord state="running" /> : ""}>
      <p className="note">{remote
        ? <span>{`This terminal runs on ${task.runner}, and its screen does not cross the log. Open it in ${task.runner}'s web view, or run `}<code>{"priory attach TASK --read-only"}</code>{" there."}</span>
        : <>{`No live terminal: the task is ${task.state} and its last run, run ${last.id}, ended `}<Time iso={last.ended} />{"."}</>}</p>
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

// Another runner's task holds its claim's `title` until its runner posts its story.
const taskHeading = (task) => task.tldr || task.brief?.title || task.brief?.request?.split("\n")[0] || task.title || taskLabel(task.key);

// The pull request, pinned: its number, state and checks, and a link to it on GitHub.
const PullPin = memo(function PullPin({ pr }) {
  if (!pr) return null;
  const sum = checkSum(pr.checks);
  return (
    <a className={`prpin ${sum?.state === "failed" ? "t-danger" : ""}`} href={pr.url} rel="noopener noreferrer" target="_blank">
      <Icon name="workflow" size="s15" /><span><span className="mono">{`${pr.repo ?? ""}#${pr.number}`}</span>{` ${pr.state}${sum ? `, ${sum.head}${sum.rest ? `, ${sum.rest}` : ""}` : ""}`}</span><Icon name="external-link" size="s15" />
    </a>
  );
});

// The id of the say field the task's page draws, or null when it draws none: a done task keeps it while
// a pull request is open, since a say reopens it there, and another runner's only while it is kept.
export const sayId = (task) => (task.id == null ? (task.hold === "kept" ? remoteId(task) : null)
  : !ENDED.includes(task.state) || (task.state === "done" && openPulls(task).length) ? task.id : null);

// Each open pull request that conflicts with its base, beside the pin: what the daemon did about it,
// else the button that puts the line in Say.
const Conflicts = memo(function Conflicts({ task }) {
  const pulls = openPulls(task);
  const say = sayId(task);
  return pulls.filter((pull) => pull.conflict).map((pull) => (
    <p key={pull.url ?? pull.number} className="conflict"><Icon name="triangle-alert" size="s15" /><span>{`${pulls.length > 1 ? `${pullName(pull, task.repo)} conflicts` : "Conflicts"} with ${pull.conflict.base ?? "its base"}`}{pull.conflict.woken ? ". The agent was woken to resolve it." : ""}</span>
      {say == null || pull.conflict.woken ? null : <Rebase id={say} pull={pull} repo={task.repo} named={pulls.length > 1} />}</p>
  ));
});

// In the dock's quiet acts: the button for each open pull request the head does not already offer it for.
const QuietRebase = memo(function QuietRebase({ task }) {
  const pulls = openPulls(task);
  const say = sayId(task);
  const quiet = pulls.filter((pull) => !pull.conflict || pull.conflict.woken);
  if (say == null || !quiet.length) return null;
  return <span className="task-acts">{quiet.map((pull) => <Rebase key={pull.url ?? pull.number} id={say} pull={pull} repo={task.repo} named={pulls.length > 1} />)}</span>;
});

/** The task's workflow steps as a rail: done, the current one in its turn's colour, and a lock on each irreversible one. */
const Stages = memo(function Stages({ task }) {
  const steps = useFlows().data?.workflows?.find((workflow) => workflow.name === task.workflow)?.steps;
  // A finished task did every step; a task at no known step, as another runner posts it, has no rail.
  const at = task.state === "done" ? steps?.length : steps?.findIndex((step) => step.id === task.step);
  if (!(at >= 0)) return null;
  return (
    <ol className="stage" aria-label={`Steps of ${task.workflow}`}>{steps.map((step, index) => (
      <li key={step.id} className={index < at ? "did" : index === at ? `cur ${task.turn?.party ?? ""}` : undefined} aria-current={index === at ? "step" : undefined}>
        {step.kind === "irreversible" ? <Icon name="lock" size="s13" label="irreversible" /> : null}<span>{step.id}</span>
      </li>
    ))}</ol>
  );
});

// The head: the context line and the title, then whose turn it is, the pull request and the stages,
// which stay in view. A phone scrolls the title away with the thread.
export const TaskHead = memo(function TaskHead({ task }) {
  const turn = task.turn;
  return (
    <>
      <div className="ask task" id="task">
        <p className="ctx"><Tile state={task.state ?? "elsewhere"} size="sm" /><span className="mono">{taskLabel(task.key)}</span><span>{task.state ?? task.hold}</span>{task.id == null ? <span>{`on ${task.runner}`}</span> : null}<span>{workStep(task)}</span><span>{task.lane || ""}</span><span>{task.band || ""}</span>{task.batch == null ? null : <a href={`/batches/${task.batch}`}>{`batch ${task.batch}`}</a>}{task.auto_answer ? <span>Answers asks itself at <b>{task.auto_answer}</b></span> : null}</p>
        <h1 className="question"><Linked text={taskHeading(task)} repo={task.repo} /></h1>
        <IssueTitle title={task.brief?.title} heading={taskHeading(task)} />
      </div>
      <div className="tstick">
        {turn ? <div className="tturn"><Mark kind={PARTY_MARK[turn.party]} /><TurnSentence party={turn.party} why={turn.why} /></div> : null}
        {task.reason && task.reason !== turn?.why ? <p className="reason"><Linked text={task.reason} repo={task.repo} /></p> : null}
        {task.id == null && task.posted ? <p className="note">{`As ${task.runner} last posted it, `}<Time iso={task.posted} />{task.dropped ? ". Its older results, asks and steps are only on its runner." : "."}</p> : null}
        <PullPin pr={task.pull_request} />
        {reviewable(task) ? <a className="btn secondary review-link" href={reviewHref(task.id)}><Icon name="file-text" size="s15" />{`Review the diff, ${task.diff.files} ${task.diff.files === 1 ? "file" : "files"}`}</a> : null}
        <Conflicts task={task} />
        <Stages task={task} />
      </div>
    </>
  );
});

/**
 * The task's open asks: from the asks listing for a task here. For another runner's task, from its
 * post and from the asks that runner posted for its key, named `<runner>:<ask>` and answered there
 * through the log.
 */
export const openOf = (asks, task) => (task.id == null ? [...new Map([...(task.asks || []), ...asks.filter((ask) => ask.runner === task.runner && ask.key === task.key)].map((ask) => [ask.id, ask])).values()].filter((ask) => ask.state === "open") : openAsksOf(asks, task));

/**
 * The open ask the dock answers: the one the address names, else one whose answer is held, so the
 * next ask never takes its place under the finger before the hold ends, else the oldest not snoozed.
 */
export const dockAsk = (open, target, now = Date.now()) =>
  open.find((ask) => `ask-${ask.id}` === target) ?? open.find(heldOf) ?? open.find((ask) => !snoozed(ask, now)) ?? open[0];

/**
 * The ask a dock answers, and whether it names it: when more than one waits, or once its options
 * took the place of `first`, the ask it answered first, so no bare option goes to an ask the page
 * does not name.
 */
export const docked = (open, target, first) => {
  const ask = dockAsk(open, target);
  return { ask, named: open.length > 1 || (ask != null && first != null && ask.id !== first) };
};

/** `docked` for a dock that stays up: the first ask it answers is kept while the page is. */
export function useDocked(open, target) {
  const ask = dockAsk(open, target);
  const [first, setFirst] = useState(ask?.id);
  if (first == null && ask) setFirst(ask.id);
  return docked(open, target, first ?? ask?.id);
}

// The dock names the ask it answers when more than one waits, or once its options took another
// ask's place, and leads to the next: `to` gives the address that docks it, by default its entry.
export const DockFor = memo(function DockFor({ ask, open, to = (next) => `#ask-${next.id}` }) {
  const others = open.length - 1;
  const next = open[(open.indexOf(ask) + 1) % open.length];
  const href = others ? to(next) : null;
  return (
    <p className="dfor"><span>Answering <b>{askHeading(ask)}</b></span>
      {others ? <a href={href} onClick={(event) => { event.preventDefault(); replace(href.startsWith("#") ? location.pathname + location.search + href : href); }}>{`${others} more ${others === 1 ? "waits" : "wait"}: show the next`}</a> : null}</p>
  );
});

// The open turn, docked under the thumb: the open ask's answer, then Say and the task's actions.
export const Dock = memo(function Dock({ task, open, target }) {
  // Once the dock answered one ask, any other it moves to is named.
  const { ask, named } = useDocked(open, target);
  // As the dock grows, such as Say with a long draft, a thread read to its end keeps that end above it.
  const dock = useRef(null);
  useEffect(() => {
    const box = dock.current;
    const thread = document.getElementById("task-scroll");
    if (!box || !thread) return undefined;
    let height = box.offsetHeight;
    const watch = new ResizeObserver(() => {
      const grew = box.offsetHeight - height;
      height = box.offsetHeight;
      if (grew > 0 && thread.scrollHeight - thread.scrollTop - thread.clientHeight <= grew + 2) thread.scrollTop = thread.scrollHeight;
    });
    watch.observe(box);
    return () => watch.disconnect();
  }, []);
  // Every ask with options is answered here, as on the Desk's card; one with none takes written words on its page.
  const answer = !ask ? null : ask.options?.length
    ? <AskDock ask={ask} named={named} notice />
    : <a className="btn primary" href={`/asks/${encodeURIComponent(ask.id)}`}>{`Answer: ${askHeading(ask)}`}</a>;
  return (
    <div className="tdock" tabIndex={-1} ref={dock}>
      {named ? <DockFor ask={ask} open={open} /> : null}{answer}<TookBack />
      {task.id == null ? <><RemoteActs task={task} /><Give task={task} /></> : <>{sayId(task) == null ? null : <Say id={task.id} pulls={task.state === "done" ? openPulls(task) : undefined} repo={task.repo} />}<TaskActs task={task.id} state={task.state} revision={task.revision} /></>}
      <QuietRebase task={task} />
    </div>
  );
});

const NONE = [];

export const TaskPage = memo(function TaskPage({ id }) {
  const { entry, href, size } = usePlace();
  const wide = size !== "compact";
  // Opening the page reads the task again, so its visit follows what the person sees.
  const { data: task, error, dataUpdatedAt } = useTask(id, { refetchOnMount: "always" });
  const visible = useStore(shown);
  const asksRead = useAsks().data;
  const asks = asksRead?.asks ?? NONE;
  const tasks = useTasks().data?.tasks;
  const [back, label] = backTo(entry.from ?? null);
  const loaded = Boolean(task);
  const rows = useMemo(() => (task ? threadOf(task) : NONE), [task]);
  const open = task ? openOf(asks, task) : NONE;
  // A link may name an entry, or a section of the tabbed page that came before; it exists once the task is read.
  const hash = /#(.*)/.exec(href)?.[1];
  const target = hash ? targetOf(hash, rows, open) : null;
  // `#say`, from a runbook's Talk, puts the caret in Say.
  useEffect(() => {
    if (loaded && target === "say") document.getElementById("say")?.focus({ preventScroll: true });
  }, [loaded, target]);
  // Opening a task clears its changed mark, for this person on every device, once a read from after
  // the page opened or the tab came back lands. One try, as the Desk.
  const since = useMemo(() => visitSince(id, visible), [id, visible]);
  const due = visitDue(since, dataUpdatedAt, visible) && typeof id === "number";
  useEffect(() => {
    if (due) post("/api/seen", { at: new Date().toISOString(), task: Number(id) }).catch(() => {});
  }, [due, id]);
  // With no place kept, the page opens at the entry its address names once both reads are in, else
  // at its end: the open turn, else the newest entry.
  // With two open asks, the end shows the newer one's text: open at the entry of the one the dock answers.
  const docked = !target && open.length > 1 ? `ask-${dockAsk(open, null).id}` : null;
  const scroll = useKeptScroll(href, loaded && Boolean(asksRead), target || docked || true);
  const top = <BackTop href={back} label={label} />;
  if (!task) return <div className={listClass(size, "list page")}>{top}<h1 className="sr">Task {id}</h1><PageState what={`task ${id}`} error={error} shape="detail" /></div>;
  // A wide screen shows the live terminal in a pane beside the thread; a phone, as the thread's entry.
  const pane = wide && task.id != null && terminalRun(task);
  const main = (
    <>
      {wide ? <div className="pinned taskhead"><TaskHead task={task} /></div> : null}
      <div className="scroll" id="task-scroll" ref={scroll}>
        {wide ? null : <TaskHead task={task} />}
        {error ? <p className="note" role="status">{`Could not read task ${id} again: ${error.message}. This is its last read.`}</p> : null}
        <Thread task={task} tasks={tasks} rows={rows} open={open} target={target} terminal={pane ? null : <Terminal task={task} />} />
      </div>
      <Dock key={task.id ?? task.key} task={task} open={open} target={target} />
    </>
  );
  return <div className={listClass(size, "list page")}>{top}{pane ? <div className="tpanes"><div className="tmain">{main}</div><aside className="tside" aria-label="Terminal"><Terminal task={task} /></aside></div> : main}</div>;
});
