import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { armsInPlace, commandAbove, dockOptions } from "../.storybook/dock.js";
import { later } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { acts } from "../acts.js";
import { keyOf } from "../queries.js";
import { flows } from "../reads/flows.js";
import { TaskPage } from "./TaskPage.jsx";

// The task page over seeded reads (DESIGN.md, Task detail): the back bar, the head, the agent's
// words under its face and name with Steer, the workflow's ladder, What happened, and the terminal
// and About beside them, or after the ladder on a phone.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const STEPS = ["plan", "approve-plan", "implement", "review", "fix", "open-pr"];
const FLOWS = { workflows: [{ name: "build", steps: STEPS.map((id) => ({ id, agent: id === "plan" ? "scout" : "builder", decides: id === "approve-plan" ? "human" : "model", kind: id === "open-pr" ? "irreversible" : "reversible" })) }] };
const run = (id, step, started, ended) => ({ id, step, agent: "builder", tmux: "demo", model: "claude-opus-5-5", started: ago(started), ended: ended == null ? null : ago(ended), end: ended == null ? null : "moved", outcome: ended == null ? null : "done", tokens: { input: 18_000, output: 2_000 } });
const RUNS = [run(1, "plan", 120, 112), run(2, "implement", 110, 80), run(3, "review", 78, 70), run(4, "fix", 66, 58), run(5, "review", 56, 50), run(6, "fix", 6, null)];
const BASE = {
  id: 320, revision: 1, key: "ENG-320", workflow: "build", step: "fix", stage: "build", state: "running", lane: "shop/web", band: "now", repo: "acme/shop",
  tldr: "Export invoices as PDF", turn: { party: "agent", why: "fix, run 2", since: ago(6) }, brief: { request: "Export each invoice as a PDF." },
  doing: { text: "I'm checking how long addresses wrap on the second page.", source: "message", time: ago(1) },
  runs: RUNS, results: RUNS.filter((each) => each.ended).map((each) => ({ run: each.id, step: each.step, outcome: "done", summary: "Measured it, then did it.", created: each.ended, links: [] })),
  asks: [], inbox: [], spent_usd: 4.21,
};
const ASK = { id: 41, task: 320, key: "ENG-320", state: "open", revision: 1, question: "Ship the PDF export behind a flag?", text: "The export works for every invoice in the test shop. Two customers print invoices longer than 40 pages, and those take 9 s.", options: ["Behind a flag", "On for everyone"], recommendation: "Behind a flag", rationale: "A flag lets the two long-invoice customers try it first.", tradeoff: "The flag stays in the settings page until the next release.", since: ago(3), step: "fix", run: 6, links: [] };
const PLAN = "# Plan: export invoices as PDF\n\n1. Stream each invoice to the PDF writer, page by page.\n2. Add a month filter to the export dialog.\n3. Keep the CSV export as it is.";
const PLAN_ASK = { ...ASK, id: 42, step: "approve-plan", question: "Approve the plan for the PDF export?", text: "The plan streams each page, so 400 invoices export under 300 MB.", options: ["approve", "revise"], recommendation: "approve", rationale: "It keeps the CSV export as it is.", tradeoff: null, approves_plan: true };
const MERGE_ASK = { ...ASK, id: 43, step: "open-pr", question: "Merge #279 into main?", text: "Screen readers now announce each invoice page.\n\n- 4 files, 120 lines\n- 9 checks passed", options: ["merge", "wait"], recommendation: "merge", rationale: "CI is green on the head commit, and the review step passed.", tradeoff: "A merge cannot be undone from here.", risk: ["irreversible"] };
const COMMAND_ASK = { ...ASK, id: 45, step: "deploy", question: "Deploy the export to staging?", options: ["deploy", "wait"], recommendation: "deploy", command: { argv: ["./deploy", "staging", "--service", "invoice-export"], target: "worktree", dir: "/srv/shop", runs: ["deploy"] } };
const COLUMN_ASK = { ...COMMAND_ASK, id: 46, options: ["deploy to the staging cluster now, before the nightly export starts", "wait for the next release train on Thursday"], recommendation: "deploy to the staging cluster now, before the nightly export starts", command: { ...COMMAND_ASK.command, runs: ["deploy to the staging cluster now, before the nightly export starts"] } };
const SHOT = { path: ".priory/after.png", alt: "The second page of a long invoice", kind: "image", media: "image/png", bytes: 84_000, width: 640, height: 400, duration_ms: null, url: `/api/asks/44/pictures/0?v=${"a".repeat(64)}`, reason: null };
const PICTURE_ASK = { ...ASK, id: 44, step: "review", review: true, question: "Does the second page look right?", text: "The address now wraps under the logo.\n\n![The second page of a long invoice](.priory/after.png)", options: ["looks right", "change it"], recommendation: "looks right", rationale: "It matches the first page's margins.", tradeoff: null, pictures: [SHOT] };
const CONFLICTED = { repo: "acme/shop", number: 279, url: "https://github.com/acme/shop/pull/279", base: "main", state: "open", checks: [], conflict: { base: "main", head_sha: "a1", since: ago(30), woken: false } };
const waiting = (ask, fields = {}) => ({ ...BASE, state: "asleep", step: ask.step, turn: { party: "you", why: ask.question, since: ago(3), on: { kind: "ask", id: ask.id } }, runs: RUNS.map((each) => (each.ended ? each : { ...each, step: ask.step, ended: ago(3), end: "asked" })), asks: [ask], ...fields });
// A task as it was `minutes` ago: every time in it that much older, as an away runner last sent it.
function earlier(task, minutes) {
  const before = (iso) => (iso ? new Date(Date.parse(iso) - minutes * 60_000).toISOString() : iso);
  return { ...task, turn: { ...task.turn, since: before(task.turn.since) }, doing: { ...task.doing, time: before(task.doing.time) },
    runs: task.runs.map((each) => ({ ...each, started: before(each.started), ended: before(each.ended) })), results: task.results.map((each) => ({ ...each, created: before(each.created) })) };
}
// Another runner's task as it sent it 2 h ago, its runner quiet since, and an act sent to it.
const AWAY = { ...earlier(BASE, 122), id: undefined, runner: "laptop", hold: "kept", generation: 1, last_seen: ago(120), posted: ago(123), detail: { state: "away", read: ago(122) }, submissions: [] };
const RESUME = { submission: "8b1d6f0e-4c2a-5e7b-9a3d-1f0e2c4b6a8d", act: "resume", generation: 1, text: null, step: null, outcome: null, why: null, applied: null };
// Blocked at a step code runs, which no agent reads a say at: the server says so in `say_refusal`.
const BLOCKED_AT_CODE = { ...BASE, state: "blocked", step: "open-pr", reason: "open-pr failed: gh pr create exited 1", turn: { party: "you", why: "blocked", since: ago(6) }, doing: null, runs: RUNS.map((each) => (each.ended ? each : { ...each, ended: ago(6), end: "moved" })), say_refusal: "task 320 is at step open-pr, which no agent runs" };
const TASKS = {
  running: BASE,
  yours: waiting(ASK),
  plan: waiting(PLAN_ASK, { plan_file: { ask: 42, revision: 1, step: "plan", run: 1, files: [{ path: "/w/320/.priory/plan.md", text: PLAN, truncated: false }], comments: [] } }),
  merge: waiting(MERGE_ASK),
  picture: waiting(PICTURE_ASK),
  command: waiting(COMMAND_ASK),
  column: waiting(COLUMN_ASK),
  remote: { id: undefined, key: "ENG-264", runner: "laptop", hold: "kept", workflow: "triage", step: "inspect", state: "running", lane: "shop/api", tldr: "Find why checkout slows on Mondays", turn: { party: "agent", why: "inspect", since: ago(12) }, last_seen: ago(1) },
  online: { ...BASE, id: undefined, runner: "laptop", hold: "kept", generation: 1, last_seen: ago(0.5), posted: ago(1), detail: { state: "kept", read: ago(0.7) } },
  away: { ...AWAY, submissions: [{ ...RESUME, sent: ago(5) }] },
  awayRefused: { ...AWAY, submissions: [{ ...RESUME, sent: ago(125), outcome: "refused", why: "task 320 is running, not kept" }] },
  awayIdle: AWAY,
  refused: { ...BASE, id: undefined, runner: "laptop", hold: "kept", generation: 1, last_seen: ago(0.5), posted: ago(1), detail: { state: "kept", read: ago(0.7) } },
  unshared: { ...BASE, id: undefined, runner: "laptop", hold: "kept", generation: 1, last_seen: ago(0.5), posted: ago(1), spent_usd: undefined, detail: { state: "off" } },
  done: { ...BASE, state: "done", step: "done", turn: null, doing: null, runs: [...RUNS.map((each) => (each.ended ? each : { ...each, ended: ago(4), end: "moved" })), run(7, "open-pr", 3, 2)] },
  blockedAtCode: BLOCKED_AT_CODE,
  remoteBlockedAtCode: { ...BLOCKED_AT_CODE, id: undefined, runner: "laptop", hold: "kept", generation: 1, last_seen: ago(0.5), posted: ago(1), detail: { state: "kept", read: ago(0.7) } },
  blocked: { ...BASE, state: "blocked", reason: "run 6 exited: claude no longer runs in tmux session priory-320", turn: { party: "you", why: "blocked", since: ago(6) }, doing: null, runs: RUNS.map((each) => (each.ended ? each : { ...each, ended: ago(6), end: "exited" })), pull_request: CONFLICTED, pull_requests: [CONFLICTED] },
};

