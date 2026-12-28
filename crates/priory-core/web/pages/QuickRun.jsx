// Quick run (DESIGN.md, Quick run): the asks whose every option can be undone, one under another, each
// answered with one press. An answered ask keeps its row as its own 5 s strip with Undo, and the run
// keeps the order it first showed until the person leaves it.
import { memo, useEffect, useMemo, useRef } from "react";
import { askHeading, heldOf } from "../asks.js";
import { cardHref, deckOf, plural } from "../desk.js";
import { faceIndex, faces } from "../faces.js";
import { agentOf, agentsOf } from "../floor.js";
import { quickAsks, rowState, runOrder, takes } from "../quick.js";
import { store } from "../store.js";
import { taskLabel } from "../tasks.js";
import { Icon } from "../components/Icon.jsx";
import { Markdown } from "../components/Md.jsx";
import { useStore } from "../hooks/useData.js";
import { useFlows } from "../hooks/useFlows.js";
import { AskNotice, CardOptions, HeldAnswer, SHOWN_MS, TookBack, answers, oneTap, undoLast } from "./Asks.jsx";
import { Byline } from "./DeskReader.jsx";
import { KindIcon } from "./DeskLists.jsx";

// The run on screen: its ids in the order it first showed them, the copy of each ask it first drew,
// the answer this page sent to each, the ask in focus and when the focus last moved.
const EMPTY = () => ({ order: null, first: new Map(), sent: new Map(), at: null, movedAt: -Infinity });
const run = store(EMPTY());
const patch = (part) => run.set({ ...run.get(), ...part });

// Every option still goes out on one tap: none the daemon refused to hold.
const quick = (ask) => takes(ask) && ask.options.every((option) => oneTap(ask, option));

/** The ids of the rows still to answer, in the run's order. */
const openIds = () => [...document.querySelectorAll(".qrun .qask[data-id]")].map((row) => row.dataset.id);

function focusOn(id) {
  patch({ at: id, movedAt: Date.now() });
}

/** Moves the focus `step` asks on, round the open ones. */
function move(step) {
  const ids = openIds();
  if (!ids.length) return;
  const at = ids.indexOf(run.get().at);
  focusOn(ids[(Math.max(at, 0) + step + ids.length) % ids.length]);
}

/**
 * Quick run's keys: J and K move, 1 to 9 answer the ask in focus, Z takes back the newest answer
 * still held. A digit within SHOWN_MS of a move answers nothing: it was meant for the ask before.
 */
export function runKey(event) {
  const name = event.key.toLowerCase();
  const digit = /^[1-9]$/.test(event.key);
  if (!digit && !["j", "k", "z"].includes(name)) return false;
  if (event.repeat) return true;
  if (name === "z") undoLast();
  else if (!digit) move(name === "j" ? 1 : -1);
  else if (Date.now() - run.get().movedAt >= SHOWN_MS) {
    document.querySelector(`.qrun .qask[aria-current="true"] .card-opts [data-answer="${Number(event.key) - 1}"]`)?.click();
  }
  return true;
}

// A horizontal swipe of more than 65 px moves to the next or previous ask; no swipe ever answers.
const SWIPE_PX = 65;
function useSwipe(node) {
  useEffect(() => {
    const element = node.current;
    if (!element) return undefined;
    let start = null;
    const down = (event) => { start = event.touches.length === 1 ? event.touches[0] : null; };
    const up = (event) => {
      if (!start) return;
      const dx = event.changedTouches[0].clientX - start.clientX;
      const dy = event.changedTouches[0].clientY - start.clientY;
      start = null;
      if (Math.abs(dx) <= SWIPE_PX || Math.abs(dx) <= Math.abs(dy) * 2) return;
      // The touch ends no tap: a swipe that ends on an option leaves it unpressed.
      if (event.cancelable) event.preventDefault();
      move(dx < 0 ? 1 : -1);
    };
    element.addEventListener("touchstart", down, { passive: true });
    element.addEventListener("touchend", up, { passive: false });
    return () => {
      element.removeEventListener("touchstart", down);
      element.removeEventListener("touchend", up);
    };
  }, [node]);
}

