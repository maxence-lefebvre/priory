// Tasks (DESIGN.md, Tasks panel): every task, by saved view, facets and search; each row opens its page.
import { memo, useEffect, useRef } from "react";
import { TASK_VIEWS, filtered, olderPart, remoteId, runnerLine, searched, taskFacets, taskViews } from "../tasks.js";
import { askFor, asked } from "../data.js";
import { searchOf } from "../frame.js";
import { replace } from "../router.js";
import { ago, clock, date, today } from "../times.js";
import { Facets, OlderRow, RowsList, RowsPage, facetPicks, facetQuery, listView } from "../components/Lists.jsx";
import { PageState } from "../components/PageState.jsx";
import { Icon } from "../components/Icon.jsx";
import { SavedViews } from "../components/SavedViews.jsx";
import { TaskListRow, TaskTableRow } from "../components/TaskRows.jsx";
import { useStore, useTasks } from "../hooks/useData.js";
import { usePlace } from "./place.js";

const EMPTY = {
  active: <>No active tasks. Add one with the + button, or run <code>priory add</code>.</>,
  changed: "No task changed since you looked. A task shows here when its step or state changes, an event reaches it or it asks.",
  blocked: "No blocked tasks. A task shows here when it needs a person to go on.",
  ended: "No task ended in the last 7 days. A task shows here once it is done, failed or dropped.",
};
const keyOf = (task) => task.id ?? remoteId(task);
const searchPart = (query) => (query ? `&q=${encodeURIComponent(query)}` : "");
const visitLine = (visit) => (visit ? `Changed since you looked at ${today(visit) ? clock(visit) : date(visit)}, newest change first.` : null);

// The tasks listing, with its ended tasks older than 7 days once the person scrolled to them.
function useTaskList() {
  const wanted = useStore(asked);
  const { href } = usePlace();
  const current = listView(href, TASK_VIEWS);
  // Only the Ended view shows the older rows: another view reads without them.
  useEffect(() => {
    if (current !== "ended" && wanted.all.tasks) askFor({ all: { ...wanted.all, tasks: false } });
  }, [current, wanted]);
  return { ...useTasks(wanted), href, current };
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

function body({ data, href, current }, wide) {
  const all = data.tasks;
  const specs = taskFacets(all);
  const picks = facetPicks(href, specs);
  const query = new URLSearchParams(searchOf(href)).get("q") ?? "";
  const views = taskViews(searched(filtered(all, picks, specs), query));
  const { counted, unloaded } = olderPart({ view: current, history: "ended", older: data.older, picked: picks.size > 0 || Boolean(query) });
  const chips = [
    { key: "active", label: "Active", count: views.active.length, on: current === "active" },
    { key: "changed", label: "Changed", count: views.changed.length, on: current === "changed" },
    { key: "blocked", label: "Blocked", count: views.blocked.length, on: current === "blocked" },
    { key: "ended", label: "Ended", count: views.ended.length + counted, on: current === "ended" },
  ];
  const head = (
    <><SavedViews views={chips} base="/tasks" facets={facetQuery(picks) + searchPart(query)}><TaskSearch query={query} base={`/tasks?view=${current}${facetQuery(picks)}`} /></SavedViews>
      <Facets view={current} picks={picks} specs={specs} base="/tasks" items={all} kept={searchPart(query)} /></>
  );
  const list = views[current];
  if (!list.length && !unloaded) return { head, rows: <p className="empty">{query ? `No task matches “${query}”.` : EMPTY[current]}</p> };
  const said = runnerLine(list, ago);
  const visit = current === "changed" ? visitLine(data.last_visit) : null;
  const line = <>{visit ? <p className="note runners">{visit}</p> : null}{said ? <p className="note runners">{said}</p> : null}</>;
  const rows = wide
    ? <>{line}<table className="tbl tasks"><thead><tr><th>State</th><th>Task</th><th>Title</th><th>Workflow and step</th><th>Lane</th><th>Band</th><th className="r">Age</th><th className="go"><span className="sr">Open</span></th></tr></thead><tbody>{list.map((task) => <TaskTableRow key={keyOf(task)} task={task} query={query} quiet={Boolean(said)} />)}<OlderRow listing="tasks" count={unloaded} wide columns={8} /></tbody></table></>
    : <>{line}{list.map((task) => <TaskListRow key={keyOf(task)} task={task} query={query} quiet={Boolean(said)} />)}<OlderRow listing="tasks" count={unloaded} /></>;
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