// Another machine's task has no id here: its address names its runner and key.
const routeOf = (task) => task.id ?? `${task.runner}:${task.key}`;
let cache = null;
const seeded = (task) => (fresh) => {
  cache = fresh;
  fresh.setQueryData(keyOf("links"), []);
  fresh.setQueryData(flows().queryKey, FLOWS);
  fresh.setQueryData(keyOf("asks"), { asks: task.asks ?? [] });
  fresh.setQueryData(keyOf("tasks"), { tasks: [] });
  fresh.setQueryData(["task", routeOf(task)], task);
};
// The picture an ask attaches: a page of grey blocks, as the Desk's stories draw one.
async function shot() {
  const canvas = new OffscreenCanvas(640, 400);
  const pen = canvas.getContext("2d");
  pen.fillStyle = "#eef1f5";
  pen.fillRect(0, 0, 640, 400);
  pen.fillStyle = "#b8c2ce";
  for (let at = 0; at < 6; at += 1) pen.fillRect(24, 24 + at * 60, at % 2 ? 400 : 592, 40);
  return canvas.convertToBlob({ type: "image/png" });
}
const SCREEN = { "/api/runs/6/screen": { run: 6, task: 320, width: 60, height: 4, cursor: null, lines: ["~/shop/ENG-320", "$ pnpm test pdf", "✓ multi-page receipt", "  2 passed · 1 running"], earlier: 0, cut: 0, redacted: 0, hash: "0000000000000000", scrollback: 0, keyboard: true }, "/api/asks/44/pictures/0": () => shot() };

