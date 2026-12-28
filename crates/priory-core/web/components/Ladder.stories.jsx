import { expect } from "storybook/test";
import { ladderWords, taskRungs } from "../ladder.js";
import { Ladder, Segments } from "./Ladder.jsx";

// The ladder over the states the floor names (docs/design/the-floor.md, slice 8): a step that ran
// three times, a stopped step, a held step, a 15-step workflow, a loop back, and another machine's
// task whose workflow this machine does not know.
const NOW = Date.UTC(2026, 11, 28, 12, 0);
const at = (minutes) => new Date(NOW - minutes * 60_000).toISOString();
const run = (step, started, ended, input = 12_000) => ({ step, model: "claude-opus-5-5", started: at(started), ended: ended == null ? null : at(ended), tokens: { input } });
const BUILD = { name: "build", steps: [{ id: "plan", decides: "model" }, { id: "approve", decides: "human" }, { id: "implement", decides: "model" }, { id: "review", decides: "model" }, { id: "open-pr", decides: "code", kind: "irreversible" }] };

const TASKS = {
  // Implement ran three times: two runs stopped on failing tests, the third runs now.
  ranThrice: { step: "implement", state: "running", runs: [run("plan", 90, 84), run("implement", 80, 70), run("implement", 60, 50), run("implement", 20, null, 18_900)] },
  stopped: { step: "review", state: "blocked", runs: [run("plan", 90, 84), run("implement", 80, 60), run("review", 30, 22)] },
  held: { step: "implement", state: "held", runs: [run("plan", 90, 84)] },
  loopBack: { step: "implement", state: "running", runs: [run("plan", 90, 84), run("implement", 80, 60), run("review", 50, 40), run("implement", 10, null)] },
  remote: { step: "inspect", state: "running", runner: "laptop", hold: "kept" },
};
const LONG = { name: "release", steps: Array.from({ length: 15 }, (_, index) => ({ id: `step-${index + 1}`, decides: "model" })) };
const long = { step: "step-9", state: "running", runs: Array.from({ length: 9 }, (_, index) => run(`step-${index + 1}`, 200 - index * 20, index === 8 ? null : 190 - index * 20)) };

const Shown = ({ task, workflow }) => {
  const { rungs } = taskRungs(task, workflow, NOW);
  const { words } = ladderWords(rungs);
  return (
    <div style={{ maxWidth: 760, padding: "24px var(--gutter)" }}>
      <p className="lstate"><Segments rungs={rungs} /><span>{words}</span></p>
      <Ladder label="Steps" rungs={rungs} />
    </div>
  );
};

export default { title: "Ladder", component: Ladder, render: (args) => <Shown {...args} /> };

const rungs = (canvas) => [...canvas.querySelectorAll(".ladder > li")];
const words = (canvas) => rungs(canvas).map((rung) => rung.querySelector(".rword").textContent);

/** Each rung's node is a 26 px arch, the steps are one ordered list, and only the current step is marked. */
async function shape(canvasElement, step) {
  await step("each rung is a 26 px arch", async () => {
    for (const node of canvasElement.querySelectorAll(".rnode")) {
      const box = node.getBoundingClientRect();
      await expect([box.width, box.height]).toEqual([26, 26]);
    }
  });
  await step("the ladder is one ordered list, and only the current step carries aria-current", async () => {
    await expect(canvasElement.querySelector(".ladder").tagName).toBe("OL");
    await expect(canvasElement.querySelectorAll('[aria-current="step"]').length).toBeLessThanOrEqual(1);
  });
}

export const RanThreeTimes = {
  args: { task: TASKS.ranThrice, workflow: BUILD },
  play: async ({ canvasElement, step }) => {
    await shape(canvasElement, step);
    await step("each state is a word, and the step that ran 3 times says so with its latest run", async () => {
      await expect(words(canvasElement)).toEqual(["Done", "Done", "Running", "Next", "Next"]);
      await expect(rungs(canvasElement)[2].querySelector(".rfacts").textContent).toBe("3 runs · claude-opus-5-5 · 19k tokens · for 20 min");
      await expect(rungs(canvasElement)[2].getAttribute("aria-current")).toBe("step");
    });
  },
};

export const Stopped = {
  args: { task: TASKS.stopped, workflow: BUILD },
  play: async ({ canvasElement, step }) => {
    await shape(canvasElement, step);
    await expect(words(canvasElement)).toEqual(["Done", "Done", "Done", "Stopped", "Next"]);
    await expect(canvasElement.querySelector(".lstate").textContent).toBe("3 of 5 steps done, step 4 has stopped");
  },
};

export const Held = {
  args: { task: TASKS.held, workflow: BUILD },
  play: async ({ canvasElement }) => expect(words(canvasElement)).toEqual(["Done", "Done", "Held", "Next", "Next"]),
};

export const FifteenSteps = {
  args: { task: long, workflow: LONG },
  play: async ({ canvasElement, step }) => {
    await shape(canvasElement, step);
    await expect(rungs(canvasElement)).toHaveLength(15);
    await expect(canvasElement.querySelector(".lstate").textContent).toBe("8 of 15 steps done, step 9 is running");
  },
};

export const LoopBack = {
  args: { task: TASKS.loopBack, workflow: BUILD },
  play: async ({ canvasElement }) => {
    await expect(words(canvasElement)).toEqual(["Done", "Done", "Running", "Runs again", "Next"]);
    await expect(rungs(canvasElement)[2].querySelector(".rnote").textContent).toBe("Back from review");
  },
};

/** Another machine's task: this machine knows only the step it is at. */
export const AnotherMachine = {
  args: { task: TASKS.remote, workflow: null },
  play: async ({ canvasElement, step }) => {
    await shape(canvasElement, step);
    await expect(words(canvasElement)).toEqual(["Running"]);
    await expect(canvasElement.querySelector(".rfacts")).toBeNull();
  },
};

// The same ladder at each width the floor draws.
export const Desktop = { ...RanThreeTimes, globals: { viewport: { value: "desktop" } } };
export const Wide = { ...Stopped, globals: { viewport: { value: "wide" } } };
export const Tablet = { ...FifteenSteps, globals: { viewport: { value: "tablet" } } };
export const Phone = { ...RanThreeTimes, globals: { viewport: { value: "phone" } } };
