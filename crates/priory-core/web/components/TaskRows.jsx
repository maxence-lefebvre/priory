// A task's row in a list or a table (DESIGN.md, Task row and run row), as Tasks and Queue draw it,
// and a live run's row in Tasks' Running now.
// Another runner's task has its hold for a state, and no page here: a tap opens its actions in place.
// Tasks alone passes `query`, which marks the letters a search found, and `quiet`, set when it says
// the rows' one runner above them.
import { Fragment, memo, useEffect } from "react";
import { acts, disarmTask, draft, writeTask } from "../acts.js";
import { role } from "../icons.js";
import { runHref } from "../runs.js";
import { prStack } from "../stack.js";
import { store } from "../store.js";
import { elsewhere, hits, remoteActs, remoteId, remoteSent, taskLabel } from "../tasks.js";
import { ago } from "../times.js";
import { useStore } from "../hooks/useData.js";
import { Icon, StateWord, Tile } from "./Icon.jsx";
import { TaskActs } from "./TaskActs.jsx";
import { Time } from "./Text.jsx";

// The remote task row opened in place, by its id `runner:key`. A rotation swaps the List for the Page.
export const remoteOpen = store(null);
const toggleRemote = (id) => remoteOpen.set(remoteOpen.get() === id ? null : id);

export const reasonShown = (task) => Boolean(task.reason) && ["blocked", "held", "failed", "dropped"].includes(task.state);

const BatchTag = ({ task }) => (task.batch == null ? null : <a className="tag" href={`/batches/${task.batch}`}><Icon name="layers" size="s13" />{`batch ${task.batch}`}</a>);
// "3 PRs" for a task with a stack of two or more. The queue carries no stacks; the tasks listing does.
const PrsTag = ({ stack }) => {
  const { label } = prStack(stack);
  return label ? <span className="tag">{label}</span> : null;
};
// A table's cell is the mono one, a list's link.
const KeyLink = ({ id, label, cell, query }) => <a className={cell ? undefined : "mono"} href={`/tasks/${id}`} title={`task ${id}`}><Hit text={label} query={query} /></a>;

