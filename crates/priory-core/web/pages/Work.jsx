// Work (DESIGN.md, Work): every active task once, on the floor by machine and stage, or By turn under
// the party whose turn it is. By turn's room group keeps the queue's order, its Move menu and a drag;
// a wide screen opens the picked task in the reader beside either.
import { memo, useDeferredValue, useEffect, useLayoutEffect, useRef, useState } from "react";
import { DragDropProvider } from "@dnd-kit/react";
import { isSortable, useSortable } from "@dnd-kit/react/sortable";
import { ENDED } from "../acts.js";
import { nextLabel, stepOf } from "../abbots.js";
import { askFor, asked, refresh } from "../data.js";
import { actionNote, jamsOf, onRoom, plural } from "../desk.js";
import { parts, where } from "../frame.js";
import { idleText, laneCap, moveOptions, noneWaitText } from "../queue.js";
import { go, replace, selecting } from "../router.js";
import { linkedRun, runHref } from "../runs.js";
import { post, refuse } from "../session.js";
import { store } from "../store.js";
import { rowKey, searched, taskFacets, taskHref, taskLabel, taskViews, filtered } from "../tasks.js";
import { GROUPS, byTurn, reader, dropMove, paneId, ownAsk, queueHeld, roomBands, span, stepMove, withParam, workAt, workRows } from "../work.js";
import { Icon } from "../components/Icon.jsx";
import { Holders } from "../components/Jam.jsx";
import { Facets, facetPicks } from "../components/Lists.jsx";
import { PageState } from "../components/PageState.jsx";
import { PageTop } from "../components/PhonePage.jsx";
import { MenuItem, PopMenu } from "../components/PopMenu.jsx";
import { RemoteActs, Say } from "../components/RemoteActs.jsx";
import { SLIDE, Settled, keepEscape, plugins, sensors } from "../components/AbbotOrder.jsx";
import { Segmented } from "../components/Segmented.jsx";
import { TaskActs } from "../components/TaskActs.jsx";
import { TitleBar } from "../components/TitleBar.jsx";
import { TaskListRow } from "../components/TaskRows.jsx";
import { WorldKinds } from "../components/WorldKinds.jsx";
import { Time } from "../components/Text.jsx";
import { GroupHeader, TurnSentence } from "../components/Turn.jsx";
import { useDesk, useQueue, useReads, useRuns, useStore, useTask, useTasks } from "../hooks/useData.js";
import { useKeptScroll } from "../hooks/useKeptScroll.js";
import { useLiveRuns } from "../hooks/useLiveRuns.js";
import { useMinute } from "../hooks/useScreen.js";
import { runbooksKey } from "../runbookkeys.js";
import { Floor } from "./Floor.jsx";
import { Runbooks } from "./Runbooks.jsx";
import { TaskHead, sayId } from "./TaskPage.jsx";
import { openPulls } from "../rebase.js";
import { usePlace } from "./place.js";

// The task whose move is in flight, each task's last refusal, the open Move menu, and a move the
// page draws before the server's next read: { id, band, index, revision }.
export const moving = store({ busy: null, notices: new Map(), open: null, pending: null, seen: null });
const change = (part) => moving.set({ ...moving.get(), ...part });

// A write's reply; a dropped connection answers status 0.
const send = (path, body) => post(path, body).catch(() => ({ status: 0, body: { error: "the connection dropped" } }));

// The page's live region, which a screen reader reads out.
const say = (text) => { document.getElementById("announce").textContent = text; };

/**
 * Sends one move of a task, as `priory move --expected`; a refusal puts the row back and says why
 * under it. `menu`: its Move button takes the focus back, unless the person put it elsewhere
 * meanwhile. `said`: the live region says it, or the refusal.
 */
export async function moveTask(task, body, pending = null, menu = false, said = null) {
  if (moving.get().busy !== null) return;
  change({ busy: task.id, pending });
  const reply = await send(`/api/tasks/${task.id}/move`, body);
  const notices = new Map(moving.get().notices);
  const focus = document.activeElement;
  const back = menu && (focus === document.body || focus?.closest(`[data-move="${task.id}"]`));
  if (reply.status === 401) {
    change({ busy: null, open: null, pending: null });
    return refuse();
  }
  if (reply.status === 200) notices.delete(task.id);
  else notices.set(task.id, actionNote("Move", reply.status, reply.body));
  change({ busy: null, open: null, notices, pending: reply.status === 200 ? pending : null });
  if (said) say(reply.status === 200 ? said : notices.get(task.id));
  if (back) document.getElementById(`move-${task.id}`)?.focus();
  refresh();
}

