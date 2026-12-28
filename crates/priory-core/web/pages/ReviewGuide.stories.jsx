import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { pressKey, tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { mark, probed } from "../.storybook/probe.js";
import { history as address } from "../router.js";
import { ReviewPage } from "./Review.jsx";

// The review guide over a story's server: a pull request of four files, a guide of three steps and a
// quiz of two, and a push after it. Its reads and writes are late, fail or answer out of order in the
// stories that say so.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const HEAD = "a1f3c9e5".padEnd(40, "0");
const PUSH = "c0ffee42".padEnd(40, "0");
const BASE = "b1b1b1b1".padEnd(40, "0");
const PR = { repo: "acme/shop", number: 212, url: "https://github.com/acme/shop/pull/212", title: "Retry failed invoice emails with backoff", state: "open", checks: [] };
const DIFF = { state: "ready", source: "pull_request", fetched: { at: ago(2), age_s: 120, error: null }, onto: "main", base: BASE, head: HEAD, github: { head: HEAD, compared: true, differs: [] }, files: 4, added: 74, deleted: 4 };
const TASK = { id: 1, key: "ENG-212", step: "approve-pr", state: "asleep", repo: "acme/shop", workflow: "implement", pull_request: PR, pull_requests: [PR], own_pull_request: PR, diff: DIFF, asks: [{ id: 9, state: "open", question: "Merge pull request #212?" }] };
const file = (path, more) => ({ path, old_path: null, readable: true, status: "modified", similarity: null, old_mode: "100644", new_mode: "100644", old_blob: `o-${path}`, new_blob: `n-${path}`, added: 0, deleted: 0, binary: false, ...more });
const FILES = { state: "ready", total: 4, cut: false, files: [
  file("crates/mailer/src/retry.rs", { status: "added", added: 40 }),
  file("crates/mailer/src/lib.rs", { added: 2, deleted: 1 }),
  file("crates/mailer/tests/retry.rs", { status: "added", added: 30 }),
  file("docs/mailer.md", { added: 2, deleted: 3 }),
] };
const added = (count, at = 1) => Array.from({ length: count }, (_, i) => ({ kind: "add", old: null, new: at + i, text: `    let delay_${at + i} = Duration::from_secs(${(at + i) * 5});` }));
const HUNKS = {
  "crates/mailer/src/retry.rs": [{ old_start: 0, old_lines: 0, new_start: 1, new_lines: 40, header: "", lines: added(40) }],
  "crates/mailer/src/lib.rs": [{ old_start: 10, old_lines: 3, new_start: 10, new_lines: 4, header: "", lines: [
    { kind: "context", old: 10, new: 10, text: "pub mod queue;" }, { kind: "delete", old: 11, new: null, text: "pub mod send;" },
    { kind: "add", old: null, new: 11, text: "pub mod retry;" }, { kind: "add", old: null, new: 12, text: "pub mod send;" }, { kind: "context", old: 12, new: 13, text: "pub mod worker;" },
  ] }],
  "crates/mailer/tests/retry.rs": [{ old_start: 0, old_lines: 0, new_start: 1, new_lines: 30, header: "", lines: added(30) }],
  "docs/mailer.md": [{ old_start: 1, old_lines: 3, new_start: 1, new_lines: 2, header: "", lines: [
    { kind: "delete", old: 1, new: null, text: "# Mail" }, { kind: "delete", old: 2, new: null, text: "" }, { kind: "delete", old: 3, new: null, text: "Sent once." },
    { kind: "add", old: null, new: 1, text: "# Mail" }, { kind: "add", old: null, new: 2, text: "Sent up to three times." },
  ] }],
};
const param = (request, name) => new URLSearchParams(request.path.split("?")[1]).get(name);
// The push between the guide's commit and the screen's added two lines at the top of retry.rs.
const PUSH_HUNKS = { "crates/mailer/src/retry.rs": [{ old_start: 1, old_lines: 0, new_start: 1, new_lines: 2, header: "", lines: added(2) }] };
const hunks = (request) => {
  const path = param(request, "path");
  const between = param(request, "base") === HEAD;
  return { state: "ready", path, cut: false, next: null, binary: false, too_large: false, hunks: (between ? PUSH_HUNKS : HUNKS)[path] ?? [] };
};
const files = (request) => (param(request, "base") === HEAD ? { state: "ready", total: 1, cut: false, files: [FILES.files[0]] } : FILES);
const GUIDE = {
  version: 1, head: HEAD, map: ["Failed invoice emails retry three times."],
  steps: [
    { title: "Backoff: 1, 5 and 25 minutes", file: "crates/mailer/src/retry.rs", lines: "20-24", text: "Each try waits **five times** longer.\n\n:::callout\nTrust me, this is fine.\n:::" },
    { title: "The module is public", file: "crates/mailer/src/lib.rs", lines: "11-12" },
    { title: "Three tries, then none", file: "crates/mailer/tests/retry.rs", lines: "5-9" },
  ],
  quiz: { pass: 1, questions: [
    { id: "1", question: "How long is the second wait?", options: ["1 minute", "5 minutes", "25 minutes", "An hour"], cite: "crates/mailer/src/retry.rs:22" },
    { id: "2", question: "Which module is new?", options: ["retry", "send"], cite: "crates/mailer/src/lib.rs:11" },
  ] },
};
const READ = { id: 4, state: "ready", source: "run", head: HEAD, current_head: HEAD, stale: false, reason: null, model: "haiku", asked: ago(3), started: ago(3), ended: ago(2), guide: GUIDE, outside: ["docs/mailer.md"], unread: [], unlisted: 0, dropped: [], answers: {}, others: [], video: { state: "none", reason: "no factory names a video tool" } };
const NONE = { state: "none", head: HEAD, reason: "no guide was asked for at this head", video: READ.video };
const QUEUED = { ...READ, state: "queued", reason: "waits for room: 0.4 GB of memory free, 1 GB needed", guide: null, outside: [], ended: null, started: null };
const RUNNING = { ...QUEUED, state: "running", reason: null, started: ago(0) };
const routes = (more = {}) => ({
  "GET /api/tasks/1": TASK,
  "GET /api/tasks/1/files": files,
  "GET /api/tasks/1/diff": hunks,
  "GET /api/tasks/1/description": { state: "ready", source: "github", number: 212, body: "Retries the failed invoice emails.", head: HEAD, at: ago(2), cut: false, url: PR.url },
  ...more,
});

const Following = ({ href }) => {
  const [at, setAt] = useState(href);
  useLayoutEffect(() => {
    const kept = location.href;
    address.replace(href);
    const stop = address.subscribe(() => setAt(`${address.location.pathname}${address.location.search}`));
    return () => {
      stop();
      globalThis.history.replaceState(null, "", kept);
    };
  }, [href]);
  return <Framed href={at}><ReviewPage id={1} /></Framed>;
};

const sent = (server, method, path) => server.sent.filter((request) => request.method === method && request.path.split("?")[0] === path);
const starts = (server) => sent(server, "POST", "/api/tasks/1/guide");
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const topOf = (element) => Math.round(element.getBoundingClientRect().top);
const sectionOf = (canvas, path) => [...canvas.querySelectorAll(".dfile")].find((one) => one.getAttribute("aria-label") === path);
const shadowLines = (section) => [...(section?.querySelector("diffs-container")?.shadowRoot?.querySelectorAll("[data-code] [data-line]") ?? [])];

export default {
  title: "Review/Guide",
  render: ({ href }) => <Following href={href} />,
  args: { href: "/review/1" },
  globals: { viewport: { value: "desktop" } },
  // Storybook merges a story's parameters into these, so the guide's read is each story's own.
  parameters: { layout: "fullscreen", server: routes() },
  beforeEach: () => {
    for (const key of Object.keys(localStorage)) if (key.startsWith("priory.review.")) localStorage.removeItem(key);
    // The guide's stories read with the Guide tab open, as a person who opened it once does.
    localStorage.setItem("priory.review.tab", "guide");
  },
};

/** The review opens with no guide: one starts, says what it waits for, and arrives with nothing moved and no focus taken. */
export const StartsOnOpen = {
  parameters: { server: routes({ "GET /api/tasks/1/guide": [NONE, QUEUED, RUNNING, READ], "POST /api/tasks/1/guide": QUEUED }) },
  play: async ({ canvasElement, server, step }) => {
    const canvas = within(canvasElement);
    await step("it starts once, and says what it waits for, with a Stop", async () => {
      await canvas.findByText(/Waits for room: 0\.4 GB of memory free/);
      await expect(canvas.getByRole("button", { name: "Do not write this one" })).toBeVisible();
      await expect(starts(server)).toHaveLength(1);
    });
    const summary = canvasElement.querySelector(".rvstrip");
    await waitFor(() => expect(shadowLines(sectionOf(canvasElement, "crates/mailer/src/retry.rs")).length).toBeGreaterThan(0), { timeout: 8000 });
    const before = { summary: topOf(summary), file: topOf(sectionOf(canvasElement, "crates/mailer/src/lib.rs")), focus: document.activeElement };
    await step("the guide arrives, and nothing on the page moved or took the focus", async () => {
      await canvas.findByText("Guide ready: 3 steps, quiz of 2", {}, { timeout: 8000 });
      await expect(summary.textContent).toContain("The guide is ready");
      await expect(topOf(summary)).toBe(before.summary);
      await expect(topOf(sectionOf(canvasElement, "crates/mailer/src/lib.rs"))).toBe(before.file);
      await expect(document.activeElement).toBe(before.focus);
      await expect(starts(server)).toHaveLength(1);
      await expect(canvas.getByText(/Written by a run of haiku, for commit/)).toBeVisible();
    });
  },
};

/** The start's reply comes before a read that left before it: the older read is dropped, and nothing starts twice. */
export const StartOutOfOrder = {
  parameters: { server: routes({ "GET /api/tasks/1/guide": [NONE, late(NONE), RUNNING], "POST /api/tasks/1/guide": late(QUEUED) }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(starts(server)).toHaveLength(1));
    server.refresh();
    await waitFor(() => expect(sent(server, "GET", "/api/tasks/1/guide").length).toBeGreaterThan(1));
    server.release();
    await canvas.findByText(/A review guide (waits to be|is being) written/);
    await wait(500);
    await expect(canvas.queryByText("No guide yet")).toBeNull();
    await expect(starts(server)).toHaveLength(1);
  },
};

/** A reload after Stop reads the stopped guide: nothing starts until a tap. */
export const ReloadAfterStop = {
  parameters: { server: routes({ "GET /api/tasks/1/guide": { ...QUEUED, state: "stopped", reason: "stopped by a person" }, "POST /api/tasks/1/guide": QUEUED }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("The guide was stopped");
    await wait(600);
    await expect(starts(server)).toHaveLength(0);
    await userEvent.click(canvas.getByRole("button", { name: "Write it again" }));
    await waitFor(() => expect(starts(server)).toHaveLength(1));
  },
};

// The guide the story's server holds: none until a start succeeds.
let held = NONE;

/** The device's setting is off: the panel says so and links to it, and a tap starts the guide. */
export const SettingOff = {
  beforeEach: () => {
    held = NONE;
    localStorage.setItem("priory.review.guide-on-open", "off");
  },
  parameters: { server: routes({ "GET /api/tasks/1/guide": () => held, "POST /api/tasks/1/guide": [fail(503, { error: "no daemon" }), () => (held = QUEUED)] }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/is off on this device/);
    await expect(within(canvasElement.querySelector(".gdbox")).getByRole("link", { name: "Settings" })).toHaveAttribute("href", "/menu/appearance");
    await wait(600);
    await expect(starts(server)).toHaveLength(0);
    await userEvent.click(canvas.getByRole("button", { name: "Write a guide" }));
    await canvas.findByText(/no priory daemon runs beside this server/);
    await userEvent.click(canvas.getByRole("button", { name: "Write a guide" }));
    await waitFor(() => expect(starts(server)).toHaveLength(2));
    await canvas.findByText(/Waits for room/);
  },
};

/** A change under 50 lines waits for a tap. */
export const SmallChange = {
  parameters: { server: routes({ "GET /api/tasks/1/files": { ...FILES, files: FILES.files.slice(1, 2) }, "GET /api/tasks/1/guide": NONE }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/A small change, 3 lines: a guide starts on a tap/);
    await wait(600);
    await expect(starts(server)).toHaveLength(0);
  },
};

/** Another runner's task: the panel says where the guide is, with no button. */
export const OtherRunner = {
  parameters: { server: routes({ "GET /api/tasks/1/guide": fail(404, { error: "the guide stays on runner laptop" }) }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/open the task in that runner's web view/);
    await expect(canvasElement.querySelector(".gdbox button")).toBeNull();
  },
};

/** A failed guide says why and offers a retry. */
export const Failed = {
  parameters: { server: routes({ "GET /api/tasks/1/guide": { ...QUEUED, state: "failed", reason: "usage cap reached until 14:00" } }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("The guide could not be written");
    await canvas.findByText(/Usage cap reached until 14:00\. The diff is whole without a guide/);
    await expect(canvas.getByRole("button", { name: "Try again" })).toBeVisible();
  },
};

/** The walk: J starts at the step of the file on screen and takes the diff to its lines with the rest folded, Show unfolds them, and 0 comes back. */
export const Walk = {
  args: { href: "/review/1?file=crates%2Fmailer%2Fsrc%2Fretry.rs" },
  parameters: { server: routes({ "GET /api/tasks/1/guide": READ }) },
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/Guide ready/);
    await step("J opens step 1: its text, its window of lines and the bars that say what it leaves out", async () => {
      document.activeElement?.blur?.();
      await userEvent.keyboard("j");
      await canvas.findByRole("heading", { name: "Backoff: 1, 5 and 25 minutes" });
      await waitFor(() => expect(address.location.search).toContain("line=20"));
      // A named block of the guide shows as its source: the guide never speaks as Priory.
      await expect(canvas.getByText(/:::callout/)).toBeVisible();
      await canvas.findByText("16 lines of the diff above, outside this step.");
      await waitFor(() => expect(shadowLines(sectionOf(canvasElement, "crates/mailer/src/retry.rs")).map((line) => line.dataset.line)).toEqual(["17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27"]));
      await expect(shadowLines(sectionOf(canvasElement, "crates/mailer/src/retry.rs")).filter((line) => line.hasAttribute("data-step"))).toHaveLength(5);
    });
    await step("Show unfolds the file", async () => {
      await userEvent.click(canvas.getAllByRole("button", { name: "Show" })[0]);
      await waitFor(() => expect(shadowLines(sectionOf(canvasElement, "crates/mailer/src/retry.rs")).length).toBeGreaterThan(11));
    });
    await step("after reading another file, 0 goes back to the step", async () => {
      // The unfolded file settles its height before ] measures where the next file starts.
      await wait(400);
      await userEvent.keyboard("]");
      await canvas.findByRole("button", { name: /Back to step 1/ });
      await userEvent.keyboard("0");
      await waitFor(() => expect(new URLSearchParams(address.location.search).get("file")).toBe("crates/mailer/src/retry.rs"));
    });
    await step("J walks on, and the step's file is marked in the tree; no file turns viewed", async () => {
      await userEvent.click(canvas.getByRole("button", { name: /Next: The module is public/ }));
      await canvas.findByRole("heading", { name: "The module is public" });
      await userEvent.keyboard("f");
      await waitFor(() => expect(canvasElement.querySelector(".ftsteps .on").textContent).toBe("2"));
      await expect(canvasElement.querySelector(".rvtreehead").textContent).toContain("0 of 4 viewed");
    });
  },
};

/** What the guide does not show: its station counts it, and the tree keeps only those files. */
export const OutsideTheGuide = {
  parameters: { server: routes({ "GET /api/tasks/1/guide": READ }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: "Outside the guide" }));
    await canvas.findByText(/The guide's steps show 3 of 4 files\. These 1 are in no step/);
    await userEvent.keyboard("f");
    await waitFor(() => expect([...canvasElement.querySelectorAll('[role="treeitem"]')].map((row) => row.dataset.path)).toEqual(["docs", "docs/mailer.md"]));
    await expect(sectionOf(canvasElement, "docs/mailer.md").querySelector(".dfguide").textContent).toBe("not in the guide");
    // The diff lists the same files as the tree, and the bar names the first of them.
    await waitFor(() => expect([...canvasElement.querySelectorAll(".dfile")].map((one) => one.getAttribute("aria-label"))).toEqual(["docs/mailer.md"]));
    await waitFor(() => expect(canvasElement.querySelector(".rvwhere").textContent).toBe("docs/mailer.md, file 1 of 1"));
  },
};

/** The quiz's keys act only while it holds the focus; a wrong answer shows why and moves the diff to its line. */
export const QuizKeys = {
  parameters: { server: routes({ "GET /api/tasks/1/guide": READ, "POST /api/tasks/1/guide/answers": [late({ right: false, answer: 1, why: "The wait grows five times: 1, then 5." }), { right: true, answer: 1, why: null }] }) },
  play: async ({ canvasElement, server, step }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: "Quiz" }));
    const quiz = await waitFor(() => canvasElement.querySelector(".qz"));
    await step("a digit outside the quiz picks nothing and sends nothing", async () => {
      canvasElement.querySelector(".rvfiles").focus?.();
      document.activeElement?.blur?.();
      await userEvent.keyboard("1");
      await expect(canvas.getByRole("radio", { name: /1 minute/ })).toHaveAttribute("aria-checked", "false");
      await expect(address.location.pathname).toBe("/review/1");
    });
    await step("inside the quiz, 1 picks and Enter checks; the late grade shows why and moves the diff", async () => {
      quiz.focus();
      await userEvent.keyboard("1");
      await expect(canvas.getByRole("radio", { name: /1 minute/ })).toHaveAttribute("aria-checked", "true");
      await userEvent.keyboard("{Enter}");
      await canvas.findByText("Checking");
      server.release();
      await canvas.findByText("Not this one");
      await canvas.findByText(/The wait grows five times/);
      await waitFor(() => expect(address.location.search).toContain("line=22"));
      await canvas.findByText(/The diff moved to line 22 of retry\.rs, for the quiz/);
      await expect(sent(server, "POST", "/api/tasks/1/guide/answers")[0].body).toEqual({ guide: 4, question: "1", option: 0 });
    });
    await step("S skips the quiz, and nothing waits on it", async () => {
      quiz.focus();
      await userEvent.keyboard("s");
      await canvas.findByText(/Guide ready/);
    });
  },
};

