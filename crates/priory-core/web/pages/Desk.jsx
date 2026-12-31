// The Desk (DESIGN.md, Desk): the person's turns as a list of 56 px rows in four bands, and beside it
// a reader of one turn at a time. A phone draws the list first, with Start for its first turn. The
// order never moves under a person who reads: only their own act moves the reader on, and a new turn
// says it is there.
import { memo, useEffect, useRef, useState } from "react";
import { answerCobalt, offersCobalt } from "../appearance.js";
import { askHeading, heldOf } from "../asks.js";
import { asked, cache, deskShownAt, refresh } from "../data.js";
import { autopilotView, bandsOf, cardHref, cardIn, cardKey, deckOf, deskBanners, onRoom, plural, quietWords, waitingOf } from "../desk.js";
import { quickAsks } from "../quick.js";
import { searchOf, where } from "../frame.js";
import { go, history, hrefOf } from "../router.js";
import { post, refuse, session, writeRefusal } from "../session.js";
import { store } from "../store.js";
import { taskLabel } from "../tasks.js";
import { ago, clock, today } from "../times.js";
import { openAdd } from "../components/AddSheet.jsx";
import { openKeys } from "../components/KeysSheet.jsx";
import { Connection, FactoryName, SettingsLink } from "../components/Frame.jsx";
import { Icon } from "../components/Icon.jsx";
import { PageState, readError } from "../components/PageState.jsx";
import { AddIcon } from "../components/PhonePage.jsx";
import { SearchButton } from "../components/SearchButton.jsx";
import { Countdown } from "../components/Countdown.jsx";
import { Time } from "../components/Text.jsx";
import { RunningListRow } from "../components/TaskRows.jsx";
import { useDesk, useQueue, useStore, useTasks, useViews } from "../hooks/useData.js";
import { useHistory } from "../hooks/useHistory.js";
import { useKeptFocus } from "../hooks/useKeptFocus.js";
import { useKeptScroll } from "../hooks/useKeptScroll.js";
import { useOlder } from "../hooks/useOlder.js";
import { HeldAnswer, SHOWN_MS, TookBack, heldDue, answers, goKeepingFocus, undoLast, useAsksList, useListSearch, useShownGuard } from "./Asks.jsx";
import { askOfItem, turnTitle } from "./DeskActs.jsx";
import { DeskLists, Ladder, listOf } from "./DeskLists.jsx";
import { Reader } from "./DeskReader.jsx";
import { SEEN_HOLD_MS, cardOf, deck, noteOn, resort, seens, stepped, toggleFold, tried, unfolded, unhand, unsee, useSteady, useTitleFocus } from "./deck.js";
import { causeLine, causesOf, drawnOf, groupsOf, staysWords } from "../folds.js";
import { AWAY_KEY } from "./DeskFolds.jsx";
import { AwayPage, CausePage, GroupPage, LeadPage, useFaceOf, watchKind } from "./DeskWatch.jsx";
import { usePlace } from "./place.js";
import { QuickRun, runKey } from "./QuickRun.jsx";
import { useRowClicks } from "../components/Lists.jsx";

/** How long after a key or pointer input a look still has a person behind it. */
export const ACTIVE_MS = 5 * 60_000;
/** Whether a person is behind a look: the Desk just came into view, or an input came within ACTIVE_MS. */
export const activeLook = (cameIntoView, input, now) => cameIntoView || now - input < ACTIVE_MS;

// Records a visit as of the last desk read, which each task's and ask's changed mark counts from. A visit
// bumps the revision, so the read it starts must not send it again, unless this look is a person's and
// that one was not: only a person's look moves History's Since I looked.
let sent = { at: null, active: false };
let input = -Infinity;
async function seen(cameIntoView) {
  const at = deskShownAt();
  const active = activeLook(cameIntoView, input, Date.now());
  if (!at || (at === sent.at && (sent.active || !active)) || session.get().failed) return;
  sent = { at, active };
  // One try. A visit not recorded keeps the changed marks until the next one.
  const { status, body } = await post("/api/seen", { at, active }).catch((error) => ({ status: 0, body: { error: error.message } }));
  if (status !== 200) console.warn(`priory: could not record the visit: ${body.error || status}`);
}

/**
 * Calls `look` while `node` is on screen in a visible page: with true when it comes on screen or the
 * page turns visible, with false after each desk read that succeeds. Notes each key and pointer input
 * meanwhile, for the next look. Returns the cleanup.
 */
