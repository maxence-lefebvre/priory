// The Desk (DESIGN.md, Desk): the deck of the person's turns, one card at a time, the first one
// first, and what comes next. Its lists show every turn and the asks by state; a quiet Desk says what
// runs. A wide screen draws the list beside the card. The deck never moves by itself: only the
// person's own act or answer moves it, and a new turn above says it is there.
import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { answeredBy, askHeading, cardOptions, dismissable, heldOf, routedNote, runnerOf, sentNote, snoozeShortcut } from "../asks.js";
import { asked, cache, deskShownAt, refresh } from "../data.js";
import { autopilotView, batchParts, cardAfter, cardHref, cardIn, cardKey, commentWords, deckOf, deskBanners, noteView, onRoom, plural, quietWords, stoppedView, taskRepo } from "../desk.js";
import { searchOf, where } from "../frame.js";
import { role } from "../icons.js";
import { go, history, hrefOf } from "../router.js";
import { post, refuse, session, writeRefusal } from "../session.js";
import { store } from "../store.js";
import { reviewHref, reviewable } from "../review.js";
import { taskLabel } from "../tasks.js";
import { ago, clock, today } from "../times.js";
import { openAdd } from "../components/AddSheet.jsx";
import { openKeys } from "../components/KeysSheet.jsx";
import { Connection } from "../components/Frame.jsx";
import { Icon, Tile } from "../components/Icon.jsx";
import { Markdown } from "../components/Md.jsx";
import { MenuButton } from "../components/MenuButton.jsx";
import { PageState, readError } from "../components/PageState.jsx";
import { SearchButton } from "../components/SearchButton.jsx";
import { Linked, Time } from "../components/Text.jsx";
import { RunningListRow } from "../components/TaskRows.jsx";
import { useDesk, useQueue, useStore, useTask, useTasks, useViews } from "../hooks/useData.js";
import { useHistory } from "../hooks/useHistory.js";
import { useKeptFocus } from "../hooks/useKeptFocus.js";
import { useKeptScroll } from "../hooks/useKeptScroll.js";
import { useMinute } from "../hooks/useScreen.js";
import { AskNotice, CardOptions, Command, HeldAnswer, SHOWN_MS, SentLine, heldDue, answers, dismiss, goKeepingFocus, snooze, useAsksList, useListSearch, useShownGuard, writeAnswer } from "./Asks.jsx";
import { ItemKey, TodoText, askOfItem, itemActs, itemTile, stoppedKind, turnTitle } from "./DeskActs.jsx";
import { DeskLists, listOf, turnsWords } from "./DeskLists.jsx";
import { UnroutedRows } from "./Inbox.jsx";
import { usePlace } from "./place.js";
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
  const results = [desk, asks, queue, tasks];
  if (results.some((result) => !result.data)) return { results };
  return { results, data: { desk: desk.data, listing: asks.data, queue: queue.data, tasks: tasks.data.tasks } };
}

// What the deck holds beyond the reads: the keys each card first saw above it, the last copy of
// each card, so one that leaves stays drawn until the person moves on, each item's last refused
// Later, and what the card after a put-off one says about it.
// The Work groups the quiet Desk opens: what runs, the room of the queue, and what waits on the world.
const WORK = { running: "/work?group=agents", queue: "/work?group=room", asleep: "/work?group=world" };
const deck = store({ notices: new Map(), said: null });
// The asks this tab sent an answer to from a card, by id, until it stored or their card shows again:
// one whose answer failed after the person moved on says so above the card they are on.
const tried = new Map();
const known = new Map();
const kept = new Map();

// A card the deck never drew, such as a notification's for an ask answered meanwhile, from the asks listing.
function listedItem(key, byId) {
  const ask = key.startsWith("ask:") ? byId.get(key.slice(4)) : null;
  return ask ? { kind: "ask", id: ask.id, task: ask.task ?? null, key: ask.key, step: ask.step, since: ask.since, what: ask.question, question: ask.question } : null;
}

