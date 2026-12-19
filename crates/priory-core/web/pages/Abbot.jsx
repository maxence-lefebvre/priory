// An abbot (DESIGN.md, Abbot panel): its control room, what needs the person, what it closed and
// what it watches, or its journal notes and asks as a conversation. A switch picks one; the
// browser keeps it.
import { memo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Face } from "../components/Face.jsx";
import { Icon, Tile } from "../components/Icon.jsx";
import { PageState } from "../components/PageState.jsx";
import { Segmented } from "../components/Segmented.jsx";
import { Time } from "../components/Text.jsx";
import { useDesk, useKeptTasks, usePageReads } from "../hooks/useData.js";
import { useJournalEntries } from "../hooks/useJournals.js";
import { VIEWS, automationLine, conversation, keepView, keptView, needsLine, nextLabel } from "../abbots.js";
import { abbot as abbotRead } from "../reads/abbots.js";
import { decoded } from "../pages.js";
import { taskLabel } from "../tasks.js";
import { ItemRow } from "./Desk.jsx";
import { listClass, usePlace } from "./place.js";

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
  return (
    <div className={listClass(size, "list page abbot")}>
      {size === "compact" ? <div className="top"><a className="back" href="/more"><Icon name="chevron-left" size="s22" />More</a></div> : null}
      {panel ? <Header panel={panel} view={view} onPick={pick} /> : null}
      <div className="scroll">
        {panel ? (view === "conversation" ? <Conversation panel={panel} /> : <Control panel={panel} />)
          : read.error?.status === 404 ? <p className="empty">{`No abbot named ${id}. An abbot is a file under abbots/ in the factory.`}</p>
          : <PageState what="this abbot" error={read.error} onRetry={() => read.refetch()} />}
      </div>
    </div>
  );
});

const Header = memo(function Header({ panel, view, onPick }) {
  const count = panel.needs.length;
  return (
    <div className="abhead">
      <Face name={panel.name} path={panel.avatar} size="l" />
      <div className="aname">
        <h1>{panel.name}</h1>
        <span className={count ? "acount" : "t-muted"}>{needsLine(count)}</span>
        {panel.description ? <p className="t-muted">{panel.description}</p> : null}
      </div>
      <Segmented className="seg two" label="View" options={VIEWS} value={view} onPick={onPick} />
    </div>
  );
});

const Control = memo(function Control({ panel }) {
  const tasks = useKeptTasks() ?? [];
  const revision = useDesk().data?.revision;
  const more = panel.closed_count - panel.closed.length;
  return (
    <>
      <h2 className="ah">Needs you</h2>
      {panel.needs.length ? <div className="rows">{panel.needs.map((item) => <ItemRow key={`${item.kind}-${item.id}`} item={item} tasks={tasks} revision={revision} />)}</div>
        : <p className="empty">Nothing needs you. Its asks and stopped items land here.</p>}
      <h2 className="ah">Closed this week{more > 0 ? <span className="t-dim">{`${more} more`}</span> : null}</h2>
      {panel.closed.length ? <div className="rows">{panel.closed.map((task) => (
        <a key={task.id} className="row" href={`/tasks/${task.id}`}>
          <Tile state={task.state} />
          <span className="l1"><span className="mono">{taskLabel(task.key)}</span><span>{task.state}</span><span className="age"><Time iso={task.since} /></span></span>
          <span className="l2 r">{task.tldr || task.title || ""}</span>
          <span className="chev"><Icon name="chevron-right" size="s15" /></span></a>
      ))}</div> : <p className="empty">Nothing closed in the last 7 days.</p>}
      <h2 className="ah">Watching</h2>
      {panel.automations.length ? <div className="rows">{panel.automations.map((automation) => <Watch key={automation.trigger} automation={automation} />)}</div>
        : <p className="empty">It owns no trigger yet.</p>}
    </>
  );
});

const Watch = memo(function Watch({ automation }) {
  const next = nextLabel(automation.next);
  const name = automation.journal ? <a className="mono" href={`/journals/${encodeURIComponent(automation.trigger)}`}>{automation.trigger}</a> : <span className="mono">{automation.trigger}</span>;
  return (
    <div className="row">
      <Icon name={automation.source === "schedule" ? "clock" : "inbox"} size="s15" label={automation.source} />
      <span className="l1">{name}<span>{automation.source}</span>{next ? <span className="age num">{next}</span> : null}</span>
      <span className="l2">{automationLine(automation)}</span>
    </div>
  );
});

const Conversation = memo(function Conversation({ panel }) {
  const read = useJournalEntries(`abbot-${panel.id}`, "said");
  const messages = conversation(panel, read.data?.pages[0]?.entries ?? []);
  if (read.isPending && !messages.length) return null;
  if (!messages.length) return <p className="empty">{`${panel.name} has said nothing yet.`}</p>;
  return (
    <ol className="thread">
      {messages.map((message) => (
        <li key={message.id} className={message.open ? "open" : ""}>
          <Face name={panel.name} path={panel.avatar} />
          <div className="bubble">
            <span className="t-dim">{panel.name} · <Time iso={message.at} />{message.task ? <> · <a href={`/tasks/${message.task}`}>task {message.task}</a></> : null}</span>
            <p>{message.text}</p>
            {message.open ? <a className="btn secondary" href={`/tasks/${message.task}`}>Answer</a> : null}
          </div>
        </li>
      ))}
    </ol>
  );
});
