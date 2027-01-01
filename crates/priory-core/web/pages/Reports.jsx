// Reports (DESIGN.md, Reports): the shelf, and the reader of one report: its sections in its own
// order, picks with an Undo, threads on rows, and comment mode through the report endpoints.
import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { askFor, asked, cache, refresh } from "../data.js";
import { sectionInView } from "../desk.js";
import { pathOf, searchOf, where } from "../frame.js";
import { keyOf } from "../queries.js";
import { picking } from "../picking.js";
import { dossier, everyPart, nextPick, readerOf, refusal } from "../reports.js";
import { go } from "../router.js";
import { onSignOut, post, refuse, session, writeRefusal } from "../session.js";
import { dayText, shelfOf, writerOf } from "../shelf.js";
import { store } from "../store.js";
import { taskHref, taskLabel } from "../tasks.js";
import { Face } from "../components/Face.jsx";
import { Icon, Tile } from "../components/Icon.jsx";
import { PageState } from "../components/PageState.jsx";
import { BackTop, Panel } from "../components/PhonePage.jsx";
import { Markdown } from "../components/Md.jsx";
import { Linked } from "../components/Text.jsx";
import { useReport, useReports, useStore, useTasks } from "../hooks/useData.js";
import { useBeside, useMinute } from "../hooks/useScreen.js";
import { usePlace } from "./place.js";
import { Shelf, shelfQuery } from "./ReportShelf.jsx";
import { Edition, useReportsDue } from "./ReportsEdition.jsx";
import { editionOf } from "../edition.js";
import { LinkCards } from "../components/LinkCards.jsx";
import { SEND_KEY, SendKbd, sendKey } from "../components/SendKey.jsx";
import { useOtherTab } from "../hooks/useOtherTab.js";
import { useReadMark } from "../hooks/useReadMark.js";
import { draftsKey } from "../reportdrafts.js";
import { commenting, leaveReport, placeAll, readDrafts, showReport, write } from "./commenting.js";
import { Band, CommentButton, Dock, LiveBar, Notes, Part, PartDraft, Said, Sheets, Side, Waiting, commentKey, focusId, useReaderKeys } from "./ReportComments.jsx";
import { Block, Headline } from "./ReportBlocks.jsx";
import { Compare } from "./ReportCompare.jsx";
import { againstOf, compareHref, seriesDays } from "../changes.js";

// What the page holds beyond the reads, kept from one visit to the next: each row's pick waiting
// out its Undo, then in flight; each row's last refusal; the search text, null while it is closed; the row
// whose agreed pick Change reopened; a pick's or a comment's outcome once its row has left the report;
// the reply field open on a thread, with its text; whether a comment verb is in flight; the report's task;
// each section's filter chips.
const FRESH = () => ({ filters: {}, pending: new Map(), notices: new Map(), query: null, changing: null, flash: null, compose: null, remarking: false, task: undefined });
const page = store(FRESH());
const set = (part) => page.set({ ...page.get(), ...part });
// The row Next pick reached last.
let reached = null;
const picks = picking({ send: sendPick, changed: (pending) => set({ pending }) });
onSignOut(() => {
  picks.cancel();
  page.set(FRESH());
});

const drawn = () => cache.getQueryData(keyOf("report", asked.get()));
// The threads whose part is gone sit under the report's head, as one part no draft can take.
const GONE = JSON.stringify(["gone"]);
const partsOf = (read) => {
  const view = dossier(read, { now: Date.now() });
  return [...everyPart(view), { id: GONE, threads: view.gone }];
};
const rowOf = (read, id) => (read ? partsOf(read).find((row) => row.id === id) : null);
const offline = () => Boolean(session.get().failed);

// A note under its row, or above the sections once the row has left the report or another task's
// report replaced it.
function noteRow(id, text, task) {
  const read = drawn();
  if (task === read?.report.task && rowOf(read, id)) set({ notices: new Map(page.get().notices).set(id, text) });
  else set({ flash: text });
}
const unnote = (id) => {
  const notices = new Map(page.get().notices);
  notices.delete(id);
  return notices;
};

function pick(rowId, option) {
  const read = drawn();
  const row = rowOf(read, rowId);
  const reopened = row?.pick?.state === "agreed" && page.get().changing === row.id;
  if (!row?.pick || (row.pick.state !== "open" && !reopened) || option === row.pick.chosen || offline()) return;
  if (picks.start({ row: row.id, task: read.report.task, pick: row.pick.id, option, from: row.pick.chosen, revision: read.report.revision })) {
    set({ notices: unnote(row.id), flash: null });
  }
}