/** The agent's words on an ask: its reason for the pick, else its short text. */
const Says = ({ ask }) => (ask.rationale ? <p className="says">{ask.rationale}</p> : ask.text ? <div className="says"><Markdown text={ask.text} repo={ask.repo} /></div> : null);

// One ask to answer: its kind, key and title, who asks, what they say and the trade-off, then its options.
const RunAsk = memo(function RunAsk({ ask, by, current, changed, onAnswered }) {
  const id = String(ask.id);
  const heading = askHeading(ask);
  const notice = useStore(answers).notices.has(ask.id);
  return (
    <section className={`qask${current ? " current" : ""}`} data-id={id} aria-current={current ? "true" : "false"} aria-labelledby={`q-${id}`} tabIndex={-1} onFocusCapture={() => { if (!current) focusOn(id); }}>
      <div className="qtext">
        <p className="qhead"><KindIcon kind="quick" /><a className="mono" href={cardHref(`ask:${id}`)} title="Open it on the Desk">{ask.key ? taskLabel(ask.key) : "Ask"}<Icon name="chevron-right" size="s15" /></a>
          {changed ? <span className="t-warn">{`The question changed: revision ${ask.revision}`}</span> : null}</p>
        <h2 id={`q-${id}`}>{heading}</h2>
        {by}<Says ask={ask} />
        {ask.tradeoff ? <p className="qtrade"><b>Trade-off</b>{` · ${ask.tradeoff}`}</p> : null}
      </div>
      <div className="qopts"><CardOptions key={`${id}:${ask.revision}`} ask={ask} fit notice={false} label={`Options for ${heading}`} onAnswered={onAnswered} />
        {notice ? <><AskNotice id={ask.id} /><a className="qback" href={cardHref(`ask:${id}`)}>Back to it on the Desk</a></> : null}</div>
    </section>
  );
});

// What a row says once it is no longer to answer here.
const SETTLED = {
  sent: (sent) => <><b>Answered</b>{` ${sent}. Sent.`}</>,
  elsewhere: (_, ask) => <><b>Answered elsewhere</b>{ask?.answer ? `: ${ask.answer}` : ""}{". Nothing was sent from here."}</>,
  gone: () => <><b>No longer waits.</b>{" It was answered or withdrawn elsewhere."}</>,
  reading: () => <><b>Needs reading now.</b>{" Its options cannot all be undone."}</>,
};

// A row no longer to answer: its strip with Undo while its answer is held, else what happened, with the way to its ask.
const Settled = memo(function Settled({ state, id, ask, sent, title }) {
  return (
    <div className={`qdone q-${state}`} data-settled={id}>
      {state === "held" ? <HeldAnswer ask={ask} /> : <p><span>{SETTLED[state](sent, ask)}</span><q>{title}</q>{state === "reading" ? <a href={cardHref(`ask:${id}`)}>Open it</a> : null}</p>}
    </div>
  );
});

/** The run's bar: back to the Desk, the title, how many are left, the keys and a step either way. */
const Bar = memo(function Bar({ left, phone }) {
  return (
    <div className="qbar">
      <a className="back" href="/"><Icon name="chevron-left" size="s20" />Desk</a>
      <h1 tabIndex={-1}>Quick run</h1><span className="num">{`${left} left`}</span>
      {phone ? null : <span className="keys"><span><kbd>J</kbd><kbd>K</kbd>move</span><span><kbd>1</kbd>to<kbd>9</kbd>answer</span><span><kbd>Z</kbd>undo</span></span>}
      <button type="button" className="iconbtn" aria-label="Previous ask (K)" disabled={left < 2} onClick={() => move(-1)}><Icon name="chevron-up" size="s20" /></button>
      <button type="button" className="iconbtn" aria-label="Next ask (J)" disabled={left < 2} onClick={() => move(1)}><Icon name="chevron-down" size="s20" /></button>
    </div>
  );
});

