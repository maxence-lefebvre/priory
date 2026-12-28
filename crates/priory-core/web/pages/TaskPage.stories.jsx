import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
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
const ASK = { id: 41, task: 320, key: "ENG-320", state: "open", question: "Ship the PDF export behind a flag?", options: ["Behind a flag", "On for everyone"], recommendation: "Behind a flag", since: ago(3), step: "fix", run: 6, links: [] };
const TASKS = {
  running: BASE,
  yours: { ...BASE, state: "waiting", turn: { party: "you", why: "an ask waits", since: ago(3) }, runs: RUNS.map((each) => (each.ended ? each : { ...each, ended: ago(3), end: "asked" })), asks: [ASK] },
  remote: { id: undefined, key: "ENG-264", runner: "laptop", hold: "kept", workflow: "triage", step: "inspect", state: "running", lane: "shop/api", tldr: "Find why checkout slows on Mondays", turn: { party: "agent", why: "inspect", since: ago(12) }, last_seen: ago(1) },
  done: { ...BASE, state: "done", step: "done", turn: null, doing: null, runs: [...RUNS.map((each) => (each.ended ? each : { ...each, ended: ago(4), end: "moved" })), run(7, "open-pr", 3, 2)] },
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
const SCREEN = { "/api/runs/6/screen": { run: 6, task: 320, width: 60, height: 4, cursor: null, lines: ["~/shop/ENG-320", "$ pnpm test pdf", "✓ multi-page receipt", "  2 passed · 1 running"], earlier: 0, cut: 0, redacted: 0, hash: "0000000000000000", scrollback: 0, keyboard: true } };

const story = (name, viewport) => ({
  render: () => <><Framed href={`/tasks/${routeOf(TASKS[name])}`}><TaskPage id={routeOf(TASKS[name])} /></Framed><dialog id="keyboard" className="sheet" aria-label="Keyboard" /></>,
  parameters: { layout: "fullscreen", seed: seeded(TASKS[name]), server: SCREEN },
  globals: { viewport: { value: viewport } },
});

export default { title: "TaskPage" };

const ladder = (canvas) => canvas.querySelector(".tladder .ladder");
const tops = (canvas) => [...canvas.querySelectorAll("main h1, main h2, main li, main dt, main .say")].map((node) => node.getBoundingClientRect().top);

/** A refresh with a new revision and the same facts moves no line of the page. */
async function steady(canvasElement, step, key) {
  await step("a refresh moves nothing", async () => {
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
    await step("Tab reaches Steer and each action from the back bar, without a pointer", async () => {
      within(canvasElement.querySelector(".titlebar")).getByRole("link", { name: "Work" }).focus();
      const say = canvasElement.querySelector("#say");
      const acts = [...canvasElement.querySelectorAll(".tacts button")];
      await expect(acts.length).toBeGreaterThan(0);
      const reached = new Set();
      for (let press = 0; press < 40 && reached.size < acts.length + 1; press += 1) {
        await userEvent.tab();
        if (document.activeElement === say || acts.includes(document.activeElement)) reached.add(document.activeElement);
      }
      await expect(reached.size).toBe(acts.length + 1);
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

/** Your turn: the dock answers the open ask, and the rung says it is yours. */
export const YourTurn = {
  ...story("yours", "desktop"),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(ladder(canvasElement)).not.toBeNull());
    await expect(ladder(canvasElement).querySelector('[aria-current="step"] .rword').textContent).toBe("Your turn");
    await expect(within(canvasElement.querySelector(".tdock")).getByRole("button", { name: /Behind a flag/ })).toBeVisible();
  },
};
export const YourTurnPhone = { ...story("yours", "phone"), play: YourTurn.play };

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

/** A done task: every rung done, no current step, and no agent's words. */
export const Done = {
  ...story("done", "desktop"),
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(ladder(canvasElement)).not.toBeNull());
    await expect(canvasElement.querySelector('[aria-current="step"]')).toBeNull();
    await expect(canvasElement.querySelector(".tladder .lstate").textContent).toBe("build: All 6 steps done");
  },
};