// Another runner's screen, as this machine last received it over the log.
const LAPTOP_SCREEN = (taken) => ({ ...SCREEN["/api/runs/6/screen"], run: 6, task: null, keyboard: false, runner: "laptop", taken: ago(taken) });
const SERVERS = {
  online: { ...SCREEN, "/api/runs/laptop:6/screen": () => LAPTOP_SCREEN(0.15) },
  away: { ...SCREEN, "/api/runs/laptop:6/screen": () => LAPTOP_SCREEN(122) },
  awayRefused: { ...SCREEN, "/api/runs/laptop:6/screen": () => LAPTOP_SCREEN(122) },
  awayIdle: { ...SCREEN, "/api/runs/laptop:6/screen": () => LAPTOP_SCREEN(122) },
  refused: { ...SCREEN, "/api/runs/laptop:6/screen": fail(503, { error: "a secret on this screen stays visible after redaction, so it is not shown", refused: true }) },
  unshared: { ...SCREEN, "/api/runs/laptop:6/screen": fail(404, { error: "the screen of run 6 stays on laptop: [log] task_screens is unset", unshared: true }) },
};

const story = (name, viewport) => ({
  render: () => <><Framed href={`/tasks/${routeOf(TASKS[name])}`}><TaskPage id={routeOf(TASKS[name])} /></Framed><dialog id="keyboard" className="sheet" aria-label="Keyboard" /></>,
  parameters: { layout: "fullscreen", seed: seeded(TASKS[name]), server: SERVERS[name] ?? SCREEN },
  globals: { viewport: { value: viewport } },
});

