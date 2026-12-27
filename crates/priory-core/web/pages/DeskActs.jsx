// The Desk's acts on an item that is not an ask (DESIGN.md, Desk): Read, Release and Done, each the
// twin of its CLI verb, and the rows of what waits but is not the person's turn.
import { memo, useState } from "react";
import { cache, refresh } from "../data.js";
import { askHeading, routedMark, runnerOf, sentNote } from "../asks.js";
import { actionNote, batchParts, commentWords, dueParts, noteView, plural, rowAction, taskRepo } from "../desk.js";
import { role } from "../icons.js";
import { post, refuse, session } from "../session.js";
import { prStack } from "../stack.js";
import { store } from "../store.js";
import { taskLabel } from "../tasks.js";
import { Icon, Tile } from "../components/Icon.jsx";
import { Holders } from "../components/Jam.jsx";
import { Line1 } from "../components/Lists.jsx";
import { TaskActs } from "../components/TaskActs.jsx";
import { Linked, Time } from "../components/Text.jsx";
import { Key } from "../components/Turn.jsx";
import { useStore } from "../hooks/useData.js";

// What the page holds beyond the reads: the item whose act is in flight, each one's last refusal,
// and the items leaving, as `report-9` or `todo-5`. A row folds away as the person presses, since
// the live read can drop it before the answer lands, and comes back with its refusal (DESIGN.md, Motion).
const acts = store({ rowBusy: null, rowNotices: new Map(), todoBusy: null, todoNotices: new Map(), leaving: new Set() });
const set = (part) => acts.set({ ...acts.get(), ...part });
const leaves = (key, on) => {
  const leaving = new Set(acts.get().leaving);
  if (on) leaving.add(key);
  else leaving.delete(key);
  set({ leaving });
};
// How long a row the server took stays folded while a read still lists it.
export const LEAVE_MS = 10_000;
// A row the server took stays folded until a desk read no longer lists it, or until LEAVE_MS, when it
// unfolds with `stuck`.
function leaveOnRead(key, stuck) {
  const listed = () => cache.getQueryData(["desk"])?.items.some((item) => `${item.kind}-${item.id}` === key);
  const done = () => { clearTimeout(timer); stop(); leaves(key, false); };
  const timer = setTimeout(() => { done(); stuck(); }, LEAVE_MS);
  const stop = cache.getQueryCache().subscribe(() => { if (!listed()) done(); });
  if (!listed()) done();
}
const STUCK = "The desk still lists it. Refresh, or try again.";

/** Whether the item `key`, such as `todo-5`, is leaving: it takes no press and leaves the Tab order. */
export const useLeft = (key) => useStore(acts).leaving.has(key);

/** Read on a report and Release on a held task, the twins of `priory inbox read` and `priory release`. Resolves true once it applied. */
export async function rowAct(item, revision) {
  const action = rowAction(item, revision);
  const id = `${item.kind}-${item.id}`;
  set({ rowBusy: id });
  leaves(id, true);
  let reply;
  try {
    reply = await post(action.path, action.body);
  } catch {
    reply = { status: 0, body: { error: "the connection dropped" } };
  }
  const { status, body } = reply;
  if (status === 401) {
    set({ rowBusy: null });
    leaves(id, false);
    refuse();
    return false;
  }
  const rowNotices = new Map(acts.get().rowNotices);
  if (status === 200) rowNotices.delete(id);
  else rowNotices.set(id, actionNote(action.label, status, body));
  set({ rowBusy: null, rowNotices });
  if (status === 200) leaveOnRead(id, () => set({ rowNotices: new Map(acts.get().rowNotices).set(id, STUCK) }));
  else leaves(id, false);
  await refresh();
  return status === 200;
}