// One Undo for every open pick the section shows that has a recommendation.
function pickAll(sectionId) {
  const read = drawn();
  if (!read || offline()) return;
  const { filters, query } = page.get();
  const section = dossier(read, { now: Date.now(), filters, query: query ?? "" }).sections.find((each) => each.id === sectionId);
  const { task, revision } = read.report;
  const started = picks.batch(sectionId, (section?.recommended ?? []).map((each) => ({ ...each, task, from: null, revision })));
  if (started) set({ flash: null });
}

const filter = (sectionId, part) => {
  const { filters } = page.get();
  set({ filters: { ...filters, [sectionId]: { ...filters[sectionId], ...part } } });
};

// A new read cancels each pick still waiting out its Undo once its report no longer offers it.
// Another task's report drops the notes, which belong to rows of the old one; the comment field
// waits for its own task's report.
function accept(read) {
  const task = read?.report.task;
  if (task !== page.get().task) set({ notices: new Map(), flash: null, task });
  const offered = (pending) => {
    const row = task === pending.task ? rowOf(read, pending.row) : null;
    return row?.pick?.id === pending.pick && row.pick.state !== "applied" && row.pick.chosen === pending.from;
  };
  for (const gone of picks.cancel(offered)) noteRow(gone.row, `${gone.option} was not sent: the report changed before it went.`, gone.task);
}

// A write on another runner's report, which shows here once that runner applies it.
const sentOn = (body) => `Sent to ${body.sent}. It shows here once ${body.sent} applies it.`;

async function sendPick(pending) {
  const { status, body } = await post("/api/reports/pick", { pick: pending.pick, option: pending.option, revision: pending.revision, report: String(pending.task) })
    .catch(() => ({ status: 0, body: { error: "the connection dropped" } }));
  if (page.get().changing === pending.row) set({ changing: null });
  if (status === 401) return refuse();
  await refresh();
  if (status === 200) return;
  if (status === 202) return noteRow(pending.row, `${pending.option}: ${sentOn(body)}`, pending.task);
  const fresh = status === 409 && drawn()?.report.task === pending.task ? drawn() : null;
  noteRow(pending.row, `${pending.option}: ${writeRefusal(status, body, () => refusal(pending, fresh, body.error))}`, pending.task);
}

function compose(rowId, replyTo) {
  const task = drawn().report.task;
  const { compose: open } = page.get();
  const same = open?.row === rowId && open.task === task;
  set({ compose: { task, row: rowId, replyTo, text: same ? open.text : "" } });
}

// Sends one comment verb; a refusal says why under the row and keeps the draft. `sent` runs before
// the read that follows, so a second press cannot send the same text again.
async function remark(rowId, path, body, sent = () => {}) {
  if (page.get().remarking || offline()) return;
  const task = drawn().report.task;
  set({ remarking: true, notices: unnote(rowId) });
  // Each write names its report, since a row's or pick's id is unique on one machine only.
  const { status, body: answered } = await post(path, { ...body, report: String(task) }).catch(() => ({ status: 0, body: { error: "the connection dropped" } }));
  if (status === 401) {
    set({ remarking: false });
    return refuse();
  }
  if (status === 200 || status === 202) sent();
  await refresh();
  if (status === 202) noteRow(rowId, sentOn(answered), task);
  else if (status !== 200) noteRow(rowId, writeRefusal(status, answered), task);
  set({ remarking: false });
}

function submitReply() {
  const read = drawn();
  const { compose: sent, remarking } = page.get();
  const row = sent?.task === read?.report.task && rowOf(read, sent.row);
  const text = sent?.text.trim();
  if (!row || !text || remarking) return;
  // Text typed while it was in flight stays as the next draft.
  const done = () => {
    const now = page.get().compose;
    if (now?.row === sent.row && now.task === sent.task && now.replyTo === sent.replyTo && now.text.trim() === text) set({ compose: null });
  };
  remark(row.id, "/api/reports/reply", { comment: sent.replyTo, text }, done);
}

