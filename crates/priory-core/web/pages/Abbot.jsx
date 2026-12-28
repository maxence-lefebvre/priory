// The Abbots place (DESIGN.md, Abbot panel): a directory of the abbots in the person's order, and for
// each abbot three views. Talk is the conversation, Watching what it watches and when it wakes, and
// Plan how far its plan has come. A wide screen keeps the directory beside the open abbot, and a
// summary of the other views beside the one picked. A phone shows one at a time.
import { BackTop, PageTop } from "../components/PhonePage.jsx";
import { memo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Face } from "../components/Face.jsx";
import { Icon } from "../components/Icon.jsx";
import { Segments } from "../components/Ladder.jsx";
import { Meter } from "../components/Meter.jsx";
import { PageState } from "../components/PageState.jsx";
import { OrderList, SortedAbbots, useTurns } from "../components/AbbotOrder.jsx";
import { Segmented } from "../components/Segmented.jsx";
import { usePageReads } from "../hooks/useData.js";
import { useAbbotList, useJournalEntries } from "../hooks/useJournals.js";
import { useMinute, useShort } from "../hooks/useScreen.js";
import { age } from "../times.js";
import { VIEWS, askCount, dayMeter, directoryLine, fromLine, nextLabel, nextWake, planRungs, stateLine, viewOf } from "../abbots.js";
import { pathOf, searchOf } from "../frame.js";
import { summary } from "../journals.js";
import { ladderWords } from "../ladder.js";
import { abbot as abbotRead } from "../reads/abbots.js";
import { decoded } from "../pages.js";
import { replace } from "../router.js";
import { Conversation, useNotSent, useThread } from "./AbbotTalk.jsx";
import { Plan } from "./AbbotPlan.jsx";
import { Latest, Watching, WakesNext } from "./AbbotWatching.jsx";
import { usePlace } from "./place.js";

export { AbbotDock } from "./AbbotTalk.jsx";

export const Abbot = memo(function Abbot() {
  const { size, href = "/abbots", abbots } = usePlace();
  const named = decoded(pathOf(href ?? "").split("/").filter(Boolean)[1] ?? "");
  if (size === "compact") return named ? <div className="flat"><AbbotPage key={named} id={named} href={href} compact /></div> : <div className="flat"><PageTop title="Abbots" /><Directory compact /></div>;
  // A wide screen with no abbot named opens the first in the person's order, as its directory shows.
  const id = named || abbots?.[0]?.id;
  return (
    <div className={`abbots-place ${size}`}>
      <Directory current={id} />
      {id ? <AbbotPage key={id} id={id} href={named ? href : `/abbots/${encodeURIComponent(id)}${searchOf(href)}${/#.*$/.exec(href)?.[0] ?? ""}`} /> : <div className="abbot" />}
    </div>
  );
});

// The directory: each abbot's face and name, what it said last, its spend against its day cap, when
// it wakes next, how far its plan has come and how many asks it has open. Edit order reorders it.
const Directory = memo(function Directory({ current = null, compact = false }) {
  const { abbots } = usePlace();
  const read = useAbbotList();
  const turns = useTurns();
  const title = compact ? <p className="acap">Hold and drag an abbot to move it.</p> : <h1>Abbots</h1>;
  const row = (abbot) => <DirectoryRow abbot={abbot} entry={turns.get(abbot.id)} open={!compact && abbot.id === current} />;
  return (
    <nav className="adir" aria-label="Abbots">
      {!abbots ? <PageState what="the abbots" />
        : !abbots.length ? <><div className="ghead">{compact ? null : title}</div><p className="empty">No abbots yet. An abbot is a file under <code>abbots/</code> in the factory.</p></>
          : <OrderList abbots={abbots} title={title} foot={compact}>
            <div className="alist"><SortedAbbots abbots={abbots} className="arowlink" current={compact ? null : current} row={row} /></div>
          </OrderList>}
      {read.error && !read.data ? <PageState what="what the abbots do" error={read.error} onRetry={() => read.refetch()} /> : null}
    </nav>
  );
});

