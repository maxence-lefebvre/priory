import { expect, waitFor, within } from "storybook/test";
import { tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { ago, Following, forget, HEAD, keepTab } from "./ReviewFixtures.jsx";
import { DESCRIPTION, ID, NO_GUIDE, PULL, pullRoutes } from "./ReviewPullFixtures.jsx";

// The guide of a pull request no task holds: nothing starts before a press, the panel says what a
// run costs against the usage limits, and a block in the description shows on open with no run.
const GUIDE = `/api/pulls/${ID}/guide`;
const BLOCK = {
  version: 1, head: HEAD, map: ["Failed invoice emails retry three times."],
  steps: [
    { title: "Three tries, five seconds apart", file: "crates/mailer/src/retry.rs", lines: "8-12" },
    { title: "The module is public", file: "crates/mailer/src/lib.rs", lines: "11-12" },
  ],
};
const READ = { id: 4, state: "ready", source: "run", head: HEAD, current_head: HEAD, stale: false, reason: null, model: "haiku", asked: ago(3), started: ago(3), ended: ago(2), guide: BLOCK, outside: [], unread: [], unlisted: 0, dropped: [], answers: {}, others: [], video: NO_GUIDE.video };
const QUEUED = { ...READ, state: "queued", guide: null, started: null, ended: null };
const RUNNING = { ...QUEUED, state: "running", started: ago(0) };
const posts = (server) => server.sent.filter((request) => request.method === "POST" && request.path === GUIDE);
const opened = (canvas) => canvas.findByRole("heading", { name: PULL.title }, { timeout: 8000 });

export default {
  title: "Review of a teammate's pull request/Guide",
  render: ({ href, id = ID }) => <Following href={href} id={id} />,
  args: { href: `/review/${ID}` },
  globals: { viewport: { value: "desktop" } },
  parameters: { layout: "fullscreen", server: pullRoutes() },
  beforeEach: () => {
    forget();
    keepTab("guide");
    return forget;
  },
};

/** No guide yet: the panel names the model, the cost and the five-hour window, and starts nothing. */
export const Idle = {
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await opened(canvas);
    await canvas.findByText("A guide is one run of haiku, about a minute and 32k tokens. Nothing starts until you press.");
    await expect(await canvas.findByText("The five-hour usage window is at 41%; runs wait at 80%.")).toBeVisible();
    await expect(canvas.getByText(/The description holds no guide for head/)).toBeVisible();
    await expect(canvas.getByRole("button", { name: "Write a guide" })).toBeEnabled();
    await expect(posts(server)).toEqual([]);
  },
};

/** The press starts one run, and the panel says it is written while the late reply waits. */
export const Press = {
  parameters: { server: pullRoutes(PULL, { [`GET ${GUIDE}`]: [NO_GUIDE, RUNNING], [`POST ${GUIDE}`]: late(QUEUED) }) },
  play: async ({ canvasElement, server, step }) => {
    const canvas = within(canvasElement);
    await opened(canvas);
    await step("the press waits on its late reply", async () => {
      await tap(await canvas.findByRole("button", { name: "Write a guide" }));
      await expect(await canvas.findByRole("button", { name: "Starting" })).toBeDisabled();
      await expect(posts(server).map((request) => request.body)).toEqual([{}]);
    });
    await step("then the guide is being written", async () => {
      server.release();
      await canvas.findByText("A review guide is being written", {}, { timeout: 5000 });
      await expect(canvas.getByRole("button", { name: "Stop writing this one" })).toBeVisible();
      await expect(posts(server)).toHaveLength(1);
    });
  },
};

/** A press the server refuses says why, and the button stays for another press. */
export const PressFails = {
  parameters: { server: pullRoutes(PULL, { [`POST ${GUIDE}`]: [fail(409, { state: "none", reason: "the pull request is closed, so no guide starts" }), fail(0)] }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await opened(canvas);
    await tap(await canvas.findByRole("button", { name: "Write a guide" }));
    await expect(await canvas.findByRole("alert")).toHaveTextContent("No guide started: the pull request is closed, so no guide starts.");
    await tap(canvas.getByRole("button", { name: "Write a guide" }));
    await waitFor(() => expect(canvas.getByRole("alert")).toHaveTextContent(/^No guide started: .+ Try again\.$/));
    await expect(posts(server)).toHaveLength(2);
  },
};

/** A guide block in the description shows as the page opens, with no press and no run. */
export const BlockOnOpen = {
  parameters: {
    server: pullRoutes(PULL, {
      [`GET /api/pulls/${ID}/description`]: { ...DESCRIPTION, body: `Why.\n\n<!-- priory-guide -->\n<details><summary>Review guide</summary>\n\n\`\`\`json\n${JSON.stringify(BLOCK)}\n\`\`\`\n\n</details>\n<!-- /priory-guide -->\n` },
      [`GET ${GUIDE}`]: [NO_GUIDE, { ...READ, source: "description", model: null, started: null }],
      [`POST ${GUIDE}`]: { ...READ, source: "description", model: null, started: null },
    }),
  },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await opened(canvas);
    await canvas.findByText("Guide ready: 2 steps", {}, { timeout: 5000 });
    await expect(posts(server).map((request) => request.body)).toEqual([{ only: "block" }]);
  },
};