// The queue and its revision as Queue last drew them, so a closed menu draws again only with its own
// task, and each option's move names the revision of the bands it was worked out from.
let drawn = { bands: [], factoryBands: [], revision: 0 };
// Where task `id` stands in the queue as last drawn: "<band> <index>".
const placeOf = (id) => drawn.bands.map((band) => `${band.band} ${band.tasks.findIndex((task) => task.id === id)}`).find((at) => !at.endsWith(" -1"));

/**
 * A pick of the open menu sends its move with the newest revision. If the row's own place or band
 * changed since the menu drew, the menu draws again with that place, and sends nothing.
 */
function pickMove(task, label, seen) {
  if (placeOf(task.id) !== seen) return change({ seen: placeOf(task.id) });
  const option = moveOptions(task, drawn.bands, drawn.factoryBands, drawn.revision).find((each) => each.label === label);
  change({ open: null });
  if (option) moveTask(task, option.body, menuPending(task, option.body, drawn), true);
}

/** Where a move the menu sends draws until the queue reads it back: its band, and its index once its row left. A band alone puts it last. */
export function menuPending(task, body, { bands, revision }) {
  const band = body.band ?? task.band;
  const rows = (bands.find((group) => group.band === band)?.tasks ?? []).filter((each) => each.id !== task.id);
  const by = (id) => rows.findIndex((each) => each.id === id);
  const index = body.top ? 0 : body.before != null ? by(body.before) : body.after != null ? by(body.after) + 1 : rows.length;
  return index < 0 ? null : { id: task.id, band, index, revision };
}

const MoveMenu = memo(function MoveMenu({ task }) {
  const { busy, open, seen } = useStore(moving);
  const toggle = (opened) => {
    if (opened) change({ open: task.id, seen: placeOf(task.id) });
    else if (moving.get().open === task.id) change({ open: null });
  };
  const trigger = { id: `move-${task.id}`, className: "btn secondary move", "data-move": task.id, "aria-label": `Move ${taskLabel(task.key)}`, "aria-busy": busy === task.id ? "true" : undefined };
  return (
    <PopMenu trigger={trigger} label={<Icon name="more" size="s15" />} align="end" open={open === task.id} onOpenChange={toggle}>
      {open === task.id ? moveOptions(task, drawn.bands, drawn.factoryBands, drawn.revision).map((option, at) => (
        <MenuItem key={option.label} id={`move-${task.id}-${at}`} data-action="move" disabled={busy === task.id} stay onClick={() => pickMove(task, option.label, seen)}>{option.label}</MenuItem>
      )) : null}
    </PopMenu>
  );
});

const MoveNote = memo(function MoveNote({ task }) {
  const notice = useStore(moving).notices.get(task.id);
  return notice ? <p className="note warn" role="status"><Icon name="circle-x" size="s15" /><span>{notice}</span></p> : null;
});

// A row's run: its last terminal line, and how long it has said nothing when that is far past its step's usual time.
const Run = ({ run, quiet }) => (
  <>
    {run?.tail?.line ? <p className="wtail">{run.tail.line}</p> : null}
    {quiet ? <p className="quiet"><b>{`No output for ${span(quiet)}.`}</b>{` This step usually takes ${span(run.usual_ms)}.`}</p> : null}
  </>
);

// A row opens its task's page on a phone, and on a wide screen the reader.
const Row = memo(function Row({ task, run, quiet, current, query, pane, place, children }) {
  return (
    <TaskListRow task={task} query={query} place={place} open={pane ? paneId(task) : undefined} current={current}>
      <Run run={run} quiet={quiet} />{children}</TaskListRow>
  );
});

// A queued row: a press held 150 ms then moved lifts it, and Queue's `stepKey` moves it on Alt+Up and Alt+Down.
const QueueRow = memo(function QueueRow({ task, run, quiet, current, hidden, index, band, above, below, query, pane }) {
  const { ref } = useSortable({ id: task.id, index, group: band, transition: { ...SLIDE, idle: true } });
  return (
    <div ref={ref} role="listitem" className={ownAsk(task) ? "drag ask" : "drag"} hidden={hidden} data-task-id={task.id} data-band={band} data-index={index} data-above={above} data-below={below} aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown">
      <Row task={task} run={run} quiet={quiet} current={current} query={hidden ? undefined : query} pane={pane} place={<span className="num">{`#${index + 1}`}</span>}><MoveMenu task={task} /><MoveNote task={task} /></Row>
    </div>
  );
});