// One abbot's row. Its last line is its own words, under its face and name; with none yet, Priory's
// line of whose turn it is, muted. The open abbot's head names a silent machine, so its row does not.
const DirectoryRow = memo(function DirectoryRow({ abbot, entry, open }) {
  const panel = entry?.panel;
  const said = useJournalEntries(`abbot-${abbot.id}`, "said", Boolean(panel)).data?.pages[0]?.entries[0];
  const now = useMinute() * 60000;
  const asks = panel ? askCount(panel) : 0;
  const spend = dayMeter(panel?.spend);
  const line = panel ? directoryLine(open && panel.from ? { ...panel, from: { ...panel.from, at: new Date(now).toISOString() } } : panel, now) : "";
  return (
    <>
      <Face name={abbot.name} path={abbot.avatar} size="m" />
      <span className="arow">
        <span className="l1"><b>{abbot.name}</b>{asks ? <span className="tag yours num">{`${asks} ${asks === 1 ? "ask" : "asks"}`}</span> : null}<span className="sp" />{spend ? <span className="aspent num">{spend.short}</span> : null}</span>
        <span className="l2">{said ? summary(said.body) : panel ? <span className="t-dim">{`${abbot.name} has said nothing yet.`}</span> : null}</span>
        <span className="l3"><span>{line}</span>{spend ? <Meter share={spend.share} label={`${abbot.name}'s spend today`} text={spend.words} /> : null}</span>
      </span>
    </>
  );
});

const AbbotPage = memo(function AbbotPage({ id, href, compact = false }) {
  const read = useQuery({ ...abbotRead(id), enabled: usePageReads() });
  const hash = /#.*$/.exec(href)?.[0] ?? "";
  const { view, journal } = viewOf(hash);
  const query = new URLSearchParams(searchOf(href));
  // The ask the dock answers sits in the query and the view in the hash, so neither moves the other.
  const asked = query.get("ask");
  const target = asked ? `ask-${asked}` : hash.slice(1);
  const dockTo = (next) => {
    const to = new URLSearchParams(searchOf(href));
    to.set("ask", next.id);
    return `${pathOf(href)}?${to}${hash.startsWith("#ask-") ? "" : hash}`;
  };
  // A view the person picks replaces the address, so a reload and a second tab open it too.
  const pick = (next) => replace(`${pathOf(href)}${searchOf(href)}#${next}`);
  const panel = read.data;
  // The head's "thinking" needs the exchange, so an awake abbot reads it while another view shows.
  const thread = useThread(id, panel, view === "talk" || panel?.state === "awake");
  // While the person types on a short screen, as above a phone's keyboard, the head keeps its name
  // and the dock folds its options, so the conversation, the box and Send stay in view.
  const [typing, setTyping] = useState(false);
  const folded = useShort() && typing;
  const onFocus = (event) => event.target.id === "abbot-say" && setTyping(true);
  const onBlur = (event) => event.target.id === "abbot-say" && setTyping(false);
  const failures = thread.messages.filter((message) => message.mine && message.state === "failed").length;
  useNotSent(failures, view !== "talk" && panel?.name);
  const top = compact ? <BackTop href="/abbots" label="Abbots" /> : null;
  if (!panel) {
    return (
      <div className="abbot">{top}<div className="scroll">
        {read.error?.status === 404 ? <p className="empty">{`No abbot named ${id}. An abbot is a file under abbots/ in the factory.`}</p>
          : <PageState what="this abbot" error={read.error} onRetry={() => read.refetch()} />}
      </div></div>
    );
  }
  const views = failures ? VIEWS.map(([name, text, icon]) => [name, name === "talk" ? <>{text}<span className="t-danger">, not sent</span></> : text, icon]) : VIEWS;
  const main = view === "talk" ? <Conversation panel={panel} thread={thread} target={target} dockTo={dockTo} folded={folded} />
    : <div className="scroll aview" key={view}>{view === "plan" ? <Plan panel={panel} /> : <Watching panel={panel} journal={journal} hash={hash} query={query} />}</div>;
  return (
    <div className={`abbot v-${view}`} onFocus={onFocus} onBlur={onBlur}>
      {top}
      <Head panel={panel} thread={thread.messages} folded={folded} />
      <Segmented className="seg aviews" label="View" options={views} value={view} onPick={pick} />
      <div className="abody">
        <div className="amain">{main}</div>
        {compact ? null : <aside className="aaside" aria-label={`More about ${panel.name}`}><Aside panel={panel} view={view} /></aside>}
      </div>
    </div>
  );
});