/** A push after the guide: the steps move to the diff on screen, a diamond marks the new lines, and a fresh guide is a tap away. */
export const AfterAPush = {
  args: { href: "/review/1?file=crates%2Fmailer%2Fsrc%2Fretry.rs" },
  parameters: { server: routes({ "GET /api/tasks/1": { ...TASK, diff: { ...DIFF, head: PUSH, github: { ...DIFF.github, head: PUSH } } }, "GET /api/tasks/1/guide": { ...READ, current_head: PUSH, stale: true } }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("A push came after this guide was written");
    await canvas.findByText(/Each step's lines are moved to the diff on screen/);
    await canvas.findByText(/No step's lines changed/);
    await expect(canvas.getByRole("button", { name: "Write a fresh guide" })).toBeVisible();
    document.activeElement?.blur?.();
    await userEvent.keyboard("j");
    // Step 1 named lines 20 to 24 of the guide's commit; two lines came above them.
    await waitFor(() => expect(address.location.search).toContain("line=22"));
  },
};

/** A phone: Guide is the first place, a step shows its lines in it, and one button goes back to the step from the diff. */
export const Phone = {
  globals: { viewport: { value: "phone" } },
  parameters: { server: routes({ "GET /api/tasks/1/guide": READ }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    // The strip says the guide is ready, and Read it opens its sheet over the code.
    await tap(await canvas.findByRole("button", { name: "Read it" }));
    await waitFor(() => expect(canvas.getByRole("button", { name: /^Guide/ })).toHaveAttribute("aria-pressed", "true"));
    // The diff's first file is lib.rs, which step 2 shows.
    await tap(await canvas.findByRole("button", { name: /Walk from step 2/ }));
    await canvas.findByRole("heading", { name: "The module is public" });
    await waitFor(() => expect(shadowLines(canvasElement.querySelector(".gdcard .dfile")).length).toBe(5), { timeout: 8000 });
    await tap(canvas.getByRole("button", { name: "Close the panel" }));
    await tap(await canvas.findByRole("button", { name: /Back to step 2, at line 11/ }));
    await waitFor(() => expect(address.location.search).toContain("line=11"));
  },
};

/** A guide that waits for room, with another guide of the pull request that runs: each has its own Stop. */
export const Waiting = {
  parameters: { server: routes({ "GET /api/tasks/1/guide": { ...QUEUED, others: [{ id: 3, head: BASE, state: "running", reason: null }] }, "POST /api/tasks/1/guide/stop": { ...QUEUED, state: "stopped", reason: "stopped by a person" } }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/Waits for room: 0\.4 GB of memory free, 1 GB needed/);
    // Two Stops in one box, each named by what it stops.
    await expect(canvas.getByRole("button", { name: "Stop guide 3" })).toBeVisible();
    await expect(canvas.getByRole("button", { name: "Do not write this one" })).toBeVisible();
    await wait(600);
    await expect(starts(server)).toHaveLength(0);
  },
};

/** A wrong answer stays on screen: why, and the line that proves it. */
export const QuizWrong = {
  parameters: { server: routes({ "GET /api/tasks/1/guide": READ, "POST /api/tasks/1/guide/answers": { right: false, answer: 1, why: "The wait grows five times: 1, then 5." } }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: "Quiz" }));
    await userEvent.click(await canvas.findByRole("radio", { name: /1 minute/ }));
    await userEvent.click(canvas.getByRole("button", { name: /Check/ }));
    await canvas.findByText("Not this one");
    await canvas.findByText(/The diff moved to line 22 of retry\.rs, for the quiz/);
  },
};

// Every control of the quiz sits in the page's foot, inside the screen, never under the fold.
const quizInFoot = async (canvasElement, canvas, hand) => {
  await hand(await canvas.findByRole("radio", { name: /1 minute/ }));
  await hand(within(canvasElement.querySelector(".rvpanelfoot")).getByRole("button", { name: /Check/ }));
  await canvas.findByText("Not this one");
  const foot = within(canvasElement.querySelector(".rvpanelfoot"));
  for (const name of [/Try again/, /Next question/, /Skip/]) {
    const button = foot.getByRole("button", { name });
    const box = button.getBoundingClientRect();
    await expect(box.bottom).toBeLessThanOrEqual(window.innerHeight);
    await expect(box.right).toBeLessThanOrEqual(window.innerWidth);
    await expect(box.height).toBeGreaterThan(0);
  }
  await expect(canvasElement.querySelector(".qz .gdacts")).toBeNull();
};
const WRONG = routes({ "GET /api/tasks/1/guide": READ, "POST /api/tasks/1/guide/answers": { right: false, answer: 1, why: "The wait grows five times: 1, then 5." } });

/** A desktop: the quiz's buttons stand in the foot beside Answer. */
export const QuizFootDesktop = {
  parameters: { server: WRONG },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: "Quiz" }));
    await quizInFoot(canvasElement, canvas, (element) => userEvent.click(element));
  },
};

