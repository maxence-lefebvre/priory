// A task as one thread (DESIGN.md, Task detail): the request, the plan, each run, result, answer and
// event oldest first on one rail, then the pull request and the open asks. Finished stretches fold.
import { memo, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ENDED } from "../acts.js";
import { foldThread, foldWords, queuedPrompts } from "../activity.js";
import { askBody, askHeading, confidenceNote, courseNote, routedMark, routedNote } from "../asks.js";
import { droppedLinks } from "../cards.js";
import { handled, eventWords } from "../inbox.js";
import { STATES, role } from "../icons.js";
import { tokenText } from "../runs.js";
import { sayId, taskLabel } from "../tasks.js";
import { useMinute } from "../hooks/useScreen.js";
import { Icon, Tile } from "./Icon.jsx";
import { countOf } from "./Chart.jsx";
import { LinkCards } from "./LinkCards.jsx";
import { Mark } from "./Mark.jsx";
import { Markdown } from "./Md.jsx";
import { InThread, TaskSections } from "./TaskSections.jsx";
import { Linked, Time } from "./Text.jsx";
import { AskNotice } from "../pages/Asks.jsx";
import { Why } from "./AskSections.jsx";

/** One entry of the thread: who or what, its time, then what it says. */
export const Entry = memo(function Entry({ id, kind, mark, who, time, children }) {
  return <li id={id} className={`e ${kind}`}><p className="who">{mark ?? <span className="nd" />}<span>{who}</span>{time ? <Time iso={time} /> : null}</p>{children}</li>;
});

// The ask's own page, from its entry.
const AskLink = ({ ask }) => <a href={`/asks/${encodeURIComponent(ask.id)}`}>{askHeading(ask)}</a>;

// An auto answer opens to its confidence, rationale and trade-off, and says how to change course.
// A lead agent's or a session's answer takes the auto mark too: no person chose it.
const Answered = memo(function Answered({ id, ask, live, level }) {
  const alone = ask.answerer === "auto" || ask.answerer === "autopilot";
  const machine = alone || ask.answerer === "agent" || ask.answerer === "session";
  const who = alone ? `${ask.answerer === "auto" ? "Auto" : "Autopilot"} answered for you` : ask.by ? `Answered by ${ask.by}` : "Answered";
  const why = alone ? [["Why", ask.rationale], ["Autopilot", ask.why], ["Trade-off", ask.tradeoff], ["The ask", askBody(ask)]].filter(([, text]) => text) : [];
  return (
    <Entry id={id} kind={machine ? "auto" : "me"} mark={<Mark kind={machine ? "auto" : "you"} label={who} />} who={who} time={ask.at}>
      <p className="aq"><AskLink ask={ask} /></p>
      <p className="said">{ask.redirected ? "Redirected " : ""}<span className="ans">{ask.answer}</span>{ask.recommended == null ? "" : ` Recommended ${ask.recommended}.`}</p>
      {ask.confidence ? <p className="sure"><span className="bars" role="img" aria-label={`Confidence ${ask.confidence}`}>{[1, 2, 3].map((n) => <i key={n} className={n <= ask.bars ? "on" : undefined} />)}</span><span><b>{ask.confidence}</b>{alone ? ` ${confidenceNote(ask.answerer === "auto" ? level : null)}` : ask.rationale ? `: ${ask.rationale}` : ""}</span></p> : null}
      {why.length ? <dl className="why">{why.map(([term, text]) => [<dt key={term}>{term}</dt>, <dd key={`${term}.`}>{text}</dd>])}</dl> : null}
      <AskNotice id={ask.id} />
      {alone ? <p className="course"><span>{courseNote(ask.answerer, ask.confidence)}</span>{live ? <a href="#say">Say to the agent</a> : null}</p> : null}
    </Entry>
  );
});

// A withdrawn ask: its question and why it went, so a notification of it lands on its entry.
const Withdrawn = memo(function Withdrawn({ id, ask }) {
  return (
    <Entry id={id} kind="ev" mark={<Tile state="withdrawn" size="sm" />} who="Ask withdrawn" time={ask.at}>
      <p className="aq"><AskLink ask={ask} /></p>{ask.why ? <p className="said">{ask.why}</p> : null}
    </Entry>
  );
});

// A context record of a run as one line: a gauge warning, a compaction, or the line the server wrote, as for a resume (docs/daemon/sessions.md).
function contextWords(row) {
  const tokens = (/** @type {number} */ count) => tokenText({ input: count });
  if (row.kind === "warned") return `Context at ${row.percent}%: told the agent to finish its step`;
  if (row.line) return row.line;
  if (row.timed_out) return `Compaction${row.before == null ? "" : ` of ${tokens(row.before)} tokens`} timed out after 5 min: held prompts sent anyway`;
  return `Compacted from ${tokens(row.before)} to ${tokens(row.after)} tokens`;
}

// The time a live run's minutes count to; useMinute draws them again each minute.
const now = () => Date.now();