// The face, the name and its purpose, then one line of its state and next wake, and today's spend
// against its day cap. `folded` keeps only the face and the name.
const Head = memo(function Head({ panel, thread, folded }) {
  const line = stateLine(panel, thread);
  const wake = nextWake(panel);
  const spend = dayMeter(panel.spend);
  return (
    <header className="abhead">
      <div className="aname">
        <Face name={panel.name} path={panel.avatar} size="l" />
        <h1>{panel.name}</h1>
        {panel.description && !folded ? <p className="t-dim">{panel.description}</p> : null}
      </div>
      {folded ? null : (
        <div className="avitals">
          {line ? <span className={`astate ${line.state}`}><span className="dot" aria-hidden="true" />{line.words}{wake && line.state !== "paused" && line.state !== "capped" ? `, next wake ${nextLabel(wake.at)}` : ""}{line.link ? <>{". "}<a href={line.link.href}>{line.link.words}</a></> : null}</span> : null}
          {spend ? <span className="aspend"><Meter share={spend.share} label="Spend today against its day cap" text={spend.words} /><span className="num">{spend.words}</span></span> : null}
          {panel.from ? <From from={panel.from} /> : null}
        </div>
      )}
    </header>
  );
});

// Which runner posted the state, spend, workers and wakes this machine shows, and how long ago.
const From = memo(function From({ from }) {
  const line = fromLine(from, useMinute() * 60000, age);
  return line.stale ? <span className="afrom warnline"><Icon name="circle-alert" size="s15" />{`${line.words}. It may still run there.`}</span>
    : <span className="afrom t-dim">{line.words}</span>;
});

// Beside the view: how far its plan has come, when it wakes next and its journal, leaving out the
// view that already shows it in full.
const Aside = memo(function Aside({ panel, view }) {
  const href = (to) => `/abbots/${encodeURIComponent(panel.id)}#${to}`;
  return (
    <>
      {view === "plan" ? null : <PlanBrief panel={panel} href={href("plan")} />}
      {view === "watching" ? null : <><WakesNext panel={panel} brief /><p className="alatest"><a href={href("watching")}>See what it watches<Icon name="chevron-right" size="s15" /></a></p></>}
      {view === "watching" ? null : <Latest panel={panel} />}
    </>
  );
});

const PlanBrief = memo(function PlanBrief({ panel, href }) {
  const project = (panel.projects ?? []).find((each) => each.issues?.length) ?? panel.projects?.[0];
  if (!project) return <><h2 className="ah">Plan</h2><p className="empty">No project, so no plan.</p></>;
  const rungs = planRungs(project.issues ?? []);
  const { words } = ladderWords(rungs);
  const at = rungs.find((rung) => rung.current);
  return (
    <>
      <h2 className="ah">Plan</h2>
      <p className="abrief">{project.name}</p>
      {rungs.length ? <p className="aprog"><Segments rungs={rungs} /><span>{words.split(",")[0]}</span></p> : null}
      {at ? <p className="t-dim abrief">{`Step ${rungs.indexOf(at) + 1}, ${at.word.toLowerCase()}: ${at.title}`}</p> : null}
      <p className="alatest"><a href={href}>See the plan<Icon name="chevron-right" size="s15" /></a></p>
    </>
  );
});
