// The Desk's lists (DESIGN.md, Desk): every turn of the person, grouped, then what waits on others,
// and the asks by state with their facets and older asks, which the Asks list held.
import { memo, useState } from "react";
import { placePick } from "../facets.js";
import { askGroups, cardOptions, shownGroups } from "../asks.js";
import { cardHref, cardKey, deckGroups, othersOf, plural } from "../desk.js";
import { refresh } from "../data.js";
import { post, refuse, writeRefusal } from "../session.js";
import { clock, date, today } from "../times.js";
import { Icon } from "../components/Icon.jsx";
import { Mark } from "../components/Mark.jsx";
import { SavedViews } from "../components/SavedViews.jsx";
import { Time } from "../components/Text.jsx";
import { GroupHeader } from "../components/Turn.jsx";
import { AskRow, OlderRow, facetQuery, facetsOf, faceted, picksOf, useListSearch } from "./Asks.jsx";
import { ItemRow, PlannedRow, TodoText, TurnMeta, turnLine, turnTitle, useLeft } from "./DeskActs.jsx";

/** The Desk's lists, by their `list` in the address: the person's turns, then the asks by state. */
const LISTS = [["yours", "Yours"], ["snoozed", "Snoozed"], ["answered", "Answered"], ["asks", "All asks"]];
// Each list of asks, by the Asks list's view it took.
const ASK_VIEW = { snoozed: "snoozed", answered: "answered", asks: "all" };

/** Whether the list `list` shows the older asks, which only Answered and All asks do. */
export const showsOlder = (list) => ["answered", "asks"].includes(list);

/** The list an address names, or null for the deck's card. @param {string} search */
export const listOf = (search) => {
  const name = new URLSearchParams(search).get("list");
  return LISTS.some(([key]) => key === name) ? name : null;
};

const EMPTY_WORDS = { snoozed: "No snoozed asks. A snoozed ask waits here until its time.", answered: "No answered asks yet. An ask moves here once someone answers it.", asks: "No asks yet. Agents ask here when they need you." };

const Facet = memo(function Facet({ list, picks, spec: [key, label, values, order, named = (name) => name], asks }) {
  const others = new Map([...picks].filter(([other]) => other !== key));
  const picked = picks.get(key);
  if (picked) return <a className="facet" aria-current="true" href={`/?list=${list}${facetQuery(others)}`} aria-label={`${label}: ${picked}. Clear`}>{picked}<Icon name="x" size="s13" /></a>;
  const counts = new Map();
  for (const item of asks) for (const value of values(item)) counts.set(value, (counts.get(value) || 0) + 1);
  const offered = [...counts].sort(([a], [b]) => (order ? order().indexOf(a) - order().indexOf(b) : a.localeCompare(b)));
  return (
    <details className="facet" onToggle={placePick}><summary aria-label={`Filter by ${key}`}>{label}<Icon name="chevron-down" size="s13" /></summary>
      <div className="pick">{offered.map(([name, count]) => <a key={name} href={`/?list=${list}${facetQuery(others)}&${key}=${encodeURIComponent(name)}`}>{named(name)}<span className="num">{count}</span></a>)}</div></details>
  );
});

/** One turn of the person, which opens its card: the shared task row's title and age, its key and step, then one sentence. */
const TurnRow = memo(function TurnRow({ item, ask, tasks, current }) {
  const key = cardKey(item);
  const left = useLeft(`${item.kind}-${item.id}`);
  const title = turnTitle(item, ask, tasks);
  const line = turnLine(item, ask, tasks, title);
  return (
    <a className={`row trow turnrow${ask?.changed ? " changed" : ""}`} href={cardHref(key)} aria-current={current ? "true" : "false"} inert={left}>
      <Mark kind={item.priority === "alarm" ? "stopped" : "you"} />
      <span className="ti">{item.kind === "todo" ? <TodoText item={item} /> : title}</span><span className="age"><Time iso={item.since} /></span>
      <TurnMeta item={item} ask={ask} />{line ? <p className="turn">{line}</p> : null}</a>
  );
});

