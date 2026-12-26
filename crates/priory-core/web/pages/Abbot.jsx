// The Abbots page and an abbot's page (DESIGN.md, Abbot panel). The list says whose turn it is for
// each abbot, in the person's order. An abbot's page holds its conversation with the person, its
// work, its journal and what it watches: side by side on a wide screen, a part at a time on a phone.
import { BackTop, PageTop } from "../components/PhonePage.jsx";
import { memo, useLayoutEffect, useRef } from "react";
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
import { useMinute } from "../hooks/useScreen.js";
import { age } from "../times.js";
import { PHONE_TABS, SIDE_TABS, amount, automationLine, conversation, entersSend, fromLine, withoutOptions, meter, nextLabel, sourceIcon, stateLine, tabOf, wakeLine } from "../abbots.js";
import { askHeading, cardOptions } from "../asks.js";
import { chat, draftTo, retry, sendTo } from "../chat.js";
import { pathOf, searchOf } from "../frame.js";
import { abbotJournal, ownerOf, summary } from "../journals.js";
import { abbot as abbotRead } from "../reads/abbots.js";
import { decoded } from "../pages.js";
import { replace } from "../router.js";
import { taskHref, taskLabel } from "../tasks.js";
import { Projects } from "./AbbotProjects.jsx";
import { CardOptions } from "./Asks.jsx";
import { ItemRow } from "./Desk.jsx";
import { JournalReader, entryIn } from "./Journals.jsx";
import { listClass, usePlace } from "./place.js";
import { Line1 } from "../components/Lists.jsx";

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
  const journal = new URLSearchParams(searchOf(href)).get("journal");
  // A part the person picks replaces the address, so a reload and a second tab open it too.
  const pick = (next) => replace(`${pathOf(href)}${searchOf(href)}#${next}`);
  const panel = read.data;
  // The header's "thinking" needs the exchange, so an awake abbot reads it while another part shows.
  const thread = useThread(id, panel, wide || tab === "talk" || panel?.state === "awake");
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
        : tab === "watching" ? <Watching panel={panel} /> : <Work panel={panel} wide={wide} onJournal={() => pick("journal")} />}
    </div>
  );
  return (
    <div className={listClass(size, `list page abbot${wide ? " two" : ""}`)}>
      {top}
      <Header panel={panel} thread={thread.messages} meter={!wide} />
      {wide ? (
        <div className="abody">
          <section className="atalk" aria-label={`Conversation with ${panel.name}`}><Conversation panel={panel} thread={thread} /></section>
          <aside className="aparts" aria-label={`About ${panel.name}`}><Segmented className="seg apick" label="Part" options={SIDE_TABS} value={tab} onPick={pick} />{part}</aside>
        </div>
      ) : <><Segmented className="seg apick" label="Part" options={PHONE_TABS} value={tab} onPick={pick} />{tab === "talk" ? <Conversation panel={panel} thread={thread} /> : part}</>}
    </div>
  );
});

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

const Header = memo(function Header({ panel, thread, meter: shown }) {
  const line = stateLine(panel, thread);
  return (
    <div className="abhead">
      <Face name={panel.name} path={panel.avatar} size="l" />
      <div className="aname">
        <h1>{panel.name}</h1>
        {panel.description ? <p className="t-muted">{panel.description}</p> : null}
        {line ? <span className={`astate ${line.state}`}><span className="dot" aria-hidden="true" />{line.words}{line.link ? <>{". "}<a href={line.link.href}>{line.link.words}</a></> : null}</span> : null}
        {panel.from ? <From from={panel.from} /> : null}
      </div>
      {shown ? <Meter spend={panel.spend} first /> : null}
    </div>
  );
});

// Which runner posted the state, meters, workers and wakes this machine shows, and how long ago.
const From = memo(function From({ from }) {
  const line = fromLine(from, useMinute() * 60000, age);
  return line.stale ? <span className="afrom warnline"><Icon name="circle-alert" size="s15" />{line.words}</span>
    : <span className="afrom t-dim">{line.words}</span>;
});