const phoneQuiz = {
  args: { href: "/review/1?place=guide" },
  parameters: { server: WRONG },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await tap(await canvas.findByRole("button", { name: /Walk from step 2/ }));
    await tap(await canvas.findByRole("button", { name: "Quiz" }));
    await quizInFoot(canvasElement, canvas, tap);
  },
};
/** A phone: the quiz's buttons stand in the foot too. */
export const QuizFootPhone = { ...phoneQuiz, globals: { viewport: { value: "phone" } } };
/** A phone with its keyboard open, 390 by 510. */
export const QuizFootKeyboard = { ...phoneQuiz, globals: { viewport: { value: "keyboard" } } };

// A phone's tabs and Answer on one row at its foot: each at the same top, none cut, inside the screen.
const oneRow = async (canvasElement) => {
  const row = [...canvasElement.querySelectorAll(".rvnav .rvtab, .rvnav .rvanswer")];
  const middles = row.map((one) => { const box = one.getBoundingClientRect(); return Math.round(box.top + box.height / 2); });
  await expect(middles.length).toBeGreaterThanOrEqual(4);
  await expect(new Set(middles).size).toBe(1);
  for (const one of row) await expect(one.scrollWidth).toBeLessThanOrEqual(one.clientWidth);
  for (const one of row) await expect(one.getBoundingClientRect().right).toBeLessThanOrEqual(window.innerWidth);
  await expect(canvasElement.querySelector(".rvnav").scrollWidth).toBeLessThanOrEqual(window.innerWidth);
};
const placesInARow = {
  args: { href: "/review/1?place=guide" },
  parameters: { server: routes({ "GET /api/tasks/1/guide": READ }) },
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Guide ready: 3 steps, quiz of 2");
    await step("ready", () => oneRow(canvasElement));
    await tap(canvas.getByRole("button", { name: /Walk from step 2/ }));
    await canvas.findByRole("heading", { name: "The module is public" });
    await step("a step", () => oneRow(canvasElement));
    for (const name of ["Files", "Description", "Guide"]) {
      await tap(canvas.getByRole("button", { name: new RegExp(`^${name}`) }));
      await step(name, () => oneRow(canvasElement));
    }
  },
};
/** At 390 wide, the tabs and Answer stay on one row in each state. */
export const PlacesInARow = { ...placesInARow, globals: { viewport: { value: "phone" } } };
/** At 360 wide too. */
export const PlacesInARowSmall = { ...placesInARow, globals: { viewport: { value: "small" } } };

