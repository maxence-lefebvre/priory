// History (DESIGN.md, History): what happened since the person was last here, in one feed, and the
// filters and lenses that took the Reports list, Costs, Unrouted events and the Changed view.
import { memo, useEffect } from "react";
import { askGroups } from "../asks.js";
import { money } from "../costs.js";
import { asked } from "../data.js";
import { pathOf, searchOf, where } from "../frame.js";
import { RANGES, feed, groupNote, hiddenFailures, historyAt, itemKey, reportItems, rowOf, sinceOf, sinceWords, tally } from "../history.js";
import { replace } from "../router.js";
import { failureWords } from "../session.js";
import { taskViews } from "../tasks.js";
import { clock, date, today } from "../times.js";
import { Icon } from "../components/Icon.jsx";
import { Line1, OlderRow, RowsList, RowsPage } from "../components/Lists.jsx";
import { Mark } from "../components/Mark.jsx";
import { PageState } from "../components/PageState.jsx";
import { Segmented } from "../components/Segmented.jsx";
import { TaskListRow } from "../components/TaskRows.jsx";
import { Time } from "../components/Text.jsx";
import { GroupHeader, Key } from "../components/Turn.jsx";
import { useAsks, useDesk, useReports, useStore, useTasks } from "../hooks/useData.js";
import { useHistory } from "../hooks/useHistory.js";
import { useOlder } from "../hooks/useOlder.js";
import { useMinute, useWidth } from "../hooks/useScreen.js";
import { AskRow } from "./Asks.jsx";
import { CostsLens } from "./Costs.jsx";
import { UnroutedRows } from "./Inbox.jsx";
import { ReportDetail } from "./Reports.jsx";
import { usePlace } from "./place.js";

const FILTERS = [[null, "All"], ["report", "Reports"], ["answered", "Answered"], ["snoozed", "Snoozed"], ["asks", "Asks"], ["ended", "Ended"], ["unrouted", "Unrouted"]];
const SPANS = [["looked", "Since I looked"], ["today", "Today"], ["week", "This week"]];
const rangeHref = (range) => (range === "looked" ? "/history" : `/history?range=${range}`);
const EMPTY = {
  answered: "No answered asks yet. An ask shows here once someone answers it.",
  snoozed: "No snoozed asks. A snoozed ask waits here until its time.",
  asks: "No asks yet. Agents ask here when they need you.",
  ended: "No task ended in the last 7 days. A task shows here once it is done, failed or dropped.",
};
const FOOT = "Another runner's answers, failures and posted notes stay on that runner: only its merges, reports and journal entries reach here.";

/** The 1, 2 and 3 keys pick the feed's range. */
export function historyKey(event) {
  const range = RANGES[["1", "2", "3"].indexOf(event.key)];
  const { kind, lens, report } = historyAt(location.search);
  if (!range || where(location.pathname).here !== "history" || kind || lens || report) return false;
  replace(rangeHref(range));
  return true;
}

const FeedRow = memo(function FeedRow({ item }) {
  const { mark, icon, label, title, parts, href } = rowOf(item);
  const glyph = mark ? <Mark kind={mark} label={label} /> : <Icon name={icon} size="s15" />;
  const at = <span className="age"><Time iso={item.at} text={today(item.at) ? clock(item.at) : date(item.at)} /></span>;
  return (
    <div className="row hrow" data-href={href ?? undefined}>{glyph}
      <Line1 age={at}>{href ? <a href={href}>{title}</a> : title}</Line1>
      <span className="l3">{item.key ? <Key value={item.key} /> : null}{parts.map((part) => <span key={part}>{part}</span>)}</span>
      {href ? <span className="chev"><Icon name="chevron-right" size="s15" /></span> : null}</div>
  );
});

// The rows at or after this time draw by group, older ones under them: kept per range, pinned to the
// first page's oldest row once an older page loads, so the rows drawn before it stay where they are.
const bounds = new Map();

// The since line, the counts once read, and the range control, which stays while a range fails.
const Head = memo(function Head({ range, words, counts }) {
  return (
    <header className="hhead">
      <div><h2>{words?.title ?? SPANS.find(([value]) => value === range)[1]}</h2>{words ? <p>{words.span}</p> : null}</div>
      {counts ? <ul className="tally">{counts.map(([count, label]) => <li key={label}><b className="num">{count}</b>{label}</li>)}</ul> : null}
      <Segmented options={SPANS} value={range} onPick={(picked) => replace(rangeHref(picked))} label="Count from" />
    </header>
  );
});

// The panel width from which the feed takes a side column with Costs and Attention.
const SIDE = 940;