/** Read or Release, with its refusal under it. `onDone` hears that it applied. */
const RowActs = memo(function RowActs({ item, revision, prefix = "", onDone }) {
  const { rowBusy, rowNotices, leaving } = useStore(acts);
  const { failed } = useStore(session);
  const action = rowAction(item, revision);
  const id = `${item.kind}-${item.id}`;
  // A cached desk has no revision yet: Release waits for the live read, or it would skip the 409 check.
  const left = leaving.has(id);
  const busy = rowBusy !== null || left || Boolean(failed) || Object.values(action.body).includes(undefined);
  const pending = rowBusy === id;
  const notice = rowNotices.get(id);
  return (
    <>
      <span className="task-acts"><button type="button" id={`${prefix}row-${id}`} className="btn secondary act" aria-disabled={busy ? "true" : "false"} aria-busy={pending ? "true" : undefined} data-left={left ? "" : undefined} onClick={() => { if (!busy) rowAct(item, revision).then((done) => done && onDone?.()); }}>{pending ? action.pending : action.label}</button></span>
      {notice ? <p className="note acts-note" role="status">{notice}</p> : null}
    </>
  );
});

/** Done on a to-do, as `priory todo done`. Resolves true once it applied. */
export async function markDone(id) {
  set({ todoBusy: id });
  leaves(`todo-${id}`, true);
  let reply;
  try {
    reply = await post(`/api/todos/${id}/done`, {});
  } catch {
    reply = { status: 0, body: { error: "the connection dropped" } };
  }
  const { status, body } = reply;
  if (status === 401) {
    set({ todoBusy: null });
    leaves(`todo-${id}`, false);
    refuse();
    return false;
  }
  const todoNotices = new Map(acts.get().todoNotices);
  if (status === 200) todoNotices.delete(id);
  else todoNotices.set(id, status === 503 ? "Could not send: no priory daemon runs beside this server. Start priory daemon, then send again."
    : status === 504 || status === 0 ? "The daemon may have applied this but did not confirm it. Check the desk before you send again."
      : `Could not mark it done: ${body.error || `the server answered ${status}`}.`);
  set({ todoBusy: null, todoNotices });
  if (status === 200) leaveOnRead(`todo-${id}`, () => set({ todoNotices: new Map(acts.get().todoNotices).set(id, STUCK) }));
  else leaves(`todo-${id}`, false);
  await refresh();
  return status === 200;
}

const TodoDone = memo(function TodoDone({ id, prefix = "", onDone }) {
  const { todoBusy, todoNotices, leaving } = useStore(acts);
  const { failed } = useStore(session);
  const left = leaving.has(`todo-${id}`);
  const busy = todoBusy !== null || left || Boolean(failed);
  const notice = todoNotices.get(id);
  return (
    <>
      <span className="task-acts"><button type="button" id={`${prefix}todo-${id}`} className="btn secondary act" aria-disabled={busy ? "true" : "false"} aria-busy={todoBusy === id ? "true" : undefined} data-left={left ? "" : undefined} onClick={() => { if (!busy) markDone(id).then((done) => done && onDone?.()); }}>Done</button></span>
      {notice ? <p className="note acts-note" role="status">{notice}</p> : null}
    </>
  );
});

// The time a draw compares due times with; useMinute draws the Desk again each minute.
const now = () => Date.now();

/** A to-do's text with its due time in local time; the `<time>` keeps the UTC time (DESIGN.md, Copy). */
export const TodoText = ({ item }) => {
  const due = dueParts(item.what, now());
  return due ? <><Linked text={`${due.text}, due `} /><Time iso={due.iso} text={due.label} /></> : <Linked text={item.what} />;
};

export const stoppedKind = (item) => ["blocked", "failed"].includes(item.kind);

// A task's own title, from the tasks listing.
const taskOf = (tasks, id) => (id == null ? null : (tasks || []).find((task) => task.id === id) ?? null);
const ownTitle = (task) => task?.title || task?.tldr || null;
/** An ask item's question, which its `what` holds with the options after it. */
const questionOf = (item) => item.question ?? item.what;
/** The ask a desk item stands for when the asks listing lacks it: its question, without options. */
export const askOfItem = (item, state = "open") => ({ ...item, question: questionOf(item), options: [], state });