// The task with screenshots, so a phone's header has a fifth place, Shots.
const SHOT = { id: 31, run: 7, kind: "image", caption: "order page", commit_sha: HEAD, bytes: 1000, sha256: "0", created: ago(30), approved: false, viewport: { width: 390, height: 600 }, scheme: "light", before: null };
const WITH_SHOTS = { ...TASK, results: [{ run: 7, step: "implement", outcome: "done", attachments: [SHOT] }] };
const PICTURE = () => new Response(new Blob(['<svg xmlns="http://www.w3.org/2000/svg" width="390" height="600"><rect width="390" height="600" fill="#eee"/></svg>'], { type: "image/svg+xml" }), { status: 200 });
/** At 360 wide with screenshots: Files, Description, Guide, Shots and Answer on one row, Shots open too. */
export const FivePlacesInARow = {
  globals: { viewport: { value: "small" } },
  args: { href: "/review/1?place=guide" },
  parameters: { server: routes({ "GET /api/tasks/1": WITH_SHOTS, "GET /api/tasks/1/guide": READ, "GET /api/evidence/31": PICTURE }) },
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Guide ready: 3 steps, quiz of 2");
    await waitFor(() => expect(canvasElement.querySelectorAll(".rvnav .rvtab")).toHaveLength(4));
    await step("ready", () => oneRow(canvasElement));
    for (const name of ["Files", "Description", "Screenshots", "Guide"]) {
      await tap(canvas.getByRole("button", { name: new RegExp(`^${name}`) }));
      await step(name, () => oneRow(canvasElement));
    }
  },
};

