// The Reports shelf (DESIGN.md, Reports): the week strip, then every report by its day or by its
// series. A row opens its report in the reader beside the shelf, or on a phone in its place.
import { memo, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useQueries, useQuery } from "@tanstack/react-query";
import { PixelFace } from "../components/Face.jsx";
import { faceIndex } from "../faces.js";
import { Icon } from "../components/Icon.jsx";
import { RowsList, RowsPage } from "../components/Lists.jsx";
import { PageState } from "../components/PageState.jsx";
import { Segmented } from "../components/Segmented.jsx";
import { Time } from "../components/Text.jsx";
import { GroupHeader } from "../components/Turn.jsx";
import { usePageReads } from "../hooks/useData.js";
import { abbotOwners, avatar } from "../reads/abbots.js";
import { go } from "../router.js";

/** The query of the shelf's address: the day, week, order and filter, each left out at its default. */
export const shelfQuery = ({ day = null, week = null, by = null, show = null }) => {
  const query = new URLSearchParams();
  if (day) query.set("day", day);
  if (week) query.set("week", week);
  if (by === "series") query.set("by", "series");
  if (show === "pick" || show === "unread") query.set("show", show);
  return query.size ? `?${query}` : "";
};

/** A report's address, with the shelf's day, week, order and filter kept. */
const reportHref = (task, held) => `/reports/${encodeURIComponent(task)}${shelfQuery(held)}`;

const plural = (count, one) => `${count} ${count === 1 ? one : `${one}s`}`;
const same = (a, b) => a != null && String(a) === String(b);

const ORDERS = [["day", "By day"], ["series", "By series"]];

const Order = memo(function Order({ shelf, held, here }) {
  return <Segmented className="seg htabs sorder" options={ORDERS} value={shelf.by} label="List the reports" onPick={(by) => go(`${here}${shelfQuery({ ...held, by })}`)} />;
});

const Filters = memo(function Filters({ shelf, held, here }) {
  const chip = (show, label, count) => <a key={show} href={`${here}${shelfQuery({ ...held, show })}`} aria-current={shelf.filter === show ? "true" : "false"}>{label}<span className="num">{count}</span></a>;
  return <nav className="views" aria-label="Filters">{chip("all", "All", shelf.counts.all)}{chip("unread", "Unread", shelf.counts.unread)}{chip("pick", "To pick", shelf.counts.pick)}</nav>;
});

const Strip = memo(function Strip({ shelf, held, path }) {
  const step = (week, label, key, icon) => (week == null
    ? <button type="button" className="iconbtn" disabled aria-label={label}><Icon name={icon} size="s20" /></button>
    : <a className="iconbtn" href={`${path}${shelfQuery({ ...held, week })}`} data-step={key} aria-label={label} aria-keyshortcuts={key === "earlier" ? "[" : "]"}><Icon name={icon} size="s20" /></a>);
  return (
    <div className="wstrip">
      <nav aria-label={`Days, ${shelf.span}`}>
        {step(shelf.earlier, "Earlier week", "earlier", "chevron-left")}
        <ol>{shelf.strip.map((day) => (
          <li key={day.day}><a href={`/reports${shelfQuery({ ...held, day: day.day })}`} aria-current={day.picked ? "date" : undefined} className={day.today ? "today" : undefined}>
            <span className="wd">{day.weekday}</span> <b className="num">{day.number}</b><span className="num cnt" aria-hidden="true">{day.count || ""}</span><span className="visually-hidden">, {day.count ? plural(day.count, "report") : "no report"}</span></a></li>
        ))}</ol>
        {step(shelf.later, "Later week", "later", "chevron-right")}
      </nav>
      {shelf.picked ? <a className="wall" href={`/reports${shelfQuery({ ...held, day: null })}`}>Show every day</a> : null}
    </div>
  );
});

/**
 * The writer's face, as `Face` draws it, or a clock for a report no abbot wrote; an empty slot when
 * no writer is known. The shelf reads each avatar once, so a row holds no read of its own.
 */
