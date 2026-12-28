// The Desk's list (DESIGN.md, Desk): the person's turns as 56 px rows under the filters All, Quick,
// Read and Stopped, then what waits on others, and Later, the turns put off.
import { memo, useState } from "react";
import { askGroups } from "../asks.js";
import { FILTERS, TURN_KINDS, cardHref, cardKey, deckOf, filtersOf, othersOf, turnKind } from "../desk.js";
import { refresh } from "../data.js";
import { post, refuse, writeRefusal } from "../session.js";
import { clock, date, today } from "../times.js";
import { Icon } from "../components/Icon.jsx";
import { Mark } from "../components/Mark.jsx";
import { SavedViews } from "../components/SavedViews.jsx";
import { Time } from "../components/Text.jsx";
import { GroupHeader, Key } from "../components/Turn.jsx";
import { AskRow } from "./Asks.jsx";
import { ItemRow, PlannedRow, TodoText, turnLine, turnTitle, useLeft } from "./DeskActs.jsx";

/** The Desk's lists by their `list` in the address: the four filters, then Later. */
const LISTS = [...FILTERS.map(([key]) => key), "later"];

/** The list an address names, or null for none. @param {string} search */
export const listOf = (search) => {
  const name = new URLSearchParams(search).get("list");
  return LISTS.includes(name) ? name : null;
};

const EMPTY_WORDS = {
  all: "Nothing waits on you. A turn shows here when an agent asks or work stops.",
  quick: "No quick ask waits. An ask whose options can be answered here shows in Quick.",
  read: "Nothing waits to be read.",
  stopped: "No work is stopped.",
  later: "Nothing is put off. Later puts a turn off for an hour.",
};

/** The icon of a turn's kind, in its colour, named for a screen reader. */
export const KindIcon = ({ kind }) => <span className={`kindico t-${TURN_KINDS[kind].role}`}><Icon name={TURN_KINDS[kind].icon} size="s15" label={TURN_KINDS[kind].name} /></span>;

/** One turn of the person, 56 px tall, which opens it in the reader: its kind's icon, its title and age, then its key and the recommendation or why it stopped. */
const TurnRow = memo(function TurnRow({ item, ask, tasks, current, list }) {
  const key = cardKey(item);
  const left = useLeft(`${item.kind}-${item.id}`);
  const title = turnTitle(item, ask, tasks);
  const line = turnLine(item, ask, tasks, title);
  const stopped = item.priority === "alarm";
  return (
    <a className={`turnrow${ask?.changed ? " changed" : ""}`} href={`${cardHref(key)}${list === "all" ? "" : `&list=${list}`}`} aria-current={current ? "true" : "false"} inert={left} title={title}>
      <KindIcon kind={turnKind(item, ask)} />
      <span className="ti">{item.kind === "todo" ? <TodoText item={item} /> : title}</span><span className="age"><Time iso={item.since} /></span>
      <span className={`turn${stopped ? " t-danger" : ""}`}>{item.key ? <Key value={item.key} /> : null}{line ? <span>{line}</span> : null}</span></a>
  );
});

// A stopped task or prompt put off with Later, and Bring back, which ends its snooze now.
const PutOffRow = memo(function PutOffRow({ item, tasks }) {
  const [state, setState] = useState({ busy: false, notice: null });
  const title = turnTitle(item, null, tasks);
  const until = item.snoozed_until;
  const back = async () => {
    if (state.busy) return;
    setState({ busy: true, notice: null });
    const { status, body } = await post("/api/snooze", { kind: item.kind, id: item.id, clear: true }).catch(() => ({ status: 0, body: {} }));
    if (status === 401) return refuse();
    setState({ busy: false, notice: status === 200 ? null : writeRefusal(status, body) });
    if (status === 200) await refresh();
  };
  return (
    <div className="row trow putoff">
      <Mark kind={item.priority === "alarm" ? "stopped" : "you"} />
      <span className="ti">{title}</span><span className="age"><Time iso={item.snoozed_at ?? item.since} /></span>
      <p className="turn">{`Back ${today(until) ? `at ${clock(until)}` : `on ${date(until)}`}`}</p>
      <button type="button" className="btn secondary" aria-busy={state.busy ? "true" : undefined} aria-disabled={state.busy ? "true" : undefined} onClick={back}>{state.busy ? "Bringing back…" : "Bring back"}</button>
      {state.notice ? <p className="note acts-note" role="status">{state.notice}</p> : null}
    </div>
  );
});

// The time a draw compares snoozes with.
const now = () => Date.now();

// Later: the work put off, with Bring back, then the asks put off, each until its time.
const Later = memo(function Later({ desk, listing, tasks, selected }) {
  const asks = askGroups(listing.asks, now()).snoozed;
  const work = desk.snoozed ?? [];
  if (!work.length && !asks.length) return <p className="empty">{EMPTY_WORDS.later}</p>;
  return (
    <>
      {work.length ? <><GroupHeader title="Work put off" count={work.length} />{work.map((item) => <PutOffRow key={`${item.kind}-${item.id}`} item={item} tasks={tasks} />)}</> : null}
      {asks.length ? <><GroupHeader title="Asks put off" count={asks.length} />{asks.map((ask) => <AskRow key={ask.id} ask={ask} current={String(ask.id) === selected} />)}</> : null}
    </>
  );
});

/** How many turns and asks Later holds. */
const laterCount = (desk, listing) => (desk.snoozed?.length ?? 0) + askGroups(listing.asks, Date.now()).snoozed.length;

/**
 * The list `list` of the Desk under its filters: `deck` the person's turns in the order they first
 * saw them, `current` the turn in the reader, `selected` the ask open beside the list.
 */
export const DeskLists = memo(function DeskLists({ list, deck, desk, listing, tasks, current, selected }) {
  const lists = filtersOf(deck, listing.asks);
  const later = laterCount(desk, listing);
  const views = FILTERS.map(([key, label]) => ({ key, label, count: lists[key].length, on: list === key }));
  const byId = new Map(listing.asks.map((ask) => [ask.id, ask]));
  const rows = lists[list] ?? [];
  // An ask whose answer is held is still the person's: it waits on no one else.
  const others = list === "all" ? othersOf(desk, deckOf(desk, listing.asks)) : [];
  return (
    <>
      <SavedViews views={views} base="/" param="list">
        {later || list === "later" ? <a className="later" href="/?list=later" aria-current={list === "later" ? "true" : "false"} aria-label={`Later, ${later}`} title="Later: the turns put off"><Icon name="clock" size="s15" /><span className="num">{later}</span></a> : null}
      </SavedViews>
      {list === "later" ? <Later desk={desk} listing={listing} tasks={tasks} selected={selected} /> : <>
        {rows.length ? <div className="turns">{rows.map((item) => <TurnRow key={cardKey(item)} item={item} ask={item.kind === "ask" ? byId.get(item.id) ?? null : null} tasks={tasks} current={cardKey(item) === current} list={list} />)}</div>
          : <p className="empty">{EMPTY_WORDS[list]}</p>}
        {others.length ? <><GroupHeader title="Waiting on others" count={others.filter((item) => item.kind !== "planned").length || null} />{others.map((item) => (item.kind === "planned"
          ? <PlannedRow key={`planned-${item.id}`} chain={item} tasks={tasks} revision={desk.revision} />
          : <ItemRow key={`${item.kind}-${item.id}`} item={item} tasks={tasks} revision={desk.revision} />))}</> : null}
      </>}
    </>
  );
});