export function watchLooks(node, look) {
  let onScreen = false;
  const check = (cameIntoView) => { if (onScreen && document.visibilityState === "visible") look(cameIntoView); };
  const shown = () => check(true);
  const noted = () => { input = Date.now(); };
  const observer = new IntersectionObserver(([entry]) => { onScreen = entry.isIntersecting; check(true); });
  observer.observe(node);
  const listens = [["visibilitychange", shown], ["pointerdown", noted], ["keydown", noted]];
  for (const [name, listener] of listens) document.addEventListener(name, listener);
  const unsubscribe = cache.getQueryCache().subscribe((event) => {
    if (event.type === "updated" && event.action.type === "success" && event.query.queryKey[0] === "desk") check(false);
  });
  return () => {
    observer.disconnect();
    for (const [name, listener] of listens) document.removeEventListener(name, listener);
    unsubscribe();
  };
}

// The Desk's four listings, and whether all of them are read.
function useDeskData() {
  const desk = useDesk();
  const asks = useAsksList();
  const queue = useQueue();
  const tasks = useTasks(useStore(asked));
  // The Desk shows open asks only: it reads the asks again without the older ones History loaded.
  useOlder("asks", false);
  const results = [desk, asks, queue, tasks];
  if (results.some((result) => !result.data)) return { results };
  return { results, data: { desk: desk.data, listing: asks.data, queue: queue.data, tasks: tasks.data.tasks } };
}

/** The person's turns in the deck's order, without the asks whose answer is held. */
const waitingIn = (data) => waitingOf(deckOf(data.desk), data.listing.asks);

// The Work groups the caught-up page opens: what runs, the room of the queue, and what waits on the world.
const WORK = { running: "/work?group=agents", queue: "/work?group=room", asleep: "/work?group=world" };
// The last copy of each turn, so one that leaves stays drawn until the person moves on.
const kept = new Map();

// A turn the list never drew, such as a notification's for an ask answered meanwhile, from the asks listing.
function listedItem(key, byId) {
  const ask = key.startsWith("ask:") ? byId.get(key.slice(4)) : null;
  return ask ? { kind: "ask", id: ask.id, task: ask.task ?? null, key: ask.key, step: ask.step, since: ask.since, what: ask.question, question: ask.question } : null;
}

// Autopilot's off (DESIGN.md, Desk): the window it turned off, whether it is in flight, why no other
// runner was told, and why the last one did not go.
export const pilot = store({ window: null, sending: false, untold: null, notice: null });

export async function turnOff(window) {
  const focused = document.activeElement?.id === "autopilot-off";
  pilot.set({ ...pilot.get(), sending: true, notice: null });
  let reply;
  try {
    reply = await post("/api/autopilot/off", {});
  } catch {
    reply = { status: 0, body: {} };
  }
  const { status, body } = reply;
  if (status === 401) {
    pilot.set({ window: null, sending: false, untold: null, notice: null });
    return refuse();
  }
  pilot.set(status === 200 ? { window, sending: false, untold: body.untold ?? null, notice: null }
    : { ...pilot.get(), sending: false, notice: writeRefusal(status, body) });
  await refresh();
  // The banner goes with the window: hand focus to the Desk's heading rather than the page body.
  if (focused && !document.getElementById("autopilot-off")) document.querySelector(".deck h1, .deck h2")?.focus();
}

const Autopilot = memo(function Autopilot({ autopilot }) {
  const off = useStore(pilot);
  const failed = Boolean(useStore(session).failed);
  const readAt = useDesk().dataUpdatedAt;
  const view = autopilotView(autopilot, off, failed && readAt ? new Date(readAt).toISOString() : null, { clock, ago });
  if (!view) return null;
  return (
    <><div className="bline pilot" role="status"><Icon name="bot" size="s15" /><span className={view.error ? "t-danger" : undefined} title={view.words}>{view.words}</span>
      <button type="button" id="autopilot-off" className="ghost" aria-disabled={view.busy ? "true" : "false"} onClick={() => { if (!view.busy) turnOff(autopilot?.window ?? off.window); }}>{view.label}</button></div>
      {off.notice ? <p className="note acts-note bnote" role="status">{off.notice}</p> : null}</>
  );
});

// The banners above the deck: one that says nothing starts stays a box, then each other one is a
// line, autopilot's first.
const Banners = memo(function Banners({ desk }) {
  const banners = deskBanners(desk, ago);
  const banner = ({ text, icon, intake, loud }) => (loud
    ? <div key={text} className="banner" role="status" id={intake ? "intake" : undefined}><Icon name={icon} size="s20" /><span>{text}</span></div>
    : <div key={text} className="bline" role="status"><Icon name={icon} size="s15" /><span title={text}>{text}</span></div>);
  return <>{banners.filter((each) => each.loud).map(banner)}<div className="blines"><Autopilot autopilot={desk.autopilot} />{banners.filter((each) => !each.loud).map(banner)}</div></>;
});