const Writer = memo(function Writer({ writer, faces }) {
  const [broken, setBroken] = useState(null);
  const url = writer?.abbot ? faces.get(writer.abbot) : null;
  if (url && url !== broken) return <img className="face" src={url} alt="" onError={() => setBroken(url)} />;
  if (writer?.abbot) return <span className="face pix" aria-hidden="true"><PixelFace index={faceIndex(writer.name)} /></span>;
  if (writer) return <span className="stile" aria-hidden="true"><Icon name="clock" size="s15" /></span>;
  return <span className="stile none" aria-hidden="true" />;
});

const Foot = ({ row }) => {
  const who = [row.by, row.runner ? `on ${row.runner}` : null].filter(Boolean).join(", ");
  if (!who && !row.picks) return null;
  return <span className="sl3"><span>{who}</span>{row.picks ? <span className="spicks num">{row.picks}</span> : null}</span>;
};

/** The dot of a report the person has not opened, with its word for a screen reader. */
const Unread = ({ on }) => (on ? <><span className="udot" aria-hidden="true" /><span className="visually-hidden">Unread: </span></> : null);

const ShelfRow = memo(function ShelfRow({ row, current, held, faces }) {
  return (
    <a className="srow" href={reportHref(row.task, held)} aria-current={current ? "page" : undefined} data-rank={row.rank}>
      <Writer writer={row.writer} faces={faces} />
      <span className="sl1"><b><Unread on={row.unread} />{row.title}</b>{row.time ? <Time iso={row.put} text={row.time} /> : null}</span>
      {row.line ? <span className="sl2">{row.line}</span> : null}
      <Foot row={row} />
    </a>
  );
});

/** One series: its newest report, how many the shelf keeps, and a strip of its last days. */
const SeriesRow = memo(function SeriesRow({ entry, current, held, faces }) {
  const holds = entry.days.some((day) => same(day.task, current)) || same(entry.newest.task, current);
  return (
    <div className="sseries">
      <a className="srow" href={reportHref(entry.newest.task, held)} aria-current={holds ? "page" : undefined} data-rank={entry.newest.rank}>
        <Writer writer={entry.writer} faces={faces} />
        <span className="sl1"><b><Unread on={entry.unread} />{entry.title}</b><span className="skept num">{`${entry.kept} kept`}</span></span>
        <span className="sl2">{`${entry.newestWords} ${entry.newest.headline}`}</span>
        <Foot row={entry.newest} />
      </a>
      <ol className="sdays" aria-label={`${entry.title}, its last reports`}>{entry.days.map((day) => (
        <li key={day.task}><a href={reportHref(day.task, held)} aria-current={same(day.task, current) ? "true" : undefined}><span>{day.weekday}</span> <b className="num">{day.number}</b><span className="visually-hidden">{` ${day.month}`}</span></a></li>
      ))}</ol>
    </div>
  );
});

const emptyWords = (shelf) => {
  if (shelf.filter === "pick") return shelf.picked ? "No report of this day wants a pick." : "No report wants a pick.";
  if (shelf.filter === "unread") return shelf.picked ? "You opened every report of this day." : "You opened every report.";
  return "No report is for this day.";
};

const Days = memo(function Days({ shelf, current, held, faces }) {
  if (!shelf.total) return <p className="empty">No report yet. A workflow writes one with the <code>report</code> tool or <code>priory report put</code>.</p>;
  if (!shelf.days.length) return <p className="empty">{emptyWords(shelf)}</p>;
  if (shelf.series) {
    return (
      <>{shelf.series.map((entry) => <SeriesRow key={entry.series} entry={entry} current={current} held={held} faces={faces} />)}
        {shelf.loose.length ? <section aria-label="One-off reports"><GroupHeader title="One-off reports" count={shelf.loose.length} />
          {shelf.loose.map((row) => <ShelfRow key={row.task} row={row} current={same(row.task, current)} held={held} faces={faces} />)}</section> : null}</>
    );
  }
  return shelf.days.map((day) => (
    <section key={day.day} aria-label={day.title}><GroupHeader title={day.title} count={day.rows.length} />
      {day.rows.map((row) => <ShelfRow key={row.task} row={row} current={same(row.task, current)} held={held} faces={faces} />)}</section>
  ));
});