export default { title: "TaskPage" };

const ladder = (canvas) => canvas.querySelector(".tladder .ladder");
const tops = (canvas) => [...canvas.querySelectorAll("main h1, main h2, main li, main dt, main .say")].map((node) => node.getBoundingClientRect().top);

/** A refresh with a new revision and the same facts moves no line of the page. */
async function steady(canvasElement, step, key) {
  await step("a refresh moves nothing", async () => {
    // The run's screen arrives after the page, and its rows push down the lines under it.
    await within(canvasElement).findByText(/multi-page receipt/);
    const before = tops(canvasElement);
    const old = cache.getQueryData(["task", key]);
    cache.setQueryData(["task", key], { ...old, revision: (old.revision ?? 1) + 1 });
    await new Promise((go) => setTimeout(go, 300));
    const after = tops(canvasElement);
    await expect(after.length).toBe(before.length);
    await expect(Math.max(...after.map((top, at) => Math.abs(top - before[at])))).toBe(0);
  });
}

export const Running = {
  ...story("running", "desktop"),
  play: async ({ canvasElement, step }) => {
    await waitFor(() => expect(ladder(canvasElement)).not.toBeNull());
    await step("the back bar leads to Work and names the task", async () => {
      const bar = canvasElement.querySelector(".titlebar");
      await expect(within(bar).getByRole("link", { name: "Work" })).toHaveAttribute("href", "/work");
      await expect(bar.querySelector(".tkey").textContent).toBe("ENG-320");
    });
    await step("the agent's words sit under its face and name, and Steer says who reads it", async () => {
      const steer = within(canvasElement).getByRole("region", { name: "The agent" });
      await expect(steer.querySelector(".by b").textContent).toBe("builder");
      await expect(steer.querySelector(".tsaid").textContent).toBe("builder says: I'm checking how long addresses wrap on the second page.");
      await expect(within(steer).getByLabelText("Steer builder · read on its next turn")).toBeVisible();
    });
    await step("the ladder is a list of 26 px rungs, each with a word, and marks the current step", async () => {
      const rungs = [...ladder(canvasElement).children];
      await expect(rungs.map((rung) => rung.querySelector(".rword").textContent)).toEqual(["Done", "Done", "Done", "Done", "Running", "Next"]);
      for (const node of ladder(canvasElement).querySelectorAll(".rnode")) await expect(node.getBoundingClientRect().height).toBe(26);
      await expect(rungs[4]).toHaveAttribute("aria-current", "step");
      await expect(rungs[3].querySelector(".rfacts").textContent).toMatch(/^2 runs · claude-opus-5-5 · \d+k tokens · 6m 00s$/);
    });
    await step("About says the machine, lane, workflow, age and spend so far", async () => {
      const about = canvasElement.querySelector(".about");
      await expect([...about.querySelectorAll("dt")].map((each) => each.textContent)).toEqual(["Machine", "Lane", "Workflow", "Started", "Spent"]);
      await expect(within(about).getByText("$4.21 so far")).toBeVisible();
    });
    await step("the state line says the state once: no turn pill, and the byline names the step", async () => {
      await expect(canvasElement.querySelector(".thead .ctx").textContent).toBe("runningENG-320shop/web");
      await expect(canvasElement.querySelector(".tturn")).toBeNull();
      await expect(canvasElement.textContent).not.toMatch(/An agent works/);
    });
    await step("Tab reaches More in the back bar, then Steer, without a pointer", async () => {
      within(canvasElement.querySelector(".titlebar")).getByRole("link", { name: "Work" }).focus();
      const want = [canvasElement.querySelector(".titlebar .tbmore"), canvasElement.querySelector("#say")];
      const reached = new Set();
      for (let press = 0; press < 40 && reached.size < want.length; press += 1) {
        await userEvent.tab();
        if (want.includes(document.activeElement)) reached.add(document.activeElement);
      }
      await expect(reached.size).toBe(want.length);
      await expect(canvasElement.querySelector(".tacts .act")).toBeNull();
    });
    await step("Cancel task waits behind More: the first press arms it in the menu, which stays open", async () => {
      await userEvent.click(canvasElement.querySelector(".titlebar .tbmore"));
      const menu = await within(document.body).findByRole("menu");
      await userEvent.click(within(menu).getByRole("menuitem", { name: "Cancel task" }));
      await expect(await within(menu).findByRole("menuitem", { name: /^Confirm: Cancel task/ })).toBeVisible();
      await userEvent.keyboard("{Escape}");
      await waitFor(() => expect(within(document.body).queryByRole("menu")).toBeNull());
    });
    await steady(canvasElement, step, 320);
  },
};

