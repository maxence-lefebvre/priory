// Asks (DESIGN.md, Asks panel and Ask detail): the list by saved view and facets, an ask's detail in
// the drawer or alone on a phone, and the answer sheet. The first tap on an option arms it, and a
// second within ARM_MS sends it with the revision drawn. A draft outlives the page.
import { placePick } from "../facets.js";
import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useQuery } from "@tanstack/react-query";
import { ARM_MS, ASK_VIEWS, HOLD_MS, answerComments, answeredBy, heldOf, holdable, threadOfAsk, undoNote, commentsNote, askBody, askGroups, askHeading, dismissable, CHOICE_ONLY, optionKey, planCut, planElsewhere, planUnread, planWait, press, routedMark, routedNote, runnerOf, runsCommand, seenAgo, sentNote, shownGroups, shrunkHead, snoozeShortcut, snoozed, submitted, writeLock, writeNote, writeShown } from "../asks.js";
import { acceptAsk, asked, cache, loadOlder, refresh } from "../data.js";
import { deskModel, plural } from "../desk.js";
import { pathOf, searchOf, where } from "../frame.js";
import { emptyDetail } from "../inbox.js";
import { keyOf } from "../queries.js";
import { go, history, hrefOf, replace, toHash } from "../router.js";
import { keepOpen, keysHeld, plansHeldNote, unsent } from "../plandrafts.js";
import { onSignOut, post, refuse, session } from "../session.js";
import { store } from "../store.js";
import { filtered, taskLabel } from "../tasks.js";
import { age, ago, clock, date, today } from "../times.js";
import { AskOption, Busy, keyOnce } from "../components/AskOption.jsx";
import { Icon, StateWord, Tile } from "../components/Icon.jsx";
import { openKeys } from "../components/KeysSheet.jsx";
import { PageState, readError } from "../components/PageState.jsx";
import { PageTop, Panel } from "../components/PhonePage.jsx";
import { SavedViews } from "../components/SavedViews.jsx";
import { Countdown } from "../components/Countdown.jsx";
import { IssueTitle, Section, TaskSections } from "../components/TaskSections.jsx";
import { Markdown } from "../components/Md.jsx";
import { Linked, Time } from "../components/Text.jsx";
import { usePageReads, useAsks, useDesk, useStore, useTasks } from "../hooks/useData.js";
import { useBatch } from "../hooks/useBatch.js";
import { useKeptScroll } from "../hooks/useKeptScroll.js";
import { useOlder } from "../hooks/useOlder.js";
import { useMinute } from "../hooks/useScreen.js";
import { useKeptFocus } from "../hooks/useKeptFocus.js";
import { Closes, LaneGraph, LaneKey, PlanNote, Splits, closePlanEdit } from "./Batch.jsx";
import { usePlace } from "./place.js";
import { LinkCards } from "../components/LinkCards.jsx";
import { Line1, useRowClicks } from "../components/Lists.jsx";
import { Hit } from "../components/TaskRows.jsx";

// What the page holds beyond the reads: the answer in flight, { id, text }; the option the first tap
// armed, { id, revision, text, at, timer }; each ask's draft, note and open write form; whether the
// answer sheet is open.
const EMPTY = () => ({ pending: null, armed: null, drafts: new Map(), notices: new Map(), writing: new Set(), sheet: false });
export const answers = store(EMPTY());
const set = (part) => answers.set({ ...answers.get(), ...part });
onSignOut(() => {
  clearTimeout(answers.get().armed?.timer);
  answers.set(EMPTY());
});
const offline = () => Boolean(session.get().failed);
const NONE = [];
// The time a draw compares snoozes and leases with; useMinute draws the list again each minute.
const now = () => Date.now();

// The ask on screen, the asks its list shows, and the list it was opened from, as its detail drew them last.
let onScreen = { id: null, ask: null, listUrl: "/", picks: new Map() };

// Facets
// Each facet's key, label, an ask's values and the order the picker offers them. An ask with no
// band, such as an outside ask, shows under `none`, and so does an ask with no risk.
const facetsOf = (list) => [
  ["band", "Band", (ask) => [ask.band ?? "none"], () => [...(list?.bands || []), "none"]],
  ["risk", "Risk", (ask) => (ask.risk?.length ? ask.risk : ["none"]), () => ["irreversible", "high", "medium", "low", "red", "yellow", "green", "none"]],
  ["runner", "Runner", (ask) => [ask.runner ?? "none"], null, (name) => ((list?.asks ?? NONE).some((ask) => ask.runner === name && !runnerOf(ask)) ? `${name} (here)` : name)],
];
const picksOf = (search) => {
  const found = new URLSearchParams(search);
  return new Map(facetsOf(null).map(([key]) => [key, found.get(key)]).filter(([, value]) => value));
};
const facetQuery = (picks) => [...picks].map(([key, value]) => `&${key}=${encodeURIComponent(value)}`).join("");
const faceted = (asks, picks) => filtered(asks, picks, facetsOf(null));

/** The search of the list on screen: while an ask is open, the list keeps the one it was opened from. */
export function useListSearch() {
  const { at, href, trail } = usePlace();
  return at.ask ? searchOf(trail.listUrl) : searchOf(href);
}
const viewOf = (search) => {
  const name = new URLSearchParams(search).get("view");
  return ASK_VIEWS.includes(name) ? name : "open";
};

const Facet = memo(function Facet({ view, picks, spec: [key, label, values, order, named = (name) => name], asks }) {
  const others = new Map([...picks].filter(([other]) => other !== key));
  const picked = picks.get(key);
  if (picked) return <a className="facet" aria-current="true" href={`/asks?view=${view}${facetQuery(others)}`} aria-label={`${label}: ${picked}. Clear`}>{picked}<Icon name="x" size="s13" /></a>;
  const counts = new Map();
  for (const item of asks) for (const value of values(item)) counts.set(value, (counts.get(value) || 0) + 1);
  const offered = [...counts].sort(([a], [b]) => (order ? order().indexOf(a) - order().indexOf(b) : a.localeCompare(b)));
  return (
    <details className="facet" onToggle={placePick}><summary aria-label={`Filter by ${key}`}>{label}<Icon name="chevron-down" size="s13" /></summary>
      <div className="pick">{offered.map(([name, count]) => <a key={name} href={`/asks?view=${view}${facetQuery(others)}&${key}=${encodeURIComponent(name)}`}>{named(name)}<span className="num">{count}</span></a>)}</div></details>
  );
});

// Rows
const RoutedTag = ({ ask }) => (routedMark(ask) ? <span className="tag routed">{routedMark(ask)}</span> : null);
// Only another runner's ask carries its runner. A phone row's tag keeps the name, in warn text while
// the runner is away, and says "last seen" on line 3.
export const RunnerTag = memo(function RunnerTag({ ask, full = true }) {
  const away = seenAgo(ask, now(), age);
  if (!runnerOf(ask)) return null;
  return full ? <span className="tag runner">{`${runnerOf(ask)}${away ? `, ${away}` : ""}`}</span> : <span className={`tag runner ${away ? "t-warn" : ""}`}>{runnerOf(ask)}</span>;
});
export const SentLine = memo(function SentLine({ ask }) {
  const note = sentNote(ask);
  return note ? <span className={note.refused ? "t-warn" : "t-action"}>{note.text}</span> : null;
});
const byLine = (ask) => (answeredBy(ask.answered_by) ? ` by ${answeredBy(ask.answered_by)}` : "");
const snoozedUntil = (ask) => `Snoozed until ${today(ask.snoozed_until) ? clock(ask.snoozed_until) : date(ask.snoozed_until)}`;

