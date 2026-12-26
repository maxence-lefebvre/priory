// A task's row in a list or a table (DESIGN.md, Task row and run row), as Tasks, Queue and the Desk
// draw it, and a live run's row in Tasks' Running now. Its mark and sentence are the server's `turn`.
// Tasks alone passes `query`, which marks the letters a search found, and `runners`, set in a
// factory of several runners.
import { Fragment, memo } from "react";
import { runHref } from "../runs.js";
import { prStack } from "../stack.js";
import { hits, remoteSent, staleSeen, taskHref, taskLabel } from "../tasks.js";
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
export const Hit = memo(function Hit({ text, query, breaks }) {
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

// A row's workflow and step as `workStep` words them, each marked on its own.
const WorkStep = memo(function WorkStep({ task, query }) {
  const parts = [task.workflow, task.step !== task.workflow && task.step].filter(Boolean);
  return parts.map((part, at) => <Fragment key={part}>{at ? ", " : ""}<Hit text={part} query={query} /></Fragment>);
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
const Why = ({ task }) => (task.turn ? <TurnSentence party={task.turn.party} why={task.turn.why} /> : task.reason ? <p className="turn">{task.reason}</p> : null);

/** A task's row in a list, this runner's or another's. `stack` is its pull requests, from the tasks
 * listing; `place` leads its meta line, and `children` follow, as the Queue's Move. */
export const TaskListRow = memo(function TaskListRow({ task, stack = task.stack, query, place = null, children }) {
  const href = taskHref(task.id, task.key, task.runner);
  return (
    <div className={`row trow${task.changed ? " changed" : ""}${task.id == null ? " remote" : ""}`} data-href={href}><Changed task={task} /><Lead task={task} />
      <Title task={task} query={query} className="ti" /><span className="age"><Time iso={task.since} /></span>
      <span className="meta">{place}<KeyLink task={task} href={href} query={query} /><span><WorkStep task={task} query={query} /></span><span>{task.state ?? task.hold}</span><PrsTag stack={stack} /><BatchTag task={task} />{task.lane ? <span><Hit text={task.lane} query={query} /></span> : null}{task.band ? <span>{task.band}</span> : null}{task.runner ? <span><Runner task={task} /></span> : null}</span>
      <Why task={task} /><Sent task={task} />{children}</div>
  );
});

/** A task's row in the Tasks table, this runner's or another's. */
export const TaskTableRow = memo(function TaskTableRow({ task, query, runners }) {
  const href = taskHref(task.id, task.key, task.runner);
  return (
    <tr className={[task.changed && "changed", task.id == null && "remote"].filter(Boolean).join(" ") || undefined} data-href={href}><td><Changed task={task} /><span className="sti"><Lead task={task} size="sm" />{task.state ?? task.hold}</span></td><td className="mono"><KeyLink task={task} href={href} query={query} /></td>
      <td className="q full"><span className="line"><Title task={task} query={query} /><PrsTag stack={task.stack} /><BatchTag task={task} /></span><Why task={task} /><Sent task={task} /></td>
      <td className="wf"><Hit text={task.workflow ?? ""} query={query} />{task.step && task.step !== task.workflow ? <>{" "}<span className="t3 part"><Hit text={task.step} query={query} /></span></> : null}</td>{runners ? <td><Runner task={task} /></td> : null}<td><Hit text={task.lane || ""} query={query} /></td><td>{task.band || ""}</td><td className="r"><Time iso={task.since} /></td>
      <td className="go"><Icon name="chevron-right" size="s15" /></td></tr>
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

export const RunningTableRow = memo(function RunningTableRow({ run, task, query, runners }) {
  const turn = run.turn ?? task.turn;
  return (
    <tr data-href={runHref(run)}><td><span className="sti"><RunMark turn={turn} />running</span></td><td className="mono"><RunKey run={run} task={task} query={query} /></td>
      <td className="q full"><span className="line"><Title task={task} query={query} /></span><RunWhy turn={turn} /></td><td className="wf"><Hit text={run.step} query={query} /></td><td>{`${run.agent || "no agent"} `}<span className="t3">{run.model || ""}</span></td>
      {runners ? <td>{task.runner ?? ""}</td> : null}<td className="r"><Time iso={run.started} /></td><td className="go"><Icon name="chevron-right" size="s15" /></td></tr>
  );
});