// The queue by band, in start order. A drag holds the rows as they were while dnd-kit moves them, and
// a move the server has not read back yet draws where it went.
const Queue = memo(function Queue({ rows, shown, factoryBands, revision, props }) {
  const pending = useStore(moving).pending;
  const [held, setHeld] = useState(null);
  const groups = held?.groups ?? placed(roomBands(rows), pending?.revision === revision ? pending : null);
  // The row a drag carries into another band moves there in React, and not in the page: React then
  // owns each band's rows, and a drop or Esc never finds a row where React does not expect it.
  const over = (event) => {
    const { source, target } = event.operation;
    if (!held || !isSortable(source) || !isSortable(target) || source.group === target.group) return;
    event.preventDefault();
    setHeld((now) => now && { ...now, groups: placed(now.groups, { id: source.id, band: target.group, index: target.index }) });
  };
  const focus = useRef(null);
  useLayoutEffect(() => {
    drawn = { bands: groups.filter((group) => group.band !== null).map((group) => ({ band: group.band, tasks: group.rows.map((row) => row.task) })), factoryBands, revision };
  });
  useLayoutEffect(() => {
    const id = focus.current;
    focus.current = null;
    if (id != null) document.querySelector(`[data-task-id="${id}"] .meta a`)?.focus();
  });
  useEffect(() => () => document.body.removeEventListener("keydown", keepEscape), []);
  const list = useRef(null);
  useEffect(() => {
    const node = list.current;
    const key = (event) => stepKey(event, revision);
    node.addEventListener("keydown", key);
    return () => node.removeEventListener("keydown", key);
  }, [revision]);
  const lift = ({ operation }) => {
    if (!isSortable(operation.source)) return;
    document.body.addEventListener("keydown", keepEscape);
    setHeld({ lifted: groups, groups, revision });
  };
  const drop = ({ operation, canceled }) => {
    const { source } = operation;
    if (!held) return;
    // Esc draws the rows as they were at the lift, the row back in its own band.
    if (canceled || !isSortable(source)) return setHeld({ ...held, groups: held.lifted });
    // The move names the revision the person saw at the lift, so a queue changed meanwhile refuses it.
    // The row's band at the lift: one React moved to another band mounted there anew, with that band as its first.
    const { lifted, revision: seen } = held, from = lifted.find((group) => group.rows.some((row) => row.task.id === source.id))?.band, rowsOf = (band) => lifted.find((group) => group.band === band)?.rows ?? [];
    const task = rowsOf(from).find((row) => row.task.id === source.id)?.task;
    const body = task && dropMove(rowsOf(source.group), task.id, source.group, source.index, from, seen);
    if (!body) return setHeld({ ...held, groups: lifted });
    // The held rows take the place dnd-kit moved the row to, so a refusal that lands before the drop
    // settles still draws the row back where it was.
    const spec = { id: task.id, band: source.group, index: source.index, revision: seen };
    setHeld({ ...held, groups: placed(lifted, spec) });
    moveTask(task, body, spec);
  };
  const settled = () => {
    if (!held) return;
    document.body.removeEventListener("keydown", keepEscape);
    if (document.activeElement === document.body) focus.current = moving.get().pending?.id ?? null;
    setHeld(null);
  };
  return (
    <DragDropProvider sensors={sensors} plugins={plugins} onBeforeDragStart={lift} onDragOver={over} onDragEnd={drop}>
      <Settled settled={settled} />
      <div ref={list}>
      {groups.map((group) => {
        const seen = group.rows.filter((row) => shown.has(rowKey(row.task)));
        const near = (row, step) => seen[seen.indexOf(row) + step]?.task.id;
        return (
          <div key={group.band ?? ""} className="wband">
            {seen.length ? <div className="sec">{group.band === null ? "Outside the queue" : `Band ${group.band}`}<span>{seen.length}</span></div> : null}
            {group.band === null
              ? seen.map((row) => <Row key={rowKey(row.task)} {...row} {...props} />)
              : <div role="list" aria-label={`Band ${group.band}`}>{group.rows.map((row, index) => <QueueRow key={row.task.id} {...row} {...props} hidden={!seen.includes(row)} index={index} band={group.band} above={near(row, -1)} below={near(row, 1)} />)}</div>}
          </div>
        );
      })}
      </div>
    </DragDropProvider>
  );
});

