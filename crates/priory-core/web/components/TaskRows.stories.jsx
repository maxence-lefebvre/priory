import { TaskListRow, TaskTableRow } from "./TaskRows.jsx";

const since = new Date(Date.now() - 7 * 60_000).toISOString();
const task = (fields) => ({ state: "queued", lane: "ops/reports", band: "later", since, ...fields });
const rows = [
  task({ id: 60, key: "schedule:mutation-cleanup@2026-12-25T01:00:00Z", workflow: "mutation-cleanup", step: "mutation-cleanup" }),
  task({ id: 61, key: "schedule:bonjour@2026-12-25T06:00:00Z", workflow: "bonjour", step: "bonjour" }),
  task({ id: null, runner: "laptop", last_seen: since, key: "schedule:mutation-cleanup@2026-12-25T01:00:00Z", workflow: "mutation-cleanup", state: "queued" }),
  task({ id: 239, key: "ENG-239", workflow: "implement", step: "implement", state: "ready", lane: "payments", title: "Export invoices as CSV" }),
];
// The titles the tasks listing gives schedule tasks: with `due`, from before it, with no time, and
// with a prompt, next to a task of another source and one whose key and step already fit.
const scheduled = [
  task({ id: 60, key: "schedule:mutation-cleanup@2026-12-25T01:00:00Z", workflow: "mutation-cleanup", step: "mutation-cleanup", title: "Mutation cleanup, 25 Dec 02:00" }),
  task({ id: 90, key: "schedule:dev-break", workflow: "dev-break", step: "check-the-dev-deploy", state: "blocked", band: "now", title: "Dev break, 14 Jul 09:30", reason: "The dev deploy has been red since 09:10" }),
  task({ id: 91, key: "schedule:nightly-sweep@2026-12-24T23:00:00Z", workflow: "nightly-sweep", step: "nightly-sweep", title: "Nightly sweep, 24 Dec 23:00 UTC" }),
  task({ id: 92, key: "schedule:weekly-retro@2026-12-25T15:00:00Z", workflow: "weekly-retro", step: "summarize-the-week-and-file-follow-ups", title: "Weekly retro, 25 Dec 16:00" }),
  task({ id: 93, key: "schedule:renamed-sweep", workflow: "sweep", step: "sweep", title: "Renamed sweep" }),
  task({ id: 94, key: "schedule:standup@2026-12-25T08:00:00Z", workflow: "standup", step: "standup", title: "Post the standup notes" }),
  task({ id: 11, key: "github:acme/shop#190", workflow: "implement", step: "review", state: "ready", lane: "payments", title: "Add a currency column" }),
  task({ id: 239, key: "ENG-239", workflow: "implement", step: "implement", state: "ready", lane: "payments", title: "Export invoices as CSV" }),
];

const Table = ({ tasks }) => (
  <table className="tbl tasks"><thead><tr><th>State</th><th>Task</th><th>Title</th><th className="wf">Workflow and step</th><th className="lane">Lane</th><th className="band">Band</th><th className="r age">Changed</th><th className="go"><span className="sr">Open</span></th></tr></thead>
    <tbody>{tasks.map((row) => <TaskTableRow key={row.id} task={row} />)}</tbody></table>
);

export default {
  title: "TaskRows",
  component: TaskListRow,
  render: ({ width, table, tasks = rows }) => <div style={{ width }}>{table ? <Table tasks={tasks} /> : tasks.map((row, at) => <TaskListRow key={at} task={row} />)}</div>,
};

/** A long key wraps line 1 by whole parts, and the age keeps the first line's right end. */
export const Phone390 = { args: { width: 390 } };

/** The narrowest phone: the 46-character key breaks inside itself, never past the row's edge. */
export const Phone320 = { args: { width: 320 } };

/** Schedule tasks titled by their schedule and due time, on a phone. */
export const ScheduleRows390 = { args: { width: 390, tasks: scheduled } };

/** The same rows on the Tasks table: a key and a step wrap by whole parts, and a step equal to its workflow is written once. */
export const ScheduleRows1280 = { args: { width: 1280, table: true, tasks: scheduled } };
