// An abbot (DESIGN.md, Abbot panel): its control room, what needs the person, what it closed and
// what it watches, or its exchange with the person and a box to message it. A switch picks one;
// the browser keeps it.
import { memo, useLayoutEffect, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Face } from "../components/Face.jsx";
import { Icon, Tile } from "../components/Icon.jsx";
import { PageState } from "../components/PageState.jsx";
import { Segmented } from "../components/Segmented.jsx";
import { Markdown } from "../components/Md.jsx";
import { Linked, Time } from "../components/Text.jsx";
import { useAsks, useDesk, useKeptTasks, usePageReads, useStore } from "../hooks/useData.js";
import { useJournalEntries } from "../hooks/useJournals.js";
import { useMinute } from "../hooks/useScreen.js";
import { age } from "../times.js";
import { VIEWS, automationLine, conversation, entersSend, fromLine, withoutOptions, keepView, keptView, meter, needsLine, nextLabel, sourceIcon, stateLine, wakeLine } from "../abbots.js";
import { money } from "../costs.js";
import { askHeading, cardOptions } from "../asks.js";
import { chat, draftTo, retry, sendTo } from "../chat.js";
import { abbot as abbotRead } from "../reads/abbots.js";
import { decoded } from "../pages.js";
import { taskHref, taskLabel } from "../tasks.js";
import { Projects } from "./AbbotProjects.jsx";
import { AskRow, CardOptions } from "./Asks.jsx";
import { ItemRow } from "./Desk.jsx";
import { listClass, usePlace } from "./place.js";
import { Line1 } from "../components/Lists.jsx";