export const AskRow = memo(function AskRow({ ask, current }) {
  const options = ask.options || [];
  const line3 = ask.state === "answered" ? <span>Answered <b>{ask.answer}</b>{byLine(ask)}</span>
    : ask.state === "withdrawn" ? <span>{`Withdrawn${ask.withdrawn_why ? `: ${ask.withdrawn_why}` : ""}`}</span>
      : snoozed(ask, now()) ? <span><Icon name="clock" size="s15" />{snoozedUntil(ask)}</span>
        : sentNote(ask) ? <SentLine ask={ask} />
          : ask.recommendation ? <span>Recommends <b>{ask.recommendation}</b></span> : <span>{plural(options.length, "option")}</span>;
  const away = ask.state === "open" && !sentNote(ask) && seenAgo(ask, now(), age);
  return (
    <a className={`row ${ask.state !== "open" ? "past" : ""}${ask.changed ? " changed" : ""}`} href={`/asks/${ask.id}`} aria-current={current ? "true" : "false"}>
      {ask.changed ? <span className="sr">Changed. </span> : null}<Tile state={ask.state === "open" ? "ask" : ask.state} />
      <Line1 age={<span className="age"><Time iso={ask.state === "answered" && ask.answered_at ? ask.answered_at : ask.since} /></span>}><span className="mono">{taskLabel(ask.key)}</span><span>{ask.step}</span>{ask.command ? <span className="tag">Command</span> : null}<RunnerTag ask={ask} full={false} /><RoutedTag ask={ask} /></Line1>
      <span className="l2">{askHeading(ask)}</span>
      <span className="l3">{away ? <span className="t-warn">{`${runnerOf(ask)} ${away}`}</span> : null}{line3}</span>
      <span className="chev"><Icon name="chevron-right" size="s15" /></span></a>
  );
});

/** The fifth column's content again under the question: CSS shows it when that column folds. Its ids take the prefix `fold-`. */
export const Fold = ({ children }) => (children ? <div className="fifth">{children}</div> : null);
// The third column's step, again under the key: CSS shows it when that column folds.
export const StepFold = ({ step }) => (step ? <span className="third part">{step}</span> : null);

export const AskTableRow = memo(function AskTableRow({ ask, selected }) {
  const answered = ask.state === "answered";
  const status = answered ? `${ask.answer}${byLine(ask)}` : ask.state === "withdrawn" ? ask.withdrawn_why || "" : snoozed(ask, now()) ? snoozedUntil(ask) : sentNote(ask) ? <SentLine ask={ask} /> : null;
  const folded = status ?? (ask.recommendation ? <>Recommends <b>{ask.recommendation}</b></> : "");
  return (
    <tr className={ask.changed ? "changed" : undefined} data-href={`/asks/${ask.id}`} aria-current={String(ask.id) === selected ? "true" : "false"}>
      <td>{ask.changed ? <span className="sr">Changed. </span> : null}<StateWord state={ask.state === "open" ? "ask" : ask.state} /></td><td className="mono"><Hit text={taskLabel(ask.key)} breaks /><StepFold step={ask.step} /></td><td className="wf">{ask.step}</td><td className="q"><span><a href={`/asks/${ask.id}`}>{askHeading(ask)}</a></span><RunnerTag ask={ask} /><RoutedTag ask={ask} /><Fold>{folded}</Fold></td>
      <td className="recw">{status ?? ask.recommendation ?? ""}</td><td className="r"><Time iso={answered && ask.answered_at ? ask.answered_at : ask.since} /></td></tr>
  );
});

/** The last row of a list that left out older rows; scrolling to it loads them. */
export const OlderRow = memo(function OlderRow({ listing, count, wide, columns = 6 }) {
  const row = useRef(null);
  useEffect(() => {
    if (!count) return undefined;
    const observer = new IntersectionObserver(([entry]) => { if (entry.isIntersecting) loadOlder(listing); });
    observer.observe(row.current);
    return () => observer.disconnect();
  }, [listing, count]);
  if (!count) return null;
  const text = `Loading older ${listing}…`;
  return wide ? <tr className="grp" data-older={listing} ref={row}><td colSpan={columns}>{text}</td></tr> : <p className="empty" data-older={listing} ref={row}>{text}</p>;
});

/** The key hint bar of a wide list. "? all keys" is a button too, so the sheet and its setting stay reachable with the keys off. */
export const KeyHints = () => <div className="keys"><span><kbd>J</kbd><kbd>K</kbd>move</span><span><kbd>Enter</kbd>open</span><span><kbd>Esc</kbd>close</span><span><kbd>N</kbd>add</span><button type="button" data-action="keys-open" aria-haspopup="dialog" aria-keyshortcuts="?" onClick={openKeys}><kbd>?</kbd>all keys</button></div>;

const EMPTY_WORDS = { open: "No open asks. Agents ask here when they need you.", snoozed: "No snoozed asks. A snoozed ask waits here until its time.", answered: "No answered asks yet. An ask moves here once someone answers it.", all: "No asks yet. Agents ask here when they need you." };

// The asks list's saved views, facets and rows, as a table on a wide screen.
function useAsksBody(list, wide) {
  const search = useListSearch();
  const { at } = usePlace();
  const selected = at.ask;
  const picks = picksOf(search);
  const asks = faceted(list.asks, picks);
  const current = viewOf(search);
  useOlder("asks", Boolean(selected) || ["answered", "all"].includes(current));
  const { open, snoozed: asleep, answered, withdrawn } = askGroups(asks, now());
  // shortcut: older counts are not per facet, so a facet counts the loaded rows only; split `older` by facet if that misleads.
  const pending = list.older;
  const left = picks.size ? { answered: 0, withdrawn: 0 } : pending;
  const total = { open: open.length, snoozed: asleep.length, answered: answered.length + left.answered, all: asks.length + left.answered + left.withdrawn };
  const unloaded = { open: 0, snoozed: 0, answered: pending.answered, all: pending.answered + pending.withdrawn }[current];
  const views = [["open", "Open"], ["snoozed", "Snoozed"], ["answered", "Answered"], ["all", "All"]].map(([key, label]) => ({ key, label, count: total[key], on: current === key }));
  const facets = facetsOf(list).filter(([key]) => key !== "runner" || list.asks.some((ask) => ask.runner));
  const head = <><SavedViews views={views} base="/asks" facets={facetQuery(picks)} /><div className="facets" aria-label="Facets">{facets.map((spec) => <Facet key={spec[0]} view={current} picks={picks} spec={spec} asks={list.asks} />)}</div></>;
  const section = (title, rows, note, count = rows.length) => {
    if (!count) return null;
    if (wide) return [<tr key={title} className="grp"><td colSpan="6">{title}<span>{note}</span></td></tr>, ...rows.map((ask) => <AskTableRow key={ask.id} ask={ask} selected={selected} />)];
    return [<div key={title} className="sec">{title}<span>{note}</span></div>, ...rows.map((ask) => <AskRow key={ask.id} ask={ask} current={String(ask.id) === selected} />)];
  };
  const answeredToday = answered.filter((ask) => ask.answered_at && today(ask.answered_at));
  const answeredEarlier = answered.filter((ask) => !answeredToday.includes(ask));
  const shows = (group) => shownGroups(current).includes(group);
  const sections = [
    shows("open") ? section("Open", open, `${open.length}, oldest first`) : null,
    shows("snoozed") ? section("Snoozed", asleep, asleep.length) : null,
    shows("answered") ? section("Answered today", answeredToday, answeredToday.length) : null,
    shows("answered") ? section("Answered earlier", answeredEarlier, answeredEarlier.length + left.answered, answeredEarlier.length + left.answered) : null,
    shows("withdrawn") ? section("Withdrawn", withdrawn, withdrawn.length + left.withdrawn, withdrawn.length + left.withdrawn) : null,
    <OlderRow key="older" listing="asks" count={unloaded} wide={wide} />,
  ];
  const rows = wide
    ? <table className="tbl asks"><thead><tr><th>State</th><th>Task</th><th>Step</th><th>Question</th><th>{current === "open" ? "Recommends" : "Answer"}</th><th className="r">Age</th></tr></thead><tbody>{sections}</tbody></table>
    : sections;
  return { head, rows: total[current] || unloaded ? rows : <p className="empty">{EMPTY_WORDS[current]}</p> };
}

