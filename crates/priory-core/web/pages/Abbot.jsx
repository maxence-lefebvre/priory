// The Abbots page and an abbot's page (DESIGN.md, Abbot panel). The list says whose turn it is for
// each abbot, in the person's order. An abbot's page holds its conversation with the person, its
// work, its journal and what it watches: side by side on a wide screen, a part at a time on a phone.
import { BackTop, PageTop } from "../components/PhonePage.jsx";
import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Face } from "../components/Face.jsx";
import { Icon, Tile } from "../components/Icon.jsx";
import { PageState } from "../components/PageState.jsx";
import { OrderList, SortedAbbots, useTurns } from "../components/RailAbbots.jsx";
import { Segmented } from "../components/Segmented.jsx";
import { Markdown } from "../components/Md.jsx";
import { Linked, Time } from "../components/Text.jsx";
import { useAsks, useDesk, useKeptTasks, usePageReads, useStore } from "../hooks/useData.js";
import { useAbbotList, useJournalEntries, useJournals } from "../hooks/useJournals.js";
import { useMinute, useShort } from "../hooks/useScreen.js";
import { age } from "../times.js";
import { PHONE_TABS, SIDE_TABS, amount, automationLine, conversation, entersSend, fromLine, withoutOptions, meter, nextLabel, sourceIcon, stateLine, tabOf, wakeLine } from "../abbots.js";
import { askHeading, cardOptions, heldOf } from "../asks.js";
import { chat, draftTo, retry, sendTo } from "../chat.js";
import { pathOf, searchOf } from "../frame.js";
import { abbotJournal, ownerOf, summary } from "../journals.js";
import { abbot as abbotRead } from "../reads/abbots.js";
import { decoded } from "../pages.js";
import { replace } from "../router.js";
import { taskHref, taskLabel } from "../tasks.js";
import { Projects } from "./AbbotProjects.jsx";
import { CardOptions } from "./Asks.jsx";
import { DockFor, dockAsk, useDocked } from "./TaskPage.jsx";
import { Entry } from "../components/Thread.jsx";
import { Mark } from "../components/Mark.jsx";
import { ItemRow } from "./DeskActs.jsx";
import { JournalReader, entryIn } from "./Journals.jsx";
import { listClass, usePlace } from "./place.js";
import { Line1 } from "../components/Lists.jsx";
import { SEND_KEY, SendKbd, sendKey } from "../components/SendKey.jsx";

export const Abbot = memo(function Abbot() {
  const { size, href = "/abbots" } = usePlace();
  const id = decoded(pathOf(href ?? "").split("/").filter(Boolean)[1] ?? "");
  return id ? <AbbotPage key={id} id={id} href={href} size={size} /> : <AbbotList size={size} />;
});

// A row says only what its page does not: whose turn it is, and since when.
const listRow = (turns) => (abbot) => {
  const turn = turns.get(abbot.id)?.turn;
  return (
    <>
      <Face name={abbot.name} path={abbot.avatar} size="l" />
      <span className="arow">
        <span className="l1"><b>{abbot.name}</b>{turn?.yours ? <span className="tag yours num">{`${turn.yours} yours`}</span> : null}<span className="sp" />{turn?.at ? <Time iso={turn.at} /> : null}</span>
        <span className="l2">{turn?.words ?? ""}</span>
      </span>
    </>
  );
};

