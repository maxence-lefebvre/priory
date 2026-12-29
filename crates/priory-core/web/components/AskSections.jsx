// The parts of an ask that its page and the Desk's card both draw under its question: what the
// agent asks, the plan it approves, its history and its command, and the reads they rest on.
import { memo } from "react";
import { useQuery } from "@tanstack/react-query";
import { askBody, byLine, planElsewhere, planLocked, planUnread, runnerOf, submitted } from "../asks.js";
import { refresh } from "../data.js";
import { plural } from "../desk.js";
import { session } from "../session.js";
import { useBatch } from "../hooks/useBatch.js";
import { usePageReads } from "../hooks/useData.js";
import { Closes, LaneGraph, LaneKey, PlanNote, Splits } from "../pages/Batch.jsx";
import { Icon, Tile } from "./Icon.jsx";
import { Markdown } from "./Md.jsx";
import { PicturesOf } from "./Pictures.jsx";
import { Section, TaskSections } from "./TaskSections.jsx";
import { Time } from "./Text.jsx";

// The argv word by word, each in its own box, so a space, a quote or an empty word shows as it is.
// One that `scrolls` stands in a dock and scrolls inside itself, so a long command shows whole.
export const CommandBlock = memo(function CommandBlock({ ask, note, scrolls = false }) {
  const { argv, target, dir } = ask.command;
  return (
    <div className="cmd" tabIndex={scrolls ? 0 : undefined} role={scrolls ? "region" : undefined} aria-label={scrolls ? "Command" : undefined}><ol className="argv" aria-label="Command, word by word">{argv.map((word, at) => <li key={at}><code>{word}</code></li>)}</ol>
      <small>In <span className="mono">{dir}</span>{` (${target}). ${note}`}</small></div>
  );
});


// History: every revision and refused answer, newest first; an ask listed before Priory kept them shows its current revision.
const AskHistory = memo(function AskHistory({ ask }) {
  const dated = [
    ...(ask.revisions || [{ revision: ask.revision, at: ask.since, answer: ask.answer, answered_at: ask.answered_at }]).flatMap((revision) => [
      [revision.at, <li key={`r${revision.revision}`}><Tile state="ask" size="sm" /><span>Asked revision <b>{revision.revision}</b>{revision.question ? `: ${revision.question}` : ""}</span><Time iso={revision.at} /></li>],
      ...(revision.answer == null ? [] : [[revision.answered_at || revision.at, <li key={`a${revision.revision}`}><Tile state="answered" size="sm" /><span>Answered <b>{revision.answer}</b>{ask.state === "answered" && revision.revision === ask.revision ? byLine(ask) : ""}</span><Time iso={revision.answered_at || revision.at} /></li>]]),
    ]),
    ...(ask.refused || []).map((refusal, at) => [refusal.at, <li key={`x${at}`}><Tile state="refused" size="sm" /><span className="t-warn"><b>Refused:</b>{` ${refusal.answer}, sent for revision ${refusal.revision} from ${refusal.by}: ${refusal.why}`}</span><Time iso={refusal.at} /></li>]),
    ...submitted(ask).map((sent, at) => [sent.at, <li key={`s${at}`}><Tile state={sent.tile} size="sm" /><span className={sent.tile === "refused" ? "t-warn" : ""}>{sent.text}</span><Time iso={sent.at} /></li>]),
  // Built oldest first; reversed, entries of the same second stay newest first through the stable sort.
  ].reverse().sort(([a], [b]) => b.localeCompare(a));
  const items = dated.map(([, item]) => item);
  if (ask.state === "withdrawn") items.unshift(<li key="w"><Tile state="withdrawn" size="sm" /><span>{`Withdrawn${ask.withdrawn_why ? `: ${ask.withdrawn_why}` : ""}`}</span><span /></li>);
  return <section className="sect" id="history"><div className="sh"><Icon name="history" size="s15" />Answer history</div><ol className="hist">{items}</ol></section>;
});

/**
 * What the agent asks, on the ask's page and as the open ask's entry of its task's thread, after `head`.
 * In the reader, `sure` follows the agent's sentence: how sure it is, and why autopilot left the ask.
 */
