import { expect, waitFor, within } from "storybook/test";
import { tap } from "../.storybook/hands.js";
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

const Page = ({ task, asks = [ASK], column = false }) => {
  const open = openOf(asks, task);
  const thread = <Thread task={task} tasks={[]} rows={threadOf(task)} open={open} target={null} terminal={null} />;
  return (
    <div className="flat" style={{ display: "flex", flexDirection: "column", height: "100%" }}>
      <div className="pinned taskhead"><TaskHead task={task} /></div>
      {/* With `column`, the thread sits in the task page's column, a grid that sizes to its content. */}
      <div className="scroll" id="task-scroll">{column ? <div className="tcol"><section className="thappened">{thread}</section></div> : thread}</div>
      <Dock task={task} open={open} />
    </div>
  );
};

export default {
  title: "Thread",
  component: Thread,
  parameters: { seed, layout: "fullscreen" },
  render: ({ width, task = TASK, asks, column }) => <div style={{ width, height: 844 }}><Page task={task} asks={asks} column={column} /></div>,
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

// A plan file as an editor wraps it, at 100 columns: on a wide page its paragraphs flow to the width.
// It has no heading: the task page's plan headings skip a level after its h1, a fault of their own.
const PLAN = [
  "**Measured now.** The mailer drops an invoice email when the provider answers 5xx. Over the last 7",
  "days 212 of 18,400 emails failed that way, and each one needed a person to send it again by hand",
  "from the admin page.",
  "",
  "**The change.**",
  "",
  "1. Add `RetryQueue` to the mailer. A failed send goes back in the queue with a 1, 5 and 25 minute",
  "   backoff, and a fourth failure lands in the failures table for the weekly report.",
  "2. Keep the send idempotent: each email carries its invoice id, so a retry after a timeout never",
  "   sends the same invoice twice.",
  "",
  "**Risks.** A provider outage longer than 31 minutes still drops emails into the failures table. That",
  "is the same place a person looks today, so nothing is lost.  ",
  "This line ends with two spaces, so it breaks here.",
].join("\n");
const PLAN_ASK = { ...ASK, id: 62, title: "Approve the plan?", question: "Approve the plan?", approves_plan: true, options: ["approve", "revise", "stop"], recommendation: "approve", what_waits: "The implement step waits on your answer." };
const PLAN_TASK = { ...TASK, step: "plan", turn: { party: "you", why: "Approve the plan?", since: ago(3) }, pull_request: null, plan_file: { ask: 62, revision: 2, comments: [], files: [{ path: ".priory/plan.md", text: PLAN }] } };
const planSeed = (cache) => {
  seed(cache);
  cache.setQueryData(["task", 7], PLAN_TASK);
};

/** A plan approval: its options sit in the dock, with no Answer link, and the plan's paragraphs flow. */
export const PlanPhone390 = { args: { width: 390, task: PLAN_TASK, asks: [PLAN_ASK] }, parameters: { seed: planSeed } };

export const PlanWide1440 = { args: { width: 1440, task: PLAN_TASK, asks: [PLAN_ASK] }, parameters: { seed: planSeed } };

/** An ask of more than 4 options and a command: the dock answers both, two taps for the command. */
export const ManyOptions = { args: { width: 390, asks: [{ ...ASK, options: ["1 minute", "5 minutes", "25 minutes", "1 hour", "never"], recommendation: "5 minutes" }] } };

export const Command = { args: { width: 390, asks: [{ ...ASK, command: { argv: ["gh", "pr", "create", "--fill"], runs: ["open"], target: "worktree", dir: "~/work/shop" } }] } };

/** A plan a person approved in an earlier ask: Priory passed the approval step itself, and one line links that ask. */
export const CarriedApproval = {
  args: {
    width: 390,
    asks: [],
    task: {
      ...TASK, step: "implement", state: "running", turn: { party: "agent", why: "implements the plan" }, pull_request: null, inbox: [], asks: [],
      runs: [{ id: 101, step: "plan", agent: "implementer", started: ago(30), ended: ago(12), end: "moved", outcome: "passed" }, { id: 102, step: "implement", agent: "implementer", started: ago(11) }],
      results: [{ run: 101, step: "plan", outcome: "passed", summary: "Plan the retry queue: a table and one column.", created: ago(12), links: [] }],
      plan_carried: [{ step: "approve-plan", target: "implement", ask_id: "893", ask: 893, at: ago(12), line: "Plan approved in ask 893 on 26 Dec, unchanged", broken: false }],
    },
  },
};

const SLOW = Array.from({ length: 7 }, (_, at) => ({ path: `/api/v1/item/${at}`, p95_ms: 300 + at * 17, budget_ms: 250 }));
const PROBE = { id: 9, step: "probe", action: "run", status: "found", created: ago(5), result: { outcome: "found", summary: "Eleven endpoints answer slower than their budget. <b>not bold</b>", slow: SLOW } };
const CLEAN = { id: 10, step: "probe-docs", action: "run", status: "clean", created: ago(4), result: { outcome: "clean", checked: 148 } };

/** A run step's JSON result: its summary as plain text, and the object in a closed fold that opens to scroll inside its box. */
export const CodeStepResult = {
  args: { width: 390, column: true, task: { ...TASK, steps: [PROBE, CLEAN, { id: 11, step: "open-pr", action: "open-pr", status: "opened", created: ago(3), result: null }] } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(page.getByText("Eleven endpoints answer slower than their budget. <b>not bold</b>")).toBeVisible();
    await expect(page.getByText("4 lines, 4 words")).toBeVisible();
    // "Code step" sits on the baseline of the step's words beside it.
    const words = page.getByText("probe, found").firstChild;
    const caption = [...page.getAllByText("Code step")[0].childNodes].find((node) => node.nodeType === Node.TEXT_NODE);
    const bottom = (node) => { const range = document.createRange(); range.selectNodeContents(node); return range.getBoundingClientRect().bottom; };
    await expect(Math.abs(bottom(words) - bottom(caption))).toBeLessThan(0.5);
    // Each entry keeps a placeholder height until the first frame decides which are on screen, so
    // the fold moves once that frame draws. A person taps what a frame drew: so does the story.
    for (let frame = 0; frame < 2; frame += 1) await new Promise(requestAnimationFrame);
    const fold = page.getAllByText("JSON result")[0];
    await tap(fold);
    await waitFor(() => expect(page.getByLabelText("JSON result of probe")).toBeVisible());
    // The object's widest line scrolls inside its box, and never widens the thread.
    const box = page.getByLabelText("JSON result of probe");
    await expect(box.scrollWidth).toBeGreaterThan(box.clientWidth);
    const scroller = canvasElement.querySelector("#task-scroll");
    await expect(scroller.scrollWidth).toBe(scroller.clientWidth);
    await expect(page.queryByText(/open-pr, opened/)).toBeNull();
  },
};