// Alt+Up and Alt+Down on a queued row move it past the shown row above or below it, in its band.
function stepKey(event, revision) {
  const step = stepOf(event);
  const row = step ? event.target.closest(".drag") : null;
  if (!row) return;
  event.preventDefault();
  const { taskId, band, above, below } = row.dataset;
  const body = stepMove(above && Number(above), below && Number(below), step, revision);
  // It takes the place of the row it passes, which a search may have drawn several rows away.
  const passed = row.parentElement.querySelector(`[data-task-id="${step < 0 ? above : below}"]`);
  // The announcement names the row by its title, as the person reads it.
  const key = row.querySelector(".ti")?.textContent;
  if (body && passed) moveTask({ id: Number(taskId) }, body, { id: Number(taskId), band, index: Number(passed.dataset.index), revision }, false, `${key} moved ${step < 0 ? "up" : "down"} one.`);
}

/** The bands with the pending move drawn: its row taken out of its band and put at its index of the band it went to. */
export function placed(groups, pending) {
  if (!pending) return groups;
  const row = groups.flatMap((group) => group.rows).find((each) => each.task.id === pending.id);
  if (!row) return groups;
  return behind(groups.map((group) => {
    const rows = group.rows.filter((each) => each !== row);
    if (group.band === pending.band) rows.splice(pending.index, 0, row);
    return { ...group, rows };
  }));
}

// The queue's words for where a task starts, which the daemon writes in start order across the bands.
const STARTS = /^(behind \S+(, band \S+)?|starts when a runner has room)$/;
/** The bands with each row's "behind" line said again from the order drawn, as the daemon will say it once it reads the move. */
function behind(groups) {
  let before = null;
  return groups.map((group) => {
    if (group.band === null) return group;
    const rows = group.rows.map((row) => {
      const was = before;
      before = { key: row.task.key, band: group.band };
      const why = row.task.turn?.why;
      if (!why || !STARTS.test(why)) return row;
      const now = !was ? "starts when a runner has room" : `behind ${taskLabel(was.key)}${was.band === group.band ? "" : `, band ${was.band ?? "none"}`}`;
      return now === why ? row : { ...row, task: { ...row.task, turn: { ...row.task.turn, why: now } } };
    });
    return { ...group, rows };
  });
}

// The next 3 runs, queued or scheduled, and each capped lane's runs against its cap.
const UpNext = memo(function UpNext({ queue }) {
  const next = (queue.up_next ?? []).slice(0, 3);
  const when = (run) => (run.kind === "queued" ? (onRoom(run) ? "now, when a runner has room" : "now") : nextLabel(run.at));
  const what = (run) => <><span className="mono">{run.key ? taskLabel(run.key) : run.trigger}</span>{` ${run.why}`}</>;
  return (
    <>
      {next.length ? <><div className="sec">Up next<span>next 3 runs</span></div><div className="strip"><ol>{next.map((run, at) => <li key={at}><Time iso={run.at} text={when(run)} />{run.task ? <a href={`/tasks/${run.task}`}>{what(run)}</a> : <span>{what(run)}</span>}</li>)}</ol></div></> : null}
      {queue.lanes?.length ? <><div className="sec">Lane caps<span>runs per lane on this runner</span></div><ul className="strip caps">{queue.lanes.map((each) => {
        const { lane, now, cap, full } = laneCap(each);
        return <li key={lane}><span className="mono">{lane}</span><span className={full ? "t-warn" : ""}>{now}</span><span className="cap">{cap}</span></li>;
      })}</ul></> : null}
    </>
  );
});

// A group: its header, its rows or its empty text, and on a wide screen its own scroll.
// One with no title holds other groups, as the third column of a wide screen holds the world's and the person's.
const Group = memo(function Group({ id, title, count, wide, keep, children }) {
  const scroll = useKeptScroll(keep, wide);
  return (
    <section className="wgroup" id={`work-${id}`} aria-label={title}>
      {title ? <GroupHeader title={title} count={count} /> : null}
      {wide ? <div className="scroll" ref={scroll}>{children}</div> : children}
    </section>
  );
});

const rowsOf = (rows, props) => rows.map((row) => <Row key={rowKey(row.task)} {...row} {...props} />);
// What waits on the person: its first 3 rows, the rest in place on a tap, and the Desk, which lists them all.
function Yours({ rows, props }) {
  const [all, setAll] = useState(false);
  const more = rows.length - 3;
  const open = all || more < 2 || rows.slice(3).some((row) => row.current);
  return <>{rowsOf(open ? rows : rows.slice(0, 3), props)}{open ? null : <button type="button" className="wmore" onClick={() => setAll(true)}>{`${more} more wait on you`}</button>}<a className="open" href="/">Open the Desk</a></>;
}
const Empty = ({ text }) => <p className="empty">{text}</p>;
// A queue jam above the queue it holds (DESIGN.md, Work): its short title, what happens next and its holders.
const Jam = memo(function Jam({ jam }) {
  return <div className="wjam"><p>{jam.title ?? jam.what}</p>{jam.next ? <p>{jam.next}</p> : null}<Holders holders={jam.holders} /></div>;
});