const useAsksList = () => {
  const result = useAsks(useStore(asked));
  // A plan comment's draft goes with its ask once the list holds it closed.
  useEffect(() => keepOpen(result.data?.asks), [result.data]);
  return result;
};

const AsksRows = memo(function AsksRows({ list, wide, phone }) {
  useMinute();
  const { head, rows } = useAsksBody(list, wide);
  const scroll = useKeptScroll(`asks ${phone} ${useListSearch()}`);
  // A row opens through the list's one listener, as on the Desk.
  useRowClicks(scroll);
  if (phone) return <div className="scroll" ref={scroll}>{head}{rows}</div>;
  return <>{head}<div className="scroll" ref={scroll}>{rows}</div></>;
});

/** The asks beside other panels. */
export const AsksList = memo(function AsksList() {
  const result = useAsksList();
  if (!result.data) return <div className="list" role="region" aria-label="Asks"><div className="lhead"><h1>Asks</h1></div><PageState what="asks" error={result.error} /></div>;
  return <AsksListBody list={result.data} />;
});

const AsksListBody = memo(function AsksListBody({ list }) {
  const wide = usePlace().size === "wide";
  const part = useRef(null);
  useKeptFocus(part);
  return (
    <div className="list" role="region" aria-label="Asks" ref={part}><div className="lhead"><h1>Asks</h1></div>
      <AsksRows list={list} wide={wide} phone={false} />{wide ? <KeyHints /> : null}</div>
  );
});

/** The asks alone on a phone. */
export const AsksPage = memo(function AsksPage() {
  const result = useAsksList();
  if (!result.data) return <div className="flat"><PageTop title="Asks" /><Panel label="Asks"><PageState what="asks" error={result.error} /></Panel></div>;
  return <div className="flat"><PageTop title="Asks" /><Panel label="Asks"><AsksRows list={result.data} wide={false} phone /></Panel></div>;
});

// Answers: each is the twin of a CLI verb, sent with the revision the page showed.
const listedNow = () => {
  const desk = cache.getQueryData(keyOf("desk"));
  const list = cache.getQueryData(keyOf("asks", asked.get()));
  if (!desk || !list) return [];
  return listedOpen(desk, list.asks, onScreen.picks);
};

/**
 * The open asks the desk names, in the list's facets. An answer's reply stores its ask before the
 * desk reads again, so an ask the listing shows answered or withdrawn leaves at once.
 */
export const listedOpen = (desk, asks, picks) =>
  faceted(deskModel({ desk, asks, queue: {}, tasks: [] }, ago).open.filter((ask) => !ask.state || ask.state === "open"), picks);
const shownId = () => where(hrefOf(history.location)).ask;

// An answer leaves at once: a tapped option was already confirmed by its second tap, and Send is a
// deliberate press of its own. "Sending" shows only while the request is in flight.
function answer(ask, text, written, run = false, hold = false) {
  disarm();
  if (answers.get().pending) return;
  const notices = new Map(answers.get().notices);
  notices.delete(ask.id);
  // An open answer sheet stays while the answer sends, and after a refusal, so both show where the person pressed.
  set({ pending: { id: ask.id, text }, notices });
  send(ask, text, written, run, hold);
}

/** The first tap on an option arms it; the second, within ARM_MS, sends it. */
function arm(armed) {
  disarm();
  set({ armed: { ...armed, timer: setTimeout(() => set({ armed: null }), ARM_MS) } });
}

export function disarm() {
  const { armed } = answers.get();
  if (!armed) return;
  clearTimeout(armed.timer);
  set({ armed: null });
}

// The call id of each press: a resend of the same answer to the same revision carries it again,
// so the daemon stores it once. A stored answer forgets it.
const calls = new Map();
// The options of each revision the daemon would not hold: they arm first instead.
const unheld = new Set();
// When each held answer applies by this device's clock, which may run fast or slow of the server's:
// this tab's own from its send, any other from the time the server said was left when it was first read.
const deadlines = new Map();
// The call whose Undo takes the focus once its strip draws: this tab's own one-tap answer.
let focusUndo = null;
// The ask and option that take the focus back once an Undo of this tab applies.
let focusOption = null;
// A page that changes leaves no focus to move.
history.subscribe(() => {
  focusUndo = null;
  focusOption = null;
});
// The focus moves only from where the answer left it: the tapped option, its strip, or nowhere. A
// person who went on to type keeps the focus.
const focusFree = () => {
  const at = document.activeElement;
  return !at || at === document.body || Boolean(at.closest?.("[data-answer], .sent"));
};

const oneTap = (ask, option) => holdable(ask, option) && !unheld.has(JSON.stringify([ask.id, ask.revision, false, option]));

/** When a held answer applies, in this device's milliseconds. */
export const heldDue = (held) => deadlines.get(held.call) ?? held.until ?? Date.parse(held.due);

async function send(ask, text, written, run, hold) {
  const key = JSON.stringify([ask.id, ask.revision, written, text]);
  if (!calls.has(key)) calls.set(key, crypto.randomUUID());
  const body = { [written ? "text" : "option"]: text, revision: ask.revision, call: calls.get(key) };
  if (run) body.run = true;
  if (hold) body.hold_ms = HOLD_MS;
  const at = Date.now();
  const sent = await write(ask, `/api/asks/${encodeURIComponent(ask.id)}/answer`, body, text);
  if (sent === null) {
    unheld.add(key);
    set({ pending: null, notices: new Map(answers.get().notices).set(ask.id, "This answer cannot be undone. Tap it again to send it.") });
    return arm({ id: ask.id, revision: ask.revision, text, at: Date.now() });
  }
  if (sent && hold) {
    deadlines.set(body.call, at + HOLD_MS);
    focusUndo = body.call;
  }
  // A refused or lost answer keeps an open answer sheet, which shows its note.
  set(sent ? { pending: null, sheet: false } : { pending: null });
  if (!sent) return;
  calls.delete(key);
  await answered(ask, sent.ask);
}

/** After a stored answer: the reply's ask patches the lists, so the next ask opens without reading them again. */
export async function answered(ask, stored) {
  // The order holds the answered ask only until its reply patches the lists.
  const order = listedIds();
  if (stored) await acceptAsk(stored);
  next(ask, order);
}

// The reply's body once the daemon applied the write, else false: the reason shows on the ask and the draft stays.
// One write at a time: a second tap on Snooze or Dismiss while the first is in flight sends nothing.
let inFlight = false;
// A hold the daemon refused gives null: nothing was stored, and the answer arms instead.
async function write(ask, path, body, draft, method, note = writeNote) {
  if (inFlight) return false;
  inFlight = true;
  let reply;
  try {
    reply = await post(path, body, method);
  } catch {
    reply = { status: 0, body: { error: "the connection dropped" } };
  } finally {
    inFlight = false;
  }
  const { status, body: answered } = reply;
  const { drafts, notices, writing } = answers.get();
  const [nextDrafts, nextNotices, nextWriting] = [new Map(drafts), new Map(notices), new Set(writing)];
  if (status === 200 || status === 202) {
    nextDrafts.delete(ask.id);
    nextWriting.delete(ask.id);
    nextNotices.delete(ask.id);
    set({ drafts: nextDrafts, notices: nextNotices, writing: nextWriting });
    return answered;
  }
  if (status === 401) {
    refuse();
    return false;
  }
  if (status === 422 && body?.hold_ms) return null;
  if (draft) {
    nextDrafts.set(ask.id, draft);
    nextWriting.add(ask.id);
  }
  const fresh = answered.ask;
  if (status === 409 && fresh) await acceptAsk(fresh);
  nextNotices.set(ask.id, note(status, answered, age, ask));
  set({ drafts: nextDrafts, notices: nextNotices, writing: nextWriting });
  if ((status === 409 && fresh) || status === 504 || status === 0) refresh();
  return false;
}

