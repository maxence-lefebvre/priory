// A task as one thread (DESIGN.md, Task detail): the request, the plan, each run, result, answer and
// event oldest first on one rail, then the pull request and the open asks. Finished stretches fold.
import { memo, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ENDED } from "../acts.js";
import { foldThread, foldWords, queuedPrompts } from "../activity.js";
import { askHeading, confidenceNote, courseNote } from "../asks.js";
import { droppedLinks } from "../cards.js";
import { handled, eventWords } from "../inbox.js";
import { STATES, role } from "../icons.js";
import { tokenText } from "../runs.js";
import { taskLabel } from "../tasks.js";
import { useMinute } from "../hooks/useScreen.js";
import { Icon, Tile } from "./Icon.jsx";
import { LinkCards } from "./LinkCards.jsx";
import { Mark } from "./Mark.jsx";
import { Markdown } from "./Md.jsx";
import { InThread, TaskSections } from "./TaskSections.jsx";
import { Linked, Time } from "./Text.jsx";
import { Why } from "../pages/Asks.jsx";

/** One entry of the thread: who or what, its time, then what it says. */
export const Entry = memo(function Entry({ id, kind, mark, who, time, children }) {
  return <li id={id} className={`e ${kind}`}><p className="who">{mark ?? <span className="nd" />}<span>{who}</span>{time ? <Time iso={time} /> : null}</p>{children}</li>;
});

// An auto answer opens to its confidence, rationale and trade-off, and says how to change course.
const Answered = memo(function Answered({ id, ask, live, level }) {
  const alone = ask.answerer === "auto" || ask.answerer === "autopilot";
  const who = alone ? `${ask.answerer === "auto" ? "Auto" : "Autopilot"} answered for you` : `Answered by ${ask.by ?? "a person"}`;
  const why = alone ? [["Why", ask.rationale], ["Autopilot", ask.why], ["Trade-off", ask.tradeoff], ["The ask", ask.question !== ask.title ? ask.question : null]].filter(([, text]) => text) : [];
  return (
    <Entry id={id} kind={alone ? "auto" : "me"} mark={<Mark kind={alone ? "auto" : "you"} label={who} />} who={who} time={ask.at}>
      <p className="aq">{ask.title}</p>
      <p className="said">{ask.redirected ? "Redirected " : ""}<span className="ans">{ask.answer}</span>{ask.recommended == null ? "" : ` Recommended ${ask.recommended}.`}</p>
      {ask.confidence ? <p className="sure"><span className="bars" role="img" aria-label={`Confidence ${ask.confidence}`}>{[1, 2, 3].map((n) => <i key={n} className={n <= ask.bars ? "on" : undefined} />)}</span><span><b>{ask.confidence}</b>{alone ? ` ${confidenceNote(ask.answerer === "auto" ? level : null)}` : ask.rationale ? `: ${ask.rationale}` : ""}</span></p> : null}
      {why.length ? <dl className="why">{why.map(([term, text]) => [<dt key={term}>{term}</dt>, <dd key={`${term}.`}>{text}</dd>])}</dl> : null}
      {alone ? <p className="course"><span>{courseNote(ask.answerer, ask.confidence)}</span>{live ? <a href="#say">Say to the agent</a> : null}</p> : null}
    </Entry>
  );
});

// A context record of a run as one line: a gauge warning or a compaction (docs/daemon/sessions.md).
function contextWords(row) {
  const tokens = (/** @type {number} */ count) => tokenText({ input: count });
  if (row.kind === "warned") return `Context at ${row.percent}%: told the agent to finish its step`;
  if (row.timed_out) return `Compaction${row.before == null ? "" : ` of ${tokens(row.before)} tokens`} timed out after 5 min: held prompts sent anyway`;
  return `Compacted from ${tokens(row.before)} to ${tokens(row.after)} tokens`;
}

const Run = memo(function Run({ id, run, scores, context, runner }) {
  useMinute();
  const tokens = tokenText(run.tokens);
  const minutes = Math.round(((run.ended ? Date.parse(run.ended) : Date.now()) - Date.parse(run.started)) / 60000);
  const words = `${run.step}, run ${run.id}${[run.agent, run.model].filter(Boolean).map((part) => `, ${part}`).join("")}, ${run.ended ? "" : "live for "}${minutes} min${run.outcome ? `, ${run.outcome}` : ""}${tokens ? `, ${tokens} tokens` : ""}${runner && !run.ended ? ` on ${runner}` : ""}`;
  return (
    <Entry id={id} kind="run" mark={<Tile state={run.ended ? run.end || "moved" : "running"} size="sm" />} who={words} time={run.started}>
      {scores.length ? <ol className="scores" aria-label={`Scores of run ${run.id}`}>{scores.map((score) => (
        <li key={score.scorer}><Tile state={score.verdict} size="sm" /><span><span className="mono">{score.scorer}</span> <span className={`v t-${role(score.verdict)}`}>{score.verdict}</span><span className="meta">{score.reason}</span></span></li>
      ))}</ol> : null}
      {context.length ? <ol className="scores context" aria-label={`Context of run ${run.id}`}>{context.map((row, index) => (
        <li key={index}><span className={row.timed_out ? "t-warn" : undefined}>{contextWords(row)}</span><Time iso={row.time} /></li>
      ))}</ol> : null}
    </Entry>
  );
});