export const RunningWide = { ...story("running", "wide"), play: async ({ canvasElement, step }) => { await waitFor(() => expect(ladder(canvasElement)).not.toBeNull()); await steady(canvasElement, step, 320); } };
export const RunningTablet = { ...story("running", "tablet"), play: RunningWide.play };

/** On a phone the title comes right under the top bar, before any other row, and the terminal and About follow the ladder. */
export const RunningPhone = {
  ...story("running", "phone"),
  play: async ({ canvasElement, step }) => {
    await waitFor(() => expect(ladder(canvasElement)).not.toBeNull());
    await step("the title is the first row under the top bar", async () => {
      const top = canvasElement.querySelector(".top").getBoundingClientRect().bottom;
      await expect(canvasElement.querySelector(".ttitle").getBoundingClientRect().top - top).toBeLessThan(24);
    });
    await step("the terminal and About come after the ladder, before What happened", async () => {
      const order = [".tladder", ".tabout", ".thappened"].map((selector) => canvasElement.querySelector(selector).getBoundingClientRect().top);
      await expect([...order].sort((a, b) => a - b)).toEqual(order);
    });
    await steady(canvasElement, step, 320);
  },
};

/** The ask under the agent's face, as the Desk's reader draws it: its title, its words, the agent's pick and the trade-off. */
const asked = (ask, { picture = false } = {}) => async ({ canvasElement, step }) => {
  await waitFor(() => expect(ladder(canvasElement)).not.toBeNull());
  const steer = within(canvasElement).getByRole("region", { name: "The agent" });
  await step("the ask's title and text sit under the agent's face, with its pick and trade-off", async () => {
    await expect(steer.querySelector(".by b").textContent).toBe("builder");
    await expect(steer.querySelector(".tq").textContent).toBe(ask.question);
    await expect(steer.querySelector(".says").textContent).toBe(`I recommend ${ask.recommendation}. ${ask.rationale}`);
    if (ask.tradeoff) await expect(within(steer).getByText(ask.tradeoff)).toBeVisible();
    if (picture) await expect(await within(steer).findByRole("img", { name: SHOT.alt })).toBeInTheDocument();
  });
  await step("Priory's words never stand as the agent's, and the thread does not repeat the ask", async () => {
    await expect(canvasElement.querySelector(".tsaid")).toBeNull();
    await expect(canvasElement.querySelector(`.thappened #ask-${ask.id}`)).toBeNull();
    await expect(canvasElement.querySelector(".thead .ctx").textContent).not.toMatch(ask.question);
  });
  await step("the rung is yours and the dock answers it", async () => {
    await expect(ladder(canvasElement).querySelector('[aria-current="step"] .rword').textContent).toBe("Your turn");
    await expect(within(canvasElement.querySelector(".tdock")).getByRole("button", { name: new RegExp(ask.options[0]) })).toBeVisible();
  });
};