// The groups by turn. The runs gone quiet too long lead the agents' group.
// The queue keeps every row it holds mounted, the ones a search or a filter leaves out hidden, so
// a letter typed never takes 400 rows out of the drag.
const TurnGroups = memo(function TurnGroups({ rows, every, queue, tasks, wide, props, keep }) {
  const jams = jamsOf(useDesk().data);
  const groups = byTurn(rows, queue?.bands);
  const shown = new Set(groups.room.map((row) => rowKey(row.task)));
  const { agents } = groups;
  const quiet = agents.filter((row) => row.quiet).length;
  // A pause, a spend cap or a review limit holds every queued task: the group says why once.
  const hold = queueHeld(groups.room);
  const room = groups.room.length ? <Queue rows={byTurn(every, queue?.bands).room} shown={shown} factoryBands={queue?.bands ?? []} revision={tasks.revision} props={props} /> : <Empty text={queue ? noneWaitText(queue) : "Nothing waits for room."} />;
  return [
    <Group key="agents" id="agents" title={GROUPS[0][1]} count={quiet ? `${agents.length}, ${quiet} quiet too long` : agents.length} wide={wide} keep={`${keep} agents`}>{agents.length ? rowsOf(agents, props) : <Empty text={queue ? idleText(queue) : "No agent runs now."} />}</Group>,
    <Group key="room" id="room" title={GROUPS[1][1]} count={groups.room.length} wide={wide} keep={`${keep} room`}>{jams.map((jam) => <Jam key={jam.id} jam={jam} />)}{hold ? <div className="whold"><TurnSentence party={hold.party} why={hold.why} /></div> : null}{room}{queue ? <UpNext queue={queue} /> : null}</Group>,
    <Group key="rest" id="rest" wide={wide} keep={`${keep} rest`}>{GROUPS.slice(2).map(([name, title]) => (groups[name].length ? <Group key={name} id={name} title={title} count={groups[name].length}>{name === "you" ? <Yours rows={groups.you} props={props} /> : <WorldKinds rows={groups.world} filtered={rows.length < every.length} draw={(each) => rowsOf(each, props)} />}</Group> : null))}</Group>,
  ];
});

/** Closes the reader, and gives the focus back to the card or row that opened it. */
function closePane(id) {
  replace(withParam(here(), "task", null));
  requestAnimationFrame(() => {
    const opener = document.querySelector(`.work [data-pane="${CSS.escape(id)}"]`);
    (opener?.matches(".fcard") ? opener : opener?.querySelector(".meta a"))?.focus();
  });
}

// The reader: the picked task's turn, whose words name a held task's conditions, Say and its acts.
// The terminal is on the task's page; another runner's task shows no diff or screen, as none crosses the log.
const Pane = memo(function Pane({ id }) {
  const read = useTask(/^\d+$/.test(id ?? "") ? Number(id) : id, { enabled: useReads() && Boolean(id) });
  const task = read.data;
  const aside = useRef(null);
  // A card opened from the keyboard hands the focus to the reader's first act once the task draws.
  useEffect(() => {
    if (!task || reader.focus !== id) return;
    reader.focus = null;
    aside.current.querySelector(".wacts a, .wacts button")?.focus();
  }, [task, id]);
  // Esc closes the reader wherever the focus is, the page itself included. A field that holds
  // words, an open menu and an open sheet keep their own Esc.
  useEffect(() => {
    const keyDown = (event) => {
      if (event.key !== "Escape" || event.defaultPrevented || document.querySelector("dialog[open]")) return;
      const field = event.target.closest?.("textarea, input");
      if ((field && field.value) || event.target.closest?.("[role=menu]")) return;
      event.preventDefault();
      closePane(id);
    };
    document.addEventListener("keydown", keyDown);
    return () => document.removeEventListener("keydown", keyDown);
  }, [id]);
  return (
    <aside className="wpane" aria-label="Picked task" ref={aside}>
      <button type="button" className="iconbtn wclose" aria-label="Close the task" onClick={() => closePane(id)}><Icon name="x" size="s20" /></button>
      {!task ? <PageState what="the task" error={read.error} /> : (
        <>
          <TaskHead task={task} />
          <div className="wacts"><a className="btn primary" href={taskHref(task.id, task.key, task.runner)}>Open the task</a>
            {task.id == null ? <RemoteActs task={task} /> : <>{sayId(task) == null ? null : <Say id={task.id} pulls={task.state === "done" ? openPulls(task) : undefined} repo={task.repo} />}<TaskActs task={task.id} state={task.state} revision={task.revision} prefix="pane-" /></>}</div>
        </>
      )}
    </aside>
  );
});