export const Why = memo(function Why({ ask, id = "why", head, quiet = false, by = null, sure = null, children }) {
  const body = askBody(ask);
  const pick = by && ask.recommendation && ask.rationale ? <Says ask={ask} /> : null;
  const says = pick || sure ? <>{pick}{sure}</> : null;
  // On the Desk's card the title is the question, so a Why with nothing more is left out.
  // With no words of the agent's, how sure it is stands alone, under no byline or heading.
  if (quiet && !(body || head || ask.text || ask.tradeoff || ask.what_waits || children || pick)) return sure;
  // The reader opens the agent's words with who says them, in place of a heading.
  const Wrap = by ? Said : Section;
  return (
    <Wrap id={id} icon="message-text" title="What the agent asks" by={by} meta={ask.run ? <>run <span className="mono">{ask.run}</span></> : null}>
      {says}<PicturesOf pictures={ask.pictures}>{head}{body ? <Markdown text={body} repo={ask.repo} /> : null}
        {ask.text || !(body || head || quiet) ? <Markdown text={ask.text || ask.question} repo={ask.repo} /> : null}</PicturesOf>
      {ask.tradeoff ? <p className="fact"><Icon name="scale" size="s15" /><span><b>Trade-off.</b>{` ${ask.tradeoff}`}</span></p> : null}
      {ask.what_waits ? <p className="fact"><Icon name="hourglass" size="s15" /><span><b>What waits.</b>{` ${ask.what_waits}`}</span></p> : null}{children}</Wrap>
  );
});

/** The agent's words under its byline `by`, in the reader. */
const Said = ({ id, by, children }) => <section className="sect said" id={id}>{by}{children}</section>;

/** The agent's pick in its own voice, when it said why: the star on the option already names the pick alone. */
const Says = ({ ask }) => <p className="says">{"I recommend "}<b>{ask.recommendation}</b>{`. ${ask.rationale}`}</p>;

/** The command an answer of `ask` runs, or the one an outside asker attached. */
const Command = memo(function Command({ ask, owner }) {
  if (!ask.command) return null;
  if (typeof ask.command === "string") {
    return (
      <section className="sect" id="command"><div className="sh"><Icon name="terminal" size="s15" />Command the asker attached</div>
        <div className="cmd"><span className="mono">{`$ ${ask.command}`}</span><small>Priory stores this command and never runs it: the ask came from outside Priory.</small></div></section>
    );
  }
  return (
    <section className="sect" id="command"><div className="sh"><Icon name="terminal" size="s15" />Command an answer runs</div>
      <CommandBlock ask={ask} note={`${owner ? `Runs on ${owner} when` : "Runs when"} answered ${ask.command.runs.join(" or ")}. Bound to revision ${ask.revision}. Runs at most once.`} /></section>
  );
});


/** The go ask's batch, once the batch names this ask as its go, read for this revision of the ask. */
export function useGoBatch(ask) {
  // Another runner's batch lives on that runner; this server cannot read its plan.
  const which = ask?.key?.startsWith("batch:") && !runnerOf(ask) ? ask.key : null;
  const result = useBatch(which, ask?.revision ?? null);
  const enabled = Boolean(which);
  const batch = enabled && result.data?.ask === ask.id ? result.data : null;
  return { batch, read: enabled ? result.data ?? null : null, error: enabled ? result.error : null };
}

// The ask's task as /api/tasks/{id} serves it, read again with each refresh.
// Like a page's own read, it waits while the session failed: the listings' reads heal it.
// Another runner's task lives there, so its ask brings only the plan it posted. An ask whose
// asker attached a plan brings it too, in place of its task's.
export function useAskTask(ask) {
  const id = ask?.task && !runnerOf(ask) ? ask.task : null;
  const reads = usePageReads();
  const result = useQuery({ queryKey: ["task", id], enabled: reads && id !== null });
  const own = ask?.plan_file ? { plan_file: ask.plan_file, repo: ask.repo } : undefined;
  if (id) return own && result.data ? { ...result, data: { ...result.data, ...own } } : result;
  return { data: own, error: null };
}


