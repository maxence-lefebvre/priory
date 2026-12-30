// A task's row in a list (DESIGN.md, Task row and run row), as Work, History and the Desk draw it,
// and a live run's row on the Desk. Its mark and sentence are the server's `turn`. Work alone passes
// `query`, which marks the letters a search found.
import { memo } from "react";
import { runHref } from "../runs.js";
import { prStack } from "../stack.js";
import { hits, isStopped, remoteSent, staleSeen, stateWord, stoppedSince, taskHref, taskLabel } from "../tasks.js";
import { ago } from "../times.js";
import { Icon, Tile } from "./Icon.jsx";
import { Mark, PARTY_MARK } from "./Mark.jsx";
import { Time } from "./Text.jsx";
import { Key, TurnSentence, marked } from "./Turn.jsx";

const BatchTag = ({ task }) => (task.batch == null ? null : <a className="tag" href={`/batches/${task.batch}`}><Icon name="layers" size="s13" />{`batch ${task.batch}`}</a>);
// "3 PRs" for a task with a stack of two or more. The queue carries no stacks; the tasks listing does.
const PrsTag = ({ stack }) => {
  const { label } = prStack(stack);
  return label ? <span className="tag">{label}</span> : null;
};
// The link's name is the whole key, so a screen reader hears "ENG-239", not its parts.
const KeyLink = ({ task, href, query }) => <a href={href} aria-label={taskLabel(task.key)} title={task.id == null ? `task on ${task.runner}` : `task ${task.id}`}><Key value={task.key} query={query} /></a>;

/** `text` with the letters `query` finds in it in bold, underlined. A key `breaks` into parts after
 * each `@`, `:` and date, and each part wraps whole. */
const Hit = memo(function Hit({ text, query, breaks }) {
  const found = new Set(query && text ? hits(query, text) : null);
  const parts = breaks && text ? text.split(/(?<=@|\D:|\dT)/) : [];
  if (parts.length < 2) return found.size ? marked(text, found) : text;
  let end = 0;
  return parts.map((part) => {
    const from = end;
    end += part.length;
    return <span key={from} className="part">{marked(text, found, from, end)}</span>;
  });
});

// A row's workflow and step as `workStep` words them, each marked on its own, so Work can keep the step alone.
const WorkStep = memo(function WorkStep({ task, query }) {
  const parts = [task.workflow, task.step !== task.workflow && task.step].filter(Boolean);
  return parts.map((part, at) => <span key={part}><Hit text={part} query={query} />{at < parts.length - 1 ? ", " : null}</span>);
});

const title = (task) => task.title || task.tldr || "";
// A changed row's dot and bold title come from CSS; a screen reader hears the word.
const Changed = ({ task }) => (task.changed ? <span className="sr">Changed. </span> : null);
// A title, or "No title yet" muted: never the key twice.
const Title = memo(function Title({ task, query, className = "" }) {
  const text = title(task);
  return <span className={`${className}${text ? "" : " t3"}`.trim() || undefined}>{text ? <Hit text={text} query={query} /> : "No title yet"}</span>;
});

// Another runner's task: the last act this machine sent it, and what came of it.
const TONE = { action: "t-action", warn: "t-warn", quiet: "" };
const Sent = ({ task }) => {
  const sent = remoteSent(task);
  return sent ? <p className={`turn ${TONE[sent.tone]}`}>{sent.text}</p> : null;
};

// A runner's name, and when it was last seen once that says something.
const Runner = ({ task }) => {
  const seen = staleSeen(task, ago);
  return <>{task.runner ?? ""}{seen ? <span className="t-warn">{` ${seen}`}</span> : null}</>;
};

// What stopped is the person's turn, drawn stopped. A dropped task is not done: it keeps its muted
// tile. A server from before `turn` sends none: the row keeps its state's tile and the daemon's reason.
const markOf = (turn, state) => (["failed", "blocked"].includes(state) ? "stopped" : PARTY_MARK[turn.party]);
const Lead = ({ task, size }) => (task.turn && task.state !== "dropped" ? <Mark kind={markOf(task.turn, task.state)} /> : <Tile state={task.id == null ? "elsewhere" : task.state} size={size} />);
const Why = ({ task }) => (task.turn ? <TurnSentence party={isStopped(task) ? "stopped" : task.turn.party} why={task.turn.why} /> : task.reason ? <p className="turn">{task.reason}</p> : null);

/** A task's row in a list, this runner's or another's. `stack` is its pull requests, from the tasks
 * listing; `place` leads its meta line, and `children` follow, as Work's Move. `open` names it for
 * Work's reader, which a tap opens instead of its page, and `current` marks it picked. Each part of
 * the meta line has a class, so Work's CSS keeps the key, the step and the runner alone. */
export const TaskListRow = memo(function TaskListRow({ task, stack = task.stack, query, place = null, open, current, children }) {
  const href = taskHref(task.id, task.key, task.runner);
  return (
    <div className={`row trow${task.changed ? " changed" : ""}${task.id == null ? " remote" : ""}`} data-href={href} data-pane={open} aria-current={current ? "true" : undefined}><Changed task={task} /><Lead task={task} />
      <Title task={task} query={query} className="ti" /><span className="age"><Time iso={isStopped(task) ? stoppedSince(task) : task.since} /></span>
      <span className="meta">{place}<KeyLink task={task} href={href} query={query} /><span className="ws"><WorkStep task={task} query={query} /></span><span className="xs">{stateWord(task)}</span><PrsTag stack={stack} /><span className="fit"><BatchTag task={task} /></span>{task.lane ? <span className="xs"><Hit text={task.lane} query={query} /></span> : null}{task.band ? <span className="xs">{task.band}</span> : null}{task.runner ? <span className="rn"><Runner task={task} /></span> : null}</span>
      <Why task={task} /><Sent task={task} />{children}</div>
  );
});

const agentModel = (run) => [run.agent, run.model].filter(Boolean).join(", ") || "no agent";
const RunKey = ({ run, task, query }) => <a href={runHref(run)} aria-label={taskLabel(task.key)} title={task.id == null ? `task on ${task.runner}, run ${run.run}` : `task ${task.id}, run ${run.run}`}><Key value={task.key} query={query} /></a>;

// A live run's turn: the agent's, unless the server says another party has it, such as an open ask.
// Its sentence shows only then, as the meta line already names the step.
const RunMark = ({ turn }) => <Mark kind={turn ? PARTY_MARK[turn.party] : "agent"} />;
const RunWhy = ({ turn }) => (turn && turn.party !== "agent" ? <TurnSentence party={turn.party} why={turn.why} /> : null);

/** A live run: its task, step, agent and model, band, runner and age. `runners` shows the runner.
 * The queue's and the desk's runs carry their task's key, title and turn themselves. */
export const RunningListRow = memo(function RunningListRow({ run, task = { id: run.task, key: run.key, title: run.title, runner: run.runner }, query, runners = true }) {
  const turn = run.turn ?? task.turn;
  return (
    <div className="row trow" data-href={runHref(run)}><RunMark turn={turn} />
      <Title task={task} query={query} className="ti" /><span className="age"><Time iso={run.started} /></span>
      <span className="meta"><RunKey run={run} task={task} query={query} /><span><Hit text={run.step} query={query} /></span><span>{agentModel(run)}</span>{run.band ? <span>{`band ${run.band}`}</span> : null}{runners && task.runner ? <span>{task.runner}</span> : null}<span>{`run ${run.run}`}</span></span><RunWhy turn={turn} /></div>
  );
});