// Up next: the next three runs, and the queue that holds them.
const UpNext = memo(function UpNext({ upNext }) {
  const next = (upNext || []).slice(0, 3);
  const when = (run) => {
    if (run.kind === "queued") return onRoom(run) ? "now, when a runner has room" : "now";
    const time = clock(run.at);
    return today(run.at) ? time : `${time} ${new Date(run.at).toLocaleDateString("en", { weekday: "short" })}`;
  };
  const what = (run) => <><span className="mono">{run.key ? taskLabel(run.key) : run.trigger}</span>{` ${run.why}`}</>;
  const link = <a className="open" href={WORK.queue}>Open the queue</a>;
  return (
    <section className="dsec" aria-labelledby="upnext"><h2 className="gh" id="upnext">Up next<span className="count">next 3 runs</span></h2>
      {next.length
        ? <div className="strip"><ol>{next.map((run, at) => <li key={at}><Time iso={run.at} text={when(run)} />{run.task ? <a href={`/tasks/${run.task}`} title={`task ${run.task}`}>{what(run)}</a> : <span>{what(run)}</span>}</li>)}</ol>{link}</div>
        : <><p className="empty">Nothing is queued or scheduled to run next.</p>{link}</>}
    </section>
  );
});

// Since you looked: how much History holds since the person's line, which History lists.
const SinceLooked = memo(function SinceLooked() {
  const page = useHistory(null).data?.pages?.[0];
  if (!page) return null;
  const count = page.items.length + (page.failures?.length ?? 0);
  const words = count ? `${page.more ? `More than ${count}` : count} ${count === 1 && !page.more ? "thing" : "things"} happened since you looked.` : "Nothing happened since you looked.";
  return <section className="dsec" aria-labelledby="since"><h2 className="gh" id="since">Since you looked<span className="count"><Time iso={new Date(page.since).toISOString()} /></span></h2><p className="dline">{words} <a href="/history">Open History</a></p></section>;
});

// Still holding the factory: each cause that holds work while nothing waits on the person, with its page.
const Holding = memo(function Holding({ desk }) {
  const causes = causesOf(desk, clock).filter((cause) => !cause.cleared);
  if (!causes.length) return null;
  return (
    <section className="dsec" aria-labelledby="holding"><h2 className="gh" id="holding">Still holding the factory<span className="count">{causes.length}</span></h2>
      {causes.map((cause) => <p key={cause.id} className="dline"><span>{`${cause.title}. ${causeLine(cause)}.`}</span> <a href={cardHref(cardKey(cause))}>Open</a></p>)}</section>
  );
});

/** The caught-up page (DESIGN.md, Desk): what runs, what holds the factory, what comes next and what happened since the person looked. */
const Quiet = memo(function Quiet({ data, waiting, phone }) {
  const { desk, queue, tasks, listing } = data;
  const words = quietWords(tasks, listing.asks);
  const running = queue.running ?? [];
  const Heading = phone ? "h1" : "h2";
  useTitleFocus();
  return (
    <div className="dquiet">
      <Heading className="dhero" tabIndex={-1}>{waiting ? `${plural(waiting.length, "turn waits", "turns wait")} on you now.` : "You're caught up."}</Heading>
      {waiting ? <p className="newturn" role="status"><span>{`First: ${turnTitle(waiting[0], null, tasks)}`}</span><a href={cardHref(cardKey(waiting[0]))}>Show it</a></p> : null}
      <p className="dline">{[words.elsewhere, words.last ? `Your last answer went out ${ago(words.last)}.` : null].filter(Boolean).join(" ")}</p>
      <button type="button" className="btn primary add" data-action="add-open" aria-haspopup="dialog" onClick={openAdd}><Icon name="plus" size="s15" />Add a task</button>
      <section className="dsec" aria-labelledby="agents"><h2 className="gh" id="agents">With agents<span className="count">{plural(running.length, "running", "running")}</span></h2>
        {running.length ? running.slice(0, 3).map((run) => <RunningListRow key={`${run.runner ?? ""}${run.id}`} run={run} />) : <p className="empty">No run is live.</p>}
        <p className="dline"><a href={WORK.running}>Open what runs</a></p></section>
      <Holding desk={desk} />
      <UpNext upNext={queue.up_next} />
      <SinceLooked />
      {desk.counts?.asleep ? <p className="dline"><a href={WORK.asleep}>{`${plural(desk.counts.asleep, "task")} asleep on waits`}</a></p> : null}
    </div>
  );
});

// The turns that came in since the person first looked: they wait below the rows already drawn.
const NewTurns = memo(function NewTurns({ fresh, title }) {
  if (!fresh.length) return null;
  return <p className="newturn" role="status"><span>{`${plural(fresh.length, "new turn")} since you looked: ${title}`}</span><a href={cardHref(cardKey(fresh[0]))} onClick={resort}>Show it</a></p>;
});

