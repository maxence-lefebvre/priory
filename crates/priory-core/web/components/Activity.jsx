// The task page's Activity timeline: answered asks, inbox events and runs on one rail, newest first,
// with long stretches of routine rows folded (DESIGN.md, Task detail).
import { memo, useLayoutEffect, useRef, useState } from "react";
import { ENDED } from "../acts.js";
import { activityOf, foldActivity } from "../activity.js";
import { confidenceNote, courseNote } from "../asks.js";
import { Icon } from "./Icon.jsx";
import { InboxRow, Run, Section, taskNamer } from "./TaskSections.jsx";
import { Time } from "./Text.jsx";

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

const Reason = memo(function Reason({ term, text }) {
  return <><dt>{term}</dt><dd>{text}</dd></>;
});

// An auto answer opens to its confidence, rationale and trade-off, and says how to change course.
const Answered = memo(function Answered({ id, ask, live, level }) {
  const [name, label] = ANSWERERS[ask.answerer] || ["check", "Answered"];
  const alone = ask.answerer === "auto" || ask.answerer === "autopilot";
  const head = <><p className="aq">{ask.title}</p><p className="said">{ask.redirected ? "Redirected" : "Answered"} <b>{ask.answer}</b><By ask={ask} />{ask.recommended == null ? "" : `. Recommended ${ask.recommended}.`}</p></>;
  if (!alone) {
    return (
      <li id={id} className="arow"><Icon name={name} size="who" label={label} />
        <div>{head}{ask.confidence ? <p className="sure dim"><Confidence level={ask.confidence} bars={ask.bars} />{`${ask.confidence}${ask.rationale ? `: ${ask.rationale}` : ""}`}</p> : null}</div><Time iso={ask.at} /></li>
    );
  }
  const why = [["Why", ask.rationale], ["Autopilot", ask.why], ["Trade-off", ask.tradeoff], ["The ask", ask.question !== ask.title ? ask.question : null]].filter(([, text]) => text);
  return (
    <li id={id} className="arow auto"><Icon name={name} size="who" label={label} />
      <div>{head}
        {ask.confidence ? <p className="sure"><Confidence level={ask.confidence} bars={ask.bars} /><span><b>{ask.confidence}</b> {confidenceNote(ask.answerer === "auto" ? level : null)}</span></p> : null}
        {why.length ? <dl className="why">{why.map(([term, text]) => <Reason key={term} term={term} text={text} />)}</dl> : null}
        <p className="course"><span>{courseNote(ask.answerer, ask.confidence)}</span>{live ? <a href="#say">Say to the agent</a> : null}<a href={`/asks/${encodeURIComponent(ask.id)}`}>{`Open ask ${ask.id}`}</a></p></div><Time iso={ask.at} /></li>
  );
});

/** `anchors` maps a row's key to the id a tab jumps to. Each run is `run-<id>`, which `/runs/<id>` and the Runs tab open. */
const Row = memo(function Row({ row, task, nameOf, anchors }) {
  const id = anchors[row.key];
  if (row.kind === "ask") return <Answered id={id} ask={row.item} live={!ENDED.includes(task.state)} level={task.auto_answer} />;
  if (row.kind === "event") return <InboxRow event={row.item} task={task.id} nameOf={nameOf} />;
  const run = String(row.item.id);
  return <Run id={`run-${run}`} run={row.item} scores={(task.scores || []).filter((score) => score.run === run)} context={(task.context || []).filter((line) => line.run === run)} />;
});

/** `askAnchor`: the newest answered ask takes the Asks tab's jump, when the task has no open ask. */
export const Activity = memo(function Activity({ task, tasks, askAnchor }) {
  const [opened, setOpened] = useState(() => new Set());
  const list = useRef(null);
  // An opened fold's button goes away: its first row takes the focus, so the keyboard keeps its place.
  const focusAt = useRef(-1);
  useLayoutEffect(() => {
    const row = list.current?.children[focusAt.current];
    focusAt.current = -1;
    if (!row) return;
    row.tabIndex = -1;
    row.focus();
  });
  const rows = activityOf(task);
  if (!rows.length) return null;
  const nameOf = taskNamer(tasks);
  const anchors = askAnchor ? { [rows.find((row) => row.kind === "ask")?.key]: "asks" } : {};
  const row = (each) => <Row key={each.key} row={each} task={task} nameOf={nameOf} anchors={anchors} />;
  return (
    <Section id="activity" icon="history" title="Activity" meta="newest first">
      <ol ref={list} className="hist activity" aria-label="Answered asks, events and runs of this task, newest first">{foldActivity(rows).map((part) => {
        if (part.kind !== "fold") return row(part);
        if (opened.has(part.key)) return part.rows.map(row);
        return (
          <li key={part.key} className="fold"><button type="button" className="ghost" onClick={(event) => {
            focusAt.current = [...list.current.children].indexOf(event.currentTarget.parentElement);
            setOpened(new Set(opened).add(part.key));
          }}>
            <Icon name="chevron-down" size="s15" />{`${part.rows.length} older events`}
          </button></li>
        );
      })}</ol>
    </Section>
  );
});
