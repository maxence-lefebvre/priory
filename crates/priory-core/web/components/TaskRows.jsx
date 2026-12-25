// A task's row in a list or a table (DESIGN.md, Task row and run row), as Tasks and Queue draw it,
// and a live run's row in Tasks' Running now.
// Another runner's task has its hold for a state until it posts one. Tasks alone passes `query`,
// which marks the letters a search found, and `runners`, set in a factory of several runners.
import { Fragment, memo } from "react";
import { role } from "../icons.js";
import { runHref } from "../runs.js";
import { prStack } from "../stack.js";
import { elsewhere, hits, remoteSent, staleSeen, taskHref, taskLabel } from "../tasks.js";
import { ago } from "../times.js";
import { Icon, StateWord, Tile } from "./Icon.jsx";
import { Time } from "./Text.jsx";
import { Line1 } from "./Lists.jsx";

export const reasonShown = (task) => Boolean(task.reason) && ["blocked", "held", "failed", "dropped"].includes(task.state);

const BatchTag = ({ task }) => (task.batch == null ? null : <a className="tag" href={`/batches/${task.batch}`}><Icon name="layers" size="s13" />{`batch ${task.batch}`}</a>);
// "3 PRs" for a task with a stack of two or more. The queue carries no stacks; the tasks listing does.
const PrsTag = ({ stack }) => {
  const { label } = prStack(stack);
  return label ? <span className="tag">{label}</span> : null;
};
// A table's cell is the mono one, a list's link.
const KeyLink = ({ id, label, cell, query }) => <a className={cell ? undefined : "mono"} href={`/tasks/${id}`} title={`task ${id}`}><Hit text={label} query={query} breaks /></a>;

/** `text` with the letters `query` finds in it in bold, underlined. A key `breaks` into parts after
 * each `@`, `:` and date, and each part wraps whole. */
