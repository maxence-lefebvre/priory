// A report's headline and blocks (DESIGN.md, Reports, Blocks): numbers, a chart, a table and
// prose, each part a button in comment mode. `slot` draws the drafts and threads of some parts.
import { memo, useEffect, useRef, useState } from "react";
import { useStore } from "../hooks/useData.js";
import { Markdown } from "../components/Md.jsx";
import { commenting } from "./commenting.js";
import { Part } from "./ReportComments.jsx";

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

/** The scale's top: the least of 1, 2, 3, 4, 5, 6 or 8 times a power of ten that holds `most`. */
const niceTop = (most) => {
  if (!(most > 0)) return 1;
  const ten = 10 ** Math.floor(Math.log10(most));
  return [1, 2, 3, 4, 5, 6, 8, 10].map((times) => times * ten).find((top) => top >= most * (1 - 1e-9));
};

/** A chart point's tip: its label, its value and the last report's. */
const tipOf = (point, unit) => `${point.label}: ${withUnit(point.value, unit)}${point.previous == null ? "" : `. Last report: ${withUnit(point.previous, unit)}`}`;

// The line and the last report's dashed line run through each column's middle, on the bars' scale.
const Line = ({ points, top }) => {
  const at = (value, index) => `${(((index + 0.5) / points.length) * 100).toFixed(2)} ${(100 - (Math.max(0, value) / top) * 100).toFixed(2)}`;
  const path = (values) => values.map((value, index) => `${index ? "L" : "M"}${at(value, index)}`).join("");
  const now = path(points.map((point) => point.value));
  const previous = points.every((point) => point.previous != null) ? path(points.map((point) => point.previous)) : null;
  const ends = `L${(((points.length - 0.5) / points.length) * 100).toFixed(2)} 100L${((0.5 / points.length) * 100).toFixed(2)} 100Z`;
  return (
    <svg className="rline" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
      <path className="area" d={`${now}${ends}`} />{previous ? <path className="was" d={previous} /> : null}<path className="now" d={now} />
    </svg>
  );
};

/**
 * A chart (DESIGN.md, Reports, Blocks): a scale, the last report's values dashed, a column per point the
 * whole plot high, and its table twin. A point's tip shows on hover, focus and tap. The chart is one tab
 * stop: arrows, Home and End move between its points. In the mode each column is the point's part.
 */
