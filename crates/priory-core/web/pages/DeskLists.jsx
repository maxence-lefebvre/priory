// The Desk's list (DESIGN.md, Desk): the ladder of counts, then the person's turns as 56 px rows in
// four bands, Stopped, Decide, Limits and Anytime, in the server's order, then Later, the turns put
// off, and what waits on others.
import { memo, useState } from "react";
import { askGroups } from "../asks.js";
import { TURN_KINDS, bandsOf, cardHref, cardKey, deckOf, listNamed, othersOf, plural, seenBy, turnKind } from "../desk.js";
import { causesOf, drawnOf, groupsOf } from "../folds.js";
import { refresh } from "../data.js";
import { post, refuse, writeRefusal } from "../session.js";
import { clock, date, today } from "../times.js";
import { Icon } from "../components/Icon.jsx";
import { Mark } from "../components/Mark.jsx";
import { Pips } from "../components/Pips.jsx";
import { Time } from "../components/Text.jsx";
import { GroupHeader } from "../components/Turn.jsx";
import { AskRow } from "./Asks.jsx";
import { ItemRow, PlannedRow, TodoText, turnLine, turnTitle, useLeft } from "./DeskActs.jsx";
import { deck, resort, unfolded } from "./deck.js";
import { UsageRow } from "../components/UsageMeters.jsx";
import { BriefRows, CauseRow, Fold, FoldLines, GroupRow, WithLead } from "./DeskFolds.jsx";
import { useStore } from "../hooks/useData.js";

/** The list an address names: a band, `all` or `later`, an old filter's band, or null for none. @param {string} search */
export const listOf = (search) => listNamed(new URLSearchParams(search).get("list"));

const EMPTY_WORDS = {
  all: "Nothing waits on you. A turn shows here when an agent asks or work stops.",
  stopped: "No work is stopped.",
  decide: "No decision waits on you.",
  limits: "Nothing limits the factory.",
  anytime: "Nothing waits to be read or filed.",
  later: "Nothing is put off. Later puts a turn off for an hour.",
};

/** The icon of a turn's kind, in its colour, named for a screen reader. */
export const KindIcon = ({ kind }) => <span className={`kindico t-${TURN_KINDS[kind].role}`}><Icon name={TURN_KINDS[kind].icon} size="s15" label={TURN_KINDS[kind].name} /></span>;

/** A band's heading: its name, its count and what it holds. It stays at the top while its rows scroll. */
const BandHead = ({ name, count, hint }) => <h2 className="band">{name}<span className="num">{count}</span><small>{hint}</small></h2>;

/**
 * One turn of the person, 56 px tall, which opens it in the reader: its kind's icon, its title and
 * age, then one sentence: why it comes first, the agent's pick with its pips, or why it stopped. A
 * turn someone saw reads lighter and says who.
 */