const listedIds = () => listedNow().map((candidate) => candidate.id);

// After an answer, the ask after it in the order the page showed opens at once, or the list once
// none is left; the lists read again behind it.
function next(ask, before = listedIds()) {
  const { listUrl } = onScreen;
  // A failed read says so in the strip; nothing waits on it here.
  refresh().catch(() => {});
  if (shownId() !== String(ask.id)) return;
  const left = listedNow().filter((candidate) => candidate.id !== ask.id);
  const following = left.find((candidate) => before.indexOf(candidate.id) > before.indexOf(ask.id)) || left[0];
  go(following ? `/asks/${encodeURIComponent(following.id)}` : listUrl);
}

async function snooze(ask, how) {
  const body = { kind: "ask", id: ask.id };
  if (how.clear) body.clear = true;
  else if (how.for) body.for = how.for;
  else {
    const at = new Date();
    at.setDate(at.getDate() + 1);
    at.setHours(how.tomorrow, 0, 0, 0);
    body.until = at.toISOString();
  }
  if (!(await write(ask, "/api/snooze", body, null))) return;
  if (body.clear) return refresh();
  next(ask);
}

async function dismiss(ask) {
  if (await write(ask, `/api/asks/${encodeURIComponent(ask.id)}/dismiss`, { revision: ask.revision }, null)) next(ask);
}

/** Undo of the held answer on the ask: the daemon withdraws it, and a reply too late says it applied. */
export async function undo(ask) {
  const held = heldOf(ask);
  if (!held || answers.get().pending) return;
  set({ pending: { id: ask.id, text: null } });
  // An undone call is spent: the same option's next tap is a new answer, under a new call id.
  for (const [key, call] of calls) if (call === held.call) calls.delete(key);
  const sent = await write(ask, `/api/asks/${encodeURIComponent(ask.id)}/answer/${held.call}`, undefined, null, "DELETE", undoNote);
  set({ pending: null });
  if (!sent) return;
  if (document.activeElement?.closest?.(".sent")) focusOption = [ask.id, held.answer];
  await acceptAsk(sent.ask);
}

// A press of an option, by its index: the detail's, the bar's, the sheet's, the cards' and the keys' own.
// With `hold`, an option that can be undone sends on the first press.
export function pressOption(ask, index, off, hold = false) {
  if (off || answers.get().pending) return;
  const option = ask.options[index];
  if (hold && oneTap(ask, option)) return answer(ask, option, false, false, true);
  const pressed = press(answers.get().armed, ask, option, Date.now());
  if (pressed.send) answer(ask, pressed.send.text, false, pressed.send.run);
  else if (pressed.arm) arm(pressed.arm);
}

// A control of the detail: nothing acts while an answer is in flight or on a disabled one.
const acting = (off, run) => (event) => {
  if (off || answers.get().pending) return;
  run(event);
};

// The draft field takes focus once Write an answer opens it. A field the layout moves, as a rotation
// does, takes back its focus and selection.
let focusDraft = false;
let movedDraft = null;
function startWriting(ask) {
  focusDraft = true;
  set({ writing: new Set(answers.get().writing).add(ask.id) });
}
function keepDraft(field) {
  if (focusDraft || (movedDraft && document.activeElement === document.body)) {
    field.focus({ preventScroll: true });
    if (movedDraft) field.setSelectionRange(...movedDraft);
  }
  focusDraft = false;
  movedDraft = null;
  return () => {
    if (document.activeElement === field) movedDraft = [field.selectionStart, field.selectionEnd, field.selectionDirection];
  };
}

const typeDraft = (ask, text) => set({ drafts: new Map(answers.get().drafts).set(ask.id, text) });

// Whether `node` draws, and some of it is on the screen.
const inView = (node) => {
  if (!node || node.checkVisibility?.() === false) return false;
  const box = node.getBoundingClientRect();
  return box.height > 0 && box.bottom > 0 && box.top < innerHeight;
};

// A held key says why: the comment box, or the line that holds the words, comes on screen with a note.
function sayHeld() {
  plansHeldNote.set(true);
  const holder = () => document.querySelector(".cform, [data-plan-keys], .gonedraft");
  if (inView(holder())) return;
  if (holder()?.checkVisibility?.() === false || !holder()) toHash("#plan");
  globalThis.requestAnimationFrame?.(() => holder()?.scrollIntoView({ block: "center" }));
}

/**
 * Whether no shortcut acts on `event`: a plan comment's field is away and the key is a character, or
 * a comment on the ask's plan holds unsent words, wherever the focus is. Tab still moves the focus.
 */
export function asksHeld(event) {
  const id = shownId() ?? null;
  if (event.key.length === 1 && keysHeld(id)) return true;
  if (event.key === "Tab" || !unsent(id)) return false;
  if (event.key.length === 1 || event.key === "Enter" || event.key === "Escape") sayHeld();
  return true;
}

/** S snoozes the ask on screen for 1 h, T opens its task, 1 to 9 press its options. Never inside an input. */
export function asksKey(event) {
  const ask = onScreen.id !== null && onScreen.id === shownId() ? onScreen.ask : null;
  if (event.key === "s" || event.key === "S") {
    const body = ask && !offline() && !answers.get().pending && snoozeShortcut(ask, Date.now());
    if (body) snooze(ask, { for: body.for });
  } else if (shownId() && (event.key === "t" || event.key === "T")) {
    document.querySelector('.ask [data-action="ask-task"]')?.click();
  } else if (shownId() && /^[1-9]$/.test(event.key)) {
    const index = optionKey(event);
    if (index !== null) document.querySelector(`.opts:not(.card-opts) .opt[data-answer="${index}"]`)?.click();
  } else return false;
  return true;
}

// The detail
const RAN = {
  running: "The command runs.",
  done: "The command ran: exit 0.",
  failed: "The command failed",
  uncertain: "Priory stopped while this ran. Check the target before you act on it.",
};

const Ran = memo(function Ran({ ran }) {
  if (!ran) return null;
  const text = ran.status === "failed" ? `${RAN.failed}: ${ran.error}.` : RAN[ran.status] || ran.status;
  return <p className={ran.status === "uncertain" ? "warnline" : "note"} role="status"><Icon name="terminal" size="s15" /><span>{text}</span></p>;
});

// The argv word by word, each in its own box, so a space, a quote or an empty word shows as it is.
const CommandBlock = memo(function CommandBlock({ ask, note }) {
  const { argv, target, dir } = ask.command;
  return (
    <div className="cmd"><ol className="argv" aria-label="Command, word by word">{argv.map((word, at) => <li key={at}><code>{word}</code></li>)}</ol>
      <small>In <span className="mono">{dir}</span>{` (${target}). ${note}`}</small></div>
  );
});

// An armed option: what the second tap does, the option, and the ring that drains over ARM_MS.
const ArmedLabel = ({ option, runs, at }) => <><span><small>{`Tap again to ${runs ? "run" : "send"}`}</small>{`Confirm: ${option}`}<small>{`Cancels in ${ARM_MS / 1000} s`}</small></span><Countdown at={at} /></>;

// The loading state of the pressed option or button, on it, beside its readable label (DESIGN.md, Ask states).

const armedOn = (armed, ask) => (armed?.id === ask.id && armed.revision === ask.revision ? armed : null);

