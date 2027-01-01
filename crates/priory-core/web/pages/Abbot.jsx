// The Abbots place (DESIGN.md, Abbot panel): a directory of the abbots in the person's order, and for
// each abbot four views. Talk is the conversation, Reports what it wrote, Watching what it watches
// and when it wakes, and Plan how far its plan has come. A wide screen keeps the directory beside the open abbot, and a
// summary of the other views beside the one picked. A phone shows one at a time.
import { BackTop, PageTop } from "../components/PhonePage.jsx";
import { memo, useLayoutEffect, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Face } from "../components/Face.jsx";
import { Icon } from "../components/Icon.jsx";
import { Segments } from "../components/Ladder.jsx";
import { Markdown } from "../components/Md.jsx";
import { Meter } from "../components/Meter.jsx";
import { PageState } from "../components/PageState.jsx";
import { OrderList, SortedAbbots, useTurns } from "../components/AbbotOrder.jsx";
import { Segmented } from "../components/Segmented.jsx";
import { useAsks, usePageReads } from "../hooks/useData.js";
import { useAbbotList, useJournalEntries } from "../hooks/useJournals.js";
import { useBeside, useMinute, useShort } from "../hooks/useScreen.js";
import { age, ago } from "../times.js";
import { VIEWS, dayMeter, directoryLine, forYou, fromLine, nextLabel, nextWake, planRungs, stateLine, untilWords, viewOf } from "../abbots.js";
import { pathOf, searchOf } from "../frame.js";
import { summary } from "../journals.js";
import { ladderWords } from "../ladder.js";
import { abbot as abbotRead } from "../reads/abbots.js";
import { decoded } from "../pages.js";
import { replace } from "../router.js";
import { Conversation, TalkDock, useNotSent, useThread } from "./AbbotTalk.jsx";
import { Plan } from "./AbbotPlan.jsx";
import { useDocked } from "./TaskPage.jsx";
import { WakeBars, Watching } from "./AbbotWatching.jsx";
import { LatestReports, OpenReport, OwnReports, ReadingStrip, useAbout } from "./AbbotReports.jsx";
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

// The directory: "For you" first, each open ask and stopped task of the abbots, then each abbot's
// face and name, what it said last, when it wakes next, how far its plan has come and its spend
// against its day cap. Edit order reorders it.
const Directory = memo(function Directory({ current = null, compact = false }) {
  const { abbots } = usePlace();
  const read = useAbbotList();
  const turns = useTurns();
  const title = compact ? <p className="acap">Hold and drag an abbot to move it.</p> : <h1>Abbots</h1>;
  const row = (abbot) => <DirectoryRow abbot={abbot} entry={turns.get(abbot.id)} open={!compact && abbot.id === current} />;
  const yours = forYou((abbots ?? []).map((abbot) => turns.get(abbot.id)?.panel).filter(Boolean));
  return (
    <nav className="adir" aria-label="Abbots">
      {!abbots ? <PageState what="the abbots" />
        : !abbots.length ? <><div className="ghead">{compact ? null : title}</div><p className="empty">No abbots yet. An abbot is a file under <code>abbots/</code> in the factory.</p></>
          : <OrderList abbots={abbots} title={title} foot={compact}>
            {yours.length ? <ForYou rows={yours} /> : null}
            {yours.length ? <h2 className="agroup">Everyone<span className="num">{abbots.length}</span><span className="sp">in your order</span></h2> : null}
            <div className="alist"><SortedAbbots abbots={abbots} className="arowlink" current={compact ? null : current} row={row} /></div>
          </OrderList>}
      {read.error && !read.data ? <PageState what="what the abbots do" error={read.error} onRetry={() => read.refetch()} /> : null}
    </nav>
  );
});