// Today's spend against its `day` cap and the last hour's against `burn`, or the spend alone.
// With `first`, only today's bar, as a phone's header draws it.
const Meter = memo(function Meter({ spend, first = false }) {
  const shown = meter(spend);
  if (!shown) return null;
  if (first) shown.bars = shown.bars.slice(0, 1);
  return (
    <div className={first ? "ameter slim" : "ameter"} aria-label="Spend">
      {shown.line ? <p className="num">{shown.line}</p> : null}
      {shown.bars.map((bar) => (
        <div key={bar.label} className={`gauge ${bar.level}`}>
          <span className="gl"><span>{bar.label}</span><span className="num"><b>{bar.spent}</b> <span className="t-dim">{`of ${bar.cap}`}</span></span></span>
          <div className="bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={bar.percent} aria-label={bar.name}><span style={{ width: `${bar.percent}%` }} /></div>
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
const Work = memo(function Work({ panel, wide, onJournal }) {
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
      <Latest panel={panel} onJournal={onJournal} />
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

// Its journal's newest entry, and the way to the whole journal.
const Latest = memo(function Latest({ panel, onJournal }) {
  const read = useJournalEntries(panel.journal, null);
  const entry = read.data?.pages[0]?.entries[0];
  const count = useJournals().data?.journals.find((each) => each.trigger === panel.journal)?.entries;
  return (
    <>
      <h2 className="ah">Journal, latest</h2>
      {entry ? <p className="alatest"><Time iso={entry.written} />{` ${summary(entry.body)}`}</p> : read.data ? <p className="empty">Its journal holds no entry yet. Each wake writes one.</p> : null}
      <p className="alatest"><button type="button" className="ghost" onClick={onJournal}>{count ? `Open the journal, ${count} ${count === 1 ? "entry" : "entries"}` : "Open the journal"}</button></p>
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
  return (
    <>
      {choices.length > 1 ? <nav className="chips jkinds" aria-label="Its journals">{choices.map((name) => <a key={name} className="kind mono" href={abbotJournal(panel.id, name)} aria-current={name === shown ? "true" : undefined}>{name}</a>)}</nav> : null}
      <JournalReader key={shown} trigger={shown} documents={hash === "#documents"} target={entryIn(hash)} />
    </>
  );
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

const Conversation = memo(function Conversation({ panel, thread }) {
  const asks = useAsks().data?.asks ?? [];
  const { messages, loading } = thread;
  const scroll = useRef(null);
  const atEnd = useRef(true);
  const newest = messages.at(-1)?.id;
  // The newest message stays in view, unless the person scrolled up to read older ones.
  useLayoutEffect(() => {
    const box = scroll.current;
    if (box && atEnd.current) box.scrollTop = box.scrollHeight;
  }, [newest, messages.length]);
  const onScroll = (event) => {
    const box = event.currentTarget;
    atEnd.current = box.scrollHeight - box.scrollTop - box.clientHeight < 48;
  };
  return (
    <>
      <div className="scroll" ref={scroll} onScroll={onScroll}>
        {loading ? null : messages.length ? (
          <ol className="thread" aria-label={`Conversation with ${panel.name}`}>
            {messages.map((message) => message.mine ? <Mine key={message.id} abbot={panel.id} message={message} />
              : <Said key={message.id} panel={panel} message={message} ask={message.open ? askOf(asks, message.item) : undefined} />)}
          </ol>
        ) : <p className="empty">{`${panel.name} has said nothing yet. Write below to start.`}</p>}
      </div>
      <Composer panel={panel} />
    </>
  );
});

const TaskLink = ({ task }) => (task ? <> · <a href={`/tasks/${task}`}>task {task}</a></> : null);

const Said = memo(function Said({ panel, message, ask }) {
  const text = ask ? askHeading(ask) : message.text;
  return (
    <li className={message.open ? "open" : ""}>
      <Face name={panel.name} path={panel.avatar} />
      <div className="bubble">
        <span className="t-dim">{panel.name} · <Time iso={message.at} /><TaskLink task={message.task} /></span>
        {ask ? <p>{text}</p> : <Markdown text={text} />}
        {ask && cardOptions(ask) ? <CardOptions ask={ask} label={`Options for ${text}`} />
          : message.open ? <a className="btn secondary" href={ask ? `/asks/${encodeURIComponent(ask.id)}` : `/tasks/${message.task}`}>Answer…</a> : null}
      </div>
    </li>
  );
});

const MARKS = { sending: "Sending", sent: "Sent, waiting for the factory to read it" };

// The person's own message: confirmed once its journal holds it, else marked, with a retry on a failure.
// It shows as typed, since GFM would read `__init__.py` or `a *b* c` as emphasis.
const Mine = memo(function Mine({ abbot, message }) {
  const failed = message.state === "failed";
  return (
    <li className={`mine${failed ? " failed" : ""}`}>
      <div className="bubble">
        {failed ? <span className="t-danger" role="alert">{`Not sent: ${message.error}. Your text is kept.`}</span>
          : message.state ? <span className="t-dim pending"><Icon name="clock" size="s15" />{MARKS[message.state]}</span>
            : <span className="t-dim">You · <Time iso={message.at} /><TaskLink task={message.task} /></span>}
        <p><Linked text={message.text} /></p>
        {failed ? <button type="button" className="btn secondary" onClick={() => retry(abbot, message.key)}>Retry</button> : null}
      </div>
    </li>
  );
});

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
    if (!entersSend(event, fine())) return;
    event.preventDefault();
    sendTo(panel.id);
  };
  return (
    <form className="composer" onSubmit={send}>
      <label className="sr" htmlFor="abbot-say">{`Message ${panel.name}`}</label>
      <textarea id="abbot-say" name="text" rows="2" placeholder={`Message ${panel.name}`} enterKeyHint="enter" value={text}
        onChange={(event) => draftTo(panel.id, event.target.value)} onKeyDown={onKeyDown} />
      <button type="submit" className="btn primary" aria-disabled={text.trim() ? undefined : "true"}>Send</button>
    </form>
  );
});