// One button per option, as the detail and the answer sheet draw them. An armed command option also shows its command.
const OptionList = memo(function OptionList({ ask, wide, locked, bound }) {
  const { pending: held, armed: armedAny } = useStore(answers);
  const pending = held?.id === ask.id ? held : null;
  const armed = armedOn(armedAny, ask);
  return (ask.options || []).map((option, i) => {
    const recommended = option === ask.recommendation;
    const runs = runsCommand(ask, option);
    const chosen = pending?.text === option;
    const on = armed?.text === option;
    const button = <AskOption key={i} option={option} index={i} recommended={recommended} runs={runs} sending={chosen} armed={on} off={Boolean(locked || pending)} label={on ? <ArmedLabel option={option} runs={runs} at={armed.at} /> : undefined} hint={wide ? i + 1 : null} describedBy={locked ? "answer-locked" : undefined} onPress={() => pressOption(ask, i, Boolean(locked))} />;
    return on && runs ? [button, <CommandBlock key={`${i}cmd`} ask={ask} note={bound} />] : button;
  });
});

/** Leaving a card disarms its ask, so opening that ask never finds an option armed by the card. */
export function leaveCard(id) {
  if (answers.get().armed?.id === id) disarm();
}

// The answer the daemon holds on the ask, on every tab that shows it: the answer, the ask it answers
// when `named`, the seconds left, and Undo, offered until the server says the answer applied.
const Held = memo(function Held({ ask, held, named }) {
  const { pending } = useStore(answers);
  const [, tick] = useState(0);
  const due = heldDue(held);
  const left = Math.ceil((due - now()) / 1000);
  useEffect(() => {
    if (left <= 0) return undefined;
    const timer = setTimeout(() => tick((n) => n + 1), Math.min(1000, due - Date.now()));
    return () => clearTimeout(timer);
  });
  const button = useRef(null);
  useEffect(() => {
    if (focusUndo !== held.call) return;
    focusUndo = null;
    if (focusFree()) button.current?.focus();
  }, [held.call]);
  // A hold that ends with the focus on Undo leaves it on the dock, on no option of the next ask.
  useLayoutEffect(() => {
    const node = button.current;
    return () => {
      if (document.activeElement !== node || focusOption) return;
      const dock = node.closest(".tdock");
      globalThis.requestAnimationFrame?.(() => {
        if (document.activeElement === document.body) dock?.focus({ preventScroll: true });
      });
    };
  }, []);
  const busy = pending?.id === ask.id ? "true" : undefined;
  return (
    <div className="sent"><span><b>Answered</b>{` ${held.answer}`}{named ? <> to <q>{askHeading(ask)}</q></> : null}{". "}<span aria-hidden="true">{left > 0 ? `Sends in ${left} s.` : "Sending…"}</span></span>
      <button ref={button} type="button" className="btn" aria-disabled={busy} aria-busy={busy} onKeyDown={keyOnce} onClick={() => undo(ask)}><Countdown at={due - HOLD_MS} ms={HOLD_MS} />Undo</button></div>
  );
});

// Stays mounted, so a screen reader hears a held answer arrive and go.
const HeldNote = ({ held }) => <p className="sr" role="status">{held ? `Answered ${held.answer}. Undo before it sends.` : ""}</p>;

/** A held answer's strip in place of the options, else `options`, under the live region. */
const HeldOr = ({ ask, named, children }) => {
  const held = heldOf(ask);
  return <><HeldNote held={held} />{held ? <Held ask={ask} held={held} named={named} /> : children}</>;
};

// How long new options in the dock ignore taps.
const SHOWN_MS = 500;

/** Why the last write to ask `id` did not apply, as the ask's note; in a task's thread, on its entry once it leaves the dock. */
export const AskNotice = memo(function AskNotice({ id }) {
  const notice = useStore(answers).notices.get(id);
  return notice ? <p className="warnline" role="status">{notice}</p> : null;
});

/**
 * The options of an ask on the Desk's next card or in a task's answer bar (DESIGN.md, Desk and Task
 * detail): each arms on the first tap and sends on the second, as in the detail. With `hold`, an
 * answer that can be undone sends on one tap, and the daemon holds it 5 s for Undo. A note goes through the detail.
 */
/** What the options show: another ask, another revision of it, or its held answer's coming or going. */
export const shownKey = (ask, holding) => `${ask.id} ${ask.revision} ${holding}`;

export const CardOptions = memo(function CardOptions({ ask, label = "Options", hold = false, named = false }) {
  // Offline disables the options.
  useStore(session);
  const id = ask.id;
  useEffect(() => () => leaveCard(id), [id]);
  const { pending: held, armed: armedAny } = useStore(answers);
  const pending = held?.id === ask.id ? held : null;
  const armed = armedOn(armedAny, ask);
  const off = offline();
  // Every place that offers the options shows a held answer instead, with its Undo.
  const kept = heldOf(ask);
  const group = useRef(null);
  useLayoutEffect(() => {
    if (kept || focusOption?.[0] !== ask.id) return;
    if (focusFree()) group.current?.querySelector(`[data-answer="${ask.options.indexOf(focusOption[1])}"]`)?.focus();
    focusOption = null;
  });
  // Options that take another ask's place ignore taps for a moment, so a late tap meant for the
  // ask before answers nothing.
  const shownAt = useRef(0);
  const shown = shownKey(ask, Boolean(kept));
  useEffect(() => {
    shownAt.current = now();
  }, [shown]);
  return (
    <>
      <HeldOr ask={ask} named={named}><div ref={group} className="opts card-opts" role="group" aria-label={label}>{ask.options.map((option, i) => {
        const on = armed?.text === option;
        const recommended = option === ask.recommendation;
        const note = hold ? [recommended && "Recommended", !oneTap(ask, option) && "Tap twice"].filter(Boolean).join(". ") : undefined;
        return <AskOption key={i} option={option} index={i} recommended={recommended} note={note} sending={pending?.text === option} armed={on} off={off || Boolean(pending)} label={on ? <ArmedLabel option={option} runs={false} at={armed.at} /> : undefined} onPress={() => { if (!hold || now() - shownAt.current >= SHOWN_MS) pressOption(ask, i, off, hold); }} />;
      })}</div></HeldOr>
      {off ? <p className="note"><Icon name="unplug" size="s15" /><span>Reconnect to answer.</span></p> : null}
      <AskNotice id={ask.id} />
      {kept ? null : <a className="ghost" href={`/asks/${encodeURIComponent(ask.id)}`}>Answer with a note…</a>}
    </>
  );
});

const CutNote = memo(function CutNote({ ask, task }) {
  const cut = planCut(ask, task);
  return cut ? <p className="note warn"><Icon name="file-text" size="s15" /><span>{cut}</span></p> : null;
});

// Why an ask's options are disabled: offline, or an ask whose plan is not read yet for this
// revision, so no answer approves a plan the page did not show.
function lockOf(ask, task, batch) {
  if (offline()) return "offline";
  if (planUnread(ask, task)) return "plan";
  if (runnerOf(ask)) return null;
  return ask.state === "open" && ask.key?.startsWith("batch:") && !batch ? "plan" : null;
}

const LockedNote = memo(function LockedNote({ ask, task, locked, error, id }) {
  if (locked === "offline") return <p className="note" id={id}><Icon name="unplug" size="s15" /><span>Reconnect to answer.</span></p>;
  if (locked) return <p className="note" id={id}><Icon name="layers" size="s15" /><span>{planWait(ask, error)}</span></p>;
  return <CutNote ask={ask} task={task} />;
});