const Run = memo(function Run({ id, run, scores, context, runner }) {
  useMinute();
  const tokens = tokenText(run.tokens);
  const minutes = Math.round(((run.ended ? Date.parse(run.ended) : now()) - Date.parse(run.started)) / 60000);
  const words = `${run.step}, run ${run.id}${[run.agent, run.model].filter(Boolean).map((part) => `, ${part}`).join("")}, ${run.ended ? "" : "live for "}${minutes} min${run.outcome ? `, ${run.outcome}` : ""}${tokens ? `, ${tokens} tokens` : ""}${runner && !run.ended ? ` on ${runner}` : ""}`;
  return (
    <Entry id={id} kind="run" mark={<Tile state={run.ended ? run.end || "moved" : "running"} size="sm" />} who={words} time={run.ended && run.started}>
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

// A code step's JSON result: program output, so its summary is plain text and the object sits in a fold.
const CodeStep = memo(function CodeStep({ id, step }) {
  const summary = typeof step.result.summary === "string" ? step.result.summary : "";
  const lines = JSON.stringify(step.result, null, 2).split("\n");
  return (
    <Entry id={id} kind="code" mark={<Tile state={STATES[step.status] ? step.status : "done"} size="sm" />} who={<>{`${step.step}, ${step.status}`}<span className="meta"><Icon name="terminal" size="s15" />Code step</span></>} time={step.created}>
      {summary ? <p className="said">{summary}</p> : null}
      <details className="jres">
        <summary><Icon name="chevron-right" size="s15" /><span>JSON result</span><span className="count">{countOf(lines, "line")}</span></summary>
        {/* oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- the object scrolls inside its box, so a keyboard must reach it */}
        <div className="jbox" role="region" tabIndex={0} aria-label={`JSON result of ${step.step}`}><pre className="mono">{lines.join("\n")}</pre></div>
      </details>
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

/**
 * An open ask, the thread's last entry: the question and what it rests on, its age, its lead, what
 * the agent does next and its risk, as its page says them. The dock answers it.
 */
const OpenAsk = memo(function OpenAsk({ ask }) {
  const routed = routedNote(ask);
  const why = (
    <Why ask={ask} id={`ask-${ask.id}`} head={<><p className="ctx"><span>asked <Time iso={ask.since} /></span>{routed ? <span className="tag routed">{routedMark(ask)}</span> : null}</p><p className="aq"><Linked text={askHeading(ask)} repo={ask.repo} /></p></>}>
      {ask.risk_estimate ? <p className="note"><Icon name="lock" size="s15" /><span>{ask.risk_estimate.line}</span></p> : null}
      {routed ? <p className="routednote"><Icon name="corner-down-right" size="s15" />{routed}</p> : null}
      {ask.next_action ? <p className="fact"><Icon name="corner-down-right" size="s15" /><span><b>Next.</b>{` ${ask.next_action}`}</span></p> : null}
      <LinkCards links={ask.links} heading="Open these before you answer" />
      <a className="ghost" href={`/asks/${encodeURIComponent(ask.id)}`}>{`Open ask ${ask.id}: its history, a note, snooze or dismiss`}</a>
    </Why>
  );
  // The plan its asker attached follows what the agent asks, with its comments.
  return ask.plan_file ? <>{why}<TaskSections task={{ plan_file: ask.plan_file, repo: ask.repo }} only={["plan"]} ask={ask} /></> : why;
});

// A step that Priory passed itself, as a person approved the plan in an earlier ask: Priory's mark, and the line that links that ask.
const Carried = memo(function Carried({ id, carried }) {
  const who = `Priory passed ${carried.step}`;
  return (
    <Entry id={id} kind="auto" mark={<Mark kind="auto" label={who} />} who={who} time={carried.at}>
      <p className="said"><a href={`/asks/${encodeURIComponent(carried.ask_id)}`}>{carried.line}</a></p>
    </Entry>
  );
});

const Row = memo(function Row({ row, task, nameOf }) {
  if (row.kind === "carried") return <Carried id={row.id} carried={row.item} />;
  if (row.kind === "ask") return <Answered id={row.id} ask={row.item} live={!ENDED.includes(task.state) && sayId(task) != null} level={task.auto_answer} />;
  if (row.kind === "withdrawn") return <Withdrawn id={row.id} ask={row.item} />;
  if (row.kind === "event") return <Event id={row.id} event={row.item} task={task.id} nameOf={nameOf} />;
  if (row.kind === "result") return <Result id={row.id} result={row.item} repo={task.repo} />;
  if (row.kind === "step") return <CodeStep id={row.id} step={row.item} />;
  if (row.kind === "heard") return <Entry id={row.id} kind="ev" mark={<Tile state="read" size="sm" />} who={<><b>{row.item.said}</b>{" read by the agent during its turn"}</>} time={row.time} />;
  const run = String(row.item.id);
  return <Run id={row.id} run={row.item} runner={task.runner} scores={(task.scores || []).filter((score) => score.run === run)} context={(task.context || []).filter((line) => line.run === run)} />;
});

/**
 * The thread of `task`, as `rows` from threadOf. `open` are its open asks, `target` the id a link
 * names, whose fold opens, and `terminal` the live terminal's entry, drawn after the pull request.
 */
export const Thread = memo(function Thread({ task, tasks, rows, open, target, terminal }) {
  // Each row the page drew open: its stretch stays open while the page is up, even once a result
  // ends it, and a fold the person opened stays open.
  const [drawn] = useState(() => new Set());
  const [, redraw] = useState(0);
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
  const parts = foldThread(rows, drawn, target);
  useLayoutEffect(() => {
    for (const part of parts) if (part.kind !== "fold") drawn.add(part.key);
  });
  return (
    <InThread.Provider value>
      <ol ref={list} className="th" id="activity" aria-label="What happened to this task, oldest first">
        <TaskSections task={task} tasks={tasks} only={planned ? ["issue", "brief"] : ["issue", "brief", "plan"]} />
        {parts.map((part) => {
          if (part.kind !== "fold") return row(part);
          return (
            <li key={part.key} className="e fold"><button type="button" className="ghost" onClick={(event) => {
              focusAt.current = [...list.current.children].indexOf(event.currentTarget.parentElement);
              for (const hidden of part.rows) drawn.add(hidden.key);
              redraw((count) => count + 1);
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
