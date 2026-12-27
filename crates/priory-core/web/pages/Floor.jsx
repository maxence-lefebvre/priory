// The floor (DESIGN.md, Work): a band per machine, a column per stage, and a card per task that runs
// or waits on the person, with its agent's face, one sentence and how long. Queued and waiting work
// folds away. A refresh never moves the card a person reads or holds.
import { memo, useLayoutEffect, useMemo, useRef, useState } from "react";
import { STAGES, agentOf, agentsOf, cardKind, floorOf, sentenceOf, slotKey, stageName, steady } from "../floor.js";
import { faces } from "../faces.js";
import { replace } from "../router.js";
import { rowKey, taskHref, taskLabel } from "../tasks.js";
import { clock } from "../times.js";
import { paneId, reader, withParam } from "../work.js";
import { PixelFace } from "../components/Face.jsx";
import { Icon } from "../components/Icon.jsx";
import { TaskListRow } from "../components/TaskRows.jsx";
import { Time } from "../components/Text.jsx";
import { useFlows } from "../hooks/useFlows.js";

const STAGE_ICONS = { plan: "file-text", build: "play", review: "eye", land: "workflow" };
const WORDS = { stopped: "Stopped", yours: "Your turn", held: "Held" };
const here = () => location.pathname + location.search;
// The box that scrolls `element`: the floor on a wide screen, the page on a phone.
function scrollerOf(element) {
  for (let node = element.parentElement; node; node = node.parentElement) if (/auto|scroll/.test(getComputedStyle(node).overflowY) && node.scrollHeight > node.clientHeight) return node;
  return document.scrollingElement;
}

// A sentence's `code` spans, as the tool template writes them.
const Words = ({ text }) => String(text ?? "").split(/`([^`]+)`/).map((part, at) => (at % 2 ? <code key={at}>{part}</code> : part));

/**
 * A task's card: one link, so one stop. Its agent's face and name lead, and an agent's own words
 * show only under them; Priory's words are muted. A wide screen opens the reader beside the floor.
 */
const Card = memo(function Card({ row, agent, face, current, wide }) {
  const { task, run } = row;
  const kind = cardKind(task);
  const said = sentenceOf(task, run);
  const pane = wide ? paneId(task) : undefined;
  const open = (event) => {
    if (!pane || event.metaKey || event.ctrlKey || event.shiftKey || event.button) return;
    event.preventDefault();
    replace(withParam(here(), "task", pane));
    // From the keyboard, the reader takes the focus, so its acts are the next stops.
    if (event.detail === 0) reader.focus = pane;
  };
  return (
    <a className={`fcard ${kind}`} href={taskHref(task.id, task.key, task.runner)} data-key={rowKey(task)} data-pane={pane} aria-current={current ? "true" : undefined} onClick={open}>
      <span className="fwho">
        {agent ? <><PixelFace index={face} /><span className="an">{agent}</span></> : null}
        <span className="ck">{taskLabel(task.key)}</span>
        {WORDS[kind] ? <strong className="cw">{WORDS[kind]}</strong> : null}
        <span className="ca"><Time iso={task.turn?.since ?? task.since} /></span>
      </span>
      <span className={`ct${task.title ? "" : " t3"}`}>{task.title || "No title yet"}</span>
      <span className={`cs ${said.voice}`}>{said.voice === "agent" ? <span className="sr">{`${agent ?? "The agent"} says: `}</span> : null}<Words text={said.text} />{said.at ? <>{", "}<Time iso={said.at} /></> : null}</span>
    </a>
  );
});

// A fold of rows under a band's head: drawn only while open, so 50 queued tasks cost nothing shut.
const Fold = memo(function Fold({ label, count, children }) {
  const [open, setOpen] = useState(false);
  if (!count) return null;
  return (
    <details className="bfold" onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary>{label}<span className="fn">{count}</span><Icon name="chevron-down" size="s15" /></summary>
      {open ? <div className="frows">{children}</div> : null}
    </details>
  );
});

const bandTitle = (band) => (band.name === null ? "No runner accepts it yet" : band.name || "This machine");
const bandId = (band) => `work-machine-${band.name ?? "none"}`;

// What the band's machine is doing, or since when it is away. Work never says a machine is lost.
function bandState(band) {
  if (band.name === null) return `${band.waiting.length} waiting`;
  if (band.never) return "away, never seen alive";
  if (band.silent) return band.seen ? `away since ${clock(band.seen)}` : "away";
  return `${band.running} running`;
}

/** Moves to the band's first stopped card and focuses it. */
function jump(band) {
  const card = document.querySelector(`#${CSS.escape(bandId(band))} .fcard.stopped`);
  card?.scrollIntoView({ block: "center" });
  card?.focus({ preventScroll: true });
}