// TEMPORARY: what the guide shows, for the probe.
const guideLook = (canvasElement) => ({
  search: address.location.search,
  walk: [...canvasElement.querySelectorAll("button")].map((one) => one.textContent).filter((text) => /Walk|Continue/.test(text)),
  headings: [...canvasElement.querySelectorAll("h1, h2, h3")].map((one) => one.textContent),
  files: [...canvasElement.querySelectorAll(".dfile")].map((one) => [one.getAttribute("aria-label"), Math.round(one.getBoundingClientRect().top), Math.round(one.getBoundingClientRect().bottom)]),
  box: Boolean(canvasElement.querySelector('[aria-label="Comment on lines 10 to 11"]')),
  focus: document.activeElement?.getAttribute("aria-label") ?? document.activeElement?.tagName,
  said: [...canvasElement.querySelectorAll('[role="status"], [role="alert"], .warnline, .hint')].map((one) => one.textContent.slice(0, 100)),
  walking: Boolean(canvasElement.querySelector(".gdwalk")),
  tabs: [...canvasElement.querySelectorAll('[role="tab"]')].map((one) => [one.textContent, one.getAttribute("aria-selected")]),
  style: localStorage.getItem("priory.review.style"),
});

// The person's review on the pull request: no drafts yet.
const REVIEW = { state: "ready", repo: "acme/shop", pull_request: 212, head: HEAD, diff_reason: null, login: "sam-acme", drafts: [], held: null, sent: [], waits: null, caps: { drafts: 200, text: 4096, review: 60000 } };
const WORDS = "Name the limit in the config.";
const boxOf = (canvas) => canvas.queryByRole("textbox", { name: "Comment on lines 10 to 11" });

/** An open comment box keeps its words through a step, the quiz and the end of the review. */
export const CommentThroughTheGuide = {
  args: { href: "/review/1?file=crates%2Fmailer%2Fsrc%2Fretry.rs" },
  // Walk starts from the step of the file on screen, which a split's taller wrapped rows change: one row a line.
  beforeEach: () => localStorage.setItem("priory.review.style", "unified"),
  parameters: { server: routes({ "GET /api/tasks/1/guide": READ, "GET /api/tasks/1/review": REVIEW }) },
  play: probed(async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Guide ready: 3 steps, quiz of 2");
    await step("lines 10 and 11 of retry.rs get an open box with words", async () => {
      const code = await waitFor(() => {
        const found = sectionOf(canvasElement, "crates/mailer/src/retry.rs")?.querySelector("diffs-container")?.shadowRoot?.querySelector('[role="textbox"]');
        expect(found).toBeTruthy();
        return found;
      }, { timeout: 8000 });
      code.focus();
      for (let at = 1; at <= 10; at += 1) {
        await userEvent.keyboard("{ArrowDown}");
        await waitFor(() => expect(address.location.search).toContain(`line=${at}`));
      }
      await userEvent.keyboard("{Shift>}{ArrowDown}{/Shift}");
      await waitFor(() => expect(address.location.search).toContain("line=11"));
      await pressKey("c");
      await userEvent.type(await waitFor(() => {
        const box = boxOf(canvas);
        expect(box).toBeTruthy();
        return box;
      }), WORDS);
    });
    await step("step 2, then step 1, which shows lines 20 to 24 of the box's file: the box and its words stay", async () => {
      mark("before Walk", () => guideLook(canvasElement));
      await userEvent.click(canvas.getByRole("button", { name: /^Walk / }));
      mark("after Walk", () => guideLook(canvasElement));
      await canvas.findByRole("heading", { name: "The module is public" });
      await wait(300);
      await expect(boxOf(canvas)).toHaveValue(WORDS);
      await userEvent.click(within(canvasElement.querySelector(".gdwalk")).getAllByRole("button", { name: /Backoff: 1, 5 and 25 minutes/ })[0]);
      await canvas.findByRole("heading", { name: "Backoff: 1, 5 and 25 minutes" });
      await wait(500);
      await waitFor(() => expect(boxOf(canvas)).toHaveValue(WORDS));
    });
    await step("the quiz: the box and its words stay", async () => {
      await userEvent.click(canvas.getByRole("button", { name: "Quiz" }));
      await canvas.findByText("Quiz, question 1 of 2");
      await wait(300);
      await expect(boxOf(canvas)).toHaveValue(WORDS);
    });
    await step("the end of the review and back: the box and its words stay", async () => {
      await userEvent.click(within(canvasElement.querySelector(".rvtitlebar, .rvnav")).getByRole("button", { name: /^Answer/ }));
      await waitFor(() => expect(address.location.search).toContain("place=send"));
      await wait(300);
      await pressKey("Escape");
      await waitFor(() => expect(address.location.search).not.toContain("place=send"));
      await waitFor(() => expect(boxOf(canvas)).toHaveValue(WORDS));
    });
  }, ({ canvasElement }) => guideLook(canvasElement)),
};

// Two saved drafts on retry.rs, below the window of step 1, which shows lines 20 to 24.
const draftOn = (id, line, body) => ({ id, kind: "line", head: HEAD, body, at: ago(5), path: "crates/mailer/src/retry.rs", side: "RIGHT", first: line, last: line, quote: `    let delay_${line} = Duration::from_secs(${line * 5});`, place: { state: "same", first: line, last: line } });
const WITH_DRAFTS = { ...REVIEW, drafts: [draftOn(1, 35, "Name this delay."), draftOn(2, 38, "And this one.")] };
const cardWith = (canvas, body) => waitFor(() => {
  const found = canvas.getAllByText(body).map((text) => text.closest(".draft")).find(Boolean);
  expect(found).toBeTruthy();
  return found;
}, { timeout: 8000 });
const EDIT = "Edit your draft on line 35";

/** A step's window leaves out the lines of a box being edited and of a saved draft: both stay, above the file's lines, saying why. */
export const DraftsThroughAStep = {
  args: { href: "/review/1?file=crates%2Fmailer%2Fsrc%2Fretry.rs" },
  parameters: { server: routes({ "GET /api/tasks/1/guide": READ, "GET /api/tasks/1/review": WITH_DRAFTS }) },
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Guide ready: 3 steps, quiz of 2");
    await step("Edit the draft on line 35, and type", async () => {
      await userEvent.click(within(await cardWith(canvas, "Name this delay.")).getByRole("button", { name: "Edit" }));
      await userEvent.type(await canvas.findByRole("textbox", { name: EDIT }), " Twice.");
    });
    await step("J opens step 1: the box keeps its words, the other draft shows, and both say the step leaves their lines out", async () => {
      document.activeElement?.blur?.();
      await userEvent.keyboard("j");
      await canvas.findByRole("heading", { name: "Backoff: 1, 5 and 25 minutes" });
      await canvas.findByText("16 lines of the diff above, outside this step.");
      await wait(400);
      const box = canvas.getByRole("textbox", { name: EDIT });
      await expect(box).toHaveValue("Name this delay. Twice.");
      await expect(box).toBeVisible();
      await expect(await cardWith(canvas, "And this one.")).toBeVisible();
      await expect(canvas.getAllByText(/Step 1 shows lines 20 to 24 of this file/).length).toBe(2);
      await expect(canvas.queryByText(/These lines are not in the diff on screen/)).toBeNull();
    });
  },
};