// History: every revision and refused answer, newest first; an ask listed before Priory kept them shows its current revision.
const AskHistory = memo(function AskHistory({ ask }) {
  const dated = [
    ...(ask.revisions || [{ revision: ask.revision, at: ask.since, answer: ask.answer, answered_at: ask.answered_at }]).flatMap((revision) => [
      [revision.at, <li key={`r${revision.revision}`}><Tile state="ask" size="sm" /><span>Asked revision <b>{revision.revision}</b>{revision.question ? `: ${revision.question}` : ""}</span><Time iso={revision.at} /></li>],
      ...(revision.answer == null ? [] : [[revision.answered_at || revision.at, <li key={`a${revision.revision}`}><Tile state="answered" size="sm" /><span>Answered <b>{revision.answer}</b>{ask.state === "answered" && revision.revision === ask.revision ? byLine(ask) : ""}</span><Time iso={revision.answered_at || revision.at} /></li>]]),
    ]),
    ...(ask.refused || []).map((refusal, at) => [refusal.at, <li key={`x${at}`}><Tile state="refused" size="sm" /><span className="t-warn"><b>Refused:</b>{` ${refusal.answer}, sent for revision ${refusal.revision} from ${refusal.by}: ${refusal.why}`}</span><Time iso={refusal.at} /></li>]),
    ...submitted(ask).map((sent, at) => [sent.at, <li key={`s${at}`}><Tile state={sent.tile} size="sm" /><span className={sent.tile === "refused" ? "t-warn" : ""}>{sent.text}</span><Time iso={sent.at} /></li>]),
  // Built oldest first; reversed, entries of the same second stay newest first through the stable sort.
  ].reverse().sort(([a], [b]) => b.localeCompare(a));
  const items = dated.map(([, item]) => item);
  if (ask.state === "withdrawn") items.unshift(<li key="w"><Tile state="withdrawn" size="sm" /><span>{`Withdrawn${ask.withdrawn_why ? `: ${ask.withdrawn_why}` : ""}`}</span><span /></li>);
  return <section className="sect" id="history"><div className="sh"><Icon name="history" size="s15" />Answer history</div><ol className="hist">{items}</ol></section>;
});

/** What the agent asks, on the ask's page and as the open ask's entry of its task's thread, after `head`. */
export const Why = memo(function Why({ ask, id = "why", head, children }) {
  const body = askBody(ask);
  return (
    <Section id={id} icon="message-text" title="What the agent asks" meta={ask.run ? <>run <span className="mono">{ask.run}</span></> : null}>
      {head}{body ? <Markdown text={body} repo={ask.repo} /> : null}
      {ask.text || !(body || head) ? <Markdown text={ask.text || ask.question} repo={ask.repo} /> : null}
      {ask.tradeoff ? <p className="fact"><Icon name="scale" size="s15" /><span><b>Trade-off.</b>{` ${ask.tradeoff}`}</span></p> : null}
      {ask.what_waits ? <p className="fact"><Icon name="hourglass" size="s15" /><span><b>What waits.</b>{` ${ask.what_waits}`}</span></p> : null}{children}</Section>
  );
});

const Command = memo(function Command({ ask, owner }) {
  if (!ask.command) return null;
  if (typeof ask.command === "string") {
    return (
      <section className="sect" id="command"><div className="sh"><Icon name="terminal" size="s15" />Command the asker attached</div>
        <div className="cmd"><span className="mono">{`$ ${ask.command}`}</span><small>Priory stores this command and never runs it: the ask came from outside Priory.</small></div></section>
    );
  }
  return (
    <section className="sect" id="command"><div className="sh"><Icon name="terminal" size="s15" />Command an answer runs</div>
      <CommandBlock ask={ask} note={`${owner ? `Runs on ${owner} when` : "Runs when"} answered ${ask.command.runs.join(" or ")}. Bound to revision ${ask.revision}. Runs at most once.`} /></section>
  );
});

// The answer bar shows once the options scroll away; only options scrolled past shrink the header.
function showBar(part, { bar: shown, shrunk }) {
  const bar = part.current?.querySelector(".abar");
  if (bar) bar.hidden = !shown;
  part.current?.querySelector(".ahead:has(.aq)")?.classList.toggle("shrunk", shrunk);
}
function useBar(part, scroll, ready) {
  const state = useRef({ bar: false, shrunk: false });
  useEffect(() => {
    const options = scroll.current?.querySelector(".opts");
    if (!options) return undefined;
    const observer = new IntersectionObserver(([entry]) => {
      state.current = { bar: !entry.isIntersecting, shrunk: !entry.isIntersecting && entry.boundingClientRect.bottom <= (entry.rootBounds?.top ?? 0) };
      showBar(part, state.current);
    }, { root: scroll.current });
    observer.observe(options);
    return () => observer.disconnect();
  }, [part, scroll, ready]);
  // A bar drawn again keeps the place the options left it in.
  useLayoutEffect(() => showBar(part, state.current));
}

const Nav = ({ to, label, name }) => (to
  ? <a className="iconbtn" href={`/asks/${to.id}`} aria-label={label}><Icon name={name} size="s20" /></a>
  : <span className="iconbtn" role="link" aria-disabled="true" aria-label={label}><Icon name={name} size="s20" /></span>);

// The answer sheet (DESIGN.md, Answer while reading): every option of the ask on screen, opened by the bar's "N options".
const sheet = () => document.getElementById("answer");
// The task key opens the task's page, or, for another runner's task, the Tasks list searched for it.
const TaskKey = ({ ask, owner }) => {
  const label = taskLabel(ask.key);
  if (ask.task == null) return <span className="mono">{label}</span>;
  return owner
    ? <a className="mono" data-action="ask-task" href={`/tasks?q=${encodeURIComponent(label)}`} title={`${label} on ${owner}`}>{label}</a>
    : <a className="mono" data-action="ask-task" href={`/tasks/${ask.task}`} title={`task ${ask.task}`}>{label}</a>;
};

const AnswerSheet = memo(function AnswerSheet({ ask, task, locked, bound }) {
  const { sheet: open, pending, notices } = useStore(answers);
  // The sheet stays while its answer is sending, so the pressed option shows it, and after a
  // refusal, so its note shows where the person pressed.
  const shown = open && ask.state === "open" && (!pending || pending.id === ask.id);
  const notice = notices.get(ask.id);
  useEffect(() => {
    const dialog = sheet();
    const closed = () => set({ sheet: false });
    const outside = (event) => { if (event.target === dialog) dialog.close(); };
    dialog.addEventListener("close", closed);
    dialog.addEventListener("click", outside);
    return () => {
      dialog.removeEventListener("close", closed);
      dialog.removeEventListener("click", outside);
      // The close listener is gone, so clear the store here, or the next ask opens the sheet unasked.
      set({ sheet: false });
      if (dialog.open) dialog.close();
    };
  }, []);
  // Closes itself once the ask is answered.
  useLayoutEffect(() => {
    const dialog = sheet();
    if (shown && !dialog.open) dialog.showModal();
    if (!shown && dialog.open) dialog.close();
  }, [shown]);
  if (!shown) return null;
  return createPortal(
    <>
      <div className="shead"><h2 id="answer-title">{`Answer ask #${ask.id}`}<small>{`revision ${ask.revision}`}</small></h2><button type="button" className="iconbtn" aria-label="Close" onClick={() => sheet().close()}><Icon name="x" size="s20" /></button></div>
      {notice ? <p className="warnline" role="status">{notice}</p> : null}
      <HeldOr ask={ask}><div className="opts" role="group" aria-label="Options"><OptionList ask={ask} wide={false} locked={locked} bound={bound} /></div></HeldOr><CutNote ask={ask} task={task} />
    </>,
    sheet(),
  );
});

/** The go ask's batch, once the batch names this ask as its go, read for this revision of the ask. */
function useGoBatch(ask) {
  // Another runner's batch lives on that runner; this server cannot read its plan.
  const which = ask?.key?.startsWith("batch:") && !runnerOf(ask) ? ask.key : null;
  const result = useBatch(which, ask?.revision ?? null);
  const enabled = Boolean(which);
  const batch = enabled && result.data?.ask === ask.id ? result.data : null;
  return { batch, read: enabled ? result.data ?? null : null, error: enabled ? result.error : null };
}

// The ask's task as /api/tasks/{id} serves it, read again with each refresh.
// Like a page's own read, it waits while the session failed: the listings' reads heal it.
// Another runner's task lives there, so its ask brings only the plan it posted.
function useAskTask(ask) {
  const id = ask?.task && !runnerOf(ask) ? ask.task : null;
  const reads = usePageReads();
  const result = useQuery({ queryKey: ["task", id], enabled: reads && id !== null });
  if (id) return result;
  return { data: runnerOf(ask) && ask.plan_file ? { plan_file: ask.plan_file, repo: ask.repo } : undefined, error: null };
}

