// Tasks (DESIGN.md, Tasks panel): every task, by saved view, facets and search; each row opens its page.
import { memo, useEffect, useRef } from "react";
import { TASK_VIEWS, filtered, olderPart, remoteId, runKey, runningNow, searched, taskFacets, taskViews } from "../tasks.js";
import { askFor, asked } from "../data.js";
import { searchOf } from "../frame.js";
import { replace } from "../router.js";
import { clock, date, today } from "../times.js";
import { Facets, OlderRow, RowsList, RowsPage, facetPicks, facetQuery, listView } from "../components/Lists.jsx";
import { PageState } from "../components/PageState.jsx";
import { Icon } from "../components/Icon.jsx";
import { SavedViews } from "../components/SavedViews.jsx";
import { RunningListRow, RunningTableRow, TaskListRow, TaskTableRow } from "../components/TaskRows.jsx";
import { useStore, useTasks } from "../hooks/useData.js";
import { useLiveRuns } from "../hooks/useLiveRuns.js";
import { usePlace } from "./place.js";

const EMPTY = {
  active: <>No active tasks. Add one with the + button, or run <code>priory add</code>.</>,
  running: "No run is live. A run shows here while an agent works on a step.",
  changed: "No task changed since you looked. A task shows here when its step or state changes, an event reaches it or it asks.",
  blocked: "No blocked tasks. A task shows here when it needs a person to go on.",
  ended: "No task ended in the last 7 days. A task shows here once it is done, failed or dropped.",
};
const keyOf = (task) => task.id ?? remoteId(task);
// Running now reads the runs listing, which the Herdr Tasks panel that shares TASK_VIEWS does not.
const VIEWS = [TASK_VIEWS[0], "running", ...TASK_VIEWS.slice(1)];
const searchPart = (query) => (query ? `&q=${encodeURIComponent(query)}` : "");
const visitLine = (visit) => (visit ? `Changed since you looked at ${today(visit) ? clock(visit) : date(visit)}, newest change first.` : null);

// The tasks listing, with its ended tasks older than 7 days once the person scrolled to them.
function useTaskList() {
  const wanted = useStore(asked);
  const { href } = usePlace();
  const current = listView(href, VIEWS);
  // Only the Ended view shows the older rows: another view reads without them.
  useEffect(() => {
    if (current !== "ended" && wanted.all.tasks) askFor({ all: { ...wanted.all, tasks: false } });
  }, [current, wanted]);
  // Running now's live runs, which also count on its chip in every view. A page's own read of the
  // live runs alone, so a failure stays on Running now and the events poll goes on.
  const { data: live, error: runsError } = useLiveRuns();
  return { ...useTasks(wanted), runs: live?.runs, runsError, href, current };
}

/**
 * Keeps a search box on the address's query. While the person types, the box keeps its own text,
 * as the address arrives a draw after each letter; a Back or Forward, which typing never fires,
 * sets the box even then. Call `typed` on each letter and `show` on each new query.
 */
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

// The search box: each letter replaces the address, so Back leaves the panel rather than the letter.
const TaskSearch = memo(function TaskSearch({ query, base }) {
  const box = useRef(null);
  const sync = useRef(null);
  useEffect(() => {
    sync.current = boxSync(window);
    return () => sync.current.stop();
  }, []);
  useEffect(() => {
    sync.current.show(box.current, query, document.activeElement === box.current);
  }, [query]);
  const change = (event) => {
    sync.current?.typed();
    replace(base + searchPart(event.target.value));
  };
  const keyDown = (event) => {
    if (event.key !== "Escape" || !event.target.value) return;
    event.preventDefault();
    event.target.value = "";
    sync.current?.typed();
    replace(base);
  };
  return (
    <label className="find"><Icon name="search" size="s15" /><span className="sr">Search tasks</span>
      <input ref={box} type="search" data-search="" defaultValue={query} placeholder="Search key, title, lane or step" autoComplete="off" spellCheck="false" onChange={change} onKeyDown={keyDown} />
      <kbd aria-hidden="true">{query ? "Esc" : "/"}</kbd></label>
  );
});