// What waits on the person, stopped tasks first: a row opens the ask on its abbot, or the task.
const ForYou = memo(function ForYou({ rows }) {
  useMinute();
  return (
    <section className="afor" aria-label="For you">
      <h2 className="agroup">For you<span className="num">{rows.length}</span></h2>
      <ul>{rows.map((row) => (
        <li key={row.key}><a className={`aforrow${row.stopped ? " stopped" : ""}`} href={row.href}>
          <Icon name={row.stopped ? "circle-alert" : "zap"} size="s20" />
          <span className="l1"><b>{row.title}</b><span className="sp" />{row.at ? <time className="num" dateTime={row.at}>{age(row.at)}</time> : null}</span>
          <span className="l2">{row.words}</span>
        </a></li>
      ))}</ul>
    </section>
  );
});

// One abbot's row. Its middle lines are its own words, under its face and name; with none yet, Priory's
// line of whose turn it is, muted. The open abbot's head names a silent machine, so its row does not.
const DirectoryRow = memo(function DirectoryRow({ abbot, entry, open }) {
  const panel = entry?.panel;
  const said = useJournalEntries(`abbot-${abbot.id}`, "said", Boolean(panel)).data?.pages[0]?.entries[0];
  const now = useMinute() * 60000;
  const spend = dayMeter(panel?.spend);
  const words = panel ? directoryLine(open && panel.from ? { ...panel, from: { ...panel.from, at: new Date(now).toISOString() } } : panel, now) : {};
  return (
    <>
      <Face name={abbot.name} path={abbot.avatar} size="m" />
      <span className="arow">
        <span className="l1"><b>{abbot.name}</b>{words.state ? <span className={`astate-w ${words.kind}`}>{words.state}</span> : null}</span>
        <span className="l2">{said ? summary(said.body) : panel ? <span className="t-dim">{`${abbot.name} has said nothing yet.`}</span> : null}</span>
        <span className={`l3${spend?.near ? " near" : ""}`}><span>{words.line}</span>{spend ? <><span className="aspent num">{spend.short}</span><Meter share={spend.share} label={`${abbot.name}'s spend today`} text={spend.words} /></> : null}</span>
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
  const opened = query.get("report");
  // The report a phone left for the talk, which a strip above the talk leads back to.
  const reading = query.get("reading");
  const target = asked ? `ask-${asked}` : hash.slice(1);
  const dockTo = (next) => {
    const to = new URLSearchParams(searchOf(href));
    to.set("ask", next.id);
    return `${pathOf(href)}?${to}${hash.startsWith("#ask-") ? "" : hash}`;
  };
  // A view the person picks replaces the address, so a reload and a second tab open it too.
  const pick = (next) => replace(`${pathOf(href)}${searchOf(href)}#${next}`);
  const panel = read.data;
  // A wide screen keeps the talk beside an open report; a narrower one reaches it with Ask.
  const beside = useBeside();
  const talking = Boolean(opened) && !compact && beside;
  // The head's "thinking" needs the exchange, so an awake abbot reads it while another view shows.
  const thread = useThread(id, panel, view === "talk" || talking || panel?.state === "awake");
  // The report the person reads, beside the talk or behind the strip over it, which a message is about.
  const about = useAbout(id, talking ? opened : reading && view === "talk" ? reading : null);
  // While the person types on a short screen, as above a phone's keyboard, the head keeps its name
  // and the dock folds its options, so the conversation, the box and Send stay in view.
  const [typing, setTyping] = useState(false);
  const short = useShort();
  const folded = short && typing;
  // A wide Watching or Plan keeps its height for the view, and a short screen's dock names the ask.
  const asking = !short && (compact || view === "talk");
  const onFocus = (event) => event.target.id === "abbot-say" && setTyping(true);
  const onBlur = (event) => event.target.id === "abbot-say" && setTyping(false);
  const failures = thread.messages.filter((message) => message.mine && message.state === "failed").length;
  useNotSent(failures, view !== "talk" && panel?.name);
  const box = useOpenedTop(`${hash}?${query.get("journal") ?? ""}?${opened ?? ""}`, hash === "#watching" || hash === "#journal" || hash === "#reports");
  const top = compact ? <BackTop href="/abbots" label="Abbots" /> : null;
  if (!panel) {
    return (
      <div className="abbot">{top}<div className="scroll">
        {read.error?.status === 404 ? <p className="empty">{`No abbot named ${id}. An abbot is a file under abbots/ in the factory.`}</p>
          : <PageState what="this abbot" error={read.error} onRetry={() => read.refetch()} />}
      </div></div>
    );
  }
  if (talking) {
    return (
      <div className="abbot v-report talking" onFocus={onFocus} onBlur={onBlur}>
        <div className="abody"><div className="amain"><OpenReport panel={panel} task={opened} ask={null} /><TalkDock panel={panel} thread={thread} target={target} dockTo={dockTo} about={about} /></div>
          <aside className="aaside atalkside" aria-label={`Talk with ${panel.name}`}><h2 className="ah">{`Talk with ${panel.name}`}</h2>
            <Conversation panel={panel} thread={thread} target={target} dockTo={dockTo} dock={false} />
            <p className="alatest"><a href={`${pathOf(href)}#talk`}>Open the whole talk<Icon name="chevron-right" size="s15" /></a></p></aside></div>
      </div>
    );
  }
  if (opened) {
    // No room beside the report for the talk: Ask opens the talk, with a way back to the report.
    const ask = { href: `${pathOf(href)}?reading=${encodeURIComponent(opened)}#talk`, name: panel.name, avatar: panel.avatar };
    const report = <OpenReport panel={panel} task={opened} ask={ask} />;
    if (compact) return <div className="abbot v-report">{report}</div>;
    return <div className="abbot v-report"><div className="abody"><div className="amain">{report}</div></div></div>;
  }
  const views = failures ? VIEWS.map(([name, text, icon]) => [name, name === "talk" ? <>{text}<span className="t-danger">, not sent</span></> : text, icon]) : VIEWS;
  const shown = { plan: <Plan panel={panel} />, reports: <OwnReports panel={panel} /> }[view] ?? <Watching panel={panel} journal={journal} hash={hash} query={query} />;
  const main = view === "talk" ? <Conversation panel={panel} thread={thread} target={target} dockTo={dockTo} folded={folded} headed={asking} about={about} />
    : <div className="scroll aview" key={view} ref={box}>{shown}</div>;
  return (
    <div className={`abbot v-${view}`} onFocus={onFocus} onBlur={onBlur}>
      {top}
      {reading && view === "talk" ? <ReadingStrip panel={panel} task={reading} href={`${pathOf(href)}?report=${encodeURIComponent(reading)}`} /> : null}
      <Head panel={panel} thread={thread.messages} folded={folded} asking={asking} target={target} dockTo={dockTo} />
      <Segmented className="seg aviews" label="View" options={views} value={view} onPick={pick} />
      <div className="abody">
        <div className="amain">{main}</div>
        {compact ? null : <aside className="aaside" aria-label={`More about ${panel.name}`}><Aside panel={panel} view={view} /></aside>}
      </div>
    </div>
  );
});

// A link, Back or the journal menu that moves between Watching and a journal shows the top of what
// it opened and gives its heading the focus. A pick in the views keeps the focus on the views.
function useOpenedTop(opened, top) {
  const box = useRef(null);
  const was = useRef(opened);
  useLayoutEffect(() => {
    if (was.current === opened) return;
    was.current = opened;
    if (!top || !box.current || document.activeElement?.closest(".aviews")) return;
    // A phone scrolls the whole page, a wide screen only the view.
    for (const at of [box.current, box.current.closest(".abbot")]) at.scrollTop = 0;
    box.current.querySelector("h2")?.focus({ preventScroll: true });
  }, [opened, top]);
  return box;
}

// The face, the name and its purpose, then one line of its state, next wake and today's spend
// against its day cap, then the ask the dock answers, first on a phone. `folded` keeps only the face and the name.
const Head = memo(function Head({ panel, thread, folded, asking, target, dockTo }) {
  const now = useMinute() * 60000;
  const line = stateLine(panel, thread);
  const wake = line?.state === "paused" || line?.state === "capped" ? null : nextWake(panel);
  const until = wake ? untilWords(wake.at, now) : null;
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
          {line ? <span className={`astate ${line.state}`}><span className="dot" aria-hidden="true" />{line.words}{line.link ? <>{". "}<a href={line.link.href}>{line.link.words}</a></> : null}</span> : null}
          {wake ? <span>{`Next wake ${nextLabel(wake.at)}${until ? `, ${until}` : ""}`}</span> : null}
          {spend ? <span className={`aspend${spend.near ? " near" : ""}`}><Meter share={spend.share} label="Spend today against its day cap" text={spend.words} /><span className="num">{spend.near ? `${spend.words}, ${spend.near}` : spend.words}</span></span> : null}
          {panel.from ? <From from={panel.from} /> : null}
        </div>
      )}
      {folded || !asking ? null : <Asked panel={panel} thread={thread} target={target} dockTo={dockTo} />}
    </header>
  );
});