/** On a phone, the page's end: the terminal and About after the ladder, then What happened. */
export const RunningPhoneEnd = {
  ...story("running", "phone"),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(ladder(canvasElement)).not.toBeNull());
    const scroll = canvasElement.querySelector("#task-scroll");
    scroll.scrollTop = scroll.scrollHeight;
    await waitFor(() => expect(canvasElement.querySelector(".thappened").getBoundingClientRect().bottom).toBeLessThanOrEqual(innerHeight));
  },
};

/** Your turn: the ask under the agent's face, and the dock that answers it. */
export const YourTurn = { ...story("yours", "desktop"), play: asked(ASK) };
export const YourTurnPhone = { ...story("yours", "phone"), play: asked(ASK) };
/** On a touch screen the dock shows no key hints, and "Answer with a note…" starts at the options' edge. */
export const YourTurnPhoneEdges = {
  ...story("yours", "phone"),
  play: async ({ canvasElement }) => {
    const option = await within(canvasElement).findByRole("button", { name: /^Behind a flag/ });
    const shown = [...canvasElement.querySelectorAll(".tdock kbd")].filter((key) => key.getBoundingClientRect().width > 0);
    await expect(shown.length).toBe(0);
    const note = within(canvasElement).getByRole("link", { name: "Answer with a note…" });
    const range = document.createRange();
    range.selectNodeContents(note);
    await expect(Math.round(range.getBoundingClientRect().left)).toBe(Math.round(option.getBoundingClientRect().left));
  },
};
/** A command to run: armed, it stands full width above the options, which keep their places. */
const armsCommand = (column) => async ({ canvasElement, step }) => {
  const deploy = await within(canvasElement).findByRole("button", { name: /^deploy/ });
  await later(600);
  await step(`the options stand ${column ? "in a column" : "in one row"}`, async () => {
    await expect((await dockOptions(canvasElement, 2)).column).toBe(column);
  });
  await step("the first tap shows the command above the options, moves none, and keeps the focus on the armed one", async () => {
    deploy.focus();
    await armsInPlace(canvasElement, deploy);
    const command = await commandAbove(canvasElement);
    await expect(command.getBoundingClientRect().width).toBeGreaterThan(canvasElement.querySelector(".tdock .card-opts").clientWidth - 10);
    await expect(canvasElement.querySelector('.tdock [data-answer="0"]')).toHaveFocus();
  });
};
// A touch screen shows no key hints, so on a phone the two options and "Tap twice. Runs a command" fit one row.
export const CommandArmed = { ...story("command", "phone"), play: armsCommand(false) };
export const CommandArmedWide = { ...story("command", "desktop"), play: armsCommand(false) };
/** Long options stand in a column; the command still stands above them all. */
export const CommandColumn = { ...story("column", "phone"), play: armsCommand(true) };
export const CommandColumnWide = { ...story("column", "desktop"), play: armsCommand(true) };
/** A plan to approve: the plan reads under the ask, as on the Desk. */
export const PlanToApprove = {
  ...story("plan", "desktop"),
  play: async (context) => {
    await asked(PLAN_ASK)(context);
    await expect(await within(context.canvasElement.querySelector(".steer")).findByText("Stream each invoice to the PDF writer, page by page.")).toBeVisible();
  },
};
export const PlanToApprovePhone = { ...story("plan", "phone"), play: PlanToApprove.play };
/** A merge: an answer that cannot be undone, so its options take two taps. */
export const Merge = { ...story("merge", "desktop"), play: asked(MERGE_ASK) };
export const MergePhone = { ...story("merge", "phone"), play: asked(MERGE_ASK) };
/** An ask with a picture: the picture shows in the agent's words. */
export const Picture = { ...story("picture", "desktop"), play: asked(PICTURE_ASK, { picture: true }) };
export const PicturePhone = { ...story("picture", "phone"), play: asked(PICTURE_ASK, { picture: true }) };