/**
 * The title of a turn, on its row and its card (DESIGN.md, Desk): an ask's heading, a note's title, a
 * comment's subject, a jam's or a stall's sentence, a task's own title, else the daemon's words. An
 * alarm report of no task and no note, as the intake's, takes the daemon's title, since its line can
 * quote an error.
 */
export function turnTitle(item, ask, tasks) {
  if (item.kind === "ask") return askHeading(ask ?? askOfItem(item));
  if (item.kind === "report") return (item.priority === "alarm" && !item.note && item.task == null ? item.title : null) ?? noteView(item).title;
  if (item.kind === "comment") return commentWords(item.what).title;
  if (item.kind === "jam" || item.kind === "stall") return item.title ?? item.what;
  if (item.task != null && item.kind !== "batch") return ownTitle(taskOf(tasks, item.task)) ?? item.what;
  return item.title ?? item.what;
}

/**
 * The one sentence under a turn's title, or null: what the agent recommends or the command it runs,
 * why a task stopped, why a comment reached no agent, else the daemon's words when the title is not them.
 */
export function turnLine(item, ask, tasks, title = turnTitle(item, ask, tasks)) {
  // What this desk sent to another runner's ask, or why that runner refused it, comes first.
  const sent = sentNote(ask);
  if (sent) return <span className={sent.refused ? "t-warn" : "t-action"}>{sent.text}</span>;
  if (ask?.command?.argv) return <>Runs <span className="mono">{ask.command.argv.join(" ")}</span></>;
  if (ask?.recommendation) return `The agent recommends ${ask.recommendation}`;
  if (stoppedKind(item)) return taskOf(tasks, item.task)?.reason ?? item.what;
  if (item.kind === "comment") return commentWords(item.what).line;
  // A jam's `what` lists its holders, which its card draws as a list.
  if (item.kind === "jam") return item.next ?? null;
  // An ask's other words repeat its question; its runner is on the meta line.
  if (item.kind === "ask") return null;
  const words = item.kind === "report" ? noteView(item).text : item.what;
  return [words, item.turn?.why].find((text) => text && !repeats(text, title)) ?? null;
}

// Whether `text` only says `title` again, as a note's text that opens with its cut title does.
const repeats = (text, title) => {
  const plain = (words) => String(words).replace(/^priory: /, "").replace(/…$/, "").trim().toLowerCase();
  return plain(text).startsWith(plain(title)) || plain(title).startsWith(plain(text));
};

/** A turn's meta line: its task key, step and runner, else what kind of turn it is. */
export const TurnMeta = ({ item, ask }) => {
  const kind = item.kind === "unrouted" ? "unrouted event" : item.kind === "memories" ? "memory candidates" : item.kind === "report" ? "report" : null;
  return <span className="meta">{item.key ? <Key value={item.key} /> : null}{item.step ? <span>{item.step}</span> : null}{runnerOf(ask) ?? item.runner ? <span>{runnerOf(ask) ?? item.runner}</span> : null}{ask?.revision > 1 ? <span>{`revision ${ask.revision}`}</span> : null}{routedMark(ask) ? <span className="tag routed">{routedMark(ask)}</span> : null}{kind ? <span>{kind}</span> : null}</span>;
};

/** The acts of an item that is not an ask, or null when it has none. */
export function itemActs(item, revision, prefix = "", onDone = undefined) {
  if (stoppedKind(item)) return <TaskActs task={item.task} state={item.kind} revision={revision} prefix={prefix} />;
  if (item.kind === "todo") return <TodoDone id={item.id} prefix={prefix} onDone={onDone} />;
  return rowAction(item, revision) ? <RowActs item={item} revision={revision} prefix={prefix} onDone={onDone} /> : null;
}

// "3 PRs" for a task with a stack of two or more. The desk carries no stacks; the tasks listing does.
const PrsTag = ({ id, tasks }) => {
  const { label } = prStack(tasks.find((each) => each.id === id)?.stack);
  return label ? <span className="tag">{label}</span> : null;
};