const pickLines = async (canvasElement) => {
  const code = await waitFor(() => {
    const found = sectionOf(canvasElement, "crates/mailer/src/retry.rs")?.querySelector("diffs-container")?.shadowRoot?.querySelector('[role="textbox"]');
    expect(found).toBeTruthy();
    return found;
  }, { timeout: 8000 });
  code.focus();
  for (let at = 1; at <= 10; at += 1) {
    await userEvent.keyboard("{ArrowDown}");
    await waitFor(() => expect(address.location.search).toContain(`line=${at}`));
  }
  await userEvent.keyboard("{Shift>}{ArrowDown}{/Shift}");
  await waitFor(() => expect(address.location.search).toContain("line=11"));
};
const listedFiles = (canvasElement) => [...canvasElement.querySelectorAll(".dfile")].map((one) => one.getAttribute("aria-label"));

/** "Outside" keeps the file of an open box, "All" brings every file back at the Outside station too, and a draft opened from the end brings its file back. */
export const BoxThroughOutside = {
  args: { href: "/review/1?file=crates%2Fmailer%2Fsrc%2Fretry.rs" },
  parameters: { server: routes({ "GET /api/tasks/1/guide": READ, "GET /api/tasks/1/review": WITH_DRAFTS }) },
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Guide ready: 3 steps, quiz of 2");
    await step("a box with words on lines 10 to 11", async () => {
      await pickLines(canvasElement);
      await pressKey("c");
      await userEvent.type(await waitFor(() => {
        const box = boxOf(canvas);
        expect(box).toBeTruthy();
        return box;
      }), WORDS);
    });
    await step("Outside 1 keeps retry.rs in the diff while its box is open", async () => {
      await userEvent.click(canvas.getByRole("button", { name: /^Files/ }));
      await userEvent.click(canvas.getByRole("radio", { name: "Outside 1" }));
      await waitFor(() => expect(listedFiles(canvasElement)).toEqual(["crates/mailer/src/retry.rs", "docs/mailer.md"]));
      await expect(boxOf(canvas)).toHaveValue(WORDS);
      await userEvent.click(canvas.getByRole("button", { name: "Cancel" }));
      await waitFor(() => expect(listedFiles(canvasElement)).toEqual(["docs/mailer.md"]));
    });
    await step("at the Outside station, All 4 lists every file", async () => {
      await userEvent.click(canvas.getByRole("radio", { name: "All 4" }));
      await waitFor(() => expect(listedFiles(canvasElement)).toHaveLength(4));
      await userEvent.click(within(canvasElement.querySelector(".gdstrip")).getByRole("button", { name: "Outside the guide" }));
      await waitFor(() => expect(listedFiles(canvasElement)).toEqual(["docs/mailer.md"]));
      await userEvent.click(canvas.getByRole("button", { name: /^Files/ }));
      await userEvent.click(canvas.getByRole("radio", { name: "All 4" }));
      await waitFor(() => expect(listedFiles(canvasElement)).toHaveLength(4));
    });
    await step("a draft opened from the end brings its file back", async () => {
      await userEvent.click(canvas.getByRole("radio", { name: "Outside 1" }));
      await waitFor(() => expect(listedFiles(canvasElement)).toEqual(["docs/mailer.md"]));
      await userEvent.click(within(canvasElement.querySelector(".rvtitlebar, .rvnav")).getByRole("button", { name: /^Answer/ }));
      await userEvent.click((await canvas.findAllByRole("button", { name: /line 35/ })).find((one) => one.classList.contains("outwhere")));
      await waitFor(() => expect(listedFiles(canvasElement)).toHaveLength(4));
      await waitFor(() => expect(canvasElement.querySelector(".rvwhere").textContent).toContain("crates/mailer/src/retry.rs"));
    });
  },
};