// The shelf left last: its address, the report it opened and that row's height from its top.
let left = null;
const rowOf = (scroller, task) => {
  const href = `/reports/${encodeURIComponent(task)}`;
  const link = [...scroller.querySelectorAll(".shelf a")].find((each) => each.getAttribute("href").split("?")[0] === href);
  return link ? link.closest(".sseries") ?? link : null;
};
const topIn = (scroller, row) => row.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
const HOLDS = ["wheel", "touchstart", "pointerdown", "keydown"];
const SETTLE_MS = 1500;

/**
 * On a phone, where a report opens in the shelf's place, puts the row of the report just opened
 * back where it was when the shelf comes back. Rows off screen have a guessed height until drawn, so the scroll's pixels alone name another
 * row; the row stays put while the rows around it draw, for SETTLE_MS or until the person moves.
 */
function useRowPlace(href, ready, compact) {
  const ref = useRef(null);
  useLayoutEffect(() => {
    const shelf = ref.current;
    const scroller = shelf?.closest(".scroll");
    if (!scroller) return undefined;
    const place = left?.href === href ? left : null;
    left = null;
    const row = place && rowOf(scroller, place.task);
    let stop = () => {};
    if (row) {
      const align = () => { scroller.scrollTop += topIn(scroller, row) - place.top; };
      align();
      const follow = new ResizeObserver(align);
      follow.observe(shelf);
      const settled = setTimeout(() => stop(), SETTLE_MS);
      stop = () => {
        follow.disconnect();
        clearTimeout(settled);
        for (const hold of HOLDS) scroller.removeEventListener(hold, stop);
      };
      for (const hold of HOLDS) scroller.addEventListener(hold, stop, { passive: true });
    }
    return () => {
      stop();
      const { pathname } = location;
      if (!compact || !pathname.startsWith("/reports/")) return;
      const task = decodeURIComponent(pathname.slice("/reports/".length));
      const opened = rowOf(scroller, task);
      if (opened) left = { href, task, top: topIn(scroller, opened) };
    };
  }, [href, ready, compact]);
  return ref;
}

const NO_FACES = new Map();

/** Each abbot's avatar as an object URL, by its id. Read once: an abbot of another runner has none here, so its face falls back. */
function useFaces() {
  const reads = usePageReads();
  const { data } = useQuery({ ...abbotOwners([]), enabled: reads });
  const drawn = (data ?? []).filter((abbot) => abbot.avatar);
  const urls = useQueries({ queries: drawn.map((abbot) => ({ ...avatar(abbot.avatar), enabled: reads })) });
  // The ids and object URLs as one string, so the map changes only when a face does.
  const key = drawn.flatMap((abbot, at) => (urls[at].data ? [abbot.id, urls[at].data] : [])).join(" ");
  return useMemo(() => {
    if (!key) return NO_FACES;
    const parts = key.split(" ");
    return new Map(parts.flatMap((part, at) => (at % 2 ? [] : [[part, parts[at + 1]]])));
  }, [key]);
}

/**
 * The shelf of `shelf`, the model `shelfOf` made, once the reports are read. `current` is the task of
 * the report the reader shows, `held` the day, week, order and filter the address names, and `path`
 * the address without its query, which the week's arrows keep.
 */
export const Shelf = memo(function Shelf({ shelf, error, current, held, path, compact }) {
  const faces = useFaces();
  // A filter or an order keeps the report the reader shows.
  const here = current == null ? "/reports" : `/reports/${encodeURIComponent(current)}`;
  const order = shelf ? <Order shelf={shelf} held={held} here={here} /> : null;
  const heads = shelf ? <><Filters shelf={shelf} held={held} here={here} /><Strip shelf={shelf} held={held} path={path} /></> : null;
  // The scroll is kept by the shelf's own address, so opening a report never moves it.
  const href = `/reports${shelfQuery(held)}`;
  const place = useRowPlace(href, Boolean(shelf), Boolean(compact));
  const body = shelf ? <div className="shelf" ref={place} data-rank={shelf.ranks.get(String(current))}><Days shelf={shelf} current={current} held={held} faces={faces} /></div> : <PageState what="the reports" error={error} />;
  if (compact) return <RowsPage label="Reports" href={href} views={shelf ? <div className="shead">{order}{heads}</div> : null}>{body}</RowsPage>;
  return <RowsList label="Reports" href={href} bar={order} views={heads}>{body}</RowsList>;
});