/** The tile state of a desk item. An uncertain command, like an uncertain prompt, waits on a person to check what happened. */
export const itemTile = (item) => (["prompt", "command"].includes(item.kind) ? "prompt" : ["blocked", "failed", "held", "batch", "todo", "memories"].includes(item.kind) ? item.kind : item.kind === "report" ? "lost" : "queued");

/** The key of an item's task, a link to its task page or batch, else plain. */
export const ItemKey = ({ item }) => {
  if (item.kind === "batch") return <a className="mono" href={`/batches/${item.id}`}>{taskLabel(item.key)}</a>;
  if (item.task != null && item.key) return <a className="mono" href={`/tasks/${item.task}`} title={`task ${item.task}`}>{taskLabel(item.key)}</a>;
  return item.key ? <span className="mono">{taskLabel(item.key)}</span> : null;
};

export const ItemRow = memo(function ItemRow({ item, tasks, revision }) {
  const left = useLeft(`${item.kind}-${item.id}`);
  if (item.kind === "memories") return <MemoriesRow item={item} />;
  if (item.kind === "jam") return <JamRow item={item} left={left} />;
  const kind = itemTile(item);
  const { line, next } = item.kind === "batch" ? batchParts(item.what) : { line: item.kind === "ask" ? questionOf(item) : item.what, next: null };
  const repo = taskRepo(tasks, item.task);
  return (
    <div className="row" inert={left}>
      <Tile state={kind} />
      <Line1 age={<span className="age"><Time iso={item.since} /></span>}><ItemKey item={item} /><span>{item.step || ""}</span><span>{item.kind}</span>{item.task && item.kind !== "batch" ? <PrsTag id={item.task} tasks={tasks} /> : null}</Line1>
      <span className={`l2 r t-${role(kind)}`}><Linked text={line} repo={repo} /></span>{next ? <span className="l3"><Linked text={next} repo={repo} /></span> : null}
      {itemActs(item, revision)}</div>
  );
});

// A queue jam: its short title, the head's key, title and runner, what happens next and what holds the room.
const JamRow = memo(function JamRow({ item, left }) {
  const head = item.head ?? {};
  return (
    <div className="row jam" inert={left}>
      <Tile state="queued" />
      <Line1 age={<span className="age"><Time iso={item.since} /></span>}>{head.key ? <span className="mono">{taskLabel(head.key)}</span> : null}{head.title ? <span>{head.title}</span> : null}{item.runner ? <span>{item.runner}</span> : null}</Line1>
      <span className="l2">{turnTitle(item)}</span>
      {item.next ? <span className="l3"><span>{item.next}</span></span> : null}
      <Holders holders={item.holders} />
    </div>
  );
});

// The one row of every memory candidate that waits, which opens their review list.
const MemoriesRow = memo(function MemoriesRow({ item }) {
  const count = item.candidates?.length ?? 0;
  return (
    <a className="row" href="/menu/memories">
      <Tile state="memories" />
      <Line1 age={<span className="age"><Time iso={item.since} /></span>}><span>memories</span><span>{plural(count, "candidate")}</span></Line1>
      <span className="l2 r">{(item.candidates || []).map((candidate) => candidate.name).join(", ")}</span>
      <span className="l3"><span>Accept or drop each before other tasks get it</span></span>
      <span className="chev"><Icon name="chevron-right" size="s15" /></span></a>
  );
});

/**
 * A chain of planned holds (DESIGN.md, Desk): one line that asks for nothing, which opens to its
 * held rows and their Release buttons.
 */
export const PlannedRow = memo(function PlannedRow({ chain, tasks, revision }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" className="row one calm planned" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Tile state="planned" /><span>{chain.line}</span><span className="num">{chain.items.length}</span><span className="chev"><Icon name={open ? "chevron-up" : "chevron-down"} size="s15" /></span></button>
      {open ? <div className="planned-held">{chain.items.map((item) => <ItemRow key={`${item.kind}-${item.id}`} item={item} tasks={tasks} revision={revision} />)}</div> : null}
    </>
  );
});