/** Every turn in a sheet over the reader on a phone, with its filters; it closes once a row opens another turn. */
const TurnsSheet = memo(function TurnsSheet({ data, list, current, onClose }) {
  const dialog = useRef(null);
  const { href } = usePlace();
  const opened = useRef(href);
  useEffect(() => {
    const node = dialog.current;
    const outside = (event) => { if (event.target === node) node.close(); };
    node.addEventListener("click", outside);
    if (!node.open) node.showModal();
    return () => {
      node.removeEventListener("click", outside);
      if (node.open) node.close();
    };
  }, []);
  useEffect(() => {
    if (cardOf(searchOf(href)) !== cardOf(searchOf(opened.current))) dialog.current?.close();
  }, [href]);
  const steady = useSteady(waitingIn(data));
  const faceOf = useFaceOf();
  return (
    <dialog ref={dialog} className="sheet turnsheet" aria-labelledby="turns-title" onClose={onClose}>
      <div className="shead"><h2 id="turns-title">Your turn<small className="num">{steady.deck.length}</small></h2><button type="button" className="iconbtn" aria-label="Close" onClick={() => dialog.current.close()}><Icon name="x" size="s20" /></button></div>
      <DeskLists list={list ?? "all"} deck={steady.deck} fresh={steady.fresh} desk={data.desk} listing={data.listing} tasks={data.tasks} current={current} selected={null} faceOf={faceOf} />
    </dialog>
  );
});

/** The reader of the turn the address names, with the strip of a held answer and the turns that came in since the person looked. */
const Deck = memo(function Deck({ data, phone }) {
  const { href } = usePlace();
  const search = searchOf(href);
  const list = listOf(search);
  const steady = useSteady(waitingIn(data));
  const lists = bandsOf(steady.deck, steady.fresh);
  const steps = drawnOf(lists, list && lists[list] ? list : "all", groupsOf(data.desk), causesOf(data.desk, clock), useStore(unfolded)).order;
  const key = cardOf(search) ?? "";
  const watch = watchKind(key);
  const faceOf = useFaceOf();
  // A turn opened from another band, or from a notification, steps through every turn.
  const inList = cardIn(steps, key);
  const shown = inList.item || !key ? inList : cardIn(steady.deck, key);
  const order = (inList.item || !key ? steps : steady.deck).map(cardKey);
  if (shown.item) kept.set(key, shown.item);
  const byId = new Map(data.listing.asks.map((ask) => [String(ask.id), ask]));
  // A turn that is no longer the person's but still on the desk, as an ask with the lead, stays live.
  const onDesk = (data.desk.items ?? []).find((each) => cardKey(each) === key) ?? null;
  const item = shown.item ?? kept.get(key) ?? onDesk ?? listedItem(key, byId);
  // A held answer takes its ask out of the turns, but not out of the reader showing it, with its Undo.
  const heldHere = item?.kind === "ask" && Boolean(heldOf(byId.get(String(item.id)) ?? {}));
  const askOf = (each) => (each?.kind === "ask" ? byId.get(String(each.id)) ?? askOfItem(each, shown.gone ? "gone" : "open") : null);
  const { said } = useStore(deck);
  const { notices } = useStore(answers);
  const [sheet, setSheet] = useState(false);
  // Every answer held on another ask, soonest to send first: this tab's, and any the listing shows
  // held, as after a reload or in a second tab. Each keeps its own Undo.
  const shownAsk = item?.kind === "ask" ? String(item.id) : null;
  const heldAsks = data.listing.asks.filter((each) => String(each.id) !== shownAsk && heldOf(each)).sort((a, b) => heldDue(heldOf(a)) - heldDue(heldOf(b)));
  // An answer that did not go after the person moved on, with the way back to its turn.
  useEffect(() => {
    if (shownAsk) tried.delete(shownAsk);
  }, [shownAsk]);
  const lost = [...tried.values()].filter((each) => String(each.id) !== shownAsk && notices.get(each.id) && !heldOf(byId.get(String(each.id)) ?? each));
  const head = useRef(null);
  const failed = useStore(session).failed;
  useEffect(() => {
    const node = head.current;
    if (!node || failed || typeof IntersectionObserver === "undefined") return;
    return watchLooks(node, seen);
  }, [failed]);
  const quiet = !item || (key === "" && !shown.item);
  const fresh = steady.fresh.filter((each) => cardKey(each) !== key);
  const place = { at: shown.at, count: (inList.item || !key ? steps : steady.deck).length, previous: shown.previous, next: shown.item ? shown.next : null };
  return (
    <div className="deck" ref={head}>
      <Banners desk={data.desk} />
      {/* Mounted while empty, so a screen reader hears what the next turn says about the last. */}
      <p className={said?.on === key ? "note said" : "sr"} role="status">{said?.on === key ? said.text : ""}{said?.on === key && said.undo ? <button type="button" className="ghost" data-action="undo-later" onClick={said.undo}>Undo</button> : null}</p><TookBack />
      {heldAsks.map((each) => <div key={each.id} className="dstrip"><HeldAnswer ask={each} onUndone={() => goKeepingFocus(cardHref(`ask:${each.id}`))} /></div>)}
      <SeenStrips desk={data.desk} listing={data.listing} tasks={data.tasks} />
      {lost.map((each) => <p key={each.id} className="note warn lost" role="alert"><Icon name="circle-x" size="s15" /><span>{`Your answer to “${askHeading(each)}” did not go: ${notices.get(each.id)}`}</span><a href={cardHref(`ask:${each.id}`)}>Back to it</a></p>)}
      {watch && (item || watch === "lead" || watch === "away") ? <WatchReader key={key} kind={watch} item={item} data={data} deckList={steady.deck} place={watch === "lead" || watch === "away" ? { at: -1, count: steps.length, previous: null, next: steps[0] ?? null } : place} list={list} phone={phone} onList={phone ? () => setSheet(true) : undefined} faceOf={faceOf} />
        : quiet ? <Quiet data={data} waiting={steady.deck.length ? steady.deck : null} phone={phone} /> : <>
        <NewTurns fresh={fresh} title={fresh.length ? turnTitle(fresh[0], askOf(fresh[0]), data.tasks) : ""} />
        <Reader key={key} item={item} ask={askOf(item)} data={data} order={order} place={place} next={shown.next && cardKey(shown.next) !== key ? shown.next : null} gone={shown.gone && !heldHere && !onDesk} phone={phone} list={list} onList={phone ? () => setSheet(true) : undefined} />
      </>}
      {sheet ? <TurnsSheet data={data} list={list} current={key} onClose={() => setSheet(false)} /> : null}
    </div>
  );
});

