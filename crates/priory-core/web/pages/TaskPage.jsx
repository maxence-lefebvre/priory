// The task page (DESIGN.md, Task detail): under a back bar, the title and whose turn it is, the agent's
// words under its face and name, Steer, and the workflow as a ladder, then the thread of what
// happened. A wide screen keeps the terminal and the About list beside them; the open ask's answer
// docks under the thumb.
import { BackTop } from "../components/PhonePage.jsx";
import { memo, useEffect, useMemo, useRef, useState } from "react";
import { ACTS, ENDED, acts, actsOf, pressTask } from "../acts.js";
import { targetOf, threadOf } from "../activity.js";
import { ARM_MS, askHeading, heldOf, openAsksOf, snoozed } from "../asks.js";
import { money } from "../costs.js";
import { faceIndex, faces } from "../faces.js";
import { agentOf, agentsOf, sentenceOf } from "../floor.js";
import { ladderWords, taskRungs } from "../ladder.js";
import { Icon, StateWord, Tile } from "../components/Icon.jsx";
import { Countdown } from "../components/Countdown.jsx";
import { Give } from "../components/Give.jsx";
import { PixelFace } from "../components/Face.jsx";
import { Ladder, Segments } from "../components/Ladder.jsx";
import { Mark, PARTY_MARK } from "../components/Mark.jsx";
import { MenuItem, PopMenu } from "../components/PopMenu.jsx";
import { PageState } from "../components/PageState.jsx";
import { Rebase } from "../components/Rebase.jsx";
import { RemoteActs, Say } from "../components/RemoteActs.jsx";
import { TaskActs } from "../components/TaskActs.jsx";
import { IssueTitle, Section } from "../components/TaskSections.jsx";
import { Thread } from "../components/Thread.jsx";
import { TitleBar } from "../components/TitleBar.jsx";
import { Linked, Time, Words } from "../components/Text.jsx";
import { TurnSentence } from "../components/Turn.jsx";
import { useAsks, useReads, useStore, useTask, useTasks } from "../hooks/useData.js";
import { useQuery } from "@tanstack/react-query";
import { useFlows } from "../hooks/useFlows.js";
import { useKeptScroll } from "../hooks/useKeptScroll.js";
import { useMinute } from "../hooks/useScreen.js";
import { Rows, TerminalPane, terminalRun } from "../components/TerminalPane.jsx";
import { backTo, visitDue, visitSince } from "../pages.js";
import { where } from "../frame.js";
import { history, hrefOf, replace } from "../router.js";
import { post, session } from "../session.js";
import { shown } from "../shown.js";
import { openPulls, pullName } from "../rebase.js";
import { checkSum } from "../stack.js";
import { reviewHref, reviewable } from "../review.js";
import { clockOf, isStopped, ownerAway, remoteActs, remoteId, sentAt, stateWord, stoppedSince, taskLabel, workStep } from "../tasks.js";
import { ago } from "../times.js";
import { AskDock, AskPanel, TookBack, undoLast } from "./Asks.jsx";

/** Z on a task's page undoes this tab's last held answer. */
export function taskKey(event) {
  if (where(hrefOf(history.location)).here !== "tasks") return false;
  // S focuses Say, as it does on Work.
  const say = event.key === "s" ? document.getElementById("say") : null;
  if (say) {
    event.preventDefault();
    say.focus();
    return true;
  }
  if (event.key !== "z" && event.key !== "Z") return false;
  if (!event.repeat) undoLast();
  return true;
}
import { listClass, usePlace } from "./place.js";

/** "was running, 2 h ago": another runner's task while its runner is away, as it last sent it. */
const wasWords = (task) => {
  const sent = sentAt(task);
  return `was ${task.state ?? task.hold}${sent ? `, ${ago(sent)}` : ""}`;
};

// The state line's tile and word: muted with no live dot while another runner is away.
const StateTile = ({ task }) => <Tile state={ownerAway(task) ? "elsewhere" : task.state ?? "elsewhere"} size="sm" />;
// A stopped task says Stopped and when it stopped, as its card on Work does.
const StateWords = ({ task }) => (ownerAway(task) ? <span className="was">{wasWords(task)}</span> : <><span>{stateWord(task)}</span>{isStopped(task) && stoppedSince(task) ? <Time iso={stoppedSince(task)} /> : null}</>);

