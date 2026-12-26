import { threadOf } from "../activity.js";
import { Thread } from "./Thread.jsx";
import { Dock, TaskHead, openOf } from "../pages/TaskPage.jsx";

const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const flows = { workflows: [{ name: "implement", start: "implement", steps: [{ id: "implement", kind: "reversible" }, { id: "approve-pr", kind: "ask" }, { id: "open-pr", kind: "irreversible" }] }] };
const seed = (cache) => {
  cache.setQueryData(["flows"], flows);
  cache.setQueryData(["links"], []);
};

const ASK = { id: 1, task: 7, revision: 2, state: "open", since: ago(3), title: "Open the pull request?", question: "Open the pull request for ENG-212?", options: ["open", "stop"], recommendation: "open", risk: [], what_waits: "The pull request waits on your answer.", links: [] };
const TASK = {
  id: 7, revision: 40, key: "ENG-212", workflow: "implement", step: "approve-pr", state: "asleep", lane: "payments", band: "now", repo: "acme/shop",
  tldr: "Retry failed invoice emails with backoff", turn: { party: "you", why: "Open the pull request?", since: ago(3) },
  brief: { request: "Invoice emails that fail are dropped. Retry them 3 times with a 1, 5 and 25 minute backoff." },
  pull_request: { repo: "acme/shop", number: 212, url: "https://github.com/acme/shop/pull/212", state: "open", title: "Retry failed invoice emails with backoff", branch: "eng-212-retry-invoice-emails", base: "main", head_sha: "a1f3c9e5d2", review: null, checks: [{ name: "test", conclusion: "success" }, { name: "lint", conclusion: "success" }] },
  runs: [{ id: 102, step: "implement", agent: "implementer", model: "claude-sonnet-5-5", started: ago(60), ended: ago(9), end: "moved", outcome: "passed" }],
  results: [{ run: 102, step: "implement", outcome: "passed", summary: "Added `RetryQueue` to the mailer. 6 tests pass.", created: ago(9), links: [] }],
  asks: [{ ...ASK, id: 61, state: "answered", answer: "1, 5 and 30 minutes", title: "Pick the retry schedule", answerer: "person", by: "a person", at: ago(40) }],
  inbox: Array.from({ length: 12 }, (_, at) => ({ seq: at, type: "github.check_run.completed", subject: "acme/shop#212", outcome: "routed", task: 7, time: ago(50 - at) })),
};

const Page = ({ task, asks = [ASK] }) => {
  const open = openOf(asks, task);
  return (
    <div className="flat" style={{ display: "flex", flexDirection: "column", height: "100%" }}>
      <div className="pinned taskhead"><TaskHead task={task} /></div>
      <div className="scroll" id="task-scroll"><Thread task={task} tasks={[]} rows={threadOf(task)} open={open} target={null} terminal={null} /></div>
      <Dock task={task} open={open} />
    </div>
  );
};

export default {
  title: "Thread",
  component: Thread,
  parameters: { seed, layout: "fullscreen" },
  render: ({ width, task = TASK, asks }) => <div style={{ width, height: 844 }}><Page task={task} asks={asks} /></div>,
};

/** The task as one thread: the folded events, the result, the pull request and the open ask, then the dock. */
export const Phone390 = { args: { width: 390 } };

export const Wide1280 = { args: { width: 1280 } };

/** A long title and a long key wrap inside the head, and the stage rail keeps one line. */
export const LongTitleAndKey = {
  args: { width: 390, task: { ...TASK, key: "schedule:mutation-cleanup@2026-12-25T01:00:00Z", tldr: "Retry every failed invoice email with an exponential backoff, and record each final failure in the failures table for the weekly report" } },
};

/** A new task: nothing happened yet, so the thread holds the request alone, and the dock Say and Cancel. */
export const Empty = {
  args: { width: 390, asks: [], task: { ...TASK, state: "queued", step: "implement", turn: { party: "room", why: "waits for a worker" }, runs: [], results: [], asks: [], inbox: [], pull_request: null } },
};

/** One tap held the answer on the server: the strip says it and counts the 5 s of Undo down. */
export const Held = {
  args: { width: 390, asks: [{ ...ASK, pending: { call: "c1", answer: "open", by: "serve", due: new Date(Date.now() + 4000).toISOString() } }] },
};

/** An irreversible ask keeps two taps: each option says so. */
export const Irreversible = {
  args: { width: 390, asks: [{ ...ASK, risk: ["irreversible"] }] },
};