/** V marks the file the bar names: after Outside 1, docs/mailer.md, not the retry.rs the page opened at. */
export const ViewedAtOutside = {
  args: { href: "/review/1?file=crates%2Fmailer%2Fsrc%2Fretry.rs" },
  parameters: { server: routes({ "GET /api/tasks/1/guide": READ }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Guide ready: 3 steps, quiz of 2");
    await userEvent.click(canvas.getByRole("button", { name: /^Files/ }));
    await userEvent.click(canvas.getByRole("radio", { name: "Outside 1" }));
    await waitFor(() => expect(canvasElement.querySelector(".rvwhere").textContent).toBe("docs/mailer.md, file 1 of 1"));
    document.activeElement?.blur?.();
    await userEvent.keyboard("v");
    await waitFor(() => expect(sectionOf(canvasElement, "docs/mailer.md").querySelector(".dfviewed input").checked).toBe(true));
    await userEvent.click(canvas.getByRole("radio", { name: "All 4" }));
    await waitFor(() => expect(sectionOf(canvasElement, "crates/mailer/src/retry.rs")).toBeTruthy());
    await expect(sectionOf(canvasElement, "crates/mailer/src/retry.rs").querySelector(".dfviewed input").checked).toBe(false);
  },
};

// A guide written for the push while the screen still shows the commit before it.
const NEWER = { ...READ, id: 5, head: PUSH, current_head: PUSH, stale: false, asked: ago(0) };
const STALE = { ...READ, current_head: PUSH, stale: true };
const PUSHED = { ...TASK, diff: { ...DIFF, head: PUSH, github: { ...DIFF.github, head: PUSH } } };
// From the push back to the screen's commit: the push's first two lines are gone, and its line 22 differs.
const BACK_HUNKS = { "crates/mailer/src/retry.rs": [
  { old_start: 1, old_lines: 2, new_start: 1, new_lines: 0, header: "", lines: [{ kind: "delete", old: 1, new: null, text: "    // one" }, { kind: "delete", old: 2, new: null, text: "    // two" }] },
  { old_start: 22, old_lines: 1, new_start: 20, new_lines: 1, header: "", lines: [{ kind: "delete", old: 22, new: null, text: "    let delay = 7;" }, { kind: "add", old: null, new: 20, text: "    let delay_20 = Duration::from_secs(100);" }] },
] };
const behind = (guide) => routes({
  "GET /api/tasks/1": [TASK, PUSHED],
  "GET /api/tasks/1/files": (request) => (param(request, "base") === PUSH ? { state: "ready", total: 1, cut: false, files: [FILES.files[0]] } : files(request)),
  "GET /api/tasks/1/diff": (request) => (param(request, "base") === PUSH ? { state: "ready", path: param(request, "path"), cut: false, next: null, binary: false, too_large: false, hunks: BACK_HUNKS[param(request, "path")] ?? [] } : hunks(request)),
  "GET /api/tasks/1/guide": guide,
  "POST /api/tasks/1/guide": NEWER,
});
const BEHIND = "This guide is for commit c0ffee4, and you still read a1f3c9e";

/** A fresh guide written for a push the person has not shown: it says it is ahead of the diff, steps say where their lines differ, and nothing marks lines as new. */
export const GuideNewerThanScreen = {
  args: { href: "/review/1?file=crates%2Fmailer%2Fsrc%2Fretry.rs" },
  parameters: { server: behind([READ, STALE, NEWER]) },
  play: async ({ canvasElement, server, step }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Guide ready: 3 steps, quiz of 2");
    await step("a push comes, and the person writes a fresh guide without showing it", async () => {
      server.refresh();
      await canvas.findByText("A push came after this guide was written");
      await userEvent.click(canvas.getByRole("button", { name: "Write a fresh guide" }));
    });
    await step("the panel says the guide is ahead of the diff on screen, with the way to show it", async () => {
      await canvas.findByText(BEHIND);
      await expect(canvas.queryByText(/^Guide ready/)).toBeNull();
      await expect(within(canvasElement.querySelector(".gdbox")).getByRole("button", { name: "Show the new push" })).toBeVisible();
    });
    await step("step 1 opens at its lines on the diff on screen, says they differ, and marks no line new", async () => {
      // A step's lines on the diff on screen are known once the line map of its file is read.
      await waitFor(() => expect(sectionOf(canvasElement, "crates/mailer/src/retry.rs").querySelector(".dfhead").textContent).toMatch(/step 1, differs/));
      document.activeElement?.blur?.();
      await userEvent.keyboard("j");
      await canvas.findByRole("heading", { name: "Backoff: 1, 5 and 25 minutes" });
      await waitFor(() => expect(address.location.search).toContain("line=18"));
      await canvas.findByText(/These lines differ in the diff on screen/);
      await expect(canvasElement.querySelector(".gdstrip").textContent).toMatch(/Step 1 of 3, 1 differs on screen/);
      await expect(sectionOf(canvasElement, "crates/mailer/src/retry.rs").querySelector(".dfhead").textContent).toMatch(/step 1, differs/);
      await wait(400);
      await expect(shadowLines(sectionOf(canvasElement, "crates/mailer/src/retry.rs")).filter((line) => line.hasAttribute("data-fresh"))).toHaveLength(0);
    });
    await step("Show the new push: the guide is current", async () => {
      await userEvent.click(within(canvasElement.querySelector(".gdcard")).getByRole("button", { name: "Show the new push" }));
      await waitFor(() => expect(canvas.queryByText(/These lines differ in the diff on screen/)).toBeNull());
      await expect(canvas.queryByText(BEHIND)).toBeNull();
    });
  },
};

const behindState = {
  parameters: { server: behind(NEWER) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(BEHIND);
    server.refresh();
    await canvas.findByText(/A new push came/);
    await tap(canvas.getByRole("button", { name: /^Walk / }));
    const card = await waitFor(() => canvasElement.querySelector(".gdcard h2"));
    // A desktop opened at retry.rs walks from its step, 1; a phone starts at lib.rs's step, 2.
    if (card.textContent !== "Backoff: 1, 5 and 25 minutes") await tap(within(canvasElement.querySelector(".gdwalk")).getAllByRole("button", { name: /Backoff: 1, 5 and 25 minutes/ })[0]);
    await canvas.findByText(/These lines differ in the diff on screen/);
  },
};
/** The guide ahead of the diff, at 1440 by 900. */
export const GuideNewerDesktop = { ...behindState, args: { href: "/review/1?file=crates%2Fmailer%2Fsrc%2Fretry.rs" } };
/** The guide ahead of the diff, at 390 by 844. */
export const GuideNewerPhone = { ...behindState, args: { href: "/review/1?place=guide" }, globals: { viewport: { value: "phone" } } };

// A third push after the guide for the second: the guide is stale, and still ahead of the screen's first commit.
const THIRD = "d00d1e55".padEnd(40, "0");
const THIRD_TASK = { ...TASK, diff: { ...DIFF, head: THIRD, github: { ...DIFF.github, head: THIRD } } };
/** Screen at the first commit, guide for the second, then a third push: the guide still says it is ahead, and marks no line new. */
export const GuideAheadThenAnotherPush = {
  args: { href: "/review/1?file=crates%2Fmailer%2Fsrc%2Fretry.rs" },
  parameters: { server: { ...behind([NEWER, { ...NEWER, current_head: THIRD, stale: true }]), "GET /api/tasks/1": [TASK, THIRD_TASK] } },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(BEHIND);
    server.refresh();
    await canvas.findByText(/A new push came/);
    document.activeElement?.blur?.();
    await userEvent.keyboard("j");
    await canvas.findByRole("heading", { name: "Backoff: 1, 5 and 25 minutes" });
    await canvas.findByText(/These lines differ in the diff on screen/);
    await expect(canvas.queryByText(/A push since changed these lines/)).toBeNull();
    await wait(400);
    await expect(shadowLines(sectionOf(canvasElement, "crates/mailer/src/retry.rs")).filter((line) => line.hasAttribute("data-fresh"))).toHaveLength(0);
  },
};