/** The card key the address names: null when it names none, "" for none on purpose. */
const cardOf = (search) => new URLSearchParams(search).get("card");
const shownCard = () => cardOf(new URL(hrefOf(history.location), "http://here").search);

/**
 * Moves the deck on from `key` after the person's own act on it, to the turn after it in `order`,
 * the keys the deck showed: only while its card is still on screen, so a late reply moves nothing.
 */
export function moveOn(key, order) {
  if (shownCard() !== key) return;
  // The focus was on the card that leaves: the next card's title, or the quiet Desk's, takes it.
  titleFocus = true;
  go(cardHref(cardAfter(order, key) ?? ""));
}
let titleFocus = false;

// The title of the card or quiet Desk the person's own act moved to takes the focus, once.
function useTitleFocus() {
  useLayoutEffect(() => {
    if (!titleFocus) return;
    titleFocus = false;
    document.querySelector(".deck #card-q, .deck .dhero")?.focus({ preventScroll: true });
  }, []);
}

// The time a draw compares snoozes with; useMinute draws the card again each minute.
const now = () => Date.now();

// What the card after a put-off one says about it, while the person stays on that card.
function putOff(key, order, text) {
  if (shownCard() === key) deck.set({ ...deck.get(), said: { on: cardAfter(order, key) ?? "", text } });
  moveOn(key, order);
}

// Later on an item: the ask's 1 h snooze, or a stopped task's.
const SNOOZES = ["blocked", "failed", "prompt"];
async function later(item, ask, order, title) {
  const key = cardKey(item);
  const back = `Later: ${title} is back in 1 h, at ${clock(new Date(Date.now() + 3_600_000).toISOString())}.`;
  if (ask) {
    if (await snooze(ask, { for: "1h" })) putOff(key, order, back);
    return;
  }
  const { status, body } = await post("/api/snooze", { kind: item.kind, id: item.id, for: "1h" }).catch(() => ({ status: 0, body: {} }));
  if (status === 401) return refuse();
  deck.set({ ...deck.get(), notices: new Map(deck.get().notices).set(key, status === 200 ? null : writeRefusal(status, body)) });
  if (status !== 200) return;
  await refresh();
  putOff(key, order, back);
}

// Autopilot's off (DESIGN.md, Desk): the window it turned off, whether it is in flight, why no other
// runner was told, and why the last one did not go.
const pilot = store({ window: null, sending: false, untold: null, notice: null });