// The ask the dock answers, above the views, its question and context cut to a few lines, and one
// line that moves the dock to the next when more wait. Its question opens its page in full.
const Asked = memo(function Asked({ panel, thread, target, dockTo }) {
  const listed = useAsks().data?.asks ?? [];
  const waiting = thread.filter((message) => message.open);
  const rowOf = (message) => listed.find((ask) => String(ask.id) === String(message.item.id));
  const { ask } = useDocked(waiting.map(rowOf).filter(Boolean), target);
  const message = waiting.find((each) => ask && String(each.item.id) === String(ask.id)) ?? waiting[0];
  if (!message) return null;
  const row = rowOf(message);
  const next = waiting[(waiting.indexOf(message) + 1) % waiting.length];
  const more = waiting.length - 1;
  const href = more ? dockTo(next.item) : null;
  return (
    <section id={`ask-${message.item.id}`} className="aasked" aria-label={`${panel.name} asks you`}>
      <p className="who"><Face name={panel.name} path={panel.avatar} size="s" /><b>{panel.name}</b><span className="t-dim">{`asks you, ${ago(message.at)}`}</span>
        {message.task ? <a href={`/tasks/${message.task}`}>{`task ${message.task}`}</a> : null}
        {more ? <a className="amore-asks" href={href} onClick={(event) => { event.preventDefault(); replace(href); }}>{`${more} more ${more === 1 ? "ask" : "asks"}: show the next`}<Icon name="chevron-right" size="s15" /></a> : null}</p>
      <p className="aq"><a href={`/asks/${message.item.id}`}>{row?.question || message.text}</a></p>
      {row?.text ? <div className="actx"><Markdown text={row.text} /></div> : null}
    </section>
  );
});

