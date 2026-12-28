// The week's cost chart (DESIGN.md, Costs panel): a column per day, this week filled beside last
// week outlined, on a dollar scale. Each column is a button that picks the day the caption reads.
import { memo, useEffect, useState } from "react";

const label = (side) => {
  if (side.unknown) return ["No record", "No record"];
  if (side.cost == null) return ["-", "-"];
  return [side.cost.toFixed(2), String(Math.round(side.cost))];
};

// The bars rise once as the chart first draws, never on a refresh: the class leaves after the rise.
function useFresh() {
  const [fresh, setFresh] = useState(true);
  useEffect(() => {
    const timer = setTimeout(() => setFresh(false), 900);
    return () => clearTimeout(timer);
  }, []);
  return fresh;
}

const Column = memo(function Column({ column, at, picked, onPick }) {
  const { now, before, future } = column;
  const [exact, round] = label(now);
  const bar = now.unknown ? <i className="this none" /> : future ? null : <i className="this" style={{ height: `${column.nowAt * 100}%` }} />;
  return (
    <button type="button" className={`wday${picked ? " picked" : ""}`} aria-pressed={picked} disabled={future} onClick={() => onPick(column.day)}
      style={{ "--i": at, "--h": now.unknown ? "100%" : `${column.nowAt * 100}%` }}>
      {before ? <i className={`last${before.unknown ? " none" : ""}`} style={{ height: before.unknown ? "100%" : `${column.beforeAt * 100}%` }} /> : null}
      {bar}
      {future ? null : <small className={now.unknown ? "nr" : undefined} aria-hidden="true"><span className="exact">{exact}</span><span className="round">{round}</span></small>}
      <span className="sr">{column.text}</span>
    </button>
  );
});

/** `chart` is `weekChart`'s; `onPick` takes a day. */
export const WeekChart = memo(function WeekChart({ chart, onPick }) {
  const fresh = useFresh();
  return (
    <figure className={`wchart${fresh ? " fresh" : ""}${chart.first ? " first" : ""}`}>
      <div className="wlegend"><span><i className="this" />This week</span>{chart.first ? null : <span><i className="last" />Last week</span>}<small>US dollars a day</small></div>
      <div className="plot">
        {chart.lines.map((line) => <span key={line.value} className="gline" style={{ bottom: `${line.at * 100}%` }} aria-hidden="true"><small>{line.text}</small></span>)}
        <div className="wbars" role="group" aria-label="Pick a day">{chart.columns.map((column, at) => <Column key={column.day} column={column} at={at} picked={column.day === chart.picked} onPick={onPick} />)}</div>
      </div>
      <div className="wticks" aria-hidden="true">{chart.columns.map((column) => <span key={column.day} className={column.day === chart.picked ? "picked" : undefined}>{column.short} <small>{column.today ? "today" : column.date}</small></span>)}</div>
      <figcaption aria-live="polite">{chart.caption}{chart.first ? " There is no last week to draw yet." : ""}</figcaption>
    </figure>
  );
});