export const Abbot = memo(function Abbot() {
  const { size, href } = usePlace();
  const id = decoded((href ?? "").split(/[?#]/)[0].split("/").filter(Boolean)[1] ?? "");
  const read = useQuery({ ...abbotRead(id), enabled: usePageReads() && Boolean(id) });
  const [view, setView] = useState(keptView);
  const pick = (next) => {
    setView(next);
    keepView(next);
  };
  const panel = read.data;
  // The Control room shows the exchange only through "thinking", so it reads the journal only while awake.
  const thread = useThread(id, panel, view === "conversation" || panel?.state === "awake");
  return (
    <div className={listClass(size, "list page abbot")}>
      {size === "compact" ? <div className="top"><a className="back" href="/more"><Icon name="chevron-left" size="s22" />More</a></div> : null}
      {panel ? <Header panel={panel} thread={thread.messages} view={view} onPick={pick} /> : null}
      {panel && view === "conversation" ? <Conversation panel={panel} thread={thread} />
        : <div className="scroll">
          {panel ? <Control panel={panel} />
            : read.error?.status === 404 ? <p className="empty">{`No abbot named ${id}. An abbot is a file under abbots/ in the factory.`}</p>
            : <PageState what="this abbot" error={read.error} onRetry={() => read.refetch()} />}
        </div>}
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

const Header = memo(function Header({ panel, thread, view, onPick }) {
  const count = panel.needs.length;
  const line = stateLine(panel, thread);
  return (
    <div className="abhead">
      <Face name={panel.name} path={panel.avatar} size="l" />
      <div className="aname">
        <h1>{panel.name}</h1>
        <span className={count ? "acount" : "t-muted"}>{needsLine(count)}</span>
        {line ? <span className={`astate ${line.state}`}><span className="dot" aria-hidden="true" />{line.words}{line.link ? <>{". "}<a href={line.link.href}>{line.link.words}</a></> : null}</span> : null}
        {panel.from ? <From from={panel.from} /> : null}
        {panel.description ? <p className="t-muted">{panel.description}</p> : null}
      </div>
      <Meter spend={panel.spend} />
      <Segmented className="seg two" label="View" options={VIEWS} value={view} onPick={onPick} />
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
const Meter = memo(function Meter({ spend }) {
  const shown = meter(spend);
  if (!shown) return null;
  return (
    <div className="ameter" aria-label="Spend">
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

const Control = memo(function Control({ panel }) {
  const asks = useAsks().data?.asks ?? [];
  const tasks = useKeptTasks() ?? [];
  const revision = useDesk().data?.revision;
  const more = panel.closed_count - panel.closed.length;
  return (
    <>
      <h2 className="ah">Needs you</h2>
      {panel.needs.length ? <div className="rows">{panel.needs.map((item) => {
        const ask = askOf(asks, item);
        return ask ? <AskRow key={`ask-${ask.id}`} ask={ask} /> : <ItemRow key={`${item.kind}-${item.id}`} item={{ ...item, what: withoutOptions(item.what) }} tasks={tasks} revision={revision} />;
      })}</div>
        : <p className="empty">Nothing needs you. Its asks and stopped items land here.</p>}
      <Projects projects={panel.projects} />
      {panel.workers === null && panel.wakes === null ? <p className="empty">{ELSEWHERE}</p> : <>
        <Workers workers={panel.workers ?? []} from={panel.from} />
        <Wakes wakes={panel.wakes ?? []} journal={panel.journal} from={panel.from} />
      </>}
      <h2 className="ah">Closed this week{more > 0 ? <span className="t-dim">{`${more} more`}</span> : null}</h2>
      {panel.closed.length ? <div className="rows">{panel.closed.map((task) => (
        <a key={task.id} className="row" href={`/tasks/${task.id}`}>
          <Tile state={task.state} />
          <Line1 age={<span className="age"><Time iso={task.since} /></span>}><span className="mono">{taskLabel(task.key)}</span><span>{task.state}</span></Line1>
          <span className="l2 r">{task.tldr || task.title || ""}</span>
          <span className="chev"><Icon name="chevron-right" size="s15" /></span></a>
      ))}</div> : <p className="empty">Nothing closed in the last 7 days.</p>}
      <h2 className="ah">Watching</h2>
      {panel.automations.length ? <div className="rows">{panel.automations.map((automation) => <Watch key={automation.trigger} automation={automation} />)}</div>
        : <p className="empty">It owns no trigger yet.</p>}
    </>
  );
});

const ENDED = ["done", "failed", "dropped"];

// A view-only daemon shows the newest status a runner posted, and this line until one posts.
const ELSEWHERE = "Spend, workers and wakes show on the machine that runs this abbot.";

// A row of another runner's post opens that runner's task, as the Tasks list does.
const rowHref = (row, from) => (from ? taskHref(null, row.key, from.runner) : `/tasks/${row.id}`);

const Workers = memo(function Workers({ workers, from }) {
  const running = workers.filter((worker) => !ENDED.includes(worker.state)).length;
  return (
    <>
      <h2 className="ah">Workers{running ? <span className="t-dim">{`${running} running`}</span> : null}</h2>
      {workers.length ? <div className="rows">{workers.map((worker) => (
        <a key={worker.id} className="row" href={rowHref(worker, from)}>
          <Tile state={worker.state} />
          <Line1 age={<span className="age num">{money(worker.cost)}</span>}><span className="mono">{taskLabel(worker.key)}</span><span>{`${worker.workflow}, ${worker.state}`}</span></Line1>
          <span className="l2 r">{worker.title || ""}</span>
          <span className="chev"><Icon name="chevron-right" size="s15" /></span></a>
      ))}</div> : <p className="empty">No worker in the last 24 hours. A wake starts one with priory add.</p>}
    </>
  );
});

const Wakes = memo(function Wakes({ wakes, journal, from }) {
  return (
    <>
      <h2 className="ah">Wakes{journal ? <a href={`/journals/${encodeURIComponent(journal)}`}>Open the journal</a> : null}</h2>
      {wakes.length ? <div className="rows">{wakes.map((wake) => (
        <a key={wake.id} className="row" href={rowHref(wake, from)}>
          <Icon name={sourceIcon(wake.source)} size="s15" label={wake.source} />
          <Line1 age={<span className="age num">{money(wake.cost)}</span>}><span>{wakeLine(wake)}</span>{wake.verdict ? <span className="tag">{wake.verdict}</span> : null}</Line1>
          <span className="l2 r">{wake.what || taskLabel(wake.key)}</span>
          <span className="chev"><Icon name="chevron-right" size="s15" /></span></a>
      ))}</div> : <p className="empty">It has not woken yet. A trigger or a message wakes it.</p>}
    </>
  );
});

const Watch = memo(function Watch({ automation }) {
  const next = nextLabel(automation.next);
  const name = automation.journal ? <a className="mono" href={`/journals/${encodeURIComponent(automation.trigger)}`}>{automation.trigger}</a> : <span className="mono">{automation.trigger}</span>;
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