function reachNextPick(model) {
  const id = nextPick(model, reached);
  if (!id) return;
  reached = id;
  const row = document.getElementById(focusId("row", id));
  row?.scrollIntoView({ block: "center", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
  row?.querySelector(".rpick button")?.focus({ preventScroll: true });
}

// A disabled control says so with aria-disabled and stays in the tab order.
const unless = (off, act) => () => {
  if (!off) act();
};

// In comment mode a tap on an option opens the row's draft and never picks; a pick already held keeps its Undo.
const Pick = memo(function Pick({ row, mine, changing, failed, commenting: paused }) {
  const { pick: choice } = row;
  const reopened = choice.state === "agreed" && changing === row.id;
  if (choice.state !== "open" && !reopened) {
    const change = choice.state === "agreed" && !failed
      ? <button type="button" id={focusId("change", row.id)} className="ghost" onClick={() => set({ changing: row.id })}>Change</button> : null;
    return <p className="note rpicked"><Icon name="check" size="s15" /><span><b>{`Picked ${choice.chosen}.`}</b>{" "}<Markdown text={choice.note} inline /></span>{change}</p>;
  }
  const off = Boolean(failed) || paused;
  let note = null;
  if (mine?.batch != null) note = <p className="note rpending" role="status"><span>{mine.sending ? `Sending "${mine.option}"…` : "With the batch"}</span></p>;
  else if (mine) note = <p className="note rpending" role="status"><span>{mine.sending ? `Sending "${mine.option}"…` : `Picking "${mine.option}"`}</span>{mine.sending ? null : <button type="button" id={focusId("undo", row.id)} className="ghost" onClick={() => picks.undo(row.id)}>Undo</button>}</p>;
  else if (failed) note = <p className="note"><Icon name="unplug" size="s15" /><span>Reconnect to pick.</span></p>;
  else if (paused) note = <p className="note rpaused"><span>Leave comment mode to pick.</span></p>;
  else if (reopened) note = <p className="note"><span>{`Picked ${choice.chosen}. Pick another option to change it.`}</span>{mine ? null : <button type="button" className="ghost" onClick={() => set({ changing: null })}>{`Keep ${choice.chosen}`}</button>}</p>;
  else if (choice.note) note = <p className="note"><span><Markdown text={choice.note} inline /></span></p>;
  return (
    <><div className="rpick" role="group" aria-label={`Pick for ${row.key || row.text}`}>{choice.options.map((option) => {
      const chosen = mine ? mine.option === option.label : option.label === choice.chosen;
      const className = [chosen ? "chosen" : "", option.recommended ? "rec" : ""].filter(Boolean).join(" ");
      return <button type="button" key={option.label} id={focusId("pick", choice.id, option.label)} className={className} aria-label={option.recommended ? `${option.label}, recommended` : undefined} aria-pressed={chosen ? "true" : "false"} aria-disabled={off || mine ? "true" : "false"} onClick={paused ? () => row.commentable && write(row) : unless(off || mine, () => pick(row.id, option.label))}>{chosen ? <Icon name="check" size="s15" /> : null}{option.label}</button>;
    })}</div>{note}</>
  );
});

const STATES = [["all", "All"], ["open", "Open"], ["picked", "Picked"]];

// A section's chips filter its rows; Pick all recommended picks the open rows they show that carry a
// recommendation, behind one Undo.
const Filter = memo(function Filter({ section, pending, failed, paused }) {
  const { chips, filter: on } = section;
  if (!chips) return null;
  const batch = [...pending.values()].filter((entry) => entry.batch === section.id);
  const left = section.recommended.filter((each) => !pending.has(each.row)).length;
  const label = (option) => option ?? "None";
  const toggle = (option) => filter(section.id, { recommends: on.recommends.includes(option) ? on.recommends.filter((each) => each !== option) : [...on.recommends, option] });
  return (
    <><div className="rfilter"><div role="group" aria-label={`Show in ${section.title}`}>{chips.state.map(({ id, count }) => (
      <button type="button" key={id} aria-pressed={on.state === id ? "true" : "false"} onClick={() => filter(section.id, { state: id })}>{STATES.find(([each]) => each === id)[1]}<span className="num">{count}</span></button>
    ))}</div>
      {chips.recommends.length ? <div role="group" aria-label={`Recommends in ${section.title}`}><span className="cap">Recommends</span>{chips.recommends.map(({ option, count }) => (
        <button type="button" key={label(option)} aria-pressed={on.recommends.includes(option) ? "true" : "false"} onClick={() => toggle(option)}>{label(option)}<span className="num">{count}</span></button>
      ))}</div> : null}
      <button type="button" className="btn primary" aria-disabled={failed || paused || !left || batch.length ? "true" : "false"} onClick={unless(failed || paused || !left || batch.length, () => pickAll(section.id))}>Pick all recommended<span className="num">{left}</span></button></div>
      {batch.length ? <p className="rbatch" role="status"><Icon name="check" size="s15" /><span>{batch.some((entry) => entry.sending) ? `Sending ${batch.length} picks…` : `Picking the recommended option on ${batch.length} ${batch.length === 1 ? "row" : "rows"} in ${section.title}`}</span>{batch.some((entry) => entry.sending) ? null : <button type="button" className="btn secondary" onClick={() => picks.undo(batch[0].row)}>{`Undo all ${batch.length}`}</button>}</p> : null}</>
  );
});

// An agent's comment is markdown. A person's shows as typed, since GFM would read `__init__.py` as bold.
const Entry = ({ comment }) => <li><p className="rwho"><b>{comment.author}</b>{comment.when ? <> <span>{comment.when}</span></> : null}</p>{comment.author === "agent" ? <div className="rsay"><Markdown text={comment.text} /></div> : <p className="rsay typed"><Linked text={comment.text} /></p>}</li>;

// What the thread was written on, and whether that part reads the same now.
const WAS = { changed: "Written on an earlier version of this part.", gone: "This part is no longer in the report." };

const Thread = memo(function Thread({ row, thread, off, closed }) {
  const disabled = off ? "true" : "false";
  const verb = (action) => unless(off, () => remark(row.id, `/api/reports/${action}`, { comment: thread.id }));
  if (thread.resolved) {
    return <p className="note rresolved"><Icon name="check" size="s15" /><span>{`Resolved: ${thread.text}`}</span><button type="button" id={`reopen-${thread.id}`} className="ghost" aria-disabled={disabled} onClick={verb("reopen")}>Reopen</button></p>;
  }
  return (
    <div className="rthread" aria-label={`Thread ${thread.id}`} data-thread={thread.id}>{thread.quote ? <p className="rquote">{thread.quote}</p> : null}
      {WAS[thread.part] ? <p className="rwas">{WAS[thread.part]}</p> : null}<ol><Entry comment={thread} />{thread.replies.map((reply) => <Entry key={reply.id} comment={reply} />)}</ol><Waiting thread={thread} />
      <p className="racts">{closed ? null : <button type="button" id={`reply-${thread.id}`} className="ghost" aria-disabled={disabled} onClick={unless(off, () => compose(row.id, thread.id))}>Reply</button>}<button type="button" id={`resolve-${thread.id}`} className="ghost" aria-disabled={disabled} onClick={verb("resolve")}>Resolve</button></p></div>
  );
});

// Reply opens a field under its thread. A reply goes at once, on its own, in the mode and out of it.
const Compose = memo(function Compose({ open, failed, remarking, to }) {
  if (!open) return null;
  const submit = (event) => {
    event.preventDefault();
    submitReply();
  };
  return (
    <form className="writeform rcompose" onSubmit={submit}><p className="note">{`Replying in thread ${open.replyTo}`}</p>
      <label className="sr" htmlFor="report-reply">Reply in this thread</label>
      {/* Opening the field puts the caret in it; a refresh keeps the element, so the caret stays. */}
      {/* oxlint-disable-next-line jsx-a11y/no-autofocus */}
      <textarea id="report-reply" name="text" rows="2" autoFocus placeholder="Reply in this thread" value={open.text} onKeyDown={sendKey} onChange={(event) => set({ compose: { ...page.get().compose, text: event.target.value } })} />
      <p className="racts"><span className="rhint">{`Goes to ${to} now, on its own.`}</span><button type="button" className="btn secondary" onClick={() => set({ compose: null })}>Cancel</button><button type="submit" className="btn primary" {...SEND_KEY} aria-disabled={failed || remarking ? "true" : "false"}>Reply<SendKbd /></button></p></form>
  );
});

// A part's threads fold behind their count; an open reply field keeps them open.
const Threads = memo(function Threads({ row, held, failed, task, to, closed, named }) {
  const open = held.compose?.row === row.id && held.compose.task === task ? held.compose : null;
  const count = row.threads.length;
  if (!count) return null;
  return (
    <details className="rthreads" open={open ? true : undefined}><summary><Icon name="message-text" size="s15" />{`${count} ${count === 1 ? "comment" : "comments"}${named ? ` on ${named}` : ""}`}</summary>
      {row.threads.map((thread) => <Thread key={thread.id} row={row} thread={thread} off={failed || held.remarking} closed={closed} />)}<Compose open={open} failed={failed} remarking={held.remarking} to={to} /></details>
  );
});

// A short name of a part in a block, for the count of its threads.
const nameOf = (part) => (part.quote.length > 48 ? `${part.quote.slice(0, 47)}…` : part.quote);

/** The draft, the note and the threads of a part of the headline or a block, under it. */
const Slot = memo(function Slot({ part, near, held, failed, task, to, closed }) {
  const notice = held.notices.get(part.id);
  return (
    <><PartDraft row={part} to={to} closed={Boolean(closed)} near={near} />
      {notice ? <p className="warnline" role="status">{notice}</p> : null}
      <Threads row={part} held={held} failed={failed} task={task} to={to} closed={closed} named={nameOf(part)} /></>
  );
});

/** The threads whose part the report no longer shows, under its head, each with its quote. */
const Gone = memo(function Gone({ threads, held, failed, task, to, closed }) {
  if (!threads.length) return null;
  const notice = held.notices.get(GONE);
  return (
    <div className="rnote rgonethreads"><Icon name="message-text" size="s15" /><div><p>{threads.length === 1 ? "1 thread is on a part this report no longer shows." : `${threads.length} threads are on parts this report no longer shows.`}</p>
      {notice ? <p className="warnline" role="status">{notice}</p> : null}
      <Threads row={{ id: GONE, threads }} held={held} failed={failed} task={task} to={to} closed={closed} /></div></div>
  );
});

const Row = memo(function Row({ row, held, failed, task, mode, number, to, closed }) {
  const facts = [row.meta, row.owner].filter(Boolean);
  const notice = held.notices.get(row.id);
  return (
    <li className={number ? "rrow has" : "rrow"} id={focusId("row", row.id)}>
      <div className="rmain"><Part row={row} number={number} />
        <div className="rl1">{row.tile ? <Tile state={row.tile} size="sm" /> : null}{row.key ? <span className="mono"><Linked text={row.key} /></span> : null}<div className="rtext"><Markdown text={row.text} inline /></div>{row.fresh ? <span className="tag rnew">New</span> : null}</div>
        {facts.length || row.time ? <p className="rl2">{facts.map((fact) => <span key={fact} className={fact === row.meta ? "rmeta" : undefined} title={fact === row.meta ? fact : undefined}>{fact}</span>)}{row.time ? <span>{row.time}</span> : null}</p> : null}</div>
      {row.pick ? <Pick row={row} mine={held.pending.get(row.id)} changing={held.changing} failed={failed} commenting={mode} /> : null}
      {notice ? <p className="warnline" role="status">{notice}</p> : null}
      <PartDraft row={row} to={to} closed={Boolean(closed)} />
      <Threads row={row} held={held} failed={failed} task={task} to={to} closed={closed} /></li>
  );
});

/** Every thread of the report by its id. */
const threadsOf = (rows) => new Map([...rows.values()].flatMap((row) => row.threads.map((thread) => [thread.id, thread])));

/** Who wrote a report no abbot wrote: its schedule or trigger and its workflow, with no talk to open. */
const WrittenBy = memo(function WrittenBy({ writer, task }) {
  const by = writerOf(writer);
  if (!by || by.abbot) return null;
  const workflow = by.workflow ? <>, with the workflow <code>{by.workflow}</code></> : null;
  let who = <>The trigger <code>{by.trigger}</code> wrote this{workflow}</>;
  if (by.hand) who = <>A request by hand wrote this{workflow}</>;
  else if (by.source === "schedule") who = <>A schedule wrote this: <code>{by.trigger}</code>{workflow}</>;
  return <p className="rwriter"><span className="stile" aria-hidden="true"><Icon name="clock" size="s15" /></span><span>{who}. No abbot, so no talk about it. <a href={task}>Open its task</a></span></p>;
});

// Ask NAME: the abbot that wrote the report, on its page with the report beside its talk, or its
// talk with a way back to the report where the talk has no room beside it. None without an abbot.
function useAsk(report, ask) {
  const beside = useBeside();
  const abbot = report.writer?.abbot;
  if (ask !== undefined || !abbot?.id) return ask ?? null;
  const page = `/abbots/${encodeURIComponent(abbot.id)}`;
  const task = encodeURIComponent(report.task);
  return { href: beside ? `${page}?report=${task}` : `${page}?reading=${task}#talk`, name: abbot.name || abbot.id };
}

/** Ask NAME, with the abbot's face, to its talk. */
export const AskLink = memo(function AskLink({ ask }) {
  return <a className="btn secondary rask" data-action="ask-abbot" aria-keyshortcuts="A" href={ask.href}><Face name={ask.name} path={ask.avatar} size="s" /><span>{`Ask ${ask.name}`}</span></a>;
});

/** The toolbar's Compare: this report against the one before it in its series, or the one after. */
const CompareLink = memo(function CompareLink({ report }) {
  const against = againstOf(report);
  if (against == null) {
    return <span className="btn secondary rcmp" role="link" aria-disabled="true" title="The only report of its series here" data-action="compare"><Icon name="compare" size="s15" /><span>Compare</span></span>;
  }
  return <a className="btn secondary rcmp" href={compareHref(report.task, against)} data-action="compare" aria-keyshortcuts="Shift+C"><Icon name="compare" size="s15" /><span>Compare</span></a>;
});

/** Beside the sections on a wide report: what changed since the report before, and the series' last reports. */
const SeriesRail = memo(function SeriesRail({ report, changed }) {
  const { data: reports } = useReports();
  const today = dayText(new Date(useMinute() * 60000));
  const days = seriesDays(reports, report.series, today);
  if (!changed?.words && days.length < 2) return null;
  return (
    <aside className="rrest" aria-label="This report's series">
      {changed?.words ? <section><h2 className="rsh">{`Since ${changed.day ?? "the report before"}`}</h2>
        <ul className="rcounts"><li><span className="num">{changed.fresh}</span>new</li><li><span className="num">{changed.gone}</span>gone</li><li><span className="num">{changed.kept}</span>still here</li></ul>
        <a href={compareHref(report.task, changed.with)}>Compare the two</a></section> : null}
      {days.length > 1 ? <section><h2 className="rsh">This series</h2>
        <ol className="sdays" aria-label="Its last reports">{days.map((day) => {
          const on = day.task === String(report.task);
          return <li key={day.task}><a href={`/reports/${encodeURIComponent(day.task)}`} aria-current={on ? "true" : undefined}><span>{day.weekday}</span> <b className="num">{day.date}</b><span className="visually-hidden">{` ${day.rest}`}</span></a></li>;
        })}</ol></section> : null}
    </aside>
  );
});

const Report = memo(function Report({ read, tasks, ask: given }) {
  const held = useStore(page);
  const { mode, drafts } = useStore(commenting);
  const failed = Boolean(useStore(session).failed);
  const now = useMinute() * 60000;
  const scroller = useRef(null);
  const strip = useRef(null);
  const [lit, setLit] = useState(0);
  const model = dossier(read, { now, query: held.query ?? "", filters: held.filters });
  const count = model.sections.length;
  // The chip of the section in view.
  useEffect(() => {
    const element = scroller.current;
    if (!element || !count) return undefined;
    const light = () => {
      const sections = [...element.querySelectorAll(".sect")];
      const top = element.getBoundingClientRect().top - element.scrollTop;
      const tops = sections.map((section) => section.getBoundingClientRect().top - top);
      // A chip lands its section under the chip bar, at the section's scroll-margin-top.
      const bar = sections.length ? parseFloat(getComputedStyle(sections[0]).scrollMarginTop) || 0 : 0;
      const at = sectionInView({ tops, scrollTop: element.scrollTop, height: element.clientHeight, scrollHeight: element.scrollHeight, bar });
      if (at >= 0) setLit(at);
    };
    element.addEventListener("scroll", light, { passive: true });
    light();
    return () => element.removeEventListener("scroll", light);
  }, [count]);
  // On a phone the chips scroll sideways: the lit one stays in view.
  useEffect(() => {
    const chips = strip.current;
    const chip = chips?.children[lit];
    if (chip && chips.scrollWidth > chips.clientWidth) chips.scrollLeft = chip.offsetLeft - (chips.clientWidth - chip.offsetWidth) / 2;
  }, [lit]);
  const { agreed, total, label } = model.progress;
  const task = tasks?.find((each) => each.id === model.task);
  // Another runner's report links to its task's page there, which the key names.
  const { runner, key, cut } = read.report;
  const name = runner || task ? taskLabel(runner ? key : task.key) : `task ${model.task}`;
  // Every row of the report, whatever the search and chips show: a draft whose row is not here is gone.
  const rows = useMemo(() => new Map(everyPart(dossier(read, { now: 0 })).map((row) => [row.id, row])), [read]);
  const { closed, abbot, to } = readerOf(read.report, runner ? undefined : task?.state);
  const taskLink = runner ? taskHref(null, key, runner) : `/tasks/${model.task}`;
  const sending = useMemo(() => ({ task: String(model.task), revision: read.report.revision, rows, to, runner: runner ?? null }), [model.task, read.report.revision, rows, to, runner]);
  const threads = useMemo(() => threadsOf(rows), [rows]);
  useReaderKeys({ closed, offline: failed, report: sending });
  useOtherTab([draftsKey(sending.task)], readDrafts);
  // Another report opens at its top, with its own drafts.
  useLayoutEffect(() => {
    showReport(String(model.task));
    scroller.current?.scrollTo({ top: 0 });
  }, [model.task]);
  // A report written again moves each draft on a row without an id to the row that reads as its quote.
  useLayoutEffect(() => placeAll(rows), [rows, drafts]);
  const numbers = new Map(drafts.map((draft, at) => [draft.row, at + 1]));
  const slot = (parts, near) => parts.map((part) => <Slot key={part.id} part={part} near={near?.(part)} held={held} failed={failed} task={model.task} to={to} closed={closed} />);
  const { greeting, headline } = model;
  const ask = useAsk(read.report, given);
  return (
    <Panel label="Report" kind={mode ? "report commenting" : "report"}>
      <div className="rbar"><span className="rdate">{model.date}</span><span className="sp" />
        {model.views[1].count ? <button type="button" className="btn secondary" onClick={() => reachNextPick(model)}>Next pick</button> : null}
        <button type="button" className="iconbtn" data-search-toggle="" aria-label="Search this report" aria-keyshortcuts="/" aria-pressed={held.query == null ? "false" : "true"} onClick={() => set({ query: held.query == null ? "" : null })}><Icon name="search" size="s20" /></button>
        <CompareLink report={read.report} />
        {ask ? <AskLink ask={ask} /> : null}
        <CommentButton closed={closed} /></div>
      {held.query == null ? null : (
        <div className="rsearch"><label className="sr" htmlFor="report-query">Search this report</label>
          {/* oxlint-disable-next-line jsx-a11y/no-autofocus */}
          <input id="report-query" type="search" data-search="" placeholder="Search this report" value={held.query} autoComplete="off" autoFocus onChange={(event) => set({ query: event.target.value })} />
          {model.found == null ? null : <span className="num" role="status">{`${model.found} found`}</span>}</div>
      )}
      <Band to={to} abbot={abbot} offline={failed} /><LiveBar threads={threads} />
      <div className="scroll" data-sections="" ref={scroller}>
        <header className="rhead"><WrittenBy writer={read.report.writer} task={taskLink} />{headline.text === greeting ? null : <p className="rgreet">{greeting}</p>}<Headline part={headline} numbers={numbers} slot={slot} /><p className="meta"><a className="mono" href={taskLink} title={`task ${model.task}`}>{name}</a>{`. ${model.since}`}</p>
          {model.changed?.words ? <p className="rsince"><a href={compareHref(model.task, model.changed.with)}>{model.changed.words}</a></p> : null}
          {held.flash ? <p className="warnline" role="status">{held.flash}</p> : null}
          {total ? <p className="prog"><progress max={total} value={agreed} aria-label="Picks agreed" /><span className="num">{label}</span></p> : null}<LinkCards links={read.report.links} /><Notes closed={closed} abbot={abbot} task={taskLink} rows={rows} />
          <Gone threads={model.gone} held={held} failed={failed} task={model.task} to={to} closed={closed} /></header>
        <div className="rbody"><div className="rrail"><nav className="jump" aria-label="Sections" ref={strip}>{model.sections.map((section, i) => <a key={section.id} href={`#report-${i}`} aria-current={i === lit ? "true" : "false"}>{section.title}<span className="num">{section.count}</span></a>)}</nav>
          <SeriesRail report={read.report} changed={model.changed} /></div>
          <div>{cut ? <p className="empty">{`This report is ${Math.ceil(cut / 1024)} KB, more than the log carries, so its sections are only on runner ${runner}.`}</p> : null}
            {model.found === 0 ? <p className="empty">{`Nothing in this report holds “${held.query.trim()}”.`}</p> : null}
            {model.sections.map((section, i) => (
              <section key={section.id} className="sect" id={`report-${i}`} aria-labelledby={`report-${i}-title`}>
                <h2 className="sh" id={`report-${i}-title`}>{section.title}<span className="meta num">{section.count}</span>{section.note ? <span className="meta rnewcount">{section.note}</span> : null}</h2>
                {section.block ? <Block section={section} numbers={numbers} slot={slot} /> : <><Filter section={section} pending={held.pending} failed={failed} paused={mode} />
                  <ol className="rrows">{section.rows.map((row) => <Row key={row.id} row={row} held={held} failed={failed} task={model.task} mode={mode} number={numbers.get(row.id) ?? 0} to={to} closed={closed} />)}</ol></>}</section>
            ))}</div><Side rows={rows} /></div></div>
      <Dock report={sending} offline={failed} /><Sheets report={sending} rows={rows} offline={failed} /><Said />
    </Panel>
  );
});

/**
 * The report of task `id`, a number here or `<runner>:<number>`, in the reader. `ask` is the
 * toolbar's Ask: left out, it asks the report's abbot; null, there is none. `auto` is true when the
 * reader opened it with no word from the person, so it is read only once they act in it.
 */
export const Reader = memo(function Reader({ id, ask, auto = false }) {
  const wanted = useStore(asked);
  const { data: read, error } = useReport({ ...wanted, reportShown: id });
  useReadMark(id, read?.report, auto);
  const tasks = useTasks().data?.tasks;
  // The writes find the report on screen by the asked report.
  useEffect(() => {
    askFor({ reportShown: id });
    reached = null;
    set({ changing: null });
  }, [id]);
  useEffect(() => {
    if (read !== undefined) accept(read);
  }, [read]);
  // A pick still waiting out its Undo does not go once its page is left, nor do comments: they stay drafts.
  useEffect(() => () => {
    picks.cancel();
    leaveReport();
  }, []);
  // `read` is undefined until the first read lands, and null once it found no report.
  if (read) return <Report read={read} tasks={tasks} ask={ask} />;
  if (read === null) return <Panel label="Report"><p className="empty">No report has this address. <a href="/reports">See every report</a>.</p></Panel>;
  return <Panel label="Report"><PageState what="the report" error={error} /></Panel>;
});

const heldOf = (href) => {
  const query = new URLSearchParams(searchOf(href));
  return { day: query.get("day"), week: query.get("week"), by: query.get("by"), show: query.get("show") };
};

/**
 * The tasks of every report the Unread filter listed since it was turned on, so a report read
 * meanwhile keeps its row until the person leaves the list or the filter.
 */
function useKeptUnread(reports, on) {
  const [kept, setKept] = useState(null);
  const unread = (reports ?? []).filter((report) => !report.read_at).map((report) => String(report.task));
  const fresh = on && unread.some((task) => !kept?.has(task));
  if (fresh) setKept(new Set([...(kept ?? []), ...unread]));
  else if (!on && kept) setKept(null);
  return on ? kept : null;
}

/**
 * Reports (DESIGN.md, Reports): the shelf beside the reader. With no report, day, week, order or
 * filter named, the reader shows the day's edition, and on a phone the edition opens the shelf.
 * With one of them, the reader shows the report the address names, else the shelf's first.
 */
export const Reports = memo(function Reports() {
  const { size, href, at } = usePlace();
  const { data: reports, error } = useReports();
  const now = useMinute() * 60000;
  const { day, week, by, show } = heldOf(href);
  const kept = useKeptUnread(reports, show === "unread");
  const shelf = useMemo(() => (reports ? shelfOf(reports, { now, day, week, by, show, kept }) : null), [reports, now, day, week, by, show, kept]);
  const held = useMemo(() => ({ day, week, by, show }), [day, week, by, show]);
  // The edition stands for the list as it is today: a day, a week, an order or a filter shows the list.
  const today = !day && !week && !by && !show;
  const compact = size === "compact";
  const due = useReportsDue(today && !at.report);
  const dueRead = due.data ?? null;
  const loading = due.isPending && !due.isError;
  const edition = useMemo(() => (today && reports ? editionOf(reports, { now, due: dueRead, loading }) : null), [today, reports, now, dueRead, loading]);
  // With no report named, the reader keeps the one it opened while the address stays, though the list changes.
  const first = shelf?.first ?? null;
  const [opened, setOpened] = useState({ href, task: first });
  if (opened.href !== href || (opened.task == null && first != null)) setOpened({ href, task: first });
  const against = new URLSearchParams(searchOf(href)).get("against");
  if (compact && at.report && against) return <><BackTop href={`/reports/${encodeURIComponent(at.report)}`} label="Report" /><Compare report={at.report} against={against} /></>;
  if (compact && at.report) return <><BackTop href={`/reports${shelfQuery(held)}`} label="Reports" /><Reader id={at.report} /></>;
  if (compact) return <Shelf compact shelf={shelf} error={error} held={held} path={pathOf(href)} edition={edition} />;
  const editing = Boolean(edition) && at.report == null;
  const shown = editing ? null : at.report ?? (opened.href === href && opened.task != null ? opened.task : first);
  let reader = editing ? <Edition edition={edition} /> : shown == null ? <Panel label="Report" /> : <Reader id={String(shown)} auto={at.report == null} />;
  if (at.report && against) reader = <Compare report={at.report} against={against} />;
  return (
    <div className="reports"><Shelf shelf={shelf} error={error} current={shown} held={held} path={pathOf(href)} edition={edition} editing={editing} />
      <div className="rread">{reader}</div></div>
  );
});

/** The row after or before the report shown when no row is it, as a filter left it out: by each report's place newest first. */
function besideShown(rows, later) {
  const from = Number(document.querySelector(".shelf")?.dataset.rank);
  const rank = (row) => Number(row.dataset.rank);
  if (!Number.isFinite(from)) return rows[0];
  return later ? rows.find((row) => rank(row) > from) ?? rows.at(-1) : rows.findLast((row) => rank(row) < from) ?? rows[0];
}

/**
 * J and K open the shelf's next and previous report, and [ and ] show its earlier and later week.
 * A asks the report's abbot: its talk, or the message box when the talk sits beside the report.
 * Shift C opens Compare, and closes it.
 */
export function reportsKey(event) {
  if (event.key === "C" && !event.ctrlKey && !event.metaKey && !event.altKey) {
    const link = document.querySelector("[data-action='compare']");
    if (link?.getAttribute("href")) go(link.getAttribute("href"));
    return Boolean(link);
  }
  if (commentKey(event)) return true;
  if (event.key === "a" || event.key === "A") {
    const ask = document.querySelector("[data-action='ask-abbot']");
    const box = document.querySelector(".v-report.talking #abbot-say");
    if (ask) ask.click();
    else if (box) {
      event.preventDefault();
      box.focus();
    }
    return Boolean(ask || box);
  }
  if (where(location.pathname).here !== "reports") return false;
  if (event.key === "[" || event.key === "]") {
    const link = document.querySelector(`.wstrip [data-step="${event.key === "[" ? "earlier" : "later"}"]`);
    if (link) go(link.getAttribute("href"));
    return Boolean(link);
  }
  const rows = event.key === "j" || event.key === "k" ? [...document.querySelectorAll(".shelf .srow")] : [];
  if (!rows.length) return false;
  const at = rows.findIndex((row) => row.getAttribute("aria-current") === "page");
  const next = at < 0 ? besideShown(rows, event.key === "j") : rows[event.key === "j" ? Math.min(rows.length - 1, at + 1) : Math.max(0, at - 1)];
  if (next !== rows[at]) go(next.getAttribute("href"));
  return true;
}