/** Quick run over the Desk's listings `data`. */
export const QuickRun = memo(function QuickRun({ data, phone }) {
  const state = useStore(run);
  // A hold the daemon refused comes with a notice: the ask's row then needs reading.
  useStore(answers);
  const { desk, listing, tasks } = data;
  const asks = listing.asks;
  const order = runOrder(state.order, quickAsks(deckOf(desk, asks), asks));
  const byId = new Map(asks.map((ask) => [String(ask.id), ask]));
  const flows = useFlows().data;
  const agents = useMemo(() => agentsOf(flows), [flows]);
  const faceOf = useMemo(() => faces(agents.values()), [agents]);
  const byTask = new Map(tasks.map((task) => [task.id, task]));
  const rows = order.map((id) => {
    const ask = byId.get(id);
    const sent = state.sent.get(id) ?? null;
    return { id, ask, copy: ask ?? state.first.get(id), sent, state: rowState(ask, sent, quick) };
  });
  const open = rows.filter((row) => row.state === "open").map((row) => row.id);
  const at = open.includes(state.at) ? state.at : open[0] ?? null;
  // The run keeps what it first showed, and each answer it saw held: a later read neither reorders
  // it nor drops an answered row.
  useEffect(() => {
    const first = new Map(state.first);
    const sent = new Map(state.sent);
    for (const row of rows) {
      if (row.ask && !first.has(row.id)) first.set(row.id, row.ask);
      if (row.state === "held" && sent.get(row.id) !== heldOf(row.ask).answer) sent.set(row.id, heldOf(row.ask).answer);
    }
    const grew = first.size !== state.first.size || order.length !== (state.order?.length ?? -1);
    if (grew || sent.size !== state.sent.size || rows.some((row) => sent.get(row.id) !== state.sent.get(row.id))) patch({ order, first, sent });
  });
  useEffect(() => () => run.set(EMPTY()), []);
  const scroll = useRef(null);
  useSwipe(scroll);
  useEffect(() => {
    const row = at && scroll.current?.querySelector(`.qask[data-id="${at}"]`);
    if (!row || state.movedAt === -Infinity) return;
    row.focus({ preventScroll: true });
    row.scrollIntoView?.({ block: phone ? "start" : "nearest" });
  }, [at, state.movedAt, phone]);
  const answered = (ask) => {
    const id = String(ask.id);
    const after = open.slice(open.indexOf(id) + 1).concat(open.slice(0, open.indexOf(id))).find((other) => other !== id);
    if (after) focusOn(after);
  };
  const byline = (ask) => {
    const task = byTask.get(ask.task);
    const agent = task ? agentOf(agents, { workflow: task.workflow, step: ask.step }) : null;
    return agent ? <Byline agent={agent} face={faceOf.get(agent) ?? faceIndex(agent)} machine={task.runner ?? data.queue?.runner ?? null} /> : null;
  };
  const done = rows.filter((row) => row.state === "held" || row.state === "sent").length;
  return (
    <div className="qrun" role="region" aria-label="Quick run">
      <Bar left={open.length} phone={phone} /><TookBack />
      <div className="scroll" ref={scroll}>
        {open.length ? null : <div className="qend"><h2>{rows.length ? "No quick asks left." : "No quick ask waits."}</h2>
          <p>{done ? `You answered ${plural(done, "ask")} here. Each answer can be taken back while its strip shows.` : "An ask whose every option can be undone shows here."}</p>
          <a className="btn secondary" href="/">Back to Desk</a></div>}
        {rows.map((row) => (row.state === "open"
          ? <RunAsk key={row.id} ask={row.ask} by={byline(row.ask)} current={row.id === at} changed={row.ask.revision > (state.first.get(row.id)?.revision ?? row.ask.revision)} onAnswered={answered} />
          : <Settled key={row.id} state={row.state} id={row.id} ask={row.ask} sent={row.sent} title={askHeading(row.copy ?? { question: "" })} />))}
      </div>
    </div>
  );
});