/** Keeps the search box on the address's query while the person types, and sets it on Back or Forward. */
export function boxSync(win) {
  let popped = false;
  const pop = () => { popped = true; };
  win.addEventListener("popstate", pop);
  return {
    typed() { popped = false; },
    show(input, query, focused) {
      if (input.value !== query && (popped || !focused)) input.value = query;
      popped = false;
    },
    stop() { win.removeEventListener("popstate", pop); },
  };
}

const here = () => location.pathname + location.search;

// The search box: each letter replaces the address, so Back leaves the page rather than the letter.
const Search = memo(function Search({ query }) {
  const box = useRef(null);
  const sync = useRef(null);
  useEffect(() => {
    sync.current = boxSync(window);
    return () => sync.current.stop();
  }, []);
  useEffect(() => sync.current.show(box.current, query, document.activeElement === box.current), [query]);
  const set = (text) => {
    sync.current?.typed();
    replace(withParam(here(), "q", text || null));
  };
  const keyDown = (event) => {
    if (event.key !== "Escape" || !event.target.value) return;
    event.preventDefault();
    event.target.value = "";
    set("");
  };
  return (
    <label className="find"><Icon name="search" size="s15" /><span className="sr">Search tasks</span>
      <input ref={box} type="search" data-search="" defaultValue={query} placeholder="Search key, title, lane or step" autoComplete="off" spellCheck="false" onChange={(event) => set(event.target.value)} onKeyDown={keyDown} />
      <kbd aria-hidden="true">{query ? "Esc" : "/"}</kbd></label>
  );
});

const VIEW_NAMES = [["floor", "Floor", "panels-top-left"], ["turn", "By turn", "tasks"]];
const KEYS = {
  floor: [["J K", "move"], ["Enter", "open"], ["S", "say"], ["M", "by turn"], ["/", "search"]],
  turn: [["J K", "move"], ["Enter", "open"], ["Alt ↑ ↓", "reorder, or drag"], ["S", "say"], ["M", "floor"], ["/", "search"]],
};
const Keys = memo(function Keys({ view }) {
  return <p className="keybar" aria-label="Keys">{KEYS[view].map(([keys, what]) => <span key={what}>{keys.split(" ").map((key) => <kbd key={key}>{key}</kbd>)}{what}</span>)}</p>;
});

// The history entries whose `?group=` was scrolled to: Back to one keeps the scroll the person left.
const visited = new Set();

/** Scrolls to the group `?group=` names on a new visit, once the group draws, as Runbooks draws late. */
function useGroupScroll(group, entry) {
  useEffect(() => {
    if (!group || visited.has(entry)) return undefined;
    const to = () => {
      const node = document.getElementById(`work-${group}`);
      if (node) {
        visited.add(entry);
        node.scrollIntoView({ block: "start" });
      }
      return Boolean(node);
    };
    if (to()) return undefined;
    const watch = new MutationObserver(() => to() && watch.disconnect());
    watch.observe(document.body, { childList: true, subtree: true });
    const stop = setTimeout(() => watch.disconnect(), 10000);
    return () => {
      watch.disconnect();
      clearTimeout(stop);
    };
  }, [group, entry]);
}

