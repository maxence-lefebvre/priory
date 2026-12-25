import { TaskListRow } from "./TaskRows.jsx";

const since = new Date(Date.now() - 7 * 60_000).toISOString();
const task = (fields) => ({ state: "queued", lane: "ops/reports", band: "later", since, ...fields });
const rows = [
  task({ id: 60, key: "schedule:mutation-cleanup@2026-12-25T01:00:00Z", workflow: "mutation-cleanup", step: "mutation-cleanup" }),
  task({ id: 61, key: "schedule:bonjour@2026-12-25T06:00:00Z", workflow: "bonjour", step: "bonjour" }),
  task({ id: null, runner: "laptop", last_seen: since, key: "schedule:mutation-cleanup@2026-12-25T01:00:00Z", workflow: "mutation-cleanup", state: "queued" }),
  task({ id: 239, key: "ENG-239", workflow: "implement", step: "implement", state: "ready", lane: "payments", title: "Export invoices as CSV" }),
];

export default {
  title: "TaskRows",
  component: TaskListRow,
  render: ({ width }) => <div style={{ width }}>{rows.map((row, at) => <TaskListRow key={at} task={row} />)}</div>,
};

/** A long key wraps line 1 by whole parts, and the age keeps the first line's right end. */
export const Phone390 = { args: { width: 390 } };

/** The narrowest phone: the 46-character key breaks inside itself, never past the row's edge. */
export const Phone320 = { args: { width: 320 } };