const AbbotList = memo(function AbbotList({ size }) {
  const { abbots } = usePlace();
  const read = useAbbotList();
  const turns = useTurns();
  const compact = size === "compact";
  // A phone moves them with a held press or with Edit order, a keyboard with Alt and the arrows too.
  const title = compact ? <p className="acap">Hold and drag an abbot to move it.</p> : <h1>Abbots</h1>;
  return (
    <div className={listClass(size, "list page abbots-page")}>
      {compact ? <PageTop title="Abbots" /> : null}
      <div className="scroll">
        {!abbots ? <PageState what="the abbots" />
          : !abbots.length ? <><div className="ghead">{compact ? null : title}</div><p className="empty">No abbots yet. An abbot is a file under <code>abbots/</code> in the factory.</p></>
            : <OrderList abbots={abbots} title={title} foot={compact}>
              <div className="alist"><SortedAbbots abbots={abbots} className="arowlink" row={listRow(turns)} /></div>
              {abbots.length > 1 && !compact ? <p className="acap">Hold and drag an abbot, or press Alt+Up or Alt+Down on it, to move it. The order is the same on every device.</p> : null}
            </OrderList>}
        {read.error && !read.data ? <PageState what="what the abbots do" error={read.error} onRetry={() => read.refetch()} /> : null}
      </div>
    </div>
  );
});

const AbbotPage = memo(function AbbotPage({ id, href, size }) {
  const read = useQuery({ ...abbotRead(id), enabled: usePageReads() });
  const wide = size === "wide";
  const hash = /#.*$/.exec(href)?.[0] ?? "";
  const tab = tabOf(hash, wide);
  const query = new URLSearchParams(searchOf(href));
  const journal = query.get("journal");
  // The ask the dock answers sits in the query and the part in the hash, so neither moves the other.
  const asked = query.get("ask");
  const target = asked ? `ask-${asked}` : hash.slice(1);
  const dockTo = (next) => {
    const to = new URLSearchParams(searchOf(href));
    to.set("ask", next.id);
    return `${pathOf(href)}?${to}${hash.startsWith("#ask-") ? "" : hash}`;
  };
  // A part the person picks replaces the address, so a reload and a second tab open it too.
  const pick = (next) => replace(`${pathOf(href)}${searchOf(href)}#${next}`);
  const panel = read.data;
  // The header's "thinking" needs the exchange, so an awake abbot reads it while another part shows.
  const thread = useThread(id, panel, wide || tab === "talk" || panel?.state === "awake");
  // While the person types on a short screen, as above a phone's keyboard, the head keeps its name
  // and the dock folds its options, so the conversation, the box and Send stay in view.
  const [typing, setTyping] = useState(false);
  const folded = useShort() && typing;
  const onFocus = (event) => event.target.id === "abbot-say" && setTyping(true);
  const onBlur = (event) => event.target.id === "abbot-say" && setTyping(false);
  const failures = thread.messages.filter((message) => message.mine && message.state === "failed").length;
  const away = !wide && tab !== "talk";
  useNotSent(failures, away && panel?.name);
  const top = size === "compact" ? <BackTop href="/abbots" label="Abbots" /> : null;
  if (!panel) {
    return (
      <div className={listClass(size, "list page abbot")}>{top}<div className="scroll">
        {read.error?.status === 404 ? <p className="empty">{`No abbot named ${id}. An abbot is a file under abbots/ in the factory.`}</p>
          : <PageState what="this abbot" error={read.error} onRetry={() => read.refetch()} />}
      </div></div>
    );
  }
  const part = tab === "talk" ? null : (
    <div className="scroll apart" key={tab}>
      {tab === "journal" ? <AbbotJournal panel={panel} journal={journal} hash={hash} />
        : tab === "watching" ? <Watching panel={panel} /> : <Work panel={panel} wide={wide} />}
    </div>
  );
  return (
    <div className={listClass(size, `list page abbot${wide ? " two" : ""}`)} onFocus={onFocus} onBlur={onBlur}>
      {top}
      <Header panel={panel} thread={thread.messages} phone={!wide} tab={tab} folded={folded} />
      {wide ? (
        <div className="abody">
          <section className="atalk" aria-label={`Conversation with ${panel.name}`}><Conversation panel={panel} thread={thread} target={target} dockTo={dockTo} folded={folded} /></section>
          <aside className="aparts" aria-label={`About ${panel.name}`}><Segmented className="seg apick" label="Part" options={SIDE_TABS} value={tab} onPick={pick} />{part}</aside>
        </div>
      ) : <><Segmented className="seg apick" label="Part" options={failures ? phoneTabs : PHONE_TABS} value={tab} onPick={pick} />{tab === "talk" ? <Conversation panel={panel} thread={thread} target={target} dockTo={dockTo} folded={folded} /> : part}</>}
    </div>
  );
});

