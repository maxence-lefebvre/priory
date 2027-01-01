// A report's headline and blocks (DESIGN.md, Reports, Blocks): numbers, a chart, a table and
// prose, each part a button in comment mode. `slot` draws the drafts and threads of some parts.
import { memo, useState } from "react";
import { Markdown } from "../components/Md.jsx";
import { Part, focusId } from "./ReportComments.jsx";

// Past this many points a column is too narrow for a finger at 390 px, so a draft box moves between points.
const DENSE = 14;

const number = (value) => value.toLocaleString("en", { maximumFractionDigits: 2 });
const withUnit = (value, unit) => (unit ? `${number(value)} ${unit}` : number(value));

/** The headline, the report's title, as a part. */
export const Headline = memo(function Headline({ part, numbers, slot }) {
  const pin = numbers.get(part.id) ?? 0;
  return <><div className={pin ? "rp rhl has" : "rp rhl"}><Part row={part} number={pin} /><h1 className="greet">{part.text}</h1></div>{slot([part])}</>;
});

const Stat = memo(function Stat({ stat, pin }) {
  const { value, previous, unit, better } = stat;
  const change = previous == null ? null : value - previous;
  let tone = "";
  if (change && better) tone = (change > 0) === (better === "up") ? " good" : " bad";
  let words = null;
  if (change === 0) words = "same as before";
  else if (change != null) words = <><b>{`${change > 0 ? "+" : "−"}${number(Math.abs(change))}`}</b>{` from ${withUnit(previous, unit)}`}</>;
  return (
    <div className={`rp rstat${tone}${pin ? " has" : ""}`}><Part row={stat.part} number={pin} />
      <p className="rsl">{stat.label}</p><p className="rsv">{number(value)}{unit ? <small>{` ${unit}`}</small> : null}</p>{words ? <p className="rsc">{words}</p> : null}</div>
  );
});

const Stats = memo(function Stats({ block, numbers, slot }) {
  return <><div className="rstats">{block.stats.map((stat) => <Stat key={stat.part.id} stat={stat} pin={numbers.get(stat.part.id) ?? 0} />)}</div>{slot(block.stats.map((stat) => stat.part))}</>;
});

const ARROWS = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 };

// A line runs through each point's middle, on the same scale as the bars.
const Line = ({ points, most }) => {
  const at = (point, index) => `${((index + 0.5) / points.length) * 100},${100 - (point.value / most) * 100}`;
  return <svg className="rline" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true"><polyline points={points.map(at).join(" ")} /></svg>;
};

/**
 * A chart: a column per point, the whole plot high, so a finger finds it. In the mode the chart is one
 * tab stop: arrows, Home and End move between its points.
 */
const Chart = memo(function Chart({ block, numbers, slot, title }) {
  const { points, form, unit, note } = block;
  const most = block.most || 1;
  const dense = points.length > DENSE;
  const [at, setAt] = useState(0);
  const last = points.length - 1;
  const high = points.reduce((best, point, index) => (point.value > points[best].value ? index : best), 0);
  const reach = (index) => {
    setAt(index);
    document.getElementById(focusId("part", points[index].part.id))?.focus();
  };
  const keys = (event) => {
    const step = ARROWS[event.key];
    let next = null;
    if (step) next = Math.min(last, Math.max(0, at + step));
    if (event.key === "Home") next = 0;
    if (event.key === "End") next = last;
    if (next == null) return;
    event.preventDefault();
    reach(next);
  };
  const ticked = form !== "line" && points.some((point) => point.previous != null);
  const caption = [note && (/[.!?]$/.test(note) ? note : `${note}.`), unit && `Values in ${unit}.`, ticked && "A tick marks the last report's value."].filter(Boolean).join(" ");
  // Every label shows while they fit, else about six of them.
  const every = dense ? Math.ceil(points.length / 6) : 1;
  const near = dense ? (part) => {
    const index = points.findIndex((point) => point.part.id === part.id);
    return { earlier: points[index - 1]?.part ?? null, later: points[index + 1]?.part ?? null };
  } : undefined;
  return (
    <>
      <div className={dense ? "rchart dense" : "rchart"} data-form={form} role="group" aria-label={title}>
        {form === "line" ? <Line points={points} most={most} /> : null}
        {points.map((point, index) => {
          const pin = numbers.get(point.part.id) ?? 0;
          const height = `${(Math.max(0, point.value) / most) * 100}%`;
          const shown = index === last || (!dense && index === high);
          return (
            <div key={point.part.id} className={`rp rcol${index === last ? " now" : ""}${pin ? " has" : ""}`}>
              <Part row={point.part} number={pin} tab={index === at ? 0 : -1} keys={keys} focused={() => setAt(index)} />
              {point.previous == null || form === "line" ? null : <i className="rprev" style={{ bottom: `${(Math.max(0, point.previous) / most) * 100}%` }} />}
              {form === "line" ? <i className="rdotp" style={{ bottom: height }} /> : <i className="rbarp" style={{ height }} />}
              {shown ? <small className="rcv" style={{ bottom: height }} aria-hidden="true">{number(point.value)}</small> : null}
              <span className="sr">{point.part.quote}</span>
            </div>
          );
        })}
      </div>
      <div className={`rxs${dense ? " dense" : ""}`} aria-hidden="true">{points.map((point, index) => <span key={point.part.id}>{index % every === 0 || (!dense && index === last) ? point.label : ""}</span>)}</div>
      {caption ? <p className="rcnote">{caption}</p> : null}
      {slot(points.map((point) => point.part), near)}
    </>
  );
});

const Table = memo(function Table({ block, numbers, slot, title }) {
  const align = (column) => (column.align && column.align !== "left" ? column.align : undefined);
  return (
    <>
      <div className="rtablewrap"><table className="rtable"><caption className="sr">{title}</caption>
        <thead><tr>{block.columns.map((column) => <th key={column.title} scope="col" style={{ textAlign: align(column) }}>{column.title}</th>)}</tr></thead>
        <tbody>{block.rows.map((row) => {
          const pin = numbers.get(row.part.id) ?? 0;
          return <tr key={row.part.id} className={pin ? "rp has" : "rp"}>{row.cells.map((cell, index) => (
            <td key={block.columns[index]?.title ?? index} style={{ textAlign: align(block.columns[index] ?? {}) }}>{index === 0 ? <Part row={row.part} number={pin} /> : null}{cell}</td>
          ))}</tr>;
        })}</tbody></table></div>
      {slot(block.rows.map((row) => row.part))}
    </>
  );
});

const Prose = memo(function Prose({ block, numbers, slot }) {
  return block.paragraphs.map((part) => {
    const pin = numbers.get(part.id) ?? 0;
    return <div key={part.id} className="rprose"><div className={pin ? "rp has" : "rp"}><Part row={part} number={pin} /><div className="rsay"><Markdown text={part.text} /></div></div>{slot([part])}</div>;
  });
});

const BLOCKS = { stats: Stats, chart: Chart, table: Table, prose: Prose };

/** A block section's block, drawn by its kind. `numbers` holds each part's draft number. */
export const Block = memo(function Block({ section, numbers, slot }) {
  const Drawn = BLOCKS[section.block.kind];
  return <div className="rblock" data-kind={section.block.kind}><Drawn block={section.block} numbers={numbers} slot={slot} title={section.title} /></div>;
});