const Band = memo(function Band({ band, columns, agents, faceOf, current, wide, query }) {
  const cards = (rows) => rows.map((row) => {
    if (row.gone) return <div key={`gone ${row.gone}`} className="fgap" aria-hidden="true" />;
    const agent = agentOf(agents, row.task);
    return <Card key={rowKey(row.task)} row={row} agent={agent} face={agent ? faceOf.get(agent) : 0} current={current === paneId(row.task)} wide={wide} />;
  });
  const none = columns.none;
  const count = (rows) => rows.filter((row) => !row.gone).length;
  const empty = !Object.values(columns).some((rows) => rows.length);
  return (
    <section className={`fband${band.silent ? " away" : ""}`} id={bandId(band)} aria-labelledby={`${bandId(band)}-h`}>
      <div className="fbhead">
        <h2 id={`${bandId(band)}-h`}><Icon name="server" size="s15" />{bandTitle(band)}</h2>
        <span className="fstate"><i className="sig" aria-hidden="true" />{bandState(band)}</span>
        {band.stopped.length ? <button type="button" className="fstop" onClick={() => jump(band)}>{`${band.stopped.length} stopped`}<Icon name="arrow-down" size="s13" /></button> : null}
        <div className="folds">
          <Fold label="Queued and waiting" count={band.waiting.length}>
            {band.waiting.map((row) => <TaskListRow key={rowKey(row.task)} task={row.task} query={query} open={wide ? paneId(row.task) : undefined} current={current != null && paneId(row.task) === current} place={stageName(row.task.stage) ? <span className="stg">{stageName(row.task.stage)}</span> : null} />)}
            <a className="open" href="/work?view=turn&group=room">Reorder in By turn</a>
          </Fold>
          <Fold label="Answered" count={band.answered.length}>
            {band.answered.map((task) => <TaskListRow key={rowKey(task)} task={task} query={query} open={wide ? paneId(task) : undefined} current={current != null && paneId(task) === current} />)}
            <a className="open" href="/history?kind=ended">Open History</a>
          </Fold>
        </div>
      </div>
      {empty ? <p className="fempty">{band.silent ? "Nothing of this machine runs or waits on you, as far as its last word says." : "Nothing runs here, and nothing waits on you."}</p> : (
        <div className="ftracks">{STAGES.map(([stage, name]) => (
          <div key={stage} className={`ftrack${columns[stage].length ? "" : " vacant"}`}>
            <h3 className="sname"><Icon name={STAGE_ICONS[stage]} size="s15" />{name}<span className="fn">{count(columns[stage])}</span></h3>
            {cards(columns[stage])}
          </div>
        ))}</div>
      )}
      {none.length ? (
        <div className="nostage">
          <h3 className="sname shown">No stage<span className="fn">{count(none)}</span></h3>
          <p className="note">{band.here ? "Their steps have no stage in the factory as this machine loaded it." : `${bandTitle(band)} runs a release that sends no stage.`}</p>
          <div className="ftracks">{cards(none)}</div>
        </div>
      ) : null}
    </section>
  );
});

// The card a pointer rests on or the focus is in, by key, and each column's keys as last drawn.
const place = { held: null, drawn: new Map() };
const hold = (event) => {
  const card = event.target.closest?.(".fcard");
  if (card) place.held = card.dataset.key;
};
const leave = (event, floor) => {
  if (!event.relatedTarget?.closest?.(".fcard") && !floor?.contains(document.activeElement?.closest?.(".fcard") ?? null)) place.held = null;
};

// The phone's runner switch: one band at a time, by the address's `machine`.
const Switch = memo(function Switch({ bands, shown, href }) {
  return (
    <nav className="fswitch" aria-label="Machines">{bands.map((band) => (
      <a key={band.name ?? ""} href={withParam(href, "machine", band.name ?? "")} aria-current={band === shown ? "page" : undefined} onClick={(event) => { event.preventDefault(); replace(withParam(href, "machine", band.name ?? "")); }}>
        {bandTitle(band)}{band.stopped.length ? <span className="fn stop">{band.stopped.length}</span> : null}
      </a>
    ))}</nav>
  );
});

/**
 * The floor of `rows`, Work's active rows after the search and the filters. `ended` adds each band's
 * Answered fold, and `queue` names this runner and the runners whose lease lapsed.
 */
export const Floor = memo(function Floor({ rows, ended, queue, href, wide, compact, current, machine, query }) {
  const flows = useFlows().data;
  const agents = useMemo(() => agentsOf(flows), [flows]);
  const faceOf = useMemo(() => faces(agents.values()), [agents]);
  const bands = floorOf(rows, ended, queue?.unheard, queue?.runner ?? "");
  const node = useRef(null);
  const cardOf = (key) => document.querySelector(`.floor .fcard[data-key="${CSS.escape(String(key))}"]`);
  // Where the held card stands before this draw lands, read from the page as it still is.
  const before = place.held && cardOf(place.held)?.getBoundingClientRect().top;
  const shown = compact && bands.length > 1 ? bands.find((band) => (band.name ?? "") === machine) ?? bands[0] : null;
  const laid = (shown ? [shown] : bands).map((band) => [band, place.held ? steady(place.drawn, band.name, band.columns) : band.columns]);
  // A floor that goes holds no card, so the next one draws in its own order.
  useLayoutEffect(() => () => { place.held = null; place.drawn = new Map(); }, []);
  useLayoutEffect(() => {
    place.drawn = new Map(laid.flatMap(([band, columns]) => Object.entries(columns).map(([stage, list]) => [`${band.name} ${stage}`, list.map(slotKey)])));
    const card = place.held && before != null && cardOf(place.held);
    const moved = card ? card.getBoundingClientRect().top - before : 0;
    if (moved) scrollerOf(card).scrollTop += moved;
  });
  return (
    <div className="floor" ref={node} onPointerOver={hold} onFocus={hold} onPointerOut={(event) => leave(event, node.current)} onBlur={(event) => leave(event, node.current)}>
      {shown ? <Switch bands={bands} shown={shown} href={href} /> : null}
      <div className="stagehead ftracks" aria-hidden="true">{STAGES.map(([stage, name]) => <span key={stage} className="sname"><Icon name={STAGE_ICONS[stage]} size="s15" />{name}</span>)}</div>
      {laid.map(([band, columns]) => <Band key={band.name ?? ""} band={band} columns={columns} agents={agents} faceOf={faceOf} current={current} wide={wide} query={query} />)}
    </div>
  );
});