// A failed message says so on the Talk part, and a screen reader hears it while another part shows.
const phoneTabs = PHONE_TABS.map(([name, text]) => [name, name === "talk" ? <>{text}<span className="t-danger">, not sent</span></> : text]);

/** Announces a new failed send to the abbot named `away`, while its conversation is out of view. */
function useNotSent(failures, away) {
  const seen = useRef(failures);
  useEffect(() => {
    if (failures > seen.current && away) document.getElementById("announce").textContent = `Your message to ${away} was not sent. Talk keeps it for Retry.`;
    seen.current = failures;
  }, [failures, away]);
}

// The exchange from its journal's `said` and `heard` entries, its open items and this page's sends.
function useThread(id, panel, wanted) {
  const said = useJournalEntries(`abbot-${id}`, "said", wanted);
  const heard = useJournalEntries(`abbot-${id}`, "heard", wanted);
  const sent = useStore(chat).sent.get(id);
  const entries = (read) => read.data?.pages[0]?.entries ?? [];
  const messages = panel ? conversation(panel, entries(said), entries(heard), sent) : [];
  // A read the page does not run yet stays pending without loading: only a running one holds the draw.
  return { messages, loading: (said.isLoading || heard.isLoading) && !messages.length };
}

// The name and purpose, then its state. A phone says the state and today's spend on one line over
// today's bar, and on Work and Journal cuts the purpose to one line. `folded` keeps only the name.
const Header = memo(function Header({ panel, thread, phone, tab, folded }) {
  const line = stateLine(panel, thread);
  const state = line ? <span className={`astate ${line.state}`}><span className="dot" aria-hidden="true" />{line.words}{line.link ? <>{". "}<a href={line.link.href}>{line.link.words}</a></> : null}</span> : null;
  return (
    <div className="abhead">
      <Face name={panel.name} path={panel.avatar} size="l" />
      <div className="aname">
        <h1>{panel.name}</h1>
        {panel.description && !folded ? <p className={`t-muted${phone && tab !== "talk" ? " clamp1" : ""}`}>{panel.description}</p> : null}
        {phone || folded ? null : state}
        {panel.from && !folded ? <From from={panel.from} /> : null}
      </div>
      {phone && !folded ? <Strip spend={panel.spend} state={state} /> : null}
    </div>
  );
});

// A phone's one line of state and today's spend against its day cap, over its bar. Work holds the rest.
const Strip = memo(function Strip({ spend, state }) {
  const shown = meter(spend);
  const today = shown?.bars.find((bar) => bar.label === "Today");
  if (!state && !today) return null;
  return (
    <div className={`astrip gauge ${today?.level ?? ""}`}>
      <span className="gl">{state}{today ? <Spent bar={today} /> : null}</span>
      {today ? <Bar bar={today} /> : null}
    </div>
  );
});

// Which runner posted the state, meters, workers and wakes this machine shows, and how long ago.
const From = memo(function From({ from }) {
  const line = fromLine(from, useMinute() * 60000, age);
  return line.stale ? <span className="afrom warnline"><Icon name="circle-alert" size="s15" />{line.words}</span>
    : <span className="afrom t-dim">{line.words}</span>;
});

const Spent = ({ bar }) => <span className="num"><b>{bar.spent}</b> <span className="t-dim">{`of ${bar.cap}`}</span></span>;
const Bar = ({ bar }) => <div className="bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={bar.percent} aria-label={bar.name}><span style={{ width: `${bar.percent}%` }} /></div>;