// The agent's pick and what follows it.
export const Recommended = ({ ask, card = false }) => {
  if (!ask.recommendation) return null;
  const then = ask.next_action ? <span className="then"><Icon name="corner-down-right" size="s15" /><span>{ask.next_action}</span></span> : null;
  // In the reader the starred option names the pick and the agent says why under its name, so only what follows stays here.
  if (card) return then ? <div className="rec">{then}</div> : null;
  return <div className="rec"><span><b>{`Recommended: ${ask.recommendation}.`}</b></span>{then}</div>;
};

// The irreversible step's history, when the server has one to tell.
export const RiskLine = ({ ask }) => (ask.risk_estimate?.line ? <p className="note"><Icon name="lock" size="s15" /><span>{ask.risk_estimate.line}</span></p> : null);

// Where another runner's ask keeps its plan, and where an answer to it goes.
export const RunnerNotes = ({ ask, owner }) => (
  <>{planElsewhere(ask) ? <p className="note"><Icon name="layers" size="s15" /><span>{planElsewhere(ask)}</span></p> : null}
    {owner ? <p className="note"><Icon name="corner-down-right" size="s15" /><span>{`This ask belongs to ${owner}. Your answer goes there through the log, and ${owner} applies it when it reads it. Snooze stays on ${owner}.`}</span></p> : null}</>
);

// The plan's place while it loads, so nothing moves under a tap once it draws. A failed read says why and offers Retry.
const PlanWait = memo(function PlanWait({ ask, error }) {
  return (
    <section className="sect pwait" id="plan" aria-busy={error ? undefined : "true"}><div className="sh"><Icon name="check" size="s15" />Plan</div>
      {error
        ? <p className="note warn" role="status"><Icon name="circle-x" size="s15" /><span>{`Could not read the plan of revision ${ask.revision}: ${error}.`}</span><button type="button" className="ghost" onClick={() => refresh().catch(() => {})}>Retry</button></p>
        : <p className="note">{`Reading the plan of revision ${ask.revision}.`}</p>}</section>
  );
});

// Whether the history says more than that the ask was asked once.
const historyShown = (ask) => (ask.revisions?.length ?? 1) > 1 || (ask.refused?.length ?? 0) > 0 || submitted(ask).length > 0;

/**
 * What an ask's page holds under its question: what the agent asks, the plan it approves, its
 * history and its command. The Desk's card draws the same, with `notes` after what the agent asks,
 * no second copy of its title, and the history once there is more than one revision.
 */
export const AskSections = memo(function AskSections({ ask, task, taskError, batch, batchRead, batchError, editable = false, card = false, by = null, sure = null, notes = null }) {
  const planError = (ask.approves_plan ? taskError : batchError)?.message;
  const waits = ask.state === "open" && planLocked(ask, task, batchRead);
  // Why leads, then the plan; the task's thread holds the rest of the task.
  const lead = (task?.plan_file || task?.plan) && !batch && !planUnread(ask, task);
  // A task read again that failed keeps its last read, and says so (DESIGN.md, Error). Offline, the strip says it.
  const unread = task && taskError && !session.get().failed ? <p className="note" role="status">{`Could not read task ${ask.task} again: ${taskError.message}. This is its last read.`}</p> : null;
  // A go ask reads its batch's plan first; the planning task's own plan result says the same.
  const plan = batch ? (
    <>
      <section className="sect" id="batchplan"><div className="sh"><Icon name="layers" size="s15" />{`Plan, ${plural(batch.entries.length, "task")} in start order`}<span className="meta">{`rev ${batch.plan_revision}`}</span></div><LaneKey /><LaneGraph batch={batch} editable={editable} /><PlanNote batch={batch} /></section>
      <Closes batch={batch} /><Splits batch={batch} />
    </>
  ) : null;
  return (
    <>
      <Why ask={ask} quiet={card} by={by} sure={sure} />{notes}{plan}{unread}{waits ? <PlanWait ask={ask} error={planError} /> : null}{lead ? <TaskSections task={task} only={["plan"]} ask={ask} /> : null}
      {card && !historyShown(ask) ? null : <AskHistory ask={ask} />}<Command ask={ask} owner={runnerOf(ask)} />
    </>
  );
});