const Feed = memo(function Feed({ range, wide }) {
  const now = useMinute() * 60000;
  const since = sinceOf(range, now);
  const read = useHistory(since);
  const reports = useReports().data;
  if (!read.data) return <div className="hfeed"><Head range={range} /><PageState what="the history" error={read.error} onRetry={() => read.refetch()} /></div>;
  const [first] = read.data.pages;
  const items = new Map(read.data.pages.flatMap((page) => page.items).map((item) => [itemKey(item), item]));
  const loaded = [...items.values()];
  const oldest = (list) => list.map((item) => item.at).sort().at(0);
  if (!read.isPlaceholderData && read.data.pages.length > 1 && !bounds.has(since)) bounds.set(since, oldest(first.items));
  // A report older than the rows loaded waits for its page, so it never lands above a row read already.
  const from = read.hasNextPage ? oldest(loaded) : first.since;
  for (const item of reportItems(reports, from)) items.set(itemKey(item), item);
  const { groups, older } = feed([...items.values()], bounds.get(since), first.failures);
  const words = sinceWords(first.since, now);
  const head = <Head range={range} words={words} counts={[...tally(loaded, read.hasNextPage, first.failed), [money(first.spend?.usd), "spent"]]} />;
  const rows = groups.length || older.length
    ? <>{groups.map((group) => <section key={group.id}><GroupHeader title={group.title} count={groupNote(group, read.hasNextPage, first.failed)} />{group.items.map((item) => <FeedRow key={itemKey(item)} item={item} />)}{hiddenFailures(group, first.failed) ? <p className="note hfoot">{hiddenFailures(group, first.failed)}</p> : null}</section>)}
      {older.length ? <section><GroupHeader title="Earlier" count={older.length} />{older.map((item) => <FeedRow key={itemKey(item)} item={item} />)}</section> : null}</>
    : <p className="empty">{`Nothing happened for you ${words.title.toLowerCase()}. Merges, answers made for you, failures, reports and journal entries show here.`}</p>;
  const more = read.isFetchingNextPage ? <p className="empty" role="status">Loading older entries…</p>
    : read.hasNextPage ? <button type="button" className="btn secondary hmore" onClick={() => read.fetchNextPage()}>Show older entries</button> : null;
  const failed = read.error ? <p className="note warn" role="alert"><Icon name="circle-x" size="s15" /><span>{`Could not read the history again: ${failureWords(read.error)}. This is its last read.`}</span><button type="button" className="ghost" onClick={() => read.refetch()}>Retry</button></p> : null;
  const list = <div className="hfeed">{failed}{head}{rows}{more}<p className="note hfoot">{FOOT}</p></div>;
  return wide ? <div className="hgrid">{list}<aside className="haside" aria-label="Costs"><CostsLens aside /></aside></div> : list;
});

const ReportList = memo(function ReportList() {
  const { data, error } = useReports();
  if (!data) return <PageState what="the reports" error={error} />;
  if (!data.length) return <p className="empty">No report yet. A workflow writes one with the <code>report</code> tool or <code>priory report put</code>.</p>;
  return reportItems(data, null).map((item) => <FeedRow key={itemKey(item)} item={item} />);
});

const AskList = memo(function AskList({ kind }) {
  const { data, error } = useAsks(useStore(asked));
  useOlder("asks", kind !== "snoozed");
  if (!data) return <PageState what="asks" error={error} />;
  const { open, snoozed, answered, withdrawn } = askGroups(data.asks, Date.now());
  const list = { snoozed, answered, asks: [...open, ...snoozed, ...answered, ...withdrawn] }[kind];
  const unloaded = kind === "snoozed" ? 0 : data.older.answered + (kind === "asks" ? data.older.withdrawn : 0);
  if (!list.length && !unloaded) return <p className="empty">{EMPTY[kind]}</p>;
  return <>{list.map((ask) => <AskRow key={ask.id} ask={ask} />)}<OlderRow listing="asks" count={unloaded} /></>;
});

const Ended = memo(function Ended() {
  const { data, error } = useTasks(useStore(asked));
  useOlder("tasks", true);
  if (!data) return <PageState what="tasks" error={error} />;
  const list = taskViews(data.tasks).ended;
  if (!list.length && !data.older) return <p className="empty">{EMPTY.ended}</p>;
  return <>{list.map((task) => <TaskListRow key={task.id ?? `${task.runner}:${task.key}`} task={task} />)}<OlderRow listing="tasks" count={data.older ?? 0} /></>;
});

// The Unrouted chip counts what waits for an act there, from the Desk's counts, as the Inbox's view did.
const unroutedCount = (counts) => (counts ? (counts.unrouted ?? 0) + (counts.unheard ?? 0) + (counts.dropped ?? 0) : 0);

const Filters = memo(function Filters({ kind, lens }) {
  const waiting = unroutedCount(useDesk().data?.counts);
  const chip = (href, label, on, count = 0) => <a key={label} href={href} aria-current={on ? "true" : "false"}>{label}{count ? <span className="num">{count}</span> : null}</a>;
  return (
    <nav className="views" aria-label="Filters">
      {FILTERS.map(([name, label]) => chip(name ? `/history?kind=${name}` : "/history", label, !lens && kind === name, name === "unrouted" ? waiting : 0))}
      {chip("/history?lens=costs", "Costs", lens === "costs")}{chip("/history?lens=attention", "Attention", lens === "attention")}
    </nav>
  );
});

/**
 * History at its address. `opens` is the filter a view file's panel names, such as `inbox` for
 * Unrouted, which it shows while the address is another page's.
 */
export const History = memo(function History({ opens = null }) {
  const { size, href } = usePlace();
  const own = where(pathOf(href)).here === "history";
  const at = historyAt(own ? searchOf(href) : opens ? `?kind=${opens}` : "");
  const { kind, lens, report, range } = at;
  const [measured, wide] = useWidth(SIDE, size === "wide");
  // Leaving History drops the rows' pins, so the next visit draws its pages in their groups.
  useEffect(() => () => bounds.clear(), []);
  if (report) return <ReportDetail id={report} />;
  let body = <Feed range={range} wide={wide} />;
  if (lens) body = <CostsLens lens={lens} wide={wide} />;
  else if (kind === "unrouted") body = <UnroutedRows record />;
  else if (kind === "report") body = <ReportList />;
  else if (kind === "ended") body = <Ended />;
  else if (kind) body = <AskList kind={kind} />;
  const Rows = size === "compact" ? RowsPage : RowsList;
  return <Rows label="History" href={href} views={<Filters kind={kind} lens={lens} />}><div ref={measured}>{body}</div></Rows>;
});
