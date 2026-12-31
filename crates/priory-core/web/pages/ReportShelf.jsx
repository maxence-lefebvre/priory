// The Reports shelf (DESIGN.md, Reports): the week strip, then every report by its day. A row opens
// its report in the reader beside the shelf, or on a phone in its place.
import { memo } from "react";
import { Icon } from "../components/Icon.jsx";
import { RowsList, RowsPage } from "../components/Lists.jsx";
import { PageState } from "../components/PageState.jsx";
import { Time } from "../components/Text.jsx";
import { GroupHeader } from "../components/Turn.jsx";

/** The query of the shelf's address: the day picked and the week shown, each left out when none. */
export const shelfQuery = ({ day = null, week = null }) => {
  const query = new URLSearchParams();
  if (day) query.set("day", day);
  if (week) query.set("week", week);
  return query.size ? `?${query}` : "";
};

/** A report's address, with the shelf's day and week kept. */
const reportHref = (task, held) => `/reports/${encodeURIComponent(task)}${shelfQuery(held)}`;

const plural = (count, one) => `${count} ${count === 1 ? one : `${one}s`}`;

const Strip = memo(function Strip({ shelf, held, path }) {
  const step = (week, label, key, icon) => (week == null
    ? <button type="button" className="iconbtn" disabled aria-label={label}><Icon name={icon} size="s20" /></button>
    : <a className="iconbtn" href={`${path}${shelfQuery({ day: held.day, week })}`} data-step={key} aria-label={label} aria-keyshortcuts={key === "earlier" ? "[" : "]"}><Icon name={icon} size="s20" /></a>);
  return (
    <div className="wstrip">
      <nav aria-label={`Days, ${shelf.span}`}>
        {step(shelf.earlier, "Earlier week", "earlier", "chevron-left")}
        <ol>{shelf.strip.map((day) => (
          <li key={day.day}><a href={`/reports${shelfQuery({ day: day.day, week: held.week })}`} aria-current={day.picked ? "date" : undefined} className={day.today ? "today" : undefined}>
            <span className="wd">{day.weekday}</span> <b className="num">{day.number}</b><span className="num cnt" aria-hidden="true">{day.count || ""}</span><span className="visually-hidden">, {day.count ? plural(day.count, "report") : "no report"}</span></a></li>
        ))}</ol>
        {step(shelf.later, "Later week", "later", "chevron-right")}
      </nav>
      {shelf.picked ? <a className="wall" href={`/reports${shelfQuery({ week: held.week })}`}>Show every day</a> : null}
    </div>
  );
});

const ShelfRow = memo(function ShelfRow({ row, current, held }) {
  return (
    <a className="srow" href={reportHref(row.task, held)} aria-current={current ? "page" : undefined}>
      <span className="sl1"><b>{row.title}</b>{row.time ? <Time iso={row.put} text={row.time} /> : null}</span>
      {row.line ? <span className="sl2">{row.line}</span> : null}
      {row.runner ? <span className="sl3">{`on ${row.runner}`}</span> : null}
    </a>
  );
});

const Days = memo(function Days({ shelf, current, held }) {
  if (!shelf.total) return <p className="empty">No report yet. A workflow writes one with the <code>report</code> tool or <code>priory report put</code>.</p>;
  if (!shelf.days.length) return <p className="empty">No report is for this day.</p>;
  return shelf.days.map((day) => (
    <section key={day.day} aria-label={day.title}><GroupHeader title={day.title} count={day.rows.length} />
      {day.rows.map((row) => <ShelfRow key={row.task} row={row} current={String(row.task) === String(current)} held={held} />)}</section>
  ));
});

/**
 * The shelf of `shelf`, the model `shelfOf` made, once the reports are read. `current` is the task of
 * the report the reader shows, `held` the day and week the address names, and `path` the address
 * without its query, which the week's arrows keep.
 */
export const Shelf = memo(function Shelf({ shelf, error, current, held, path, compact }) {
  const strip = shelf ? <Strip shelf={shelf} held={held} path={path} /> : null;
  const body = shelf ? <div className="shelf"><Days shelf={shelf} current={current} held={held} /></div> : <PageState what="the reports" error={error} />;
  // The scroll is kept by the shelf's own address, so opening a report never moves it.
  const href = `/reports${shelfQuery(held)}`;
  if (compact) return <RowsPage label="Reports" href={href} views={strip}>{body}</RowsPage>;
  return <RowsList label="Reports" href={href} views={strip}>{body}</RowsList>;
});
