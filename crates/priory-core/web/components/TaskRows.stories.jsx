import { TaskListRow, TaskTableRow } from "./TaskRows.jsx";

const since = new Date(Date.now() - 7 * 60_000).toISOString();
const turn = (party, why) => ({ party, why, since, on: { kind: "task", id: null, task: null } });
const task = (fields) => ({ state: "queued", lane: "ops/reports", band: "later", since, turn: turn("room", "queue position 3"), ...fields });
const rows = [
  task({ id: 60, key: "schedule:mutation-cleanup@2026-12-25T01:00:00Z", workflow: "mutation-cleanup", step: "mutation-cleanup", title: "Mutation cleanup, 25 Dec 02:00" }),
  task({ id: 61, key: "ENG-231", workflow: "implement", step: "implement", state: "asleep", lane: "search", title: "Paginate the order history endpoint", turn: turn("you", "Should the order history cursor encode the order id or the created time?") }),
  task({ id: 62, key: "ENG-240", workflow: "implement", step: "implement", state: "running", lane: "payments", title: "Export invoices as PDF", batch: 1, turn: turn("agent", "implement, run 108, 6 min") }),
  task({ id: 63, key: "github:acme/shop#212", workflow: "implement", step: "approve-pr", state: "asleep", lane: "payments", title: "Retry failed invoice emails with backoff", stack: [{}, {}, {}], turn: turn("world", "waits on CI of acme/shop#212") }),
  task({ id: 64, key: "ENG-224", workflow: "implement", step: "implement", state: "blocked", lane: "search", title: "Index product tags in the search service", reason: "The tests need the staging search cluster", turn: turn("you", "The tests need the staging search cluster") }),
  task({ id: 65, key: "ENG-199", workflow: "implement", step: "review", state: "failed", lane: "payments", title: "Send receipts by email", turn: turn("you", "failed at review: the agent exited") }),
  task({ id: 66, key: "ENG-201", workflow: "implement", step: "done", state: "done", lane: "payments", title: "Add the invoices table", turn: turn("nobody", "done: acme/shop#198 merged") }),
];
// Another runner's tasks: one quiet for an hour with a refused act, one whose lease lapsed.
const hour = new Date(Date.now() - 62 * 60_000).toISOString();
const remote = [
  task({ id: null, runner: "laptop", last_seen: hour, key: "linear:ENG-262", workflow: "deploy", step: "deploy", state: "ready", title: "Deploy the invoice retries to staging", submissions: [{ act: "cancel", outcome: "refused", why: "the task is running" }], turn: turn("agent", "runs its deploy step") }),
  task({ id: null, runner: "desktop", last_seen: hour, key: "ENG-270", workflow: "groom", hold: "kept", state: null, title: "", turn: turn("you", "desktop's lease lapsed") }),
];
// A server from before `turn`: each row keeps its state's tile and the daemon's reason.
const older = rows.map(({ turn: _turn, ...row }) => row);
const long = [
  task({ id: 70, key: "schedule:summarize-the-week-and-file-follow-ups@2026-12-25T15:00:00Z", workflow: "weekly-retro", step: "summarize-the-week-and-file-follow-ups", title: "Weekly retro, 25 Dec 16:00: summarize the week's merged pull requests, the stalled runs and every follow-up that a person or an abbot filed", turn: turn("room", "waits for 4 GB of memory on workstation, which runs two other tasks of the same lane") }),
  task({ id: 71, key: "github:acme/a-repository-with-a-really-long-name-for-a-phone#41234", workflow: "implement", step: "implement", title: "Supercalifragilisticexpialidocious-and-then-some-more-without-spaces", turn: turn("you", "held: a person holds it until the release on Tuesday") }),
];

const Table = ({ tasks }) => (
  <table className="tbl tasks"><thead><tr><th>State</th><th>Task</th><th>Title</th><th className="wf">Workflow and step</th><th className="runner">Runner</th><th className="lane">Lane</th><th className="band">Band</th><th className="r age">Changed</th><th className="go"><span className="sr">Open</span></th></tr></thead>
    <tbody>{tasks.map((row, at) => <TaskTableRow key={at} task={row} runners />)}</tbody></table>
);

export default {
  title: "TaskRows",
  component: TaskListRow,
  render: ({ width, table, tasks = rows }) => <div style={{ width }}>{table ? <Table tasks={tasks} /> : tasks.map((row, at) => <TaskListRow key={at} task={row} />)}</div>,
};

/** Every party's mark and sentence; a blocked and a failed task are stopped and still wait on the person. */
export const Phone390 = { args: { width: 390 } };

/** The same rows on the Tasks table. */
export const Table1280 = { args: { width: 1280, table: true } };

/** Another runner's tasks: its name, when it was last seen and the last act sent to it. */
export const Remote390 = { args: { width: 390, tasks: remote } };

/** Rows from a server before `turn`: the state's tile and the reason, with no party guessed. */
export const OlderServer390 = { args: { width: 390, tasks: older } };

/** A long title wraps, and a long key moves by whole parts, breaking inside one only when wider than the row. */
export const Long390 = { args: { width: 390, tasks: long } };

/** The narrowest phone. */
export const Long320 = { args: { width: 320, tasks: long } };

/** Long rows on the Tasks table. */
export const Long1280 = { args: { width: 1280, table: true, tasks: [...long, ...remote] } };