const Chart = memo(function Chart({ block, numbers, slot, title }) {
  const { points, form, unit, note } = block;
  const { mode, open } = useStore(commenting);
  const top = niceTop(block.most);
  const ticks = [0, top / 2, top];
  const dense = points.length > DENSE;
  // The tab stop, the point under a mouse and the point a focus or a tap holds, by their part's id:
  // a report read again, or another report, may hold fewer points, and a gone one shows no tip.
  const [stop, setStop] = useState(null);
  const [hover, setHover] = useState(null);
  const [held, setHeld] = useState(null);
  const place = new Map(points.map((point, index) => [point.part.id, index]));
  const indexOf = (id) => (id == null ? null : place.get(id) ?? null);
  const at = indexOf(stop) ?? 0;
  const plot = useRef(null);
  const last = points.length - 1;
  const high = points.reduce((best, point, index) => (point.value > points[best].value ? index : best), 0);
  const opened = mode ? points.findIndex((point) => point.part.id === open?.row.id) : -1;
  const tip = indexOf(hover) ?? indexOf(held) ?? (opened < 0 ? null : opened);
  // A tap outside the chart hides a tip that a tap or a focus showed, where a tap moves no focus.
  useEffect(() => {
    if (held == null) return undefined;
    const away = (event) => {
      if (!plot.current?.contains(event.target)) setHeld(null);
    };
    document.addEventListener("pointerdown", away);
    return () => document.removeEventListener("pointerdown", away);
  }, [held]);
  // A mouse over a column shows its tip, and leaving the plot hides it; focus leaving the plot hides its own.
  useEffect(() => {
    const drawn = plot.current;
    if (!drawn) return undefined;
    const over = (event) => {
      const column = event.pointerType === "mouse" ? event.target.closest?.(".rcol") : null;
      if (column) setHover(column.dataset.point);
    };
    const leave = (event) => event.pointerType === "mouse" && setHover(null);
    const out = (event) => !drawn.contains(event.relatedTarget) && setHeld(null);
    drawn.addEventListener("pointerover", over);
    drawn.addEventListener("pointerleave", leave);
    drawn.addEventListener("focusout", out);
    return () => {
      drawn.removeEventListener("pointerover", over);
      drawn.removeEventListener("pointerleave", leave);
      drawn.removeEventListener("focusout", out);
    };
  }, []);
  const reach = (index) => {
    setStop(points[index].part.id);
    setHeld(points[index].part.id);
    plot.current?.querySelectorAll(".rcol")[index]?.querySelector("button")?.focus();
  };
  const keys = (event) => {
    if (event.key === "Escape") {
      setHover(null);
      setHeld(null);
      return;
    }
    const step = ARROWS[event.key];
    let next = null;
    if (step) next = Math.min(last, Math.max(0, at + step));
    if (event.key === "Home") next = 0;
    if (event.key === "End") next = last;
    if (next == null) return;
    event.preventDefault();
    reach(next);
  };
  const shown = (index) => {
    setStop(points[index].part.id);
    setHeld(points[index].part.id);
  };
  const previous = points.some((point) => point.previous != null);
  const caption = [note && (/[.!?]$/.test(note) ? note : `${note}.`), unit && `Values in ${unit}.`].filter(Boolean).join(" ");
  // Every label shows while they are seven at most, else about six of them, the first among them.
  const every = points.length > 7 ? Math.ceil(points.length / 6) : 1;
  const near = dense ? (part) => {
    const index = points.findIndex((point) => point.part.id === part.id);
    return { earlier: points[index - 1]?.part ?? null, later: points[index + 1]?.part ?? null };
  } : undefined;
  const bottom = (value) => `${(Math.max(0, value) / top) * 100}%`;
  return (
    <>
      {previous ? <p className="rlg" aria-hidden="true"><span><i className={form === "line" ? "k ln" : "k bx"} />This report</span><span><i className="k was" />Last report</span></p> : null}
      <div className="rchartwrap">
        <div ref={plot} className={dense ? "rchart dense" : "rchart"} data-form={form} role="group" aria-label={title}>
          {ticks.map((tick) => <i key={tick} className="rgl" style={{ bottom: bottom(tick) }} aria-hidden="true"><u>{number(tick)}</u></i>)}
          {form === "line" ? <Line points={points} top={top} /> : null}
          {form === "line" && tip != null ? <i className="rxh" style={{ left: `${((tip + 0.5) / points.length) * 100}%` }} aria-hidden="true" /> : null}
          {points.map((point, index) => {
            const pin = numbers.get(point.part.id) ?? 0;
            const height = bottom(point.value);
            const labelled = index === last || index === high;
            const above = bottom(Math.max(point.value, form === "line" ? 0 : point.previous ?? 0));
            return (
              <div key={point.part.id} className={`rp rcol${index === last ? " now" : ""}${pin ? " has" : ""}${tip === index ? " tipped" : ""}`} data-point={point.part.id}>
                {mode ? <Part row={point.part} number={pin} tab={index === at ? 0 : -1} keys={keys} focused={() => shown(index)} />
                  : <>{pin ? <span className="rpin" aria-hidden="true">{pin}</span> : null}<button type="button" className="rtipb" tabIndex={index === at ? 0 : -1} aria-label={tipOf(point, unit)} onKeyDown={keys} onFocus={() => shown(index)} onClick={() => shown(index)} /></>}
                {form === "line" ? null : <i className="rbarp" style={{ height }} />}
                {point.previous == null || form === "line" ? null : <i className="rprev" style={{ bottom: bottom(point.previous) }} />}
                {form === "line" && (labelled || tip === index) ? <i className="rdotp" style={{ bottom: height }} /> : null}
                {labelled ? <small className="rcv" style={{ bottom: form === "line" ? height : above }} aria-hidden="true">{number(point.value)}</small> : null}
              </div>
            );
          })}
          {tip == null ? null : (
            <p className="rtip" aria-hidden="true" style={{ left: `${((tip + 0.5) / points.length) * 100}%`, translate: `${points.length > 1 ? -(tip / last) * 100 : -50}% -100%` }}>{tipOf(points[tip], unit)}</p>
          )}
        </div>
        <div className="rxs" aria-hidden="true">{points.map((point, index) => <span key={point.part.id}>{index % every === 0 ? point.label : ""}</span>)}</div>
      </div>
      <details className="rtv"><summary>Show as a table</summary>
        <div className="rtablewrap"><table className="rtable"><caption className="sr">{title}</caption>
          <thead><tr><th scope="col"><span className="sr">Point</span></th><th scope="col" className="n">This report</th>{previous ? <th scope="col" className="n">Last report</th> : null}</tr></thead>
          <tbody>{points.map((point) => <tr key={point.part.id}><th scope="row">{point.label}</th><td className="n">{withUnit(point.value, unit)}</td>{previous ? <td className="n">{point.previous == null ? "" : withUnit(point.previous, unit)}</td> : null}</tr>)}</tbody>
        </table></div>
      </details>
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