const TurnRow = memo(function TurnRow({ item, ask, tasks, current, list, first, inside = false }) {
  const key = cardKey(item);
  const left = useLeft(`${item.kind}-${item.id}`);
  const open = useStore(unfolded).has(key);
  const title = turnTitle(item, ask, tasks);
  const line = first && item.why ? `First: ${item.why}` : turnLine(item, ask, tasks, title);
  const seen = item.acknowledged_by ? `seen by ${seenBy(item.acknowledged_by)}` : null;
  const stopped = item.priority === "alarm" && !first;
  const confidence = !first && ask?.recommendation ? ask.confidence ?? item.confidence : null;
  // A failing source's report holds its timed-out waits, which unfold under it.
  const folded = item.folded?.length ? item.folded : null;
  const row = (
    <a className={`turnrow${ask?.changed ? " changed" : ""}${seen ? " seen" : ""}${inside ? " in" : ""}`} href={`${cardHref(key)}${list === "all" ? "" : `&list=${list}`}`} aria-current={current ? "true" : "false"} inert={left} title={title}>
      {inside ? null : <KindIcon kind={turnKind(item, ask)} />}
      <span className="ti">{item.kind === "todo" ? <TodoText item={item} /> : title}</span><span className="age"><Time iso={item.since} /></span>
      <span className={`turn${stopped ? " t-danger" : ""}`}><span><Pips confidence={confidence} />{folded ? `${plural(folded.length, "timed-out wait")} under it` : line}{(line || folded) && seen ? ", " : null}{seen}</span></span></a>
  );
  if (!folded) return row;
  return <><div className="rw">{row}<Fold rowKey={key} label="the waits under it" /></div>{open ? <FoldLines items={folded} tasks={tasks} /> : null}</>;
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

/** The ladder of counts above the bands: All and each band, each a link that shows only its turns. */
export const Ladder = memo(function Ladder({ lists, list }) {
  const rungs = [{ key: "all", name: "All", count: lists.all.length }, ...lists.bands.map((band) => ({ key: band.key, name: band.name, count: lists[band.key].length }))];
  return (
    <nav className="rungs" aria-label="Show one band">{rungs.map((rung) => (
      <a key={rung.key} href={`/?list=${rung.key}`} aria-current={list === rung.key ? "true" : "false"}><span>{rung.name}</span> <b className="num">{rung.count}</b></a>
    ))}</nav>
  );
});

// Shows the turns that came in since the person looked in the server's order.
const showInOrder = () => {
  resort();
  deck.set({ ...deck.get(), sorted: (deck.get().sorted ?? 0) + 1 });
};

/** The turns that came in since the person first looked: they wait below the bands, behind a line that says so. */
const NewRows = ({ fresh, children }) => (fresh.length ? <>
  <p className="newturn" role="status"><span>{`${plural(fresh.length, "new turn")} since you looked`}</span><button type="button" className="ghost" onClick={showInOrder}>Show in order</button></p>
  {children}</> : null);

/**
 * The list `list` of the Desk under its ladder: `deck` the person's turns in the order they first
 * saw them, `fresh` those that came in since, `current` the turn in the reader, `selected` the ask
 * open beside the list. `ladder` false leaves the ladder to the caller, which keeps it in view.
 */
export const DeskLists = memo(function DeskLists({ list, deck: turns, fresh = [], desk, listing, tasks, current, selected, ladder = true, faceOf = null }) {
  const lists = bandsOf(turns, fresh);
  const later = laterCount(desk, listing);
  const byId = new Map(listing.asks.map((ask) => [String(ask.id), ask]));
  const first = lists.all[0] ? cardKey(lists.all[0]) : null;
  const drawn = drawnOf(lists, list, groupsOf(desk), causesOf(desk, clock), useStore(unfolded));
  const row = ({ item, inside }) => (item.kind === "group"
    ? <GroupRow key={cardKey(item)} group={item} asks={byId} current={cardKey(item) === current} list={list} />
    : <TurnRow key={cardKey(item)} item={item} ask={item.kind === "ask" ? byId.get(String(item.id)) ?? null : null} tasks={tasks} current={cardKey(item) === current} list={list} first={cardKey(item) === first} inside={inside} />);
  // An ask whose answer is held is still the person's: it waits on no one else.
  const others = list === "all" ? othersOf(desk, deckOf(desk)) : [];
  const empty = !(lists[list] ?? []).length && !drawn.bands.some((band) => band.causes.length);
  return (
    <>
      {ladder ? <Ladder lists={lists} list={list} /> : null}
      {list === "later" ? <><BandHead name="Later" count={later} hint="Put off by you" /><Later desk={desk} listing={listing} tasks={tasks} selected={selected} /></> : <>
        {list === "all" ? <div className="turns brief">{turns.length ? <BriefRows deck={turns} current={current} faceOf={faceOf} /> : null}<UsageRow /></div> : null}
        {drawn.bands.map((band) => <section key={band.key} className="bandsec" aria-label={band.name}><BandHead name={band.name} count={band.items.length} hint={band.hint} />
          {band.causes.length ? <><p className="sub">Holding work, not a turn</p><div className="turns">{band.causes.map((cause) => <CauseRow key={cardKey(cause)} cause={cause} tasks={tasks} current={cardKey(cause) === current} list={list} />)}</div></> : null}
          {band.rows.length ? <div className="turns">{band.rows.map(row)}</div> : null}</section>)}
        {empty ? <p className="empty">{EMPTY_WORDS[list]}</p> : null}
        <NewRows fresh={drawn.fresh}><div className="turns">{drawn.fresh.map(row)}</div></NewRows>
        {list === "all" && later ? <section className="bandsec" aria-label="Later"><BandHead name="Later" count={later} hint="Put off by you" /><Later desk={desk} listing={listing} tasks={tasks} selected={selected} /></section> : null}
        {list === "all" ? <WithLead desk={desk} asks={byId} current={current} BandHead={BandHead} /> : null}
        {others.length ? <><GroupHeader title="Waiting on others" count={others.filter((item) => item.kind !== "planned").length || null} />{others.map((item) => (item.kind === "planned"
          ? <PlannedRow key={`planned-${item.id}`} chain={item} tasks={tasks} revision={desk.revision} />
          : <ItemRow key={`${item.kind}-${item.id}`} item={item} tasks={tasks} revision={desk.revision} />))}</> : null}
      </>}
    </>
  );
});