// When another runner posted what the page shows, said once under the state line. Its detail, read
// on its own, says its own age where it differs.
const SentLine = ({ task }) => {
  const sent = task.id == null ? task.posted : null;
  return sent ? <p className="note"><span>{`As ${task.runner} sent it, `}<Time iso={sent} text={ago(sent)} />{task.dropped ? ". Its older results, asks and steps are only on its runner." : "."}</span></p> : null;
};

// A read of another runner's screen, with the body of a refusal too, since it says why.
async function readScreen(path, signal) {
  const { token } = session.get();
  const response = await fetch(path, { headers: { Authorization: `Bearer ${token}` }, cache: "no-store", signal });
  // A refused token goes to sign-in, as every other read's does.
  if (response.status === 401) throw Object.assign(new Error("the token was refused"), { status: 401, token, path });
  return { status: response.status, body: await response.json().catch(() => ({})) };
}

// Another runner's screen: why it stays there, or how to watch it on its runner.
const ATTACH = <>{" Or run "}<code>{"priory attach TASK --read-only"}</code>{" there."}</>;

/**
 * What the terminal says in place of another runner's screen, or null when it shows one: that a key
 * or a release keeps it there, the runner's reason for sending none, that it waits for the runner,
 * or what else went wrong. @param {any} task @param {boolean} away @param {{ status: number, body: any } | null} read
 */
export function screenNote(task, away, read, error) {
  const { status, body = {} } = read ?? {};
  if (status === 200) return null;
  if (status === 404 && body.unshared) return <>{`This terminal runs on ${task.runner}, and its screen stays there. It shows here once both machines run a release that sends it and set `}<code>{"[log] task_screens = true"}</code>{"."}{ATTACH}</>;
  if (status === 404) return `No screen here: ${body.error ?? `${task.runner} has none`}.`;
  if (status === 503 && body.refused) return `${task.runner} sends no screen now: ${body.error}.`;
  if (away) return `Its screen shows here when ${task.runner} is back.`;
  // Only a 503 that says `fetching` waits for the runner: any other, such as a log this machine
  // cannot reach, says what went wrong.
  if (error || (status && !(status === 503 && body.fetching))) return `Could not read the screen from ${task.runner}: ${error?.message ?? body.error ?? `it answered ${status}`}.`;
  return `Reading the screen from ${task.runner}…`;
}

/**
 * Another runner's live run's screen, read over the log while the page shows it, with its age. A
 * runner that does not share it, its key unset or its release older, says so in one line.
 */
const RemoteScreen = memo(function RemoteScreen({ task, run }) {
  useMinute();
  const away = ownerAway(task);
  const path = `/api/runs/${task.runner}:${run.id}/screen`;
  const { data: read, error } = useQuery({ queryKey: ["screen", task.runner, run.id], queryFn: ({ signal }) => readScreen(path, signal), enabled: useReads(), refetchInterval: 3000, retry: false });
  const { status, body = {} } = read ?? {};
  const screen = status === 200 ? body : null;
  const meta = away ? <span className="was">{wasWords(task)}</span> : <StateWord state="running" />;
  const note = screenNote(task, away, read ? { status, body } : null, error);
  return (
    <Section id="terminal" icon="terminal" title="Terminal" meta={meta}>
      {note ? <p className="note"><span>{note}</span></p> : null}
      {screen ? (
        <div className="termbox">
          {screen.redacted ? <p className="note warn" role="status"><Icon name="shield" size="s15" /><span>{`${screen.redacted} ${screen.redacted === 1 ? "secret" : "secrets"} hidden on this screen`}</span></p> : null}
          <div className="term" role="region" aria-label={`Terminal of run ${run.id} on ${task.runner}`}>
            <div className="term-head"><Icon name="terminal" size="s15" /><span className="mono">{task.runner}</span><span className="rid">{`run ${run.id}`}</span><span className="ro">read-only</span><span className="sp" /><span>{screen.taken ? <Time iso={screen.taken} text={ago(screen.taken)} /> : null}</span></div>
            {/* oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- the screen scrolls sideways, so a keyboard must reach it */}
            <pre id="term-screen" tabIndex="0" aria-label={`Screen, ${screen.width} by ${screen.height}`}><Rows screen={screen} end={away ? "away" : ""} /></pre>
          </div>
        </div>
      ) : null}
    </Section>
  );
});