export const Hit = memo(function Hit({ text, query, breaks }) {
  const found = query && text ? hits(query, text) : null;
  const marked = new Set(found);
  const mark = (from, end) => {
    const parts = [];
    for (let to = from; from < end; from = to) {
      while (to < end && marked.has(to) === marked.has(from)) to += 1;
      parts.push(marked.has(from) ? <b key={from} className="hit">{text.slice(from, to)}</b> : text.slice(from, to));
    }
    return parts;
  };
  const parts = breaks && text ? text.split(/(?<=@|\D:|\dT)/) : [];
  if (parts.length < 2) return found?.length ? mark(0, text.length) : text;
  let end = 0;
  return parts.map((part) => {
    const from = end;
    end += part.length;
    return <span key={from} className="part">{mark(from, end)}</span>;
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

const TONE = { action: "t-action", warn: "t-warn", quiet: "" };
const Sent = ({ task }) => {
  const sent = remoteSent(task);
  return sent ? <span className={TONE[sent.tone]}>{sent.text}</span> : null;
};

// A Runner cell: the runner's name, and when it was last seen once that says something.
const Runner = ({ task }) => {
  const seen = staleSeen(task, ago);
  return <>{task.runner ?? ""}{seen ? <span className="t-warn">{` ${seen}`}</span> : null}</>;
};

// Another runner's task opens its own page, `/tasks/<runner>:<key>`, as a task here does.
const RemoteListRow = memo(function RemoteListRow({ task, query }) {
  const href = taskHref(null, task.key, task.runner);
  const sent = remoteSent(task);
  return (
    <div className="row remote" data-href={href}><Tile state="elsewhere" />
      <Line1 age={<span className="age"><Time iso={task.since} /></span>}><a className="mono" href={href} title={`task on ${task.runner}`}><Hit text={taskLabel(task.key)} query={query} breaks /></a><span><Hit text={task.workflow || ""} query={query} /></span><span>{task.state ?? task.hold}</span></Line1>
      <Title task={task} query={query} className="l2 r" />{sent ? <span className="l3"><Sent task={task} /></span> : null}<span className="l3"><span><Runner task={task} /></span><span><Hit text={task.lane || ""} query={query} /></span></span>
      <span className="chev"><Icon name="chevron-right" size="s15" /></span></div>
  );
});

const RemoteTableRow = memo(function RemoteTableRow({ task, query }) {
  const href = taskHref(null, task.key, task.runner);
  const sent = remoteSent(task);
  return (
    <tr className="remote" data-href={href}><td><span className="sti"><Tile state="elsewhere" size="sm" />{task.state ?? task.hold}</span></td><td className="mono"><a href={href} title={`task on ${task.runner}`}><Hit text={taskLabel(task.key)} query={query} breaks /></a></td>
      <td className="q full"><span className="line"><Title task={task} query={query} /></span>{sent ? <span className="why"><Sent task={task} /></span> : null}</td>
      <td className="wf"><Hit text={task.workflow || ""} query={query} /></td><td><Runner task={task} /></td><td><Hit text={task.lane || ""} query={query} /></td><td>{task.band || ""}</td><td className="r"><Time iso={task.since} /></td><td className="go"><Icon name="chevron-right" size="s15" /></td></tr>
  );
});

/** A task's row in a list. `stack` is its pull requests, from the tasks listing. */
export const TaskListRow = memo(function TaskListRow({ task, stack = task.stack, query }) {
  if (elsewhere(task, ago)) return <RemoteListRow task={task} query={query} />;
  const line3 = reasonShown(task) ? <><span className={`t-${role(task.state)}`}>{task.reason}</span><BatchTag task={task} /></> : <><span><Hit text={task.lane || ""} query={query} /></span><span>{task.band || ""}</span><BatchTag task={task} /></>;
  return (
    <div className={task.changed ? "row changed" : "row"} data-href={`/tasks/${task.id}`}><Changed task={task} /><Tile state={task.state} />
      <Line1 age={<span className="age"><Time iso={task.since} /></span>}><KeyLink id={task.id} label={taskLabel(task.key)} query={query} /><span><WorkStep task={task} query={query} /></span><span>{task.state}</span><PrsTag stack={stack} /></Line1>
      <Title task={task} query={query} className="l2 r" /><span className="l3">{line3}</span><span className="chev"><Icon name="chevron-right" size="s15" /></span></div>
  );
});

/** A task's row in the Tasks table. */
export const TaskTableRow = memo(function TaskTableRow({ task, query, runners }) {
  if (elsewhere(task, ago)) return <RemoteTableRow task={task} query={query} />;
  return (
    <tr className={task.changed ? "changed" : undefined} data-href={`/tasks/${task.id}`}><td><Changed task={task} /><StateWord state={task.state} /></td><td className="mono"><KeyLink id={task.id} label={taskLabel(task.key)} cell query={query} /></td>
      <td className="q full"><span className="line"><Title task={task} query={query} /><BatchTag task={task} /></span>{reasonShown(task) ? <span className={`why t-${role(task.state)}`}>{task.reason}</span> : null}</td>
      <td className="wf"><Hit text={task.workflow ?? ""} query={query} />{task.step !== task.workflow ? <>{" "}<span className="t3 part"><Hit text={task.step} query={query} /></span></> : null}</td>{runners ? <td>{task.runner ?? ""}</td> : null}<td><Hit text={task.lane || ""} query={query} /></td><td>{task.band || ""}</td><td className="r"><Time iso={task.since} /></td>
      <td className="go"><Icon name="chevron-right" size="s15" /></td></tr>
  );
});

const agentModel = (run) => [run.agent, run.model].filter(Boolean).join(", ") || "no agent";

/** A live run in Running now: its task, step, agent and model, runner and age. `runners` shows the runner. */
export const RunningListRow = memo(function RunningListRow({ run, task, query, runners }) {
  return (
    <div className="row" data-href={runHref(run)}><Tile state="running" />
      <Line1 age={<span className="age"><Time iso={run.started} /></span>}><a className="mono" href={runHref(run)} title={task.id == null ? `task on ${task.runner}, run ${run.run}` : `task ${task.id}, run ${run.run}`}><Hit text={taskLabel(task.key)} query={query} breaks /></a><span><Hit text={run.step} query={query} /></span><span>running</span></Line1>
      <Title task={task} query={query} className="l2 r" /><span className="l3"><span>{agentModel(run)}</span>{runners && task.runner ? <span>{task.runner}</span> : null}<span>{`run ${run.run}`}</span></span><span className="chev"><Icon name="chevron-right" size="s15" /></span></div>
  );
});

export const RunningTableRow = memo(function RunningTableRow({ run, task, query, runners }) {
  return (
    <tr data-href={runHref(run)}><td><StateWord state="running" /></td><td className="mono"><a href={runHref(run)} title={task.id == null ? `task on ${task.runner}, run ${run.run}` : `task ${task.id}, run ${run.run}`}><Hit text={taskLabel(task.key)} query={query} breaks /></a></td>
      <td className="q full"><span className="line"><Title task={task} query={query} /></span></td><td className="wf"><Hit text={run.step} query={query} /></td><td>{`${run.agent || "no agent"} `}<span className="t3">{run.model || ""}</span></td>
      {runners ? <td>{task.runner ?? ""}</td> : null}<td className="r"><Time iso={run.started} /></td><td className="go"><Icon name="chevron-right" size="s15" /></td></tr>
  );
});