// Today's spend against its `day` cap and the last hour's against `burn`, or the spend alone.
const Meter = memo(function Meter({ spend }) {
  const shown = meter(spend);
  if (!shown) return null;
  return (
    <div className="ameter" aria-label="Spend">
      {shown.line ? <p className="num">{shown.line}</p> : null}
      {shown.bars.map((bar) => (
        <div key={bar.label} className={`gauge ${bar.level}`}>
          <span className="gl"><span>{bar.label}</span><Spent bar={bar} /></span>
          <Bar bar={bar} />
          {bar.note ? <span className="gn">{bar.note}</span> : null}
        </div>
      ))}
      {shown.unpriced ? <p className="t-dim">{shown.unpriced}</p> : null}
    </div>
  );
});

// The asks listing's row for a desk item that is an open ask, which carries its options as a list.
const askOf = (asks, item) => (item.kind === "ask" ? asks.find((ask) => String(ask.id) === String(item.id)) : undefined);

// Its asks are the conversation's newest entries; Work holds its other stopped items, with their acts.
const Work = memo(function Work({ panel, wide }) {
  const tasks = useKeptTasks() ?? [];
  const revision = useDesk().data?.revision;
  const items = panel.needs.filter((item) => item.kind !== "ask");
  const rate = panel.spend?.rate;
  const more = panel.closed_count - panel.closed.length;
  return (
    <>
      {items.length ? <><h2 className="ah">Needs you</h2><div className="rows">{items.map((item) => <ItemRow key={`${item.kind}-${item.id}`} item={{ ...item, what: withoutOptions(item.what) }} tasks={tasks} revision={revision} />)}</div></> : null}
      <Projects projects={panel.projects} abbot={panel.id} />
      {panel.workers === null && panel.wakes === null ? <p className="empty">{ELSEWHERE}</p> : <>
        <Workers workers={panel.workers ?? []} from={panel.from} rate={rate} />
        <Wakes wakes={panel.wakes ?? []} from={panel.from} rate={rate} />
      </>}
      {panel.spend ? <><h2 className="ah">Caps</h2><Meter spend={panel.spend} /></> : null}
      <Latest panel={panel} />
      <h2 className="ah">Closed this week{more > 0 ? <span className="t-dim">{`${more} more`}</span> : null}</h2>
      {panel.closed.length ? <div className="rows">{panel.closed.map((task) => (
        <a key={task.id} className="row" href={`/tasks/${task.id}`}>
          <Tile state={task.state} />
          <Line1 age={<span className="age"><Time iso={task.since} /></span>}><span className="mono">{taskLabel(task.key)}</span><span>{task.state}</span></Line1>
          <span className="l2 r">{task.tldr || task.title || ""}</span>
          <span className="chev"><Icon name="chevron-right" size="s15" /></span></a>
      ))}</div> : <p className="empty">Nothing closed in the last 7 days.</p>}
      {wide ? null : <Watching panel={panel} />}
    </>
  );
});

// Its journal's newest entry, and a link to the journal it counts. The focus moves to the part switch.
const Latest = memo(function Latest({ panel }) {
  const href = abbotJournal(panel.id, panel.journal);
  const open = (event) => {
    event.preventDefault();
    replace(href);
    globalThis.requestAnimationFrame?.(() => document.querySelector(".apick [aria-checked='true']")?.focus());
  };
  const read = useJournalEntries(panel.journal, null);
  const entry = read.data?.pages[0]?.entries[0];
  const count = useJournals().data?.journals.find((each) => each.trigger === panel.journal)?.entries;
  return (
    <>
      <h2 className="ah">Journal, latest</h2>
      {entry ? <p className="alatest"><Time iso={entry.written} />{` ${summary(entry.body)}`}</p> : read.data ? <p className="empty">Its journal holds no entry yet. Each wake writes one.</p> : null}
      <p className="alatest"><a href={href} onClick={open}>{count ? `Open the journal, ${count} ${count === 1 ? "entry" : "entries"}` : "Open the journal"}</a></p>
    </>
  );
});

const Watching = memo(function Watching({ panel }) {
  return (
    <>
      <h2 className="ah">Watching</h2>
      {panel.automations.length ? <div className="rows">{panel.automations.map((automation) => <Watch key={automation.trigger} abbot={panel.id} automation={automation} />)}</div>
        : <p className="empty">It owns no trigger yet.</p>}
    </>
  );
});