// A step's result: its outcome, the summary's first paragraph, and the links it gave.
const Result = memo(function Result({ id, result, repo }) {
  const summary = (result.summary || "").split(/\n\s*\n/).find((part) => part.trim()) || "";
  return (
    <Entry id={id} kind="result" mark={<Tile state={STATES[result.outcome] ? result.outcome : "done"} size="sm" />} who={`${result.step}, ${result.outcome}`} time={result.created}>
      {summary ? <div className="bub"><Markdown text={summary} repo={repo} /></div> : null}
      {result.links?.length ? <LinkCards links={result.links} label={`Links of ${result.step}`} /> : null}
    </Entry>
  );
});

// A prompt's state as a tile: delivered, waiting to be typed, being typed, or withdrawn.
const INBOX_TILES = { confirmed: "done", queued: "queued", attempted: "running", uncertain: "prompt", withdrawn: "dropped" };

/** A task's name for another task's id: its key, when the tasks listing holds it. */
const taskNamer = (tasks) => (id) => {
  const other = tasks?.find((each) => each.id === id);
  return other ? taskLabel(other.key) : `task ${id}`;
};

const Event = memo(function Event({ id, event, task, nameOf }) {
  return (
    <Entry id={id} kind="ev" mark={<Tile state={INBOX_TILES[event.prompt] || (event.outcome === "kept" && event.task === task ? "asleep" : "ready")} size="sm" />} who={<><b title={event.type}>{eventWords(event.type)}</b>{` ${event.subject || ""}: ${handled(event, task, nameOf)}`}</>} time={event.time} />
  );
});

/** An open ask, the thread's last entry: the question and what it rests on. The answer bar answers it. */
const OpenAsk = memo(function OpenAsk({ ask }) {
  return (
    <Why ask={ask} id={`ask-${ask.id}`} head={<p className="aq"><Linked text={askHeading(ask)} repo={ask.repo} /></p>}>
      <LinkCards links={ask.links} heading="Open these before you answer" />
      <a className="ghost" href={`/asks/${encodeURIComponent(ask.id)}`}>{`Open ask ${ask.id}: its history, a note, snooze or dismiss`}</a>
    </Why>
  );
});

const Row = memo(function Row({ row, task, nameOf }) {
  if (row.kind === "ask") return <Answered id={row.id} ask={row.item} live={!ENDED.includes(task.state)} level={task.auto_answer} />;
  if (row.kind === "event") return <Event id={row.id} event={row.item} task={task.id} nameOf={nameOf} />;
  if (row.kind === "result") return <Result id={row.id} result={row.item} repo={task.repo} />;
  const run = String(row.item.id);
  return <Run id={row.id} run={row.item} runner={task.runner} scores={(task.scores || []).filter((score) => score.run === run)} context={(task.context || []).filter((line) => line.run === run)} />;
});

/**
 * The thread of `task`, as `rows` from threadOf. `open` are its open asks, `target` the id a link
 * names, whose fold opens, and `terminal` the live terminal's entry, drawn after the pull request.
 */
export const Thread = memo(function Thread({ task, tasks, rows, open, target, terminal }) {
  const [opened, setOpened] = useState(() => new Set());
  const list = useRef(null);
  // An opened fold's button goes away: its first row takes the focus, so the keyboard keeps its place.
  const focusAt = useRef(-1);
  useLayoutEffect(() => {
    const row = list.current?.children[focusAt.current];
    focusAt.current = -1;
    if (!row) return;
    row.tabIndex = -1;
    row.focus({ preventScroll: true });
  });
  // One namer while the tasks hold, so an opened fold redraws only its own entries.
  const nameOf = useMemo(() => taskNamer(tasks), [tasks]);
  const planRun = task.plan?.run;
  const plan = <TaskSections key="plan" task={task} tasks={tasks} only={["plan"]} />;
  const planned = rows.some((row) => row.kind === "result" && row.item.run === planRun);
  const row = (each) => [<Row key={each.key} row={each} task={task} nameOf={nameOf} />, each.kind === "result" && each.item.run === planRun ? plan : null];
  const queued = queuedPrompts(task);
  return (
    <InThread.Provider value>
      <ol ref={list} className="th" id="activity" aria-label="What happened to this task, oldest first">
        <TaskSections task={task} tasks={tasks} only={planned ? ["issue", "brief"] : ["issue", "brief", "plan"]} />
        {foldThread(rows, opened, target).map((part) => {
          if (part.kind !== "fold") return row(part);
          return (
            <li key={part.key} className="e fold"><button type="button" className="ghost" onClick={(event) => {
              focusAt.current = [...list.current.children].indexOf(event.currentTarget.parentElement);
              setOpened(new Set(opened).add(part.key));
            }}>
              <Icon name="chevron-down" size="s15" />{`Show ${foldWords(part.rows)}`}
            </button></li>
          );
        })}
        <TaskSections task={task} tasks={tasks} only={["progress", "pr"]} />
        {task.dropped?.links ? <Entry kind="ev" who={droppedLinks(task.dropped.links, task.runner)} /> : null}
        {terminal}
        {queued.map((prompt) => <Entry key={prompt.id} kind="ev" mark={<Tile state={prompt.tile} size="sm" />} who={<><b>{prompt.words}</b>{` ${prompt.note}`}</>} time={prompt.created} />)}
        {open.map((ask) => <OpenAsk key={ask.id} ask={ask} />)}
      </ol>
    </InThread.Provider>
  );
});