// Which runner posted the state, spend, workers and wakes this machine shows, and how long ago.
const From = memo(function From({ from }) {
  const line = fromLine(from, useMinute() * 60000, age);
  return line.stale ? <span className="afrom warnline"><Icon name="circle-alert" size="s15" />{`${line.words}. It may still run there.`}</span>
    : <span className="afrom t-dim">{line.words}</span>;
});

// Beside the view: only what the head's line does not say, how far its plan has come, its last
// wakes and its newest reports, leaving out the view that already shows it in full.
const Aside = memo(function Aside({ panel, view }) {
  const href = (to) => `/abbots/${encodeURIComponent(panel.id)}#${to}`;
  return (
    <>
      {view === "plan" ? null : <PlanBrief panel={panel} href={href("plan")} />}
      {view === "watching" ? null : <><WakeBars panel={panel} /><p className="alatest"><a href={href("watching")}>See what it watches<Icon name="chevron-right" size="s15" /></a></p></>}
      {view === "reports" ? null : <LatestReports panel={panel} />}
    </>
  );
});

const PlanBrief = memo(function PlanBrief({ panel, href }) {
  const project = (panel.projects ?? []).find((each) => each.issues?.length) ?? panel.projects?.[0];
  if (!project) return <><h2 className="ah">Plan</h2><p className="alatest">No project, so no plan.</p></>;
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