/** `text` with the letters `query` finds in it in bold, underlined. */
export const Hit = memo(function Hit({ text, query }) {
  const found = query && text ? hits(query, text) : null;
  if (!found?.length) return text;
  const marked = new Set(found);
  const parts = [];
  for (let from = 0, to = 0; from < text.length; from = to) {
    while (to < text.length && marked.has(to) === marked.has(from)) to += 1;
    parts.push(marked.has(from) ? <b key={from} className="hit">{text.slice(from, to)}</b> : text.slice(from, to));
  }
  return parts;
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

const Toggle = ({ id, open, label }) => (
  <button type="button" id={`remote-${id}`} className="chev" data-action="remote-open" data-task={id} aria-expanded={open ? "true" : "false"} aria-label={`${open ? "Close" : "Open"} the actions of ${label}`}>
    <Icon name={open ? "chevron-up" : "chevron-down"} size="s15" />
  </button>
);

const RemoteSay = memo(function RemoteSay({ id, generation }) {
  const { busy, drafts } = useStore(acts);
  const text = drafts.get(id) ?? "";
  const submit = (event) => {
    event.preventDefault();
    if (text.trim() && busy === null) writeTask(id, "say", { text: text.trim(), generation });
  };
  return (
    <form className="writeform" onSubmit={submit}>
      <label className="sr" htmlFor="say">Say to the agent</label>
      <textarea id="say" name="text" rows="2" placeholder="Say to the agent" value={text} onChange={(event) => draft(id, event.target.value)} />
      <button type="submit" className="btn primary" aria-disabled={busy === id ? "true" : undefined}>Say</button>
    </form>
  );
});

function RemoteActions({ task }) {
  const id = remoteId(task);
  const armed = useStore(acts).armed;
  // A Cancel armed on another runner's task holds for the generation the list shows.
  useEffect(() => {
    if (armed?.task === id && armed.generation !== task.generation) disarmTask();
  }, [armed, id, task.generation]);
  return (
    <>
      <TaskActs task={id} only={remoteActs(task)} generation={task.generation} />
      {task.hold === "kept" ? <RemoteSay id={id} generation={task.generation} /> : null}
      <p className="note acts-note"><Icon name="corner-down-right" size="s15" /><span>{`This task runs on ${task.runner}. An action goes there through the log, and ${task.runner} applies it when it reads it.`}</span></p>
    </>
  );
}

/** A tap on a remote row opens its actions, but not one inside its actions or its Say. True: it was one. */
export function remoteClick(event) {
  const row = event.target.closest('[data-action="remote-open"]');
  if (!row || event.target.closest("form, .task-acts")) return Boolean(row);
  toggleRemote(row.dataset.task);
  return true;
}

const RemoteListRow = memo(function RemoteListRow({ task, query, quiet }) {
  const id = remoteId(task);
  const open = useStore(remoteOpen) === id;
  const label = taskLabel(task.key);
  const sent = remoteSent(task);
  const where = quiet ? <><span><Hit text={task.lane || ""} query={query} /></span><span>{task.band || ""}</span></> : <span>{elsewhere(task, ago)}</span>;
  return (
    <div className="row remote" data-action="remote-open" data-task={id}><Tile state="elsewhere" />
      <span className="l1"><span className="mono"><Hit text={label} query={query} /></span><span><Hit text={task.workflow || ""} query={query} /></span><span>{task.state ?? task.hold}</span><span className="age"><Time iso={task.since} /></span></span>
      <Title task={task} query={query} className="l2 r" />{sent ? <span className="l3"><Sent task={task} /></span> : null}<span className="l3">{where}</span>
      <Toggle id={id} open={open} label={label} />{open ? <RemoteActions task={task} /> : null}</div>
  );
});

const RemoteTableRow = memo(function RemoteTableRow({ task, query, quiet }) {
  const id = remoteId(task);
  const open = useStore(remoteOpen) === id;
  const label = taskLabel(task.key);
  const sent = remoteSent(task);
  return (
    <>
      <tr className="remote" data-action="remote-open" data-task={id}><td><span className="sti"><Tile state="elsewhere" size="sm" />{task.state ?? task.hold}</span></td><td className="mono"><Hit text={label} query={query} /></td>
        <td className="q full"><span className="line"><Title task={task} query={query} /></span>{sent ? <span className="why"><Sent task={task} /></span> : null}{quiet ? null : <span className="why t3">{elsewhere(task, ago)}</span>}</td>
        <td><Hit text={task.workflow || ""} query={query} /></td><td><Hit text={task.lane || ""} query={query} /></td><td>{task.band || ""}</td><td className="r"><Time iso={task.since} /></td><td className="go"><Toggle id={id} open={open} label={label} /></td></tr>
      {/* oxlint-disable-next-line jsx-a11y/control-has-associated-label -- the empty cells line the actions up under the title, as before React */}
      {open ? <tr className="remote-acts"><td /><td /><td colSpan={6}><RemoteActions task={task} /></td></tr> : null}
    </>
  );
});

/** A task's row in a list. `stack` is its pull requests, from the tasks listing. */
export const TaskListRow = memo(function TaskListRow({ task, stack = task.stack, query, quiet }) {
  if (elsewhere(task, ago)) return <RemoteListRow task={task} query={query} quiet={quiet} />;
  const line3 = reasonShown(task) ? <><span className={`t-${role(task.state)}`}>{task.reason}</span><BatchTag task={task} /></> : <><span><Hit text={task.lane || ""} query={query} /></span><span>{task.band || ""}</span><BatchTag task={task} /></>;
  return (
    <div className={task.changed ? "row changed" : "row"} data-href={`/tasks/${task.id}`}><Changed task={task} /><Tile state={task.state} />
      <span className="l1"><KeyLink id={task.id} label={taskLabel(task.key)} query={query} /><span><WorkStep task={task} query={query} /></span><span>{task.state}</span><PrsTag stack={stack} /><span className="age"><Time iso={task.since} /></span></span>
      <Title task={task} query={query} className="l2 r" /><span className="l3">{line3}</span><span className="chev"><Icon name="chevron-right" size="s15" /></span></div>
  );
});

/** A task's row in the Tasks table. */
export const TaskTableRow = memo(function TaskTableRow({ task, query, quiet }) {
  if (elsewhere(task, ago)) return <RemoteTableRow task={task} query={query} quiet={quiet} />;
  return (
    <tr className={task.changed ? "changed" : undefined} data-href={`/tasks/${task.id}`}><td><Changed task={task} /><StateWord state={task.state} /></td><td className="mono"><KeyLink id={task.id} label={taskLabel(task.key)} cell query={query} /></td>
      <td className="q full"><span className="line"><Title task={task} query={query} /><BatchTag task={task} /></span>{reasonShown(task) ? <span className={`why t-${role(task.state)}`}>{task.reason}</span> : null}</td>
      <td><Hit text={task.workflow ?? ""} query={query} />{" "}<span className="t3"><Hit text={task.step} query={query} /></span></td><td><Hit text={task.lane || ""} query={query} /></td><td>{task.band || ""}</td><td className="r"><Time iso={task.since} /></td>
      <td className="go"><Icon name="chevron-right" size="s15" /></td></tr>
  );
});

const agentModel = (run) => [run.agent, run.model].filter(Boolean).join(", ") || "no agent";

/** A live run in Running now: its task, step, agent and model, runner and age. `runners` shows the runner. */
export const RunningListRow = memo(function RunningListRow({ run, task, query, runners }) {
  return (
    <div className="row" data-href={runHref(run)}><Tile state="running" />
      <span className="l1"><a className="mono" href={runHref(run)} title={task.id == null ? `task on ${task.runner}, run ${run.run}` : `task ${task.id}, run ${run.run}`}><Hit text={taskLabel(task.key)} query={query} /></a><span><Hit text={run.step} query={query} /></span><span>running</span><span className="age"><Time iso={run.started} /></span></span>
      <Title task={task} query={query} className="l2 r" /><span className="l3"><span>{agentModel(run)}</span>{runners && task.runner ? <span>{task.runner}</span> : null}<span>{`run ${run.run}`}</span></span><span className="chev"><Icon name="chevron-right" size="s15" /></span></div>
  );
});

export const RunningTableRow = memo(function RunningTableRow({ run, task, query, runners }) {
  return (
    <tr data-href={runHref(run)}><td><StateWord state="running" /></td><td className="mono"><a href={runHref(run)} title={task.id == null ? `task on ${task.runner}, run ${run.run}` : `task ${task.id}, run ${run.run}`}><Hit text={taskLabel(task.key)} query={query} /></a></td>
      <td className="q full"><span className="line"><Title task={task} query={query} /></span></td><td><Hit text={run.step} query={query} /></td><td>{`${run.agent || "no agent"} `}<span className="t3">{run.model || ""}</span></td>
      {runners ? <td>{task.runner ?? ""}</td> : null}<td className="r"><Time iso={run.started} /></td><td className="go"><Icon name="chevron-right" size="s15" /></td></tr>
  );
});