// The journals it owns, each a chip when it has more than one, and the one the address names.
const AbbotJournal = memo(function AbbotJournal({ panel, journal, hash }) {
  const owners = { ids: [panel.id], triggers: new Map([panel.journal, ...panel.automations.map((each) => each.trigger), ...(panel.projects ?? []).map((project) => project.journal)].map((name) => [name, panel.id])) };
  const listed = useJournals().data?.journals ?? [];
  const shown = journal && ownerOf(journal, owners) ? journal : panel.journal;
  const choices = [...new Set([panel.journal, ...listed.map((each) => each.trigger).filter((name) => ownerOf(name, owners)), shown])];
  const menu = choices.length > 1 ? (
    <label className="chip"><span>Journal</span><select value={shown} onChange={(event) => replace(abbotJournal(panel.id, event.target.value))}>
      {choices.map((name) => <option key={name} value={name}>{name}</option>)}
    </select><Icon name="chevron-down" size="s13" /></label>
  ) : null;
  return <JournalReader key={shown} trigger={shown} documents={hash === "#documents"} target={entryIn(hash)} journals={menu} />;
});

const ENDED = ["done", "failed", "dropped"];

// A view-only daemon shows the newest status a runner posted, and this line until one posts.
const ELSEWHERE = "Spend, workers and wakes show on the machine that runs this abbot.";

// A row of another runner's post opens that runner's task, as the Tasks list does.
const rowHref = (row, from) => (from ? taskHref(null, row.key, from.runner) : `/tasks/${row.id}`);

const Workers = memo(function Workers({ workers, from, rate }) {
  const running = workers.filter((worker) => !ENDED.includes(worker.state)).length;
  return (
    <>
      <h2 className="ah">Workers{running ? <span className="t-dim">{`${running} running`}</span> : null}</h2>
      {workers.length ? <div className="rows">{workers.map((worker) => (
        <a key={worker.id} className="row" href={rowHref(worker, from)}>
          <Tile state={worker.state} />
          <Line1 age={<span className="age num">{amount(worker.cost, rate)}</span>}><span className="mono">{taskLabel(worker.key)}</span><span>{`${worker.workflow}, ${worker.state}`}</span></Line1>
          <span className="l2 r">{worker.title || ""}</span>
          <span className="chev"><Icon name="chevron-right" size="s15" /></span></a>
      ))}</div> : <p className="empty">No worker in the last 24 hours. A wake starts one with priory add.</p>}
    </>
  );
});

const Wakes = memo(function Wakes({ wakes, from, rate }) {
  return (
    <>
      <h2 className="ah">Wakes</h2>
      {wakes.length ? <div className="rows">{wakes.map((wake) => (
        <a key={wake.id} className="row" href={rowHref(wake, from)}>
          <Icon name={sourceIcon(wake.source)} size="s15" label={wake.source} />
          <Line1 age={<span className="age num">{amount(wake.cost, rate)}</span>}><span>{wakeLine(wake)}</span>{wake.verdict ? <span className="tag">{wake.verdict}</span> : null}</Line1>
          <span className="l2 r">{wake.what || taskLabel(wake.key)}</span>
          <span className="chev"><Icon name="chevron-right" size="s15" /></span></a>
      ))}</div> : <p className="empty">It has not woken yet. A trigger or a message wakes it.</p>}
    </>
  );
});

const Watch = memo(function Watch({ abbot, automation }) {
  const next = nextLabel(automation.next);
  const name = automation.journal ? <a className="mono" href={abbotJournal(abbot, automation.trigger)}>{automation.trigger}</a> : <span className="mono">{automation.trigger}</span>;
  return (
    <div className="row">
      <Icon name={automation.source === "schedule" ? "clock" : "inbox"} size="s15" label={automation.source} />
      <Line1 age={next ? <span className="age num">{next}</span> : null}>{name}<span>{automation.source}</span></Line1>
      <span className="l2">{automationLine(automation)}</span>
    </div>
  );
});