// The page of a card key that is no single turn: a group, a cause, what the lead can take, or what happened while away.
const WatchReader = memo(function WatchReader({ kind, item, ...props }) {
  if (kind === "group") return <GroupPage group={item} {...props} />;
  if (kind === "cause") return <CausePage cause={item} {...props} />;
  if (kind === "lead") return <LeadPage {...props} />;
  return <AwayPage {...props} />;
});

// The phone's top: the factory's name, the connection, the search and Settings; Add sits in the bottom bar (DESIGN.md, Phone).
const DeskTop = memo(function DeskTop() {
  const factory = useViews().data?.factory;
  return <div className="top"><FactoryName factory={factory} /><span className="sp" /><Connection /><SearchButton compact /><AddIcon /><SettingsLink /></div>;
});

/**
 * One line above the Desk's list for a person who picked another theme, once per device. It is
 * decided as the Desk draws, so it never pushes a card down later; either answer ends it.
 */
const CobaltOffer = memo(function CobaltOffer() {
  const [shown, setShown] = useState(offersCobalt);
  if (!shown) return null;
  const answer = (tried) => {
    answerCobalt(tried);
    setShown(false);
  };
  return (
    <div className="offer" role="region" aria-label="New look"><span>Priory has a new look, Cobalt.</span>
      <button type="button" className="ghost" data-action="try-cobalt" onClick={() => answer(true)}>Try Cobalt</button>
      <button type="button" className="iconbtn" data-action="close-offer" aria-label="Close, keep my theme" onClick={() => answer(false)}><Icon name="x" size="s15" /></button></div>
  );
});

// A list of the Desk, alone on a phone or beside the card. A phone ends it with Start and Quiet.
const ListBody = memo(function ListBody({ data, list, phone }) {
  const { at } = usePlace();
  const scroll = useKeptScroll(`desk ${phone} ${useListSearch()}`);
  useRowClicks(scroll);
  useStore(deck);
  const steady = useSteady(waitingIn(data));
  const current = cardOf(useListSearch());
  const lists = bandsOf(steady.deck, steady.fresh);
  const faceOf = useFaceOf();
  const ladder = <Ladder lists={lists} list={list} />;
  return (
    <>
      {phone ? null : <>{ladder}<QuietLine desk={data.desk} /></>}
      <div className="scroll" ref={scroll}>
        {phone ? <><div className="lrow"><h1 className="lhero" tabIndex={-1}>Your turn<span className="num">{steady.deck.length}</span></h1><QuickRunLink data={data} /></div>{ladder}<QuietLine desk={data.desk} /></> : null}
        <DeskLists list={list} deck={steady.deck} fresh={steady.fresh} desk={data.desk} listing={data.listing} tasks={data.tasks} current={current} selected={at.ask} ladder={false} faceOf={faceOf} />
      </div>
      {phone ? <Start data={data} first={lists.all[0] ?? null} /> : null}
    </>
  );
});