function Board({ wide }) {
  const { href, size, entry } = usePlace();
  const at = workAt(href);
  const tasks = useTasks();
  const queue = useQueue().data;
  const runs = useLiveRuns().data?.runs;
  useMinute();
  // The rows follow the address a draw behind, so a letter typed never waits for 500 rows.
  const shown = useDeferredValue(href);
  const all = tasks.data?.tasks ?? [];
  const active = all.filter((task) => !ENDED.includes(task.state));
  const specs = taskFacets(active);
  const picks = facetPicks(shown, specs);
  const query = workAt(shown).q;
  const rows = workRows(searched(filtered(active, picks, specs), query), runs);
  useGroupScroll(at.group, entry?.__TSR_key ?? href);
  const keep = `${at.view} ${parts(href)[0]}`;
  const scroll = useKeptScroll(`${keep} page`, !wide && Boolean(tasks.data));
  // One listener on the board opens a tapped row, as Lists.jsx's rowClicks does.
  const board = useRef(null);
  const drawn = Boolean(tasks.data);
  useEffect(() => {
    const node = wide ? board.current : scroll.current;
    if (!node) return undefined;
    const tap = (event) => pick(event, wide);
    node.addEventListener("click", tap);
    return () => node.removeEventListener("click", tap);
  }, [wide, drawn, scroll]);
  if (!tasks.data) return <><Head at={at} /><PageState what="tasks" error={tasks.error} /></>;
  const floor = at.view === "floor";
  // The meta line names the machine only where there is more than one, and never on the floor, whose bands name it.
  const one = floor || new Set(active.map((task) => task.runner)).size < 2 ? " one" : "";
  const props = { query: query || undefined, pane: wide };
  const current = wide ? at.task : null;
  const mark = (list) => (current ? list.map((row) => (paneId(row.task) === current ? { ...row, current: true } : row)) : list);
  const marked = mark(rows);
  const groups = floor
    ? <Floor rows={marked} ended={searched(filtered(taskViews(all).ended, picks, specs), query)} queue={queue} href={href} wide={wide} compact={size === "compact"} current={current} machine={at.machine} query={props.query} />
    : <TurnGroups rows={marked} every={mark(workRows(all, runs))} queue={queue} tasks={tasks.data} wide={wide} props={props} keep={keep} />;
  const quiet = rows.filter((row) => row.quiet).length;
  const meta = `${rows.length} active${quiet ? `, ${quiet} quiet too long` : ""}`;
  const ended = queue?.ended?.length ? <a href="/history?kind=ended">{`${plural(queue.ended.length, "task")} ended in the last day`}</a> : null;
  const kept = `${at.group ? `&group=${at.group}` : ""}${at.machine ? `&machine=${encodeURIComponent(at.machine)}` : ""}${query ? `&q=${encodeURIComponent(query)}` : ""}`;
  // On a phone the filters fold into one button, which says how many are on.
  const facets = <Facets picks={picks} specs={specs} items={active} at={`/work?view=${at.view}`} kept={kept} />;
  const head = (
    <Head at={at} meta={meta} ended={ended}>
      {size === "compact" ? <Find query={at.q} on={picks.size + (at.q ? 1 : 0)}>{facets}</Find> : <div className="views"><Search query={at.q} />{facets}</div>}
    </Head>
  );
  // The floor of an idle factory still draws each machine, empty.
  const empty = !rows.length && (!floor || query || picks.size) ? <Empty text={query || picks.size ? `No active task matches${query ? ` “${query}”` : " these filters"}.` : "No active task. Add one with +, or run priory add."} /> : null;
  if (wide) {
    return (
      <>
        {head}
        <div className={`wboard${one}${floor ? " onfloor" : ""}`} ref={board}>{empty ?? groups}</div>
        {at.task ? <Pane id={at.task} /> : null}
        <Keys view={at.view} />
      </>
    );
  }
  return (
    <div className={`scroll${one}`} ref={scroll}>
      {head}{empty ?? groups}
    </div>
  );
}

// A tap on a row opens its task, on a wide screen in the reader, which replaces the address so Back leaves Work.
function pick(event, wide) {
  const row = selecting() ? null : event.target.closest("[data-href]");
  if (!row || event.target.closest("a,button,summary,textarea")) return;
  if (wide && row.dataset.pane) replace(withParam(here(), "task", row.dataset.pane));
  else go(row.dataset.href);
}

// A phone keeps the page's search and filters behind one filter button, so the floor's runners come
// next, and the top bar's search icon stays the app's only one. A search in the address opens it.
const Find = memo(function Find({ query, on, children }) {
  return (
    <details className="ffold wfind" open={query ? true : undefined}>
      <summary className="iconbtn" aria-label="Filter tasks"><Icon name="list-filter" size="s20" />{on ? <span className="num">{on}</span> : null}</summary>
      <div className="views"><Search query={query} />{children}</div>
    </details>
  );
});

// A phone's top bar names the page already, so its title bar holds only the views and the filter.
const Head = memo(function Head({ at, meta, ended, children }) {
  const compact = usePlace().size === "compact";
  const views = <Segmented className="seg wviews" options={VIEW_NAMES} value={at.view} label="Arrange the tasks" onPick={(view) => go(withParam(withParam(here(), "group", null), "view", view === "floor" ? null : view))} />;
  return (
    <TitleBar title={compact ? null : "Work"} kind="whead">
      {meta || ended ? <p className="meta">{meta}{meta && ended ? ", " : null}{ended}</p> : null}
      {views}<a className="wbooks" href="/work/runbooks">Runbooks<Icon name="chevron-right" size="s15" /></a>{children}
    </TitleBar>
  );
});