const AskBody = memo(function AskBody({ ask, id, wide, compact, list, listUrl, listed, part }) {
  useMinute();
  // Offline locks the options.
  useStore(session);
  const { pending: held, armed: armedAny, notices, writing, drafts } = useStore(answers);
  const { data: task, error: taskError } = useAskTask(ask);
  const { batch, read: batchRead, error: batchError } = useGoBatch(ask);
  const scroll = useKeptScroll(`ask ${wide} ${compact} ${id}`);
  const pending = held?.id === ask.id ? held : null;
  const armed = armedOn(armedAny, ask);
  const owner = runnerOf(ask);
  const locked = lockOf(ask, task, batchRead);
  const planError = (ask.approves_plan ? taskError : batchError)?.message;
  const bound = `${owner ? `Runs on ${owner}. ` : ""}Bound to revision ${ask.revision}.`;
  const options = ask.options || [];
  const at = listed.findIndex((candidate) => String(candidate.id) === id);
  const back = [listUrl, where(pathOf(listUrl)).here === "history" ? "History" : list === "asks" ? "Asks" : "Desk"];
  const shrunk = shrunkHead(ask);
  const notice = notices.get(ask.id);
  const away = seenAgo(ask, now(), age);
  const sent = sentNote(ask);
  const editable = Boolean(batch) && ask.state === "open" && batch.state === "asked" && !locked;
  // A new revision is a new question: a tap armed on the old one must not run it.
  useEffect(() => {
    const { armed: now } = answers.get();
    if (now && (now.id !== ask.id || now.revision !== ask.revision)) disarm();
  }, [ask.id, ask.revision]);
  // Why leads, then the plan; the task's thread holds the rest of the task.
  const lead = (task?.plan_file || task?.plan) && !batch && !planUnread(ask, task);
  // A resize moves the options in or out of the scroll.
  // A held answer takes the options away, and an Undo brings them back.
  useBar(part, scroll, `${wide} ${options.length} ${Boolean(heldOf(ask))}`);
  const header = (
    <div className="ahead">
      {wide
        ? <span className="ctx"><Tile state="ask" size="sm" /><span>ask <span className="mono">{`#${ask.id}`}</span></span><span>{`revision ${ask.revision}`}</span><span><Time iso={ask.since} /></span></span>
        : <><a className="back" href={back[0]} aria-label={back[1]}><Icon name="chevron-left" size="s22" /><span>{back[1]}</span></a><span className="aq" aria-hidden="true"><b>{shrunk.question}</b><small>{shrunk.place}</small></span></>}
      {at >= 0 ? <span className="pos num">{at + 1}<span>{`/${listed.length}`}</span></span> : <span className="sp" />}
      <Nav to={listed[at - 1]} label="Previous ask" name="chevron-up" /><Nav to={listed[at + 1]} label="Next ask" name="chevron-down" />
      {wide ? <a className="iconbtn" href={back[0]} aria-label="Close"><Icon name="x" size="s20" /></a> : null}</div>
  );
  const commentsLine = commentsNote(answerComments(ask, task));
  const commented = commentsLine ? <p className="note" role="status"><Icon name="corner-down-right" size="s15" /><span>{commentsLine}</span></p> : null;
  const shown = writeShown(writing.has(ask.id), writeLock(ask, locked), Boolean(pending));
  const choiceOnly = !locked && writeLock(ask, locked) === "choice";
  const busy = pending ? "true" : "false";
  const submit = (event) => {
    event.preventDefault();
    const text = (answers.get().drafts.get(ask.id) || "").trim();
    if (text && writeShown(answers.get().writing.has(ask.id), writeLock(ask, lockOf(ask, task, batchRead)), Boolean(answers.get().pending)) === "form") answer(ask, text, true);
  };
  const writeForm = shown === "form"
    ? <form className="writeform" onSubmit={submit}><label className="sr" htmlFor="draft">Your answer</label><textarea id="draft" name="text" rows="3" ref={keepDraft} value={drafts.get(ask.id) || ""} onChange={(event) => typeDraft(ask, event.target.value)} /><button type="submit" className="btn primary" aria-disabled={pending ? "true" : undefined} aria-busy={pending ? "true" : undefined}>{pending ? <><Busy />Sending…</> : "Send"}</button></form>
    : <button type="button" className="ghost write" aria-disabled={shown === "disabled" ? "true" : "false"} aria-describedby={choiceOnly ? "write-locked" : undefined} onClick={acting(shown === "disabled", () => startWriting(ask))}><Icon name="pencil" size="s15" />Write an answer</button>;
  const snoozeButtons = !ask.task || owner || locked === "offline" ? null
    : ask.snoozed_until
      ? <button type="button" className="ghost" aria-disabled={busy} onClick={acting(false, () => snooze(ask, { clear: true }))}>Unsnooze</button>
      : <><button type="button" className="ghost" aria-disabled={busy} onClick={acting(false, () => snooze(ask, { for: "1h" }))}>Snooze 1 h</button><button type="button" className="ghost" aria-disabled={busy} onClick={acting(false, () => snooze(ask, { tomorrow: 9 }))}>Snooze until tomorrow 09:00</button></>;
  const more = (
    <div className="more">{editable ? <a className="ghost" href="#batchplan"><Icon name="pencil" size="s15" />Edit the plan</a> : null}{writeForm}
      {locked || !dismissable(ask) ? null : <button type="button" className="ghost" aria-disabled={busy} onClick={acting(false, () => dismiss(ask))}>Dismiss</button>}{snoozeButtons}</div>
  );
  // A closed ask still says why its runner refused an answer sent to it.
  const sentShown = !sent || notice || (ask.state !== "open" && !sent.refused) ? null : sent.refused
    ? <p className="warnline" role="status">{`${sent.text}.`}</p>
    : <p className="routednote" role="status"><Icon name="corner-down-right" size="s15" /><span>{`${sent.text}. It applies when ${owner} reads the log.${away ? ` ${owner} was ${away}.` : ""}`}</span></p>;
  const noticeLine = notice ? <p className="warnline" role="status">{notice}</p> : null;
  const decided = ask.state !== "open"
    ? <>{noticeLine}{sentShown}<div className="rec">{ask.state === "answered" ? <span><b>{`Answered: ${ask.answer}.`}</b>{` ${ask.answered_at ? ago(ask.answered_at) : ""}${byLine(ask) ? ` By ${answeredBy(ask.answered_by)}.` : ""}`}</span> : <span><b>{`Withdrawn${ask.withdrawn_why ? `: ${ask.withdrawn_why}` : ""}.`}</b></span>}</div><Ran ran={ask.ran} /><LinkCards links={ask.links} /></>
    : <>{noticeLine}{sentShown}{routedNote(ask) ? <p className="routednote"><Icon name="corner-down-right" size="s15" />{routedNote(ask)}</p> : null}{ask.recommendation ? <div className="rec"><span><b>{`Recommended: ${ask.recommendation}.`}</b></span>
        {ask.next_action ? <span className="then"><Icon name="corner-down-right" size="s15" /><span>{ask.next_action}</span></span> : null}</div> : null}
      <HeldOr ask={ask}><div className="opts" role="group" aria-label="Options"><OptionList ask={ask} wide={wide} locked={locked} bound={bound} /></div></HeldOr><LinkCards links={ask.links} heading="Open these before you answer" /><LockedNote ask={ask} task={task} locked={locked} error={planError} id="answer-locked" />{commented}{more}
      {choiceOnly ? <p className="note" id="write-locked"><Icon name="lock" size="s15" /><span>{CHOICE_ONLY}</span></p> : null}
      {planElsewhere(ask) ? <p className="note"><Icon name="layers" size="s15" /><span>{planElsewhere(ask)}</span></p> : null}
      {owner ? <p className="note"><Icon name="corner-down-right" size="s15" /><span>{`This ask belongs to ${owner}. Your answer goes there through the log, and ${owner} applies it when it reads it. Snooze stays on ${owner}.`}</span></p> : null}</>;
  const top = (
    <div className="ask">
      <p className="ctx">{wide ? null : <Tile state="ask" size="sm" />}<TaskKey ask={ask} owner={owner} /><span>{ask.step}</span><span>{ask.lane || ""}</span>{ask.command ? <span className="tag">Command</span> : null}<RunnerTag ask={ask} />{wide ? null : <><span><Time iso={ask.since} /></span><span>{`revision ${ask.revision}`}</span></>}</p>
      {ask.risk_estimate ? <p className="note"><Icon name="lock" size="s15" /><span>{ask.risk_estimate.line}</span></p> : null}
      {compact ? <h1 className="question"><Linked text={askHeading(ask)} repo={ask.repo} /></h1> : <h2 className="question"><Linked text={askHeading(ask)} repo={ask.repo} /></h2>}<IssueTitle title={ask.task_title} heading={askHeading(ask)} />{decided}</div>
  );
  // A go ask reads its batch's plan first; the planning task's own plan result says the same.
  const plan = batch ? (
    <>
      <section className="sect" id="batchplan"><div className="sh"><Icon name="layers" size="s15" />{`Plan, ${plural(batch.entries.length, "task")} in start order`}<span className="meta">{`rev ${batch.plan_revision}`}</span></div><LaneKey /><LaneGraph batch={batch} editable={editable} /><PlanNote batch={batch} /></section>
      <Closes batch={batch} /><Splits batch={batch} />
    </>
  ) : null;
  // A task read again that failed keeps its last read, and says so (DESIGN.md, Error). Offline, the strip says it.
  const unread = task && taskError && !offline() ? <p className="note" role="status">{`Could not read task ${ask.task} again: ${taskError.message}. This is its last read.`}</p> : null;
  const sections = (
    <>
      <Why ask={ask} />{plan}{unread}{lead ? <TaskSections task={task} only={["plan"]} ask={ask} /> : null}<AskHistory ask={ask} /><Command ask={ask} owner={owner} />
    </>
  );
  if (wide) return <><div className="pinned">{header}{top}</div><div className="scroll" data-sections ref={scroll}>{sections}</div></>;
  const recommended = options.find((option) => option === ask.recommendation) || options[0];
  const barArmed = armed !== null && armed.text === recommended;
  const runs = runsCommand(ask, recommended);
  const barSending = pending?.text === recommended;
  // A refused or lost answer's note shows in the bar too, since the ask's own copy has scrolled away.
  const bar = (!pending || barSending) && ask.state === "open" && options.length && !heldOf(ask) ? (
    <div className="abar" hidden>{notice ? <p className="warnline" role="status">{notice}</p> : null}{barArmed && runs ? <CommandBlock ask={ask} note={bound} /> : null}<button type="button" className="btn secondary" aria-disabled={pending ? "true" : undefined} onClick={acting(Boolean(pending), () => set({ sheet: true }))}><Icon name="chevron-up" size="s15" />{plural(options.length, "option")}</button>
      <button type="button" id="bar-answer" className={`btn primary ${barArmed ? "armed" : ""}`} data-answer={options.indexOf(recommended)} aria-disabled={locked || pending ? "true" : "false"} aria-busy={barSending ? "true" : undefined} onClick={() => pressOption(ask, options.indexOf(recommended), Boolean(locked))}>{barSending
        ? <><Busy /><span>{recommended}</span><small>Sending…</small></>
        : barArmed
        ? <ArmedLabel option={recommended} runs={runs} at={armed.at} />
        : <><span>{recommended}</span><small>{[recommended === ask.recommendation ? "Recommended" : "First option", runs && "Runs a command"].filter(Boolean).join(". ")}</small></>}</button>
      <LockedNote ask={ask} task={task} locked={locked} error={planError} /></div>
  ) : null;
  return (
    <>
      {header}<div className="scroll" data-sections ref={scroll}>{top}{sections}</div>{bar}
      <AnswerSheet ask={ask} task={task} locked={locked} bound={bound} />
    </>
  );
});