// Where the terminal is when the page cannot show it: on another runner, or gone with the last run.
const NoTerminal = memo(function NoTerminal({ task }) {
  const last = (task.runs || []).at(-1);
  const remote = task.id == null;
  if (remote && last && !last.ended) return <RemoteScreen task={task} run={last} />;
  if (!remote && (!last?.ended || !ENDED.includes(task.state))) return null;
  return (
    <Section id="terminal" icon="terminal" title="Terminal" meta="">
      <p className="note">{remote
        ? <span>{last ? `This terminal ran on ${task.runner}, and its run ended there.` : `This task's terminal is on ${task.runner}.`}{ATTACH}</span>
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
// A request's first line is Markdown: its heading marks are no part of the title, as the task list strips them too.
const taskHeading = (task) => task.tldr || task.brief?.title || task.brief?.request?.split("\n")[0].replace(/^ {0,3}#{1,6}[ \t]+/, "") || task.title || taskLabel(task.key);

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

// Whether the rebase button sends its line and resumes the task: this machine's blocked task.
const resumes = (task) => task.id != null && task.state === "blocked";

// Each open pull request that conflicts with its base, beside the pin: what the daemon did about it,
// else the button that puts the line in Say.
const Conflicts = memo(function Conflicts({ task }) {
  const pulls = openPulls(task);
  const say = sayId(task);
  return pulls.filter((pull) => pull.conflict).map((pull) => (
    <p key={pull.url ?? pull.number} className="conflict"><Icon name="triangle-alert" size="s15" /><span>{`${pulls.length > 1 ? `${pullName(pull, task.repo)} conflicts` : "Conflicts"} with ${pull.conflict.base ?? "its base"}`}{pull.conflict.woken ? ". The agent was woken to resolve it." : ""}</span>
      {say == null || pull.conflict.woken ? null : <Rebase id={say} pull={pull} repo={task.repo} named={pulls.length > 1} blocked={resumes(task)} />}</p>
  ));
});

// In the dock's quiet acts: the button for each open pull request the head does not already offer it for.
const QuietRebase = memo(function QuietRebase({ task }) {
  const pulls = openPulls(task);
  const say = sayId(task);
  const quiet = pulls.filter((pull) => !pull.conflict || pull.conflict.woken);
  if (say == null || !quiet.length) return null;
  return <span className="task-acts">{quiet.map((pull) => <Rebase key={pull.url ?? pull.number} id={say} pull={pull} repo={task.repo} named={pulls.length > 1} blocked={resumes(task)} />)}</span>;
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

// Work's reader head: the context line and the title, then whose turn it is, the pull request and the stages.
export const TaskHead = memo(function TaskHead({ task }) {
  const turn = task.turn;
  return (
    <>
      <div className="ask task" id="task">
        <p className="ctx"><StateTile task={task} /><span className="mono">{taskLabel(task.key)}</span><StateWords task={task} />{task.id == null ? <span>{`on ${task.runner}`}</span> : null}<span>{workStep(task)}</span><span>{task.lane || ""}</span><span>{task.band || ""}</span>{task.batch == null ? null : <a href={`/batches/${task.batch}`}>{`batch ${task.batch}`}</a>}{task.auto_answer ? <span>Answers asks itself at <b>{task.auto_answer}</b></span> : null}</p>
        <h1 className="question"><Linked text={taskHeading(task)} repo={task.repo} /></h1>
        <IssueTitle title={task.brief?.title} heading={taskHeading(task)} />
      </div>
      <div className="tstick">
        {turn ? <div className="tturn"><Mark kind={isStopped(task) ? "stopped" : PARTY_MARK[turn.party]} /><TurnSentence party={isStopped(task) ? "stopped" : turn.party} why={turn.why} /></div> : null}
        {task.reason && task.reason !== turn?.why ? <p className="reason"><Linked text={task.reason} repo={task.repo} /></p> : null}
        <SentLine task={task} />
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


// The open ask's answer, docked under the thumb. Say and the task's actions sit in Steer, so the
// answer is the one main action while an ask waits.
export const Dock = memo(function Dock({ open, target }) {
  // Once the dock answered one ask, any other it moves to is named.
  const { ask, named } = useDocked(open, target);
  // As the dock grows, a thread read to its end keeps that end above it.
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
  if (!ask) return null;
  // Every ask with options is answered here, as on the Desk's card; one with none takes written words on its page.
  const answer = ask.options?.length
    ? <AskDock ask={ask} named={named} notice fit />
    : <a className="btn primary" href={`/asks/${encodeURIComponent(ask.id)}`}>{`Answer: ${askHeading(ask)}`}</a>;
  return <div className="tdock" tabIndex={-1} ref={dock}>{named ? <DockFor ask={ask} open={open} /> : null}{answer}</div>;
});

/** The agent of the step the task is at, and its face as the floor draws it. */
function useSpeaker(task) {
  const flows = useFlows().data;
  const agents = useMemo(() => agentsOf(flows), [flows]);
  const faceOf = useMemo(() => faces(agents.values()), [agents]);
  const agent = agentOf(agents, task);
  return { agent, face: agent ? faceOf.get(agent) ?? faceIndex(agent) : 0, workflow: flows?.workflows?.find((workflow) => workflow.name === task.workflow) ?? null };
}

// The acts that wait behind the back bar's More, as on the Desk: a red act never sits under Say.
const BEHIND = ["cancel", "release"];

/** The task's acts: its own, or another runner's, with the revision or generation each sends. */
const actsFor = (task) => (task.id == null
  ? { id: remoteId(task), list: remoteActs(task), sent: { generation: task.generation, body: { generation: task.generation } } }
  : { id: task.id, list: actsOf(task.state), sent: { revision: task.revision } });

const MORE = { className: "ghost iconbtn tbmore", "aria-label": "More" };

/**
 * The back bar's More: Cancel task, and Release on another runner's kept task. Cancel arms on its
 * first press and stays open with its countdown, so the second press inside the menu sends it.
 */
export const TaskMore = memo(function TaskMore({ task }) {
  const { armed, busy } = useStore(acts);
  const { failed } = useStore(session);
  const { id, list, sent } = actsFor(task);
  const behind = list.filter((act) => BEHIND.includes(act));
  if (!behind.length) return null;
  const off = busy !== null || Boolean(failed) || (task.id != null && task.revision === undefined);
  return (
    <PopMenu trigger={MORE} label={<Icon name="more" size="s20" />} align="end">{behind.map((act) => {
      const on = armed?.task === id && armed.act === act;
      return (
        <MenuItem key={act} stay={!on && act === "cancel"} disabled={off} className={on ? "armed" : undefined} onClick={() => pressTask(id, act, sent)}>
          {on ? <><span>{`Confirm: ${ACTS[act]}`}<small>{`This press lapses in ${ARM_MS / 1000} s`}</small></span><Countdown at={armed.at} /></> : ACTS[act]}
        </MenuItem>
      );
    })}</PopMenu>
  );
});

/**
 * Who speaks and Steer: the agent's face and name, then the open ask the dock answers, as the
 * Desk's reader draws it, else the agent's newest words, or Priory's own line in its muted voice;
 * then Say, named after the agent, and the task's visible acts under it.
 */
export const Steer = memo(function Steer({ task, agent, face, runner, ask }) {
  useMinute();
  const said = task.state === "done" || ask ? null : sentenceOf(task, terminalRun(task), clockOf(task));
  const say = sayId(task);
  const remote = task.id == null;
  const by = agent ? <p className="by"><PixelFace index={face} /><b>{agent}</b><span>{`Agent · ${task.step}${runner ? ` · ${runner}` : ""}`}</span></p> : null;
  const visible = actsFor(task).list.filter((act) => !BEHIND.includes(act));
  return (
    <section className="steer" aria-label="The agent">
      {ask ? <div className="task-ask" id={`ask-${ask.id}`}><AskPanel ask={ask} by={<>{by}<h2 className="tq"><Linked text={askHeading(ask)} repo={ask.repo ?? task.repo} /></h2></>} /></div> : by}
      {said ? <p className={`tsaid ${said.voice}`}>{said.voice === "agent" ? <span className="sr">{`${agent ?? "The agent"} says: `}</span> : null}<Words text={said.text} />{said.at ? <>{", "}<Time iso={said.at} /></> : null}</p> : null}
      {say == null ? null : <Say id={say} generation={remote ? task.generation : undefined} pulls={task.state === "done" ? openPulls(task) : undefined} repo={task.repo} label={`Steer ${agent ?? "the agent"} · read on its next turn`} />}
      <div className="tacts">
        {remote ? <><RemoteActs task={task} say={false} only={visible} /><Give task={task} /></> : <TaskActs task={task.id} only={visible} revision={task.revision} />}
        <QuietRebase task={task} />
      </div>
    </section>
  );
});

/**
 * What the turn adds to the state line, or null: nothing while an agent runs, since the byline
 * names the step and the ladder the run, nor for an ask the page shows. Otherwise its reason, past
 * a leading "done" or "dropped" the state word already says.
 */
export function turnWords(task, ask) {
  const turn = task.turn;
  if (!turn?.why || (turn.party === "agent" && task.state === "running") || (ask && turn.on?.kind === "ask")) return null;
  const rest = turn.why.replace(/^(done|dropped)(: |, |$)/, "").trim();
  return rest && rest !== task.state && rest !== task.reason ? rest : null;
}

// The head: the title, the state line with what the turn adds to it, then the pull request, its review and its conflicts.
const Head = memo(function Head({ task, runner, ask }) {
  const words = turnWords(task, ask);
  return (
    <div className="thead" id="task">
      <h1 className="ttitle"><Linked text={taskHeading(task)} repo={task.repo} /></h1>
      <IssueTitle title={task.brief?.title} heading={taskHeading(task)} />
      <p className="ctx"><StateTile task={task} /><StateWords task={task} />{words ? <span><Linked text={words} repo={task.repo} /></span> : null}<span className="mono">{taskLabel(task.key)}</span>{runner ? <span>{task.id == null ? `on ${runner}` : runner}</span> : null}{task.lane ? <span>{task.lane}</span> : null}</p>
      {task.reason && task.reason !== task.turn?.why ? <p className="reason"><Linked text={task.reason} repo={task.repo} /></p> : null}
      <SentLine task={task} />
      <PullPin pr={task.pull_request} />
      {reviewable(task) ? <a className="btn secondary review-link" href={reviewHref(task.id)}><Icon name="file-text" size="s15" />{`Review the diff, ${task.diff.files} ${task.diff.files === 1 ? "file" : "files"}`}</a> : null}
      <Conflicts task={task} />
    </div>
  );
});

// The rungs of the last draw while they say the same, so a refresh that changed nothing on the
// ladder redraws none of its rungs.
function useSameRungs(rungs) {
  const text = JSON.stringify(rungs);
  return useMemo(() => JSON.parse(text), [text]);
}

/**
 * What the page says of the prompts, scores and costs another runner keeps, or null once they are
 * here: that its runner does not share them, its key unset or its release older, or that they come.
 */
const DETAIL_LAG_MS = 2 * 60 * 1000;

export function detailNote(task) {
  const detail = task.detail;
  if (!detail) return `${task.runner} keeps each run's model, tokens and time. This page shows what it posted.`;
  if (detail.error) return `Could not ask ${task.runner} for its prompts, scores and costs: ${detail.error}.`;
  if (detail.reason) return `${task.runner} sent no prompts, scores or costs: ${detail.reason}.`;
  if (detail.state === "off" || detail.state === "older") return <>{`${task.runner} keeps this task's prompts, scores and costs. They show here once both machines run a release that sends them and set `}<code>{"[log] task_details = true"}</code>{"."}</>;
  if (detail.state === "fetching") return `Reading the prompts, scores and costs from ${task.runner}…`;
  if (detail.state === "away" && !detail.read) return `${task.runner} sent no prompts, scores or costs before it went away.`;
  // The detail is read apart from the post, so an older one says its own age.
  if (detail.read && task.posted && Date.parse(task.posted) - Date.parse(detail.read) > DETAIL_LAG_MS) return <>{`Its prompts and costs are as ${task.runner} read them, `}<Time iso={detail.read} text={ago(detail.read)} />{"."}</>;
  return null;
}

/** The workflow as a ladder: a rung per step, with each step's latest run's model, tokens and time. */
const Workflow = memo(function Workflow({ task, workflow }) {
  useMinute();
  const away = ownerAway(task);
  const was = away ? wasWords(task) : null;
  // While its runner is away, the current step says what it last was, and no clock moves past then.
  const rungs = useSameRungs(taskRungs(task, workflow, clockOf(task)).rungs.map((rung) => (rung.current && was ? { ...rung, state: "away", word: was } : rung)));
  if (!rungs.length) return null;
  const { words } = ladderWords(rungs);
  const remote = task.id == null;
  const note = remote ? detailNote(task) : null;
  return (
    <section className="tladder" aria-labelledby="task-steps">
      <h2 id="task-steps">Workflow</h2>
      <p className="lstate"><Segments rungs={rungs} /><span>{task.workflow ? <><span className="mono">{task.workflow}</span>{": "}</> : null}{words}</span></p>
      <Ladder label={`Steps of ${task.workflow ?? "the task"}`} rungs={rungs} />
      {note ? <p className="note"><span>{note}</span></p> : null}
    </section>
  );
});

/** About this task: where it runs, its lane, its workflow and step, its age and what it spent so far. */
const About = memo(function About({ task, runner }) {
  const started = task.runs?.find((run) => run.started)?.started;
  const ended = ENDED.includes(task.state);
  const rows = [
    ["Machine", runner ?? "This machine"],
    ["Lane", [task.lane || "None", task.band].filter(Boolean).join(", ")],
    ["Workflow", workStep(task) ? `${task.workflow}, at ${task.state === "done" ? "the end" : task.step}` : "None"],
    [started ? "Started" : "Changed", (started ?? task.since) ? <Time iso={started ?? task.since} text={ago(started ?? task.since)} /> : "Not yet"],
    ...(task.spent_usd == null ? [] : [["Spent", `${money(task.spent_usd)}${ended ? "" : " so far"}`]]),
    ...(task.batch == null ? [] : [["Batch", <a key="batch" href={`/batches/${task.batch}`}>{`batch ${task.batch}`}</a>]]),
    ...(task.auto_answer ? [["Answers", <span key="auto">{"its own asks at "}<b>{task.auto_answer}</b></span>]] : []),
  ];
  return (
    <section className="tabout" aria-labelledby="task-about">
      <h2 id="task-about">About this task</h2>
      <dl className="about">{rows.map(([name, value]) => <div key={name}><dt>{name}</dt><dd>{value}</dd></div>)}</dl>
    </section>
  );
});

const NONE = [];

export const TaskPage = memo(function TaskPage({ id }) {
  const { entry, href, size } = usePlace();
  const wide = size === "wide";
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
  const speaker = useSpeaker(task ?? {});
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
  // at its top. With two open asks, it opens at the entry of the one the dock answers.
  const docked = !target && open.length > 1 ? `ask-${dockAsk(open, null).id}` : null;
  const scroll = useKeptScroll(href, loaded && Boolean(asksRead), target || docked || false);
  const more = task ? <TaskMore task={task} /> : null;
  const top = size === "compact"
    ? <BackTop href={back} label={label}>{more}</BackTop>
    : <TitleBar back={{ href: back, label }} crumb={<span className="tkey mono">{task ? taskLabel(task.key) : `Task ${id}`}</span>} kind="titlebarback">{more}</TitleBar>;
  if (!task) return <div className={listClass(size, "list page")}>{top}<h1 className="sr">Task {id}</h1><PageState what={`task ${id}`} error={error} shape="detail" /></div>;
  // This machine's own task names no runner, so the page reads no queue for one.
  const runner = task.runner ?? null;
  const facts = <><Terminal task={task} /><About task={task} runner={runner} /></>;
  // The ask the dock answers shows under the agent's face; the thread keeps the others.
  const asked = open.length ? dockAsk(open, target) : null;
  const rest = asked ? open.filter((each) => each !== asked) : open;
  return (
    <div className={`${listClass(size, "list page")} tpage`}>
      {top}
      <div className={wide ? "tpanes" : "tone"}>
        <div className="tmain">
          {/* oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- a done task may hold nothing to focus, so a keyboard must reach the page to scroll it */}
          <div className="scroll" id="task-scroll" ref={scroll} tabIndex={0}>
            <div className="tcol">
              <Head task={task} runner={runner} ask={asked} />
              {error ? <p className="note" role="status">{`Could not read task ${id} again: ${error.message}. This is its last read.`}</p> : null}
              <Steer task={task} agent={speaker.agent} face={speaker.face} runner={task.id == null ? runner : null} ask={asked} />
              <Workflow task={task} workflow={speaker.workflow} />
              {wide ? null : facts}
              <section className="thappened" aria-labelledby="task-happened">
                <h2 id="task-happened">What happened</h2>
                <Thread task={task} tasks={tasks} rows={rows} open={rest} target={target} terminal={null} />
              </section>
            </div>
          </div>
          <Dock key={task.id ?? task.key} open={open} target={target} />
          <TookBack />
        </div>
        {wide ? <aside className="tside" aria-label="Terminal and facts">{facts}</aside> : null}
      </div>
    </div>
  );
});