// The width a slot beside other panels needs for the board's columns and the reader. Work alone in
// the page takes them from DESIGN.md's 1024 px wide screen.
const BOARD_PX = 1000;

/**
 * Work in its slot: the board, or a runbook under `/work/runbooks`. A phone's top bar leads it, as
 * each phone page's does. The board takes its columns and reader on a wide screen where it fills the
 * page or its own slot is wide enough, so a view file's narrow column draws it as on a phone.
 */
export const Work = memo(function Work() {
  const { href, size } = usePlace();
  const slot = useRef(null);
  const [fits, setFits] = useState(null);
  useLayoutEffect(() => {
    const node = slot.current;
    if (!node || size !== "wide") return undefined;
    // Work fills the page when its slot takes the whole of the page's main area.
    const page = node.closest("main");
    const measure = () => { const width = node.getBoundingClientRect().width; setFits(width >= BOARD_PX || width >= (page?.clientWidth ?? 0) - 1); };
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(node);
    return () => watch.disconnect();
  }, [size]);
  if (parts(href)[1] === "runbooks") return <Runbooks />;
  const wide = size === "wide" && fits !== false;
  const picked = wide && workAt(href).task ? " picked" : "";
  // .flat draws no box of its own on a wide screen: .work is the slot's width.
  return <div className="flat">{size === "compact" ? <PageTop title="Work" /> : null}<div className={wide ? `work wide-board${picked}` : "work"} ref={slot}><Board wide={wide} /></div></div>;
});

const pickedRow = () => document.querySelector(".work :is(.trow, .fcard)[aria-current='true']");

/** Moves the pick by `step` rows or cards; on a phone the focus moves instead. */
function stepPick(step) {
  const rows = [...document.querySelectorAll(".work :is(.wboard, .scroll) :is(.trow[data-href], .fcard)")].filter((row) => !row.closest("[hidden], details:not([open])"));
  const at = rows.findIndex((row) => row.getAttribute("aria-current") === "true" || row.contains(document.activeElement));
  const next = rows[Math.max(0, Math.min(rows.length - 1, at + step))];
  if (!next) return;
  next.scrollIntoView({ block: "nearest" });
  // A request no runner accepts opens no pane: the pick goes, so S speaks to no other task.
  if (document.querySelector(".wpane") || (next.dataset.pane && document.querySelector(".wide-board"))) replace(withParam(here(), "task", next.dataset.pane ?? null));
  (next.matches(".fcard") ? next : next.querySelector(".meta a"))?.focus({ preventScroll: true });
}

/** Work's keys: J and K move, Enter opens, M switches between the floor and By turn, S says to the picked task. */
export function workKey(event) {
  const focus = document.activeElement, work = document.querySelector(".work");
  const page = where(location.pathname).here === "work";
  if (page && parts(here())[1] === "runbooks") return runbooksKey(event);
  // Each entry hears every key: Work's act only while the person sees Work, with the focus in it,
  // or on its own page with the focus outside every panel.
  if (!work || !(work.contains(focus) || (page && !focus?.closest("main > :not(nav)")))) return false;
  const { key } = event, say = document.getElementById("say"), pick = pickedRow();
  if (key === "j" || key === "k") stepPick(key === "j" ? 1 : -1);
  else if (key === "m") go(withParam(withParam(here(), "group", null), "view", workAt(here()).view === "floor" ? "turn" : null));
  else if (key === "s" && say) say.focus();
  else if (key === "Enter" && document.activeElement === document.body && pick) go(pick.dataset.href ?? pick.getAttribute("href"));
  else return false;
  event.preventDefault();
  return true;
}

/** `/runs/<id>`: once the runs read holds the run, its task's page at that run, the older runs read if it must. */
export const RunLink = memo(function RunLink() {
  const { href } = usePlace();
  const wanted = useStore(asked);
  const read = useRuns(wanted);
  const id = linkedRun(href);
  const run = id === null ? null : read.data?.runs?.find((each) => each.run === id);
  const older = !run && read.data?.older > 0 && !wanted.all.runs;
  useEffect(() => {
    if (run) replace(runHref(run));
    else if (older) askFor({ all: { ...wanted.all, runs: true } });
  }, [run, older, wanted]);
  if (!read.data || run || older) return <PageState what="the run" error={read.error} />;
  return <div className="list page"><p className="empty">{`No run ${id ?? ""}: Priory no longer lists it. `}<a href="/work">Open Work</a></p></div>;
});