/** A phone's foot of the list: Start with the first turn, and why it is first, beside Quiet. */
const Start = memo(function Start({ data, first }) {
  const title = first ? turnTitle(first, null, data.tasks) : null;
  const why = first?.why ? `${first.why[0].toUpperCase()}${first.why.slice(1)}` : null;
  return (
    <div className="start">
      {first ? <a className="btn primary" href={cardHref(cardKey(first))} data-action="start"><span>{`Start with ${title}`}</span>{why ? <small>{why}</small> : null}</a> : <span className="calm">Nothing waits on you.</span>}
      <QuietButton desk={data.desk} phone />
    </div>
  );
});

/** Quiet's words: what a press does now, and its name. */
const quietName = (on) => (on ? "End quiet" : "Quiet 1 h");

// Quiet in flight, and why the last press did not apply.
const quieting = store({ busy: false, notice: null });

/** Quiet for an hour, or End quiet (docs/daemon/desk.md, Quiet): stops every notification and hides nothing. */
async function setQuiet(on) {
  if (quieting.get().busy) return;
  quieting.set({ busy: true, notice: null });
  const { status, body } = await post("/api/quiet", on ? { for: "1h" } : { off: true }).catch(() => ({ status: 0, body: {} }));
  if (status === 401) {
    quieting.set({ busy: false, notice: null });
    return refuse();
  }
  quieting.set({ busy: false, notice: status === 200 ? null : writeRefusal(status, body, () => `Not changed: ${body.error || `the server answered ${status}`}.`) });
  await refresh();
}

/**
 * The Quiet button, `Q`: Quiet 1 h, then End quiet while it holds. Its label changes under the
 * finger, so it takes no press for SHOWN_MS after it changes, and a double tap ends nothing.
 */
const QuietButton = memo(function QuietButton({ desk, phone = false }) {
  const on = Boolean(desk.quiet_until);
  const { busy } = useStore(quieting);
  const failed = Boolean(useStore(session).failed);
  const takes = useShownGuard(on);
  const off = busy || failed;
  const label = on ? "End quiet" : "Quiet 1 h: no notification for an hour, nothing hidden";
  return (
    <button type="button" className={`ghost qbtn${phone ? " pq" : ""}`} data-action="quiet" aria-pressed={on ? "true" : "false"} aria-label={label} aria-keyshortcuts="Q" title={failed ? "Reconnect to change Quiet" : `${label} (Q)`} aria-disabled={off ? "true" : "false"} aria-busy={busy ? "true" : undefined}
      onClick={(event) => { if (!off && takes(event)) setQuiet(!on); }}><Icon name={on ? "bell-off" : "bell"} size={phone ? "s20" : "s15"} /><span className="qt">{quietName(on)}</span></button>
  );
});

/** While Quiet holds, one line says until when, with End quiet; a refused press says why. */
const QuietLine = memo(function QuietLine({ desk }) {
  const { notice } = useStore(quieting);
  const until = desk.quiet_until;
  if (!until && !notice) return null;
  return (
    <>{until ? <p className="qline" role="status"><Icon name="bell-off" size="s15" /><span>{`Quiet until ${today(until) ? clock(until) : `${clock(until)} ${new Date(until).toLocaleDateString("en", { weekday: "short" })}`}. No notification, nothing hidden.`}</span></p> : null}
      {notice ? <p className="note acts-note qnote" role="status">{notice}</p> : null}</>
  );
});

/** Quick run's door at the head of the list, with how many asks it takes; absent when it takes none. */
const QuickRunLink = memo(function QuickRunLink({ data }) {
  const count = quickAsks(waitingIn(data), data.listing.asks).length;
  if (!count) return null;
  return <a className="btn secondary qlink" href="/?view=run" title="Answer the asks whose every option can be undone, one press each"><Icon name="zap" size="s15" /><span className="qt">Quick run</span><span className="num">{count}</span></a>;
});

// A new visit to the Desk takes the server's order again.
const useResort = () => useEffect(() => resort, []);

/** The Desk's list beside the reader. */
export const DeskList = memo(function DeskList() {
  const read = useDeskData();
  const part = useRef(null);
  useKeptFocus(part);
  useResort();
  const list = listOf(useListSearch()) ?? "all";
  const { at } = usePlace();
  if (at.run) return read.data ? <QuickRun data={read.data} phone={false} /> : <PageState what="the desk" error={readError(read.results)} desk />;
  const count = read.data ? waitingIn(read.data).length : null;
  return (
    <div className="list desklist" role="region" aria-label="Desk" ref={part}><div className="lhead"><h1 tabIndex={-1}>Your turn{count === null ? null : <span className="num">{count}</span>}</h1>{read.data ? <><QuietButton desk={read.data.desk} /><QuickRunLink data={read.data} /></> : null}</div><CobaltOffer />
      {read.data ? <><ListBody data={read.data} list={list} phone={false} /><DeckKeys /></> : <PageState what="the desk" error={readError(read.results)} desk />}</div>
  );
});