// The open asks the list shows, so previous, next and the ask after an answer stay in its facets.
function useListed(picks) {
  const desk = useDesk().data;
  const list = useAsksList().data;
  if (!desk || !list) return NONE;
  return listedOpen(desk, list.asks, picks);
}

/** One ask, in the drawer or alone on a phone. `part` holds the element it draws in. */
function AskDetail({ id, wide, compact, part }) {
  const { trail, entry } = usePlace();
  const asksResult = useAsksList();
  const picks = picksOf(searchOf(trail.listUrl));
  const listed = useListed(picks);
  const list = asksResult.data;
  const ask = list?.asks.find((candidate) => String(candidate.id) === id) ?? null;
  const older = list ? list.older.answered + list.older.withdrawn : 0;
  useOlder("tasks", false);
  useEffect(() => {
    onScreen = { id, ask, listUrl: trail.listUrl, picks };
  });
  useEffect(() => {
    if (list && !ask && older) loadOlder("asks");
  }, [list, ask, older]);
  // An ask of a task opened from outside the app, as an older notification does, opens in its task's thread.
  const thread = threadOfAsk(ask, entry);
  useEffect(() => {
    if (thread) replace(thread);
  }, [thread]);
  // Leaving the ask disarms its option and closes the plan's menus.
  useEffect(() => () => {
    disarm();
    closePlanEdit();
    if (onScreen.id === id) onScreen = { ...onScreen, id: null, ask: null };
  }, [id]);
  const heading = compact ? <h1 className="sr">{`Ask #${id}`}</h1> : null;
  if (!ask) return <>{heading}{older ? <PageState what={`ask ${id}`} shape="detail" /> : <p className="empty">{`No ask ${id} here. It may belong to another factory. Check `}<code>priory asks --all</code>.</p>}</>;
  return <>{heading}<AskBody ask={ask} id={id} wide={wide} compact={compact} list={trail.list} listUrl={trail.listUrl} listed={listed} part={part} /></>;
}

// Whether the ask's listings are read; else the part says why, when no part before it does.
function useAskReady() {
  const asksResult = useAsksList();
  const tasksResult = useTasks(useStore(asked));
  return { ready: Boolean(asksResult.data && tasksResult.data), results: [asksResult, tasksResult], listsAsks: Boolean(asksResult.data) };
}

/** An ask alone on a phone. */
export const AskPage = memo(function AskPage({ id }) {
  const part = useRef(null);
  const { ready, results } = useAskReady();
  return <div className="flat" ref={part}>{ready ? <AskDetail id={id} wide={false} compact part={part} /> : <><h1 className="sr">{`Ask #${id}`}</h1><PageState what={`ask ${id}`} error={readError(results)} shape="detail" /></>}</div>;
});

/** The drawer beside a list: the ask the address names, or what to select. */
export const AskDrawer = memo(function AskDrawer({ id, panels }) {
  // With no ask it needs nothing.
  return id ? <AskInDrawer id={id} /> : <aside className="drawer" aria-label="Ask"><p className="empty">{emptyDetail(panels)}</p></aside>;
});

const AskInDrawer = memo(function AskInDrawer({ id }) {
  const part = useRef(null);
  const { size, trail } = usePlace();
  const { ready, results, listsAsks } = useAskReady();
  // The list beside it speaks first: the Desk needs the tasks too, the Asks list only the asks.
  if (!ready) return listsAsks && trail.list !== "desk" ? <aside className="drawer" aria-label="Ask"><PageState what={`ask ${id}`} error={readError(results)} shape="detail" /></aside> : null;
  return <aside className="drawer" aria-label="Ask" ref={part}><AskDetail id={id} wide={size === "wide"} compact={false} part={part} /></aside>;
});