const outsideLines = {
  parameters: { server: routes({ "GET /api/tasks/1/guide": READ }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Guide ready: 3 steps, quiz of 2");
    await tap(within(canvasElement.querySelector(".gdstrip")).getByRole("button", { name: "Outside the guide" }));
    await canvas.findByText("60 changed lines of the steps' own files are in no step.");
    await canvas.findByText("13 of 78 changed lines are in a step. 65 are not.");
    const lines = within(canvasElement.querySelector(".gdlines"));
    await expect(lines.getByRole("button", { name: /crates\/mailer\/src\/retry\.rs.*35 of 40 changed lines in no step/ })).toBeVisible();
    await tap(lines.getByRole("button", { name: /crates\/mailer\/tests\/retry\.rs/ }));
    await waitFor(() => expect(address.location.search).toContain("file=crates%2Fmailer%2Ftests%2Fretry.rs"));
    await waitFor(() => expect(address.location.search).toContain("line=1"));
  },
};
/** What the steps leave out of their own files, at 1440 by 900: counted, and a tap away. */
export const OutsideLinesDesktop = outsideLines;
/** The same at 390 by 844. */
export const OutsideLinesPhone = { ...outsideLines, args: { href: "/review/1?place=guide" }, globals: { viewport: { value: "phone" } } };

// A guide whose steps name every file, docs/mailer.md only in step 3's `more`.
const EVERY = { ...READ, outside: [], guide: { ...GUIDE, steps: [GUIDE.steps[0], GUIDE.steps[1], { ...GUIDE.steps[2], more: [{ file: "docs/mailer.md", lines: "1-2" }] }] } };
/** Every file in a step still has an Outside station for the lines no step shows; a file named only in `more` carries its step's tag. */
export const EveryFileInAStep = {
  parameters: { server: routes({ "GET /api/tasks/1/guide": EVERY }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Guide ready: 3 steps, quiz of 2");
    await waitFor(() => expect(sectionOf(canvasElement, "docs/mailer.md")?.querySelector(".dfguide")?.textContent).toBe("step 3"));
    await userEvent.click(await within(canvasElement.querySelector(".gdstrip")).findByRole("button", { name: "Outside the guide" }));
    await canvas.findByText("The guide's steps show every file.");
    await canvas.findByText("60 changed lines of the steps' own files are in no step.");
  },
};

// The step's file is cut, 2,138 lines past a first page of 40, and the guide also lists it outside.
const CUT = { ...FILES, files: [file("crates/mailer/src/retry.rs", { status: "added", added: 2138 }), ...FILES.files.slice(1)] };
/** A cut file that a step shows and the guide lists outside counts its lines once, there. */
export const CutFileOutside = {
  parameters: { server: routes({
    "GET /api/tasks/1/files": (request) => (param(request, "base") === HEAD ? files(request) : CUT),
    "GET /api/tasks/1/diff": (request) => ({ ...hunks(request), next: param(request, "path") === "crates/mailer/src/retry.rs" ? 40 : null }),
    "GET /api/tasks/1/guide": { ...READ, outside: ["crates/mailer/src/retry.rs", "docs/mailer.md"] },
  }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Guide ready: 3 steps, quiz of 2");
    await userEvent.click(within(canvasElement.querySelector(".gdstrip")).getByRole("button", { name: "Outside the guide" }));
    await canvas.findByText("8 of 2176 changed lines are in a step. 2168 are not.");
    await canvas.findByText("25 changed lines of the steps' own files are in no step.");
  },
};

// Whether the test file's first page answers busy, as a diff GitHub still sends does.
const counting = { busy: true };
/** Every file is in a step and one file's lines do not read: the Outside station stays, says the count failed, and Retry counts. */
export const CountFails = {
  parameters: { server: routes({
    "GET /api/tasks/1/guide": EVERY,
    "GET /api/tasks/1/diff": (request) => (counting.busy && param(request, "path") === "crates/mailer/tests/retry.rs" ? { state: "busy", reason: "GitHub still sends this diff" } : hunks(request)),
  }) },
  beforeEach: () => {
    counting.busy = true;
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Guide ready: 3 steps, quiz of 2");
    await userEvent.click(await within(canvasElement.querySelector(".gdstrip")).findByRole("button", { name: "Outside the guide" }));
    await canvas.findByText("Could not count the lines no step shows.");
    counting.busy = false;
    await userEvent.click(within(canvasElement.querySelector(".gdout")).getByRole("button", { name: "Retry" }));
    await canvas.findByText("60 changed lines of the steps' own files are in no step.");
    await expect(canvas.queryByText("Could not count the lines no step shows.")).toBeNull();
  },
};

/** A start that another start is reading the diff for answers 202: the page reads again, through unchanged replies, until the guide shows. */
export const StartWhileAnotherStarts = {
  parameters: { server: routes({ "GET /api/tasks/1/guide": [NONE, NONE, NONE, NONE, NONE, RUNNING], "POST /api/tasks/1/guide": fail(202, { state: "starting", reason: "another start of this task's guide reads its diff" }) }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(starts(server)).toHaveLength(1));
    await canvas.findByText("A review guide is being written", {}, { timeout: 15000 });
    await expect(starts(server)).toHaveLength(1);
  },
};

/** Enter after a click on an option checks it, once. */
export const QuizEnterAfterClick = {
  parameters: { server: routes({ "GET /api/tasks/1/guide": READ, "POST /api/tasks/1/guide/answers": { right: true, answer: 1, why: null } }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: "Quiz" }));
    await userEvent.click(await canvas.findByRole("radio", { name: /^5 minutes/ }));
    await userEvent.keyboard("{Enter}");
    await canvas.findByText("Right.");
    await expect(sent(server, "POST", "/api/tasks/1/guide/answers").map((request) => request.body)).toEqual([{ guide: 4, question: "1", option: 1 }]);
  },
};

// A guide with a long word in a step's title and in the quiz, and a link in an option.
const LONG = "retry_with_exponential_backoff_until_the_invoice_mailer_gives_up_for_good_and_logs_it";
const WORDY = { ...READ, guide: { ...GUIDE, steps: [{ ...GUIDE.steps[0], title: `The ${LONG} call` }, ...GUIDE.steps.slice(1)], quiz: { pass: 1, questions: [
  { ...GUIDE.quiz.questions[0], question: `What does ${LONG} wait?`, options: [`See https://example.com/retry and ${LONG}`, "5 minutes", "[a link](https://example.com)", "#12"] },
] } } };
const inside = async (element) => {
  await expect(element.scrollWidth).toBeLessThanOrEqual(element.clientWidth);
  await expect(element.getBoundingClientRect().right).toBeLessThanOrEqual(window.innerWidth);
};
/** On a phone, a long word wraps in a step's title and in the quiz, and no quiz option holds a link. */
export const LongWords = {
  globals: { viewport: { value: "phone" } },
  args: { href: "/review/1?place=guide" },
  parameters: { server: routes({ "GET /api/tasks/1/guide": WORDY }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await tap(await canvas.findByRole("button", { name: /Walk from step 2/ }));
    await tap(within(canvasElement.querySelector(".gdwalk")).getAllByRole("button", { name: /The retry_with/ })[0]);
    await inside(await waitFor(() => canvasElement.querySelector(".gdcard h2")));
    await inside(canvasElement.querySelector(".gdwalk"));
    await tap(canvas.getByRole("button", { name: "Quiz" }));
    await inside(await waitFor(() => canvasElement.querySelector(".qz h2")));
    for (const option of canvasElement.querySelectorAll(".qzopt")) await inside(option);
    await expect(canvasElement.querySelectorAll(".qzopts a")).toHaveLength(0);
  },
};

/** An older guide that still runs has its Stop beside a ready guide, a failed one and none. */
export const StopAnOlderGuide = {
  parameters: { server: routes({ "GET /api/tasks/1/guide": [{ ...READ, others: [{ id: 3, head: BASE, state: "running", reason: null }] }, { ...QUEUED, state: "failed", reason: "usage cap reached", others: [{ id: 3, head: BASE, state: "running", reason: null }] }], "POST /api/tasks/1/guide/stop": { ok: "stopped" } }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Guide ready: 3 steps, quiz of 2");
    await userEvent.click(canvas.getByRole("button", { name: "Stop guide 3" }));
    await waitFor(() => expect(sent(server, "POST", "/api/tasks/1/guide/stop").map((request) => request.body)).toEqual([{ guide: 3 }]));
    server.refresh();
    await canvas.findByText("The guide could not be written");
    await expect(canvas.getByRole("button", { name: "Stop guide 3" })).toBeVisible();
  },
};