/** The reader beside the Desk's list. */
export const DeskDrawer = memo(function DeskDrawer() {
  const read = useDeskData();
  const { href } = usePlace();
  const listed = listOf(searchOf(href)) !== null && cardOf(searchOf(href)) === null;
  if (!read.data) return <aside className="drawer" aria-label="Your turn" />;
  return <aside className="drawer" aria-label="Your turn">{listed ? <p className="empty">Select a turn to read it here.</p> : <Deck data={read.data} phone={false} />}</aside>;
});

/** The Desk alone on a phone: the list with Start when the address names no turn, else the reader. */
export const DeskPage = memo(function DeskPage() {
  const read = useDeskData();
  const search = useListSearch();
  const list = cardOf(search) === null ? listOf(search) ?? "all" : null;
  const { at } = usePlace();
  useResort();
  if (at.run) return <div className="flat"><DeskTop /><div className="panel" role="region" aria-label="Desk">{read.data ? <QuickRun data={read.data} phone /> : <PageState what="the desk" error={readError(read.results)} desk />}</div></div>;
  return (
    <div className="flat"><DeskTop /><CobaltOffer />
      <div className="panel" role="region" aria-label="Desk">{read.data ? (list ? <ListBody data={read.data} list={list} phone /> : <Deck data={read.data} phone />) : <PageState what="the desk" error={readError(read.results)} desk />}</div></div>
  );
});

/** The Desk drawn small under a theme in Settings, once its listings are read. */
export const DeskPreview = memo(function DeskPreview() {
  const read = useDeskData();
  return <div>{read.data ? <Deck data={read.data} phone /> : null}</div>;
});

// When a sheet last closed, the search's too: a digit typed just after it was meant for the sheet.
let closedAt = -Infinity;
if (typeof document !== "undefined") document.addEventListener("close", () => { closedAt = Date.now(); }, true);

// The control each letter of the reader presses: J and K the next and previous turn, A Seen, L Later,
// T the turn's task and R its diff. Z undoes this tab's last held Seen, else its last held answer.
const DECK_KEYS = { j: '.deck .rbar a[aria-label^="Next turn"]', k: '.deck .rbar a[aria-label^="Previous turn"]', a: '.deck [data-action="seen"]', l: '.deck [data-action="later"]', t: '.deck [data-action="open-task"]', r: '.deck [data-action="review"]', h: '.deck [data-action="handover"]' };

/**
 * X folds or unfolds the open row: a group, a cause, a failing source with its waits, or the group of
 * the open member. W opens what happened while the person was away.
 */
function foldKey(name) {
  const key = cardOf(new URL(hrefOf(history.location), "http://here").search) ?? "";
  if (name === "w") {
    go(cardHref(AWAY_KEY));
    return true;
  }
  const desk = cache.getQueryData(["desk"]);
  const group = groupsOf(desk).get(key);
  const folds = key.startsWith("group:") || key.startsWith("cause:") || (desk?.items ?? []).some((item) => cardKey(item) === key && item.folded?.length);
  if (group) toggleFold(cardKey(group));
  else if (folds) toggleFold(key);
  else if (key) noteOn(key, "X folds a group or a cause. This turn has nothing under it.");
  return true;
}

// Page Down, Page Up and Space read on in the card's scroll, whatever holds the focus outside a field or control.
const PAGE_KEYS = { PageDown: 1, PageUp: -1, " ": 1 };

/**
 * The deck's keys, on the Desk's card: Page Down, Page Up and Space scroll it, 1 to 9 press its options, and DECK_KEYS. A key held
 * down does nothing, and a digit does nothing for SHOWN_MS after a sheet closes. Off the card, J and K
 * walk the list.
 */