/** Another machine's task: the step it is at, and a word that the rest stays on its runner. */
export const Remote = {
  ...story("remote", "desktop"),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(ladder(canvasElement)).not.toBeNull());
    await expect([...ladder(canvasElement).children].map((rung) => rung.querySelector(".rword").textContent)).toEqual(["Running"]);
    await expect(canvasElement.querySelector(".tladder").textContent).toMatch(/laptop keeps each run's model, tokens and time\./);
    await expect(within(canvasElement.querySelector(".about")).getByText("laptop")).toBeVisible();
  },
};

const terminalOf = (canvas) => canvas.querySelector("#terminal");

/** Another runner's task with its runner online: its steps, words and screen as a local one's, the screen's age, and no note under Say. */
export const RemoteOnline = {
  ...story("online", "desktop"),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(terminalOf(canvasElement).querySelector("pre").textContent).toMatch(/multi-page receipt/));
    await expect(canvasElement.querySelector(".thead .ctx").textContent).toMatch(/^runningENG-320on laptopshop\/web$/);
    await expect(canvasElement.querySelector(".thead .note").textContent).toMatch(/^As laptop sent it, (just now|\d+ min ago)\.$/);
    await expect(terminalOf(canvasElement).querySelector(".term-head").textContent).toMatch(/^laptoprun 6read-only/);
    await expect(within(terminalOf(canvasElement)).queryByRole("button", { name: "Type" })).toBeNull();
    await expect(canvasElement.querySelector(".acts-note")).toBeNull();
    await expect([...ladder(canvasElement).children].map((rung) => rung.querySelector(".rword").textContent)).toEqual(["Done", "Done", "Done", "Done", "Running", "Next"]);
  },
};
export const RemoteOnlinePhone = { ...story("online", "phone"), play: RemoteOnline.play };

/** Its runner away 2 h with an act on its way: no live state anywhere, the age said once, and the wait said once under Say. */
export const RemoteAway = {
  ...story("away", "desktop"),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(terminalOf(canvasElement).querySelector("pre")).not.toBeNull());
    await expect(canvasElement.querySelector(".thead .ctx").textContent).toMatch(/^was running, 2 h agoENG-320on laptopshop\/web$/);
    await expect(canvasElement.querySelector(".thead .tile").getAttribute("aria-label")).toBe("elsewhere");
    await expect(canvasElement.querySelector(".thead .note").textContent).toBe("As laptop sent it, 2 h ago.");
    await expect(canvasElement.querySelector('[aria-current="step"] .rword').textContent).toBe("was running, 2 h ago");
    await expect(terminalOf(canvasElement).querySelector(".meta").textContent).toBe("was running, 2 h ago");
    await expect(canvasElement.querySelector(".acts-note").textContent).toBe("laptop has been away for 2 h. It applies this when it is back.");
    // No clock runs past what laptop last sent: only the note under Say counts the time away.
    await expect(canvasElement.textContent.replace(canvasElement.querySelector(".acts-note").textContent, "")).not.toMatch(/for 2 h/);
  },
};
export const RemoteAwayPhone = { ...story("away", "phone"), play: RemoteAway.play };

/** Its runner away 2 h after it refused the act: the refusal, not a wait. */
export const RemoteAwayRefused = {
  ...story("awayRefused", "desktop"),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelector(".acts-note")).not.toBeNull());
    await expect(canvasElement.querySelector(".acts-note").textContent).toBe("laptop refused resume: task 320 is running, not kept.");
    await expect(canvasElement.querySelector(".thead .ctx").textContent).toMatch(/^was running, 2 h ago/);
  },
};
export const RemoteAwayRefusedPhone = { ...story("awayRefused", "phone"), play: RemoteAwayRefused.play };

/** Its runner away 2 h, no act sent: the state says it all, with no note under Say. */
export const RemoteAwayIdle = {
  ...story("awayIdle", "desktop"),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(terminalOf(canvasElement).querySelector("pre")).not.toBeNull());
    await expect(canvasElement.querySelector(".thead .ctx").textContent).toMatch(/^was running, 2 h ago/);
    await expect(canvasElement.querySelector(".acts-note")).toBeNull();
  },
};
export const RemoteAwayIdlePhone = { ...story("awayIdle", "phone"), play: RemoteAwayIdle.play };