// The exchange as the task's thread draws it (DESIGN.md, Task detail): one rail, oldest first, its
// open asks last, and the dock under the thumb that answers them over the message box.
const Conversation = memo(function Conversation({ panel, thread, target, dockTo, folded }) {
  const asksRead = useAsks();
  const asks = asksRead.data?.asks ?? [];
  const { messages, loading } = thread;
  const scroll = useRef(null);
  const atEnd = useRef(true);
  const newest = messages.at(-1)?.id;
  // The newest message stays in view, unless the person scrolled up to read older ones, also as the
  // dock above the message box or a long message grows.
  useLayoutEffect(() => {
    const box = scroll.current;
    const pin = () => {
      if (atEnd.current) box.scrollTop = box.scrollHeight;
    };
    pin();
    const follow = new ResizeObserver(pin);
    for (const each of [box, box.firstElementChild]) if (each) follow.observe(each);
    return () => follow.disconnect();
  }, [newest, messages.length]);
  const onScroll = (event) => {
    const box = event.currentTarget;
    atEnd.current = box.scrollHeight - box.scrollTop - box.clientHeight < 48;
  };
  const open = messages.flatMap((message) => (message.open ? [askOf(asks, message.item)].filter(Boolean) : []));
  // As a task's page: it opens at the ask the address names, else with two open, at the one the dock
  // answers, whose question the end would not show. A tap that docks another ask shows its question.
  const ready = !loading && messages.length > 0 && Boolean(asksRead.data);
  const asked = target.startsWith("ask-") ? target : null;
  const opening = asked ?? (open.length > 1 ? `ask-${dockAsk(open, null).id}` : null);
  const placed = useRef(false);
  const shown = useRef(target);
  useLayoutEffect(() => {
    if (!ready) return;
    const at = placed.current ? (shown.current !== asked && asked) : opening;
    placed.current = true;
    shown.current = asked;
    if (at) atEnd.current = showEntry(scroll.current, at);
  }, [ready, asked, opening]);
  return (
    <>
      <div className="scroll atalk-scroll" ref={scroll} onScroll={onScroll}>
        {loading ? null : messages.length ? (
          <ol className="th" aria-label={`Conversation with ${panel.name}`}>
            {messages.map((message) => message.mine ? <Mine key={message.id} abbot={panel.id} message={message} />
              : <Said key={message.id} panel={panel} message={message} />)}
          </ol>
        ) : <p className="empty">{`${panel.name} has said nothing yet. Write below to start.`}</p>}
      </div>
      <AbbotDock panel={panel} open={open} target={target} dockTo={dockTo} folded={folded} />
    </>
  );
});

/** Scrolls `box` to the entry `id` with 8 px above it, and says whether that left it at its end. */
function showEntry(box, id) {
  const entry = box.querySelector(`#${CSS.escape(id)}`);
  if (entry) box.scrollTop += entry.getBoundingClientRect().top - box.getBoundingClientRect().top - 8;
  return box.scrollHeight - box.scrollTop - box.clientHeight < 48;
}

const TaskLink = ({ task }) => (task ? <>{", "}<a href={`/tasks/${task}`}>{`task ${task}`}</a></> : null);

// What the abbot said, or its open ask's question, which the dock answers and which opens its page.
const Said = memo(function Said({ panel, message }) {
  if (!message.open) return <Entry id={`m-${message.id}`} kind="said" who={<>{panel.name}<TaskLink task={message.task} /></>} time={message.at}><div className="bub"><Markdown text={message.text} /></div></Entry>;
  return (
    <Entry id={`ask-${message.item.id}`} kind="open" mark={<Mark kind="you" />} who={<>{`${panel.name} asks`}<TaskLink task={message.task} /></>} time={message.at}>
      <p className="aq"><a href={`/asks/${message.item.id}`}>{message.text}</a></p>
    </Entry>
  );
});

const MARKS = { sending: "Sending", sent: "Sent, waiting for the factory to read it" };