export function deskKey(event) {
  const { here, ask, run } = where(hrefOf(history.location));
  if (here !== "desk" || ask) return false;
  if (run) return runKey(event);
  const page = PAGE_KEYS[event.key];
  const card = document.querySelector(".deck .card > .scroll");
  if (page && card && !event.target?.closest?.("button, a, summary")) {
    event.preventDefault();
    card.scrollBy({ top: (event.shiftKey ? -page : page) * card.clientHeight * 0.9 });
    return true;
  }
  const digit = /^[1-9]$/.test(event.key);
  const name = event.key.toLowerCase();
  // Q works from the list and the reader alike: the first Quiet button drawn is the one in view.
  if (name === "q" && !event.ctrlKey && !event.metaKey && !event.altKey) {
    if (!event.repeat) document.querySelector('[data-action="quiet"]')?.click();
    return true;
  }
  if (["x", "w"].includes(name) && !event.ctrlKey && !event.metaKey && !event.altKey) return event.repeat || foldKey(name);
  if (!digit && !DECK_KEYS[name] && name !== "z") return false;
  if (["j", "k"].includes(name) && !document.querySelector(".deck .rbar")) return false;
  if (event.repeat || (digit && Date.now() - closedAt < SHOWN_MS)) return true;
  if (name === "z") {
    const seen = [...document.querySelectorAll(".dstrip [data-held] .btn")].at(-1);
    if (seen) {
      seen.focus();
      seen.click();
    } else undoLast();
    return true;
  }
  // J and K step to the turn and hand its title the focus, whatever control the person left focused.
  const step = ["j", "k"].includes(name) && document.querySelector(DECK_KEYS[name]);
  if (step) {
    stepped();
    go(step.getAttribute("href"));
    return true;
  }
  const control = document.querySelector(digit ? `.deck .card-opts [data-answer="${Number(event.key) - 1}"]` : DECK_KEYS[name]);
  if (control) control.click();
  else if (name === "h") handNotFound();
  return true;
}

// H on a turn with no hand-over to press: the ask's reason, or that only an ask goes to the lead.
function handNotFound() {
  const key = cardOf(new URL(hrefOf(history.location), "http://here").search) ?? "";
  const item = (cache.getQueryData(["desk"])?.items ?? []).find((each) => cardKey(each) === key);
  if (item) noteOn(key, item.kind === "ask" ? staysWords(item) : "Only an ask goes to the lead.");
}

/** The reader's keys under the list from 600 px: the few a person needs first, and the sheet of all of them. */
const DeckKeys = () => <div className="keys"><span><kbd>J</kbd><kbd>K</kbd>Move</span><span><kbd>A</kbd>Seen</span><span className="x"><kbd>L</kbd>Later</span><span className="x"><kbd>Z</kbd>Undo</span><button type="button" data-action="keys-open" aria-haspopup="dialog" aria-keyshortcuts="?" onClick={openKeys}><Icon name="keyboard" size="s15" />Keys</button></div>;

/**
 * Each Seen held now, as a strip above the reader with Undo and its countdown: this tab's presses,
 * and every `pending_seen` the desk shows, so a reload or a second device keeps the Undo.
 */
const SeenStrips = memo(function SeenStrips({ desk, listing, tasks }) {
  const mine = useStore(seens);
  const byId = new Map(listing.asks.map((ask) => [String(ask.id), ask]));
  const held = new Map([...mine].map(([call, each]) => [call, each]));
  // A hand-over of several asks this tab holds is one strip; another device's shows one per ask.
  const covered = new Set([...mine.values()].flatMap((each) => each.covers ?? []));
  for (const item of desk.items ?? []) {
    const key = cardKey(item);
    const title = turnTitle(item, item.kind === "ask" ? byId.get(String(item.id)) : null, tasks);
    const seen = item.pending_seen;
    if (seen && !held.has(seen.call)) held.set(seen.call, { key, title, due: Date.parse(seen.due) });
    const hand = item.pending_handover;
    if (hand && !held.has(hand.call) && !covered.has(hand.call)) held.set(hand.call, { key, title, due: Date.parse(hand.due), verb: `Handed to ${item.lead ?? "the lead"}`, undo: () => unhand(hand.call, key, [{ id: item.id, call: hand.call }]) });
  }
  return [...held].sort(([, a], [, b]) => a.due - b.due).map(([call, each]) => <SeenStrip key={call} call={call} held={each} />);
});

// The time a strip's countdown reads.
const now = () => Date.now();

const SeenStrip = memo(function SeenStrip({ call, held }) {
  const [, tick] = useState(0);
  const left = Math.ceil((held.due - now()) / 1000);
  useEffect(() => {
    if (left < 0) return undefined;
    const timer = setTimeout(() => tick((n) => n + 1), Math.max(50, Math.min(1000, held.due - Date.now())));
    return () => clearTimeout(timer);
  });
  if (left < 0) return null;
  return (
    <div className="dstrip"><div className="sent" data-held={call}><span><b>{held.verb ?? "Seen"}</b>{` ${held.title}. `}<span aria-hidden="true">{left > 0 ? `Applies in ${left} s.` : "Applying…"}</span></span>
      <button type="button" className="btn" aria-keyshortcuts="Z" onClick={() => (held.undo ? held.undo() : unsee(call, held.key))}><Countdown at={held.due - SEEN_HOLD_MS} ms={SEEN_HOLD_MS} />Undo<kbd>Z</kbd></button></div></div>
  );
});