/** A block for another head shows nothing, and the panel says why before any press. */
export const BlockForAnotherHead = {
  parameters: {
    server: pullRoutes(PULL, {
      [`GET /api/pulls/${ID}/description`]: { ...DESCRIPTION, body: `Why.\n\n<!-- priory-guide -->\n\`\`\`json\n${JSON.stringify({ ...BLOCK, head: "0ld0ld0" })}\n\`\`\`\n<!-- /priory-guide -->\n` },
      [`POST ${GUIDE}`]: { ...NO_GUIDE, block: "another_head" },
    }),
  },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await opened(canvas);
    await expect(await canvas.findByText("The description's guide is for another head, so it does not show.")).toBeVisible();
    await expect(canvas.queryByText(/The description holds no guide/)).toBeNull();
    await expect(canvas.getByRole("button", { name: "Write a guide" })).toBeEnabled();
    await expect(posts(server).map((request) => request.body)).toEqual([{ only: "block" }]);
  },
};

/** A description GitHub did not give says nothing of a block: the panel claims none, and posts nothing. */
export const DescriptionUnread = {
  parameters: {
    server: pullRoutes(PULL, {
      [`GET /api/pulls/${ID}/description`]: { ...DESCRIPTION, state: "failed", reason: "GitHub did not answer with the description", body: null },
    }),
  },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await opened(canvas);
    await canvas.findByText("A guide is one run of haiku, about a minute and 32k tokens. Nothing starts until you press.");
    await expect(canvas.queryByText(/The description holds no guide/)).toBeNull();
    await expect(posts(server)).toEqual([]);
  },
};

/** A page opened again while the guide runs reads it back as written, and starts nothing. */
export const ReloadWhileWriting = {
  parameters: { server: pullRoutes(PULL, { [`GET ${GUIDE}`]: RUNNING }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await opened(canvas);
    await canvas.findByText("A review guide is being written");
    await expect(canvas.queryByText(/longer than the minute/)).toBeNull();
    await expect(posts(server)).toEqual([]);
  },
};

/** A run past its usual minute says how long it has run, and when it stops. */
export const Slow = {
  parameters: { server: pullRoutes(PULL, { [`GET ${GUIDE}`]: { ...RUNNING, started: ago(3) } }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await opened(canvas);
    await canvas.findByText("It has run for 3 min, longer than the minute a guide usually takes. It stops by itself at 10 min, and you can start it again.");
  },
};

/** A failed run says why, and Try again starts it again. */
export const Failed = {
  parameters: { server: pullRoutes(PULL, { [`GET ${GUIDE}`]: { ...QUEUED, state: "failed", reason: "the run failed: exit 1" }, [`POST ${GUIDE}`]: QUEUED }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await opened(canvas);
    await canvas.findByText("The guide could not be written");
    await expect(canvas.getByText(/The run failed: exit 1\./)).toBeVisible();
    await tap(canvas.getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(posts(server).map((request) => request.body)).toEqual([{}]));
  },
};

/** A closed pull request starts no guide, and says so. */
export const Closed = {
  // A function, since Storybook merges a story's object into the default read and would keep its head.
  parameters: { server: pullRoutes({ ...PULL, state: "closed" }, { [`GET ${GUIDE}`]: () => ({ state: "none", reason: "the pull request is closed, so no guide starts", model: "haiku", video: NO_GUIDE.video }) }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await opened(canvas);
    await canvas.findByText("The pull request is closed, so no guide starts.");
    await expect(canvas.queryByRole("button", { name: "Write a guide" })).toBeNull();
  },
};

/** On a phone, the Guide place holds the same panel. */
export const Phone = {
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await opened(canvas);
    await tap(canvas.getByRole("button", { name: /^Guide/ }));
    await canvas.findByText("A guide is one run of haiku, about a minute and 32k tokens. Nothing starts until you press.");
    await expect(canvas.getByRole("button", { name: "Write a guide" })).toBeVisible();
    await expect(posts(server)).toEqual([]);
  },
};