// The person's own message: confirmed once its journal holds it, else marked, with a retry on a failure.
// It shows as typed, since GFM would read `__init__.py` or `a *b* c` as emphasis.
const Mine = memo(function Mine({ abbot, message }) {
  const failed = message.state === "failed";
  const who = failed ? <span className="t-danger" role="alert">{`Not sent: ${message.error}. Your text is kept.`}</span>
    : message.state ? <span className="pending"><Icon name="clock" size="s15" />{MARKS[message.state]}</span>
      : <>You<TaskLink task={message.task} /></>;
  return (
    <Entry id={`m-${message.id}`} kind={`me${failed ? " failed" : ""}`} mark={<Mark kind="you" label="You" />} who={who} time={message.state ? null : message.at}>
      <p className="said"><span className="ans typed"><Linked text={message.text} /></span></p>
      {failed ? <button type="button" className="btn secondary" onClick={() => retry(abbot, message.key)}>Retry</button> : null}
    </Entry>
  );
});

// The open turn, docked as on a task's page: the open ask's options, held 5 s with Undo for a normal
// answer, then the message box. It names the ask as the task's dock does. `folded` shows the options
// as one line that names the ask.
export const AbbotDock = memo(function AbbotDock({ panel, open, target, dockTo, folded }) {
  const { ask, named } = useDocked(open, target);
  const dock = useRef(null);
  const fold = folded && ask && cardOptions(ask) && !heldOf(ask);
  return (
    <div className="tdock" tabIndex={-1} ref={dock}>
      {named && !fold ? <DockFor ask={ask} open={open} to={dockTo} /> : null}
      {!ask ? null : fold ? <Fold ask={ask} dock={dock} /> : cardOptions(ask) ? <CardOptions ask={ask} named={named} label={`Options for ${askHeading(ask)}`} />
        : <a className="btn primary" href={`/asks/${encodeURIComponent(ask.id)}`}>{`Answer: ${askHeading(ask)}`}</a>}
      <Composer panel={panel} />
    </div>
  );
});

// The folded options. A press keeps the focus in the box, so nothing moves under the finger; the tap
// then closes the keyboard and focuses the first option, which the options' own guard holds off a
// moment, so the tap that opens them answers nothing.
const Fold = ({ ask, dock }) => (
  <button type="button" className="afold" aria-expanded="false" onPointerDown={(event) => event.preventDefault()}
    onClick={() => {
      document.activeElement?.blur();
      globalThis.requestAnimationFrame?.(() => dock.current?.querySelector("[data-answer]")?.focus({ preventScroll: true }));
    }}><span>Answer <b>{askHeading(ask)}</b></span><Icon name="chevron-down" size="s15" /></button>
);

// A touch screen reports a coarse pointer; a desktop that reports neither still sends on Enter.
const fine = () => typeof matchMedia !== "function" || !matchMedia("(pointer: coarse)").matches;

// The message box at the foot. Enter sends with a mouse and keyboard; on a touch screen it adds a
// line and Send sends. The draft is kept per abbot while the page changes.
const Composer = memo(function Composer({ panel }) {
  const text = useStore(chat).drafts.get(panel.id) ?? "";
  const send = (event) => {
    event.preventDefault();
    sendTo(panel.id);
  };
  const onKeyDown = (event) => {
    if (sendKey(event) || !entersSend(event, fine())) return;
    event.preventDefault();
    sendTo(panel.id);
  };
  return (
    <form className="writeform say" onSubmit={send}>
      <label className="sr" htmlFor="abbot-say">{`Message ${panel.name}`}</label>
      <textarea id="abbot-say" name="text" rows="2" placeholder={`Message ${panel.name}`} enterKeyHint="enter" value={text}
        onChange={(event) => draftTo(panel.id, event.target.value)} onKeyDown={onKeyDown} />
      <button type="submit" className="btn primary" {...SEND_KEY} aria-disabled={text.trim() ? undefined : "true"}>Send<SendKbd /></button>
    </form>
  );
});