/** A screen its runner refuses: its reason, in one line, and no screen. */
export const RemoteScreenRefused = {
  ...story("refused", "desktop"),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(terminalOf(canvasElement).textContent).toMatch(/laptop sends no screen now: a secret on this screen stays visible after redaction, so it is not shown\./));
    await expect(terminalOf(canvasElement).querySelector("pre")).toBeNull();
  },
};
export const RemoteScreenRefusedPhone = { ...story("refused", "phone"), play: RemoteScreenRefused.play };

/** A runner that shares neither its detail nor its screen: one line each, with the key that turns it on. */
export const RemoteUnshared = {
  ...story("unshared", "desktop"),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(terminalOf(canvasElement).textContent).toMatch(/\[log\] task_screens = true/));
    await expect(canvasElement.querySelector(".tladder > .note").textContent).toMatch(/set \[log\] task_details = true\.$/);
    await expect(terminalOf(canvasElement).querySelector("pre")).toBeNull();
  },
};
export const RemoteUnsharedPhone = { ...story("unshared", "phone"), play: RemoteUnshared.play };
/** A blocked task whose pull request conflicts: the rebase button sends its line and resumes it, once. */
const rebases = async ({ canvasElement, server }) => {
  // An earlier story's act may still be in flight for the same task.
  acts.set({ ...acts.get(), busy: null });
  const canvas = within(canvasElement);
  const button = await canvas.findByRole("button", { name: "Rebase and resolve conflicts" }, { timeout: 8000 });
  await userEvent.click(button);
  await userEvent.click(button);
  const says = () => server.sent.filter((request) => request.method === "POST" && request.path === "/api/tasks/320/say");
  await waitFor(() => expect(says().length).toBe(1));
  await expect(says()[0].body).toEqual({ text: expect.stringContaining("Update #279 to the latest main"), resume: true });
  server.release();
  await waitFor(() => expect(acts.get().busy).toBeNull());
};
const BLOCKED = { ...SCREEN, "POST /api/tasks/320/say": late({ ok: "task 320 is ready" }) };
export const BlockedRebase = { ...story("blocked", "desktop"), parameters: { ...story("blocked", "desktop").parameters, server: BLOCKED }, play: rebases };
export const BlockedRebasePhone = { ...story("blocked", "phone"), parameters: { ...story("blocked", "phone").parameters, server: BLOCKED }, play: rebases };

/** Blocked at a step code runs: no Say, since its runner refuses every say there, and Resume stays the main act. */
const noSay = async ({ canvasElement }) => {
  await waitFor(() => expect(ladder(canvasElement)).not.toBeNull());
  const steer = within(canvasElement).getByRole("region", { name: "The agent" });
  await expect(await within(steer).findByRole("button", { name: /^Resume/ })).toBeVisible();
  await expect(canvasElement.querySelector("#say")).toBeNull();
  await expect(within(canvasElement).queryByRole("link", { name: "Say to the agent" })).toBeNull();
};
export const BlockedAtCode = { ...story("blockedAtCode", "wide"), play: noSay };
export const BlockedAtCodePhone = { ...story("blockedAtCode", "phone"), play: noSay };
/** The same on another runner, which says it in its held message. */
export const RemoteBlockedAtCode = { ...story("remoteBlockedAtCode", "wide"), play: noSay };
export const RemoteBlockedAtCodePhone = { ...story("remoteBlockedAtCode", "phone"), play: noSay };

/** A done task: every rung done, no current step, and no agent's words. */
export const Done = {
  ...story("done", "desktop"),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(ladder(canvasElement)).not.toBeNull());
    await expect(canvasElement.querySelector('[aria-current="step"]')).toBeNull();
    await expect(canvasElement.querySelector(".tladder .lstate").textContent).toBe("build: All 6 steps done");
  },
};