async function turnOff(window) {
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

/** A quiet Desk (DESIGN.md, Desk): what runs, what comes next and what happened since the person looked. */
const Quiet = memo(function Quiet({ data, waiting, phone }) {
  const { desk, queue, tasks, listing } = data;
  const words = quietWords(tasks, listing.asks);
  const running = queue.running ?? [];
  const Heading = phone ? "h1" : "h2";
  useTitleFocus();
  return (
    <div className="dquiet">
      <Heading className="dhero" tabIndex={-1}>{waiting ? `${plural(waiting.length, "turn waits", "turns wait")} on you now.` : "Nothing waits on you."}</Heading>
      {waiting ? <p className="newturn" role="status"><span>{`First: ${turnTitle(waiting[0], null, tasks)}`}</span><a href={cardHref(cardKey(waiting[0]))}>Show it</a></p> : null}
      <p className="dline">{[words.elsewhere, words.last ? `Your last answer went out ${ago(words.last)}.` : null].filter(Boolean).join(" ")}</p>
      <button type="button" className="btn primary add" data-action="add-open" aria-haspopup="dialog" onClick={openAdd}><Icon name="plus" size="s15" />Add a task</button>
      <section className="dsec" aria-labelledby="agents"><h2 className="gh" id="agents">With agents<span className="count">{plural(running.length, "running", "running")}</span></h2>
        {running.length ? running.slice(0, 3).map((run) => <RunningListRow key={`${run.runner ?? ""}${run.id}`} run={run} />) : <p className="empty">No run is live.</p>}
        <p className="dline"><a href={WORK.running}>Open what runs</a></p></section>
      <UpNext upNext={queue.up_next} />
      <SinceLooked />
      {desk.counts?.asleep ? <p className="dline"><a href={WORK.asleep}>{`${plural(desk.counts.asleep, "task")} asleep on waits`}</a></p> : null}
    </div>
  );
});

// A card's line of context: the task key, step, runner and how long it waits.
const Context = ({ item, ask }) => (
  <p className="ctx"><ItemKey item={item} />{item.step ? <span>{item.step}</span> : null}{runnerOf(ask) ? <span>{`on ${runnerOf(ask)}`}</span> : null}{item.lane ? <span>{item.lane}</span> : null}{item.since ? <span>waits <Time iso={item.since} /></span> : null}{ask?.revision > 1 ? <span>{`revision ${ask.revision}`}</span> : null}</p>
);

// A stopped task's card: why it stopped, when, the last lines it left or its last result, and what its act does.
const StoppedBody = memo(function StoppedBody({ item, tasks, repo, title }) {
  const reason = tasks.find((each) => each.id === item.task)?.reason ?? item.what;
  const view = stoppedView(useTask(item.task).data, item.kind);
  return (
    <>
      {reason === title ? null : <p className="dline t-danger"><Linked text={reason} repo={repo} /></p>}
      <p className="dline t2">{`${item.kind === "blocked" ? "Blocked" : "Failed"} `}<Time iso={item.since} text={ago(item.since)} />{item.step ? ` at ${item.step}.` : "."}</p>
      {view.tail ? <figure className="tailfig"><figcaption>{`The last lines of ${view.tailOf}`}</figcaption><pre className="tail">{view.tail}</pre></figure> : null}
      {view.result ? <figure className="tailfig"><figcaption>Its last result</figcaption><div className="note-body"><Markdown text={view.result} repo={repo} /></div></figure> : null}
      <p className="fact"><Icon name="rotate-ccw" size="s15" /><span>{view.act}</span></p>
    </>
  );
});

// What an item that is not an ask rests on, under its title, each thing once.
const ItemBody = memo(function ItemBody({ item, tasks, title }) {
  const repo = taskRepo(tasks, item.task);
  if (item.kind === "report") return <div className="note-body"><Markdown text={noteView(item).text} repo={repo} /></div>;
  if (item.kind === "unrouted") return <UnroutedRows />;
  if (item.kind === "comment") {
    const words = commentWords(item.what);
    return <>{words.line ? <p className="dline">{words.line}{words.url ? <>{" "}<a href={words.url}>Open the comment</a></> : null}</p> : null}<UnroutedRows task={item.task} /></>;
  }
  if (stoppedKind(item)) return <StoppedBody item={item} tasks={tasks} repo={repo} title={title} />;
  if (item.kind === "memories") return <><p className="dline">{(item.candidates || []).map((candidate) => candidate.name).join(", ")}</p><p className="dline">Accept or drop each before other tasks get it.</p></>;
  const { line, next } = item.kind === "batch" ? batchParts(item.what) : { line: item.what, next: null };
  const why = item.turn?.why && ![item.what, title].includes(item.turn.why) ? item.turn.why : null;
  return <>{line === title ? null : <p className={`dline t-${role(itemTile(item))}`}><Linked text={line} repo={repo} /></p>}{next ? <p className="dline"><Linked text={next} repo={repo} /></p> : null}{why ? <p className="dline">{why}</p> : null}</>;
});

// The same words, but for case, spaces and the closing mark.
const same = (a, b) => String(a ?? "").trim().replace(/[.?!:]+$/, "").toLowerCase() === String(b ?? "").trim().replace(/[.?!:]+$/, "").toLowerCase();

// An ask's card under its title: the agent's words when they say more than the title, then the
// trade-off, what waits and the command its answer runs. No heading: the title is the question.
const CardWhy = memo(function CardWhy({ ask, title }) {
  const texts = [ask.question, ask.text].filter((text, at, all) => text && !same(text, title) && all.indexOf(text) === at);
  return (
    <div id="card-why">
      {sentNote(ask) ? <p className="sentline"><SentLine ask={ask} /></p> : null}
      {routedNote(ask) ? <p className="routednote"><Icon name="corner-down-right" size="s15" />{routedNote(ask)}</p> : null}
      {texts.map((text) => <Markdown key={text} text={text} repo={ask.repo} />)}
      {ask.tradeoff ? <p className="fact"><Icon name="scale" size="s15" /><span><b>Trade-off.</b>{` ${ask.tradeoff}`}</span></p> : null}
      {ask.what_waits ? <p className="fact"><Icon name="hourglass" size="s15" /><span><b>What waits.</b>{` ${ask.what_waits}`}</span></p> : null}
      {ask.command ? <Command ask={ask} owner={runnerOf(ask)} /> : null}
    </div>
  );
});

// The written answer of the card's ask: its draft stays with the ask, on the card or the ask's page.
const WriteForm = memo(function WriteForm({ ask, onSent }) {
  const { drafts, pending } = useStore(answers);
  const field = useRef(null);
  // The field and Send stay in view at the dock's end, also as the keyboard opens and shrinks it.
  useEffect(() => {
    const input = field.current;
    const form = input?.form;
    const box = form?.closest(".tdock");
    if (!box) return undefined;
    const keep = () => {
      const below = form.getBoundingClientRect().bottom - box.getBoundingClientRect().bottom;
      if (below > 0) box.scrollTop += below;
    };
    input.focus({ preventScroll: true });
    keep();
    const watch = new ResizeObserver(keep);
    watch.observe(box);
    return () => watch.disconnect();
  }, []);
  const draft = drafts.get(ask.id) || "";
  const submit = (event) => {
    event.preventDefault();
    const text = draft.trim();
    if (!text || answers.get().pending) return;
    tried.set(String(ask.id), ask);
    writeAnswer(ask, text).then((stored) => {
      if (!stored) return;
      tried.delete(String(ask.id));
      onSent();
    });
  };
  return (
    <form className="writeform" onSubmit={submit}><label className="sr" htmlFor="deck-draft">Your answer</label>
      <textarea id="deck-draft" ref={field} rows="3" value={draft} onChange={(event) => answers.set({ ...answers.get(), drafts: new Map(answers.get().drafts).set(ask.id, event.target.value) })} />
      <button type="submit" className="btn primary" aria-disabled={pending ? "true" : undefined} aria-busy={pending?.id === ask.id ? "true" : undefined}>{pending?.id === ask.id ? "Sending…" : "Send"}</button></form>
  );
});

// The card's More: a popover over the page, so no box cuts it off, which Esc and a tap outside
// close. It opens above its button, at its right edge, and closes as one of its acts is picked.
const MoreMenu = ({ children }) => {
  const button = useRef(null);
  const menu = useRef(null);
  useEffect(() => {
    const node = menu.current;
    if (!node) return undefined;
    const place = (event) => {
      if (event.newState !== "open" || !button.current) return;
      const box = button.current.getBoundingClientRect();
      node.style.right = `${Math.max(8, innerWidth - box.right)}px`;
      node.style.bottom = `${innerHeight - box.top + 4}px`;
    };
    const picked = (event) => {
      if (event.target.closest?.("button, a")) node.hidePopover?.();
    };
    node.addEventListener("beforetoggle", place);
    node.addEventListener("click", picked);
    return () => {
      node.removeEventListener("beforetoggle", place);
      node.removeEventListener("click", picked);
    };
  }, []);
  return (
    <>
      <button ref={button} type="button" className="ghost iconbtn" aria-label="More" popoverTarget="card-more"><Icon name="more" size="s20" /></button>
      <div ref={menu} id="card-more" popover="auto" className="cpick">{children}</div>
    </>
  );
};

// The card's second row: write an answer, Later, and the task or ask that holds the rest.
const CardMore = memo(function CardMore({ item, ask, order, title, writing, setWriting }) {
  const { failed } = useStore(session);
  const notice = useStore(deck).notices.get(cardKey(item));
  const snoozable = ask ? Boolean(snoozeShortcut(ask, now())) : SNOOZES.includes(item.kind);
  const key = cardKey(item);
  const own = ask ? (ask.task != null && !runnerOf(ask) ? ask.task : null) : item.task ?? null;
  const task = useTask(own, { enabled: own != null }).data;
  const ghost = (label, run, extra = {}) => <button type="button" className="ghost" aria-disabled={failed ? "true" : "false"} onClick={() => { if (!failed) run(); }} {...extra}>{label}</button>;
  const open = ask ? <a className="ghost" data-action="open-task" aria-keyshortcuts="T" href={ask.task != null && !runnerOf(ask) ? `/tasks/${ask.task}#ask-${ask.id}` : `/asks/${encodeURIComponent(ask.id)}`}>{ask.task != null && !runnerOf(ask) ? "Open task" : "Open ask"}</a>
    : item.kind === "memories" ? <a className="ghost" href="/menu/memories">Review</a>
      : item.task != null ? <a className="ghost" data-action="open-task" aria-keyshortcuts="T" href={`/tasks/${item.task}`}>Open task</a> : null;
  return (
    <>
      <div className="cmore">
        {ask && ask.state === "open" && !heldOf(ask) && !writing ? ghost("Write an answer", () => setWriting(true)) : null}
        {snoozable ? ghost("Later", () => later(item, ask, order, title), { "data-action": "later", "aria-label": "Later, back in 1 h", "aria-keyshortcuts": "L" }) : null}
        {reviewable(task) ? <a className="ghost" data-action="review" href={reviewHref(task.id)}>Review the diff</a> : null}
        {open}
        {ask && ask.state === "open" ? <MoreMenu>
          {snoozable ? <button type="button" onClick={() => snooze(ask, { tomorrow: 9 }).then((done) => done && putOff(key, order, `Snoozed: ${title} is back tomorrow at 09:00.`))}>Snooze until tomorrow 09:00</button> : null}
          {dismissable(ask) && !runnerOf(ask) ? <button type="button" onClick={() => dismiss(ask).then((done) => done && moveOn(key, order))}>Dismiss</button> : null}
          <a href={`/asks/${encodeURIComponent(ask.id)}`}>{`Open ask ${ask.id}: its history and a note`}</a></MoreMenu> : null}
      </div>
      {notice ? <p className="note acts-note" role="status">{notice}</p> : null}
    </>
  );
});

// An ask that left the deck: what became of it, and the turn after it.
const GoneWords = ({ item, ask, tasks }) => {
  if (ask?.state === "answered") return <><b>{`Answered: ${ask.answer}.`}</b>{` ${answeredBy(ask.answered_by) ? `By ${answeredBy(ask.answered_by)}` : "Answered"} ${ask.answered_at ? ago(ask.answered_at) : ""}.`}</>;
  if (ask?.state === "withdrawn") return <b>{`Withdrawn${ask.withdrawn_why ? `: ${ask.withdrawn_why}` : ""}.`}</b>;
  return <>{`This turn left the Desk${item ? `: ${turnTitle(item, ask, tasks)}` : ""}.`}</>;
};

/** One turn as a card: its context and question first, then its answer or acts under the thumb. */
const Card = memo(function Card({ item, ask, data, order, next, gone }) {
  useMinute();
  const { desk, tasks } = data;
  const key = cardKey(item);
  const [writing, setWriting] = useState(false);
  // A new card takes no tap and no key for SHOWN_MS: a double tap's second tap, or a key pressed
  // for the card before, presses nothing in its dock. The deck's keys press by click. The dock takes
  // the early tap itself, so it moves no focus off the title either.
  const takes = useShownGuard(key);
  useTitleFocus();
  const guard = (event) => {
    if (takes(event)) return;
    event.preventDefault();
    event.stopPropagation();
  };
  const moved = () => moveOn(key, order);
  const answered = (answeredAsk) => {
    tried.delete(String(answeredAsk.id));
    moved();
  };
  // Words being written stay to copy once the ask is answered elsewhere.
  const draft = useStore(answers).drafts.get(ask?.id)?.trim();
  const repo = ask?.repo || taskRepo(tasks, item.task);
  const quick = ask && cardOptions(ask);
  const title = turnTitle(item, ask, tasks);
  const dock = gone ? <><p className="gone"><span><GoneWords item={item} ask={ask} tasks={tasks} /></span>{next ? <a className="btn primary" href={cardHref(cardKey(next))}>Next turn</a> : null}</p>
    {draft ? <div className="keptdraft"><label htmlFor="deck-kept">Your words were not sent. Copy them from here:</label><textarea id="deck-kept" readOnly rows="3" value={draft} /></div> : null}</>
    : ask ? <>{quick ? <CardOptions key={`${ask.id}:${ask.revision}`} ask={ask} hold notice={false} label={`Options for ${askHeading(ask)}`} onSend={(sent) => tried.set(String(sent.id), sent)} onAnswered={answered} /> : <a className="btn primary" href={`/asks/${encodeURIComponent(ask.id)}`}>Answer…</a>}
      {writing ? <WriteForm ask={ask} onSent={moved} /> : null}</>
      : itemActs(item, desk.revision, "card-", moved);
  return (
    <article className="card" aria-labelledby="card-q">
      <div className="scroll" data-sections>
        <Context item={item} ask={ask} />
        <h2 className="q" id="card-q" tabIndex={-1}>{item.kind === "todo" ? <TodoText item={item} /> : <Linked text={title} repo={repo} />}</h2>
        {ask ? <CardWhy ask={ask} title={title} /> : <ItemBody item={item} tasks={tasks} title={title} />}
        {next && !gone ? <p className="then"><span>Then</span><Tile state={itemTile(next)} size="sm" /><span>{turnTitle(next, null, tasks)}</span></p> : null}
      </div>
      <div className="tdock" onClickCapture={guard} onMouseDownCapture={guard}>{dock}{ask && !gone ? (quick ? <AskNotice id={ask.id} /> : <HeldAnswer ask={ask} />) : null}{gone ? null : <CardMore item={item} ask={ask} order={order} title={title} writing={writing} setWriting={setWriting} />}</div>
    </article>
  );
});

// The deck's head: whose turn, the card's place, a step back or on, and the turn strip.
const Head = memo(function Head({ deckList, at, phone, Heading }) {
  const previous = at > 0 ? deckList[at - 1] : null;
  const next = at >= 0 ? deckList[at + 1] : null;
  const link = (to, label, name) => (to ? <a className="iconbtn" href={cardHref(cardKey(to))} aria-label={label}><Icon name={name} size="s20" /></a> : <span className="iconbtn" role="link" aria-disabled="true" aria-label={label}><Icon name={name} size="s20" /></span>);
  return (
    <div className="dhead">
      <Heading tabIndex={-1}>Your turn<span className="pos num">{at >= 0 ? `${at + 1} of ${deckList.length}` : plural(deckList.length, "turn")}</span></Heading>
      {link(previous, "Previous turn", "chevron-left")}{link(next, "Next turn", "chevron-right")}
      {phone ? <a className="all" href="/?list=yours">{`All ${deckList.length}`}<Icon name="chevron-right" size="s15" /></a> : null}
      <ol className="tstrip" aria-hidden="true">{deckList.map((item, index) => <li key={cardKey(item)} className={`${index === at ? "on" : ""}${item.priority === "alarm" ? " alarm" : ""}`} />)}</ol>
    </div>
  );
});

/** The card the address names in the deck, with the strip of a held answer and the turns that came in above it. */
const Deck = memo(function Deck({ data, phone }) {
  const { href } = usePlace();
  const deckList = deckOf(data.desk, data.listing.asks);
  const key = cardOf(searchOf(href)) ?? "";
  if (!known.has(key)) known.set(key, new Set(deckList.map(cardKey)));
  const shown = cardIn(deckList, key, known.get(key));
  if (shown.item) kept.set(key, shown.item);
  const byId = new Map(data.listing.asks.map((ask) => [String(ask.id), ask]));
  const item = shown.item ?? kept.get(key) ?? listedItem(key, byId);
  const askOf = (each) => (each?.kind === "ask" ? byId.get(String(each.id)) ?? askOfItem(each, shown.gone ? "gone" : "open") : null);
  const { said } = useStore(deck);
  const { notices } = useStore(answers);
  // Every answer held on another ask, soonest to send first: this tab's, and any the listing shows
  // held, as after a reload or in a second tab. Each keeps its own Undo.
  const shownAsk = item?.kind === "ask" ? String(item.id) : null;
  const heldAsks = data.listing.asks.filter((each) => String(each.id) !== shownAsk && heldOf(each)).sort((a, b) => heldDue(heldOf(a)) - heldDue(heldOf(b)));
  // An answer that did not go after the person moved on, with the way back to its card.
  useEffect(() => {
    if (shownAsk) tried.delete(shownAsk);
  }, [shownAsk]);
  const lost = [...tried.values()].filter((each) => String(each.id) !== shownAsk && notices.get(each.id) && !heldOf(byId.get(String(each.id)) ?? each));
  const order = deckList.map(cardKey);
  const head = useRef(null);
  const failed = useStore(session).failed;
  useEffect(() => {
    const node = head.current;
    if (!node || failed || typeof IntersectionObserver === "undefined") return;
    return watchLooks(node, seen);
  }, [failed]);
  const Heading = phone ? "h1" : "h2";
  const quiet = !item || (key === "" && !shown.item);
  const fresh = shown.fresh;
  return (
    <div className="deck" ref={head}>
      <Banners desk={data.desk} />
      {/* Mounted while empty, so a screen reader hears what the next card says about the last. */}
      <p className={said?.on === key ? "note said" : "sr"} role="status">{said?.on === key ? said.text : ""}</p>
      {heldAsks.map((each) => <div key={each.id} className="dstrip"><HeldAnswer ask={each} onUndone={() => goKeepingFocus(cardHref(`ask:${each.id}`))} /></div>)}
      {lost.map((each) => <p key={each.id} className="note warn lost" role="alert"><Icon name="circle-x" size="s15" /><span>{`Your answer to “${askHeading(each)}” did not go: ${notices.get(each.id)}`}</span><a href={cardHref(`ask:${each.id}`)}>Back to it</a></p>)}
      {quiet ? <Quiet data={data} waiting={deckList.length ? deckList : null} phone={phone} /> : <>
        <Head deckList={deckList} at={shown.at} phone={phone} Heading={Heading} />
        {fresh.length ? <p className="newturn" role="status"><span>{`${plural(fresh.length, "new turn")} before this one: ${turnTitle(fresh[0], askOf(fresh[0]), data.tasks)}`}</span><a href={cardHref(cardKey(fresh[0]))}>Show it</a></p> : null}
        <Card key={key} item={item} ask={askOf(item)} data={data} order={order} next={shown.next && cardKey(shown.next) !== key ? shown.next : null} gone={shown.gone} />
      </>}
    </div>
  );
});

// The phone's top: the factory's menu, the connection, the search and Add (DESIGN.md, Phone).
const DeskTop = memo(function DeskTop() {
  const factory = useViews().data?.factory;
  return (
    <div className="top"><MenuButton factory={factory} /><span className="sp" /><Connection /><SearchButton compact />
      <button type="button" className="iconbtn" data-action="add-open" aria-label="Add a task" aria-keyshortcuts="N" aria-haspopup="dialog" onClick={openAdd}><Icon name="plus" size="s20" /></button></div>
  );
});

// A list of the Desk, alone on a phone or beside the card.
const ListBody = memo(function ListBody({ data, list, phone }) {
  const { at } = usePlace();
  const scroll = useKeptScroll(`desk ${phone} ${useListSearch()}`);
  useRowClicks(scroll);
  const deckList = deckOf(data.desk, data.listing.asks);
  const current = cardOf(useListSearch());
  const Heading = phone ? "h1" : "h2";
  return (
    <div className="scroll" ref={scroll}>
      <Heading className="lhero" tabIndex={-1}>{turnsWords(deckList.length)}</Heading>
      <DeskLists list={list} deck={deckList} desk={data.desk} listing={data.listing} tasks={data.tasks} current={current} selected={at.ask} />
    </div>
  );
});

/** The Desk's list beside the card. */
export const DeskList = memo(function DeskList() {
  const read = useDeskData();
  const part = useRef(null);
  useKeptFocus(part);
  const list = listOf(useListSearch()) ?? "yours";
  return (
    <div className="list" role="region" aria-label="Desk" ref={part}><div className="lhead"><h1 tabIndex={-1}>Desk</h1></div>
      {read.data ? <><ListBody data={read.data} list={list} phone={false} /><DeckKeys /></> : <PageState what="the desk" error={readError(read.results)} desk />}</div>
  );
});

/** The card beside the Desk's list. */
export const DeskDrawer = memo(function DeskDrawer() {
  const read = useDeskData();
  const { href } = usePlace();
  const listed = listOf(searchOf(href)) !== null && cardOf(searchOf(href)) === null;
  if (!read.data) return <aside className="drawer" aria-label="Your turn" />;
  return <aside className="drawer" aria-label="Your turn">{listed ? <p className="empty">Select a turn or an ask to read it here.</p> : <Deck data={read.data} phone={false} />}</aside>;
});

/** The Desk alone on a phone: the card, or a list. */
export const DeskPage = memo(function DeskPage() {
  const read = useDeskData();
  const list = listOf(useListSearch());
  return (
    <div className="flat"><DeskTop />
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

// The control each letter of the deck presses: J and K the next and previous turn, Z the held
// answer's Undo, L Later and T the card's task.
const DECK_KEYS = { j: '.deck .dhead a[aria-label="Next turn"]', k: '.deck .dhead a[aria-label="Previous turn"]', z: ".deck .sent .btn", l: '.deck [data-action="later"]', t: '.deck [data-action="open-task"]' };

/**
 * The deck's keys, on the Desk's card: 1 to 9 press the card's options, and DECK_KEYS. A key held
 * down does nothing, and a digit does nothing for SHOWN_MS after a sheet closes. Off the card, J and K
 * walk the list.
 */
export function deskKey(event) {
  const { here, ask } = where(hrefOf(history.location));
  if (here !== "desk" || ask) return false;
  const digit = /^[1-9]$/.test(event.key);
  const name = event.key.toLowerCase();
  if (!digit && !DECK_KEYS[name]) return false;
  if (["j", "k"].includes(name) && !document.querySelector(".deck .dhead")) return false;
  if (event.repeat || (digit && Date.now() - closedAt < SHOWN_MS)) return true;
  document.querySelector(digit ? `.deck .card-opts [data-answer="${Number(event.key) - 1}"]` : DECK_KEYS[name])?.click();
  return true;
}

/** The deck's keys under the list on a wide screen. */
export const DeckKeys = () => <div className="keys"><span><kbd>J</kbd><kbd>K</kbd>next, previous</span><span><kbd>1</kbd>to<kbd>9</kbd>answer</span><span><kbd>Z</kbd>undo</span><span><kbd>L</kbd>later</span><span><kbd>T</kbd>task</span><button type="button" data-action="keys-open" aria-haspopup="dialog" aria-keyshortcuts="?" onClick={openKeys}><kbd>?</kbd>all keys</button></div>;