// Running now's rows: one per live run, with its task's title, step, agent and model, runner and age.
function runningRows(running, { query, wide, runners }) {
  if (!wide) return running.map(({ run, task }) => <RunningListRow key={runKey(run)} run={run} task={task} query={query} runners={runners} />);
  return (
    <table className="tbl tasks running"><thead><tr><th>State</th><th>Task</th><th>Title</th><th>Step</th><th>Agent and model</th>{runners ? <th>Runner</th> : null}<th className="r">Age</th><th className="go"><span className="sr">Open</span></th></tr></thead>
      <tbody>{running.map(({ run, task }) => <RunningTableRow key={runKey(run)} run={run} task={task} query={query} runners={runners} />)}</tbody></table>
  );
}

function body({ data, runs, runsError, href, current }, wide) {
  const all = data.tasks;
  const specs = taskFacets(all);
  const picks = facetPicks(href, specs);
  const query = new URLSearchParams(searchOf(href)).get("q") ?? "";
  const shown = searched(filtered(all, picks, specs), query);
  const views = taskViews(shown);
  const running = runs ? runningNow(shown, runs) : null;
  const { counted, unloaded } = olderPart({ view: current, history: "ended", older: data.older, picked: picks.size > 0 || Boolean(query) });
  const chips = [
    { key: "active", label: "Active", count: views.active.length, on: current === "active" },
    { key: "running", label: "Running now", count: running ? running.length : null, on: current === "running" },
    { key: "changed", label: "Changed", count: views.changed.length, on: current === "changed" },
    { key: "blocked", label: "Blocked", count: views.blocked.length, on: current === "blocked" },
    { key: "ended", label: "Ended", count: views.ended.length + counted, on: current === "ended" },
  ];
  const head = (
    <><SavedViews views={chips} base="/tasks" facets={facetQuery(picks) + searchPart(query)}><TaskSearch query={query} base={`/tasks?view=${current}${facetQuery(picks)}`} /></SavedViews>
      <Facets view={current} picks={picks} specs={specs} base="/tasks" items={all} kept={searchPart(query)} /></>
  );
  if (current === "running") {
    if (!running) return { head, rows: <PageState what="runs" error={runsError} /> };
    if (!running.length) return { head, rows: <p className="empty">{query ? `No task matches “${query}”.` : EMPTY.running}</p> };
    return { head, rows: runningRows(running, { query, wide, runners: all.some((task) => task.runner) }) };
  }
  const list = views[current];
  if (!list.length && !unloaded) return { head, rows: <p className="empty">{query ? `No task matches “${query}”.` : EMPTY[current]}</p> };
  const runners = all.some((task) => task.runner);
  const visit = current === "changed" ? visitLine(data.last_visit) : null;
  const line = visit ? <p className="note runners">{visit}</p> : null;
  const rows = wide
    ? <>{line}<table className="tbl tasks"><thead><tr><th>State</th><th>Task</th><th>Title</th><th className="wf">Workflow and step</th>{runners ? <th className="runner">Runner</th> : null}<th className="lane">Lane</th><th className="band">Band</th><th className="r age" aria-sort="descending">Changed<span aria-hidden="true"> ↓</span></th><th className="go"><span className="sr">Open</span></th></tr></thead><tbody>{list.map((task) => <TaskTableRow key={keyOf(task)} task={task} query={query} runners={runners} />)}<OlderRow listing="tasks" count={unloaded} wide columns={runners ? 9 : 8} /></tbody></table></>
    : <>{line}{list.map((task) => <TaskListRow key={keyOf(task)} task={task} query={query} />)}<OlderRow listing="tasks" count={unloaded} /></>;
  return { head, rows };
}

/** Tasks beside other panels. */
export const TasksList = memo(function TasksList() {
  const read = useTaskList();
  const { size } = usePlace();
  if (!read.data) return <RowsList label="Tasks" href={read.href}><PageState what="tasks" error={read.error} /></RowsList>;
  const { head, rows } = body(read, size === "wide");
  return <RowsList label="Tasks" href={read.href} views={head}>{rows}</RowsList>;
});

/** Tasks alone on a phone. */
export const TasksPage = memo(function TasksPage() {
  const read = useTaskList();
  if (!read.data) return <RowsPage label="Tasks" href={read.href}><PageState what="tasks" error={read.error} /></RowsPage>;
  const { head, rows } = body(read, false);
  return <RowsPage label="Tasks" href={read.href} views={head}>{rows}</RowsPage>;
});