// The person's turns by group, then what waits on others.
const Yours = memo(function Yours({ deck, desk, asks, tasks, current }) {
  const byId = new Map(asks.map((ask) => [ask.id, ask]));
  const askOf = (item) => (item.kind === "ask" ? byId.get(item.id) ?? null : null);
  const groups = deckGroups(deck, (item) => cardOptions(askOf(item)));
  const others = othersOf(desk, deck);
  return (
    <>
      {deck.length ? null : <p className="empty">Nothing waits on you. A turn shows here when an agent asks or work stops.</p>}
      {groups.map((group) => [
        <GroupHeader key={group.title} title={group.title} count={group.items.length} />,
        ...group.items.map((item) => <TurnRow key={cardKey(item)} item={item} ask={askOf(item)} tasks={tasks} current={cardKey(item) === current} />),
      ])}
      {others.length ? <><GroupHeader title="Waiting on others" count={others.filter((item) => item.kind !== "planned").length || null} />{others.map((item) => (item.kind === "planned"
        ? <PlannedRow key={`planned-${item.id}`} chain={item} tasks={tasks} revision={desk.revision} />
        : <ItemRow key={`${item.kind}-${item.id}`} item={item} tasks={tasks} revision={desk.revision} />))}</> : null}
    </>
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
    <div className="row trow turnrow putoff">
      <Mark kind={item.priority === "alarm" ? "stopped" : "you"} />
      <span className="ti">{title}</span><span className="age"><Time iso={item.snoozed_at ?? item.since} /></span>
      <TurnMeta item={item} ask={null} /><p className="turn">{`Back ${today(until) ? `at ${clock(until)}` : `on ${date(until)}`}`}</p>
      <button type="button" className="btn secondary" aria-busy={state.busy ? "true" : undefined} aria-disabled={state.busy ? "true" : undefined} onClick={back}>{state.busy ? "Bringing back…" : "Bring back"}</button>
      {state.notice ? <p className="note acts-note" role="status">{state.notice}</p> : null}
    </div>
  );
});

// The asks of a list by state, in its facets, as the Asks list drew them.
const AskLists = memo(function AskLists({ list, listing, selected }) {
  const view = ASK_VIEW[list];
  const picks = picksOf(useListSearch());
  const asks = faceted(listing.asks, picks);
  const { open, snoozed: asleep, answered, withdrawn } = askGroups(asks, Date.now());
  const pending = listing.older;
  const left = picks.size ? { answered: 0, withdrawn: 0 } : pending;
  const unloaded = { snoozed: 0, answered: pending.answered, all: pending.answered + pending.withdrawn }[view];
  const facets = facetsOf(listing).filter(([key]) => key !== "runner" || listing.asks.some((ask) => ask.runner));
  const section = (title, rows, note, count = rows.length) => (count
    ? [<GroupHeader key={title} title={title} count={note} />, ...rows.map((ask) => <AskRow key={ask.id} ask={ask} current={String(ask.id) === selected} />)]
    : null);
  const answeredToday = answered.filter((ask) => ask.answered_at && today(ask.answered_at));
  const answeredEarlier = answered.filter((ask) => !answeredToday.includes(ask));
  const shows = (group) => shownGroups(view).includes(group);
  const total = { snoozed: asleep.length, answered: answered.length + left.answered, all: asks.length + left.answered + left.withdrawn }[view];
  return (
    <>
      <div className="facets" aria-label="Facets">{facets.map((spec) => <Facet key={spec[0]} list={list} picks={picks} spec={spec} asks={listing.asks} />)}</div>
      {total || unloaded ? <>
        {shows("open") ? section("Open", open, `${open.length}, oldest first`) : null}
        {shows("snoozed") ? section("Snoozed", asleep, asleep.length) : null}
        {shows("answered") ? section("Answered today", answeredToday, answeredToday.length) : null}
        {shows("answered") ? section("Answered earlier", answeredEarlier, answeredEarlier.length + left.answered, answeredEarlier.length + left.answered) : null}
        {shows("withdrawn") ? section("Withdrawn", withdrawn, withdrawn.length + left.withdrawn, withdrawn.length + left.withdrawn) : null}
        <OlderRow listing="asks" count={unloaded} wide={false} />
      </> : <p className="empty">{EMPTY_WORDS[list]}</p>}
    </>
  );
});

/**
 * The list `list` of the Desk, under its chips: `deck` the person's turns, `current` the card on
 * screen, `selected` the ask open beside it.
 */
export const DeskLists = memo(function DeskLists({ list, deck, desk, listing, tasks, current, selected }) {
  const picks = picksOf(useListSearch());
  const views = LISTS.map(([key, label]) => ({ key, label, count: key === "yours" ? deck.length : null, on: list === key }));
  return (
    <>
      <SavedViews views={views} base="/" param="list" facets={list === "yours" ? "" : facetQuery(picks)} />
      {list === "snoozed" && desk.snoozed?.length ? <><GroupHeader title="Work put off" count={desk.snoozed.length} />{desk.snoozed.map((item) => <PutOffRow key={`${item.kind}-${item.id}`} item={item} tasks={tasks} />)}</> : null}
      {list === "yours" ? <Yours deck={deck} desk={desk} asks={listing.asks} tasks={tasks} current={current} /> : <AskLists list={list} listing={listing} selected={selected} />}
    </>
  );
});

/** The heading of the list of turns: how many are the person's. */
export const turnsWords = (count) => (count ? `${plural(count, "turn is", "turns are")} yours` : "No turn is yours");
