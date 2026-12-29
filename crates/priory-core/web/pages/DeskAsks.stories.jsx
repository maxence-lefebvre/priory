import { useLayoutEffect, useState } from "react";
import { expect, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { armsInPlace, commandAbove, dockOptions } from "../.storybook/dock.js";
import { later, pressKey, tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { useSize } from "../hooks/useScreen.js";
import { keyOf } from "../queries.js";
import { history } from "../reads/history.js";
import { history as address } from "../router.js";
import { DeskDrawer, DeskList, DeskPage, deskKey } from "./Desk.jsx";
import { seedFlows } from "../.storybook/factory.js";

// The Desk's card for each kind of ask: the card shows what the ask's page shows, and its dock
// answers it. A text over 1 KiB parses in the built Markdown worker, which Storybook does not
// serve, so the demo's pictures show the long plan and the chart.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const SHORT_PLAN = `# Plan: retry a failed export

1. Keep each failed export in the queue with its reason.
2. Retry it at most twice, an hour apart.
`;
const PLAN = `# Plan: export invoices as PDF

## Measured

- An export of 400 invoices takes 38 s and holds 1.2 GB.
- 3 of 12 customers asked for a per-month file.

## The change

1. Stream each invoice to the PDF writer, page by page.
2. Add a month filter to the export dialog.
3. Keep the CSV export as it is.

## How I prove it

- A test exports 400 invoices under 300 MB.
- A story for the month filter at 390 and 1280 px.
`;
const planFile = (text, ask = 3) => ({ ask, revision: 1, step: "plan", run: 8, files: [{ path: "/w/3/.priory/plan.md", text, truncated: false }], comments: [] });
const task = (text) => ({ id: 3, key: "ENG-412", title: "Export invoices as PDF", repo: "acme/shop", state: "asked", brief: { request: "Export invoices as PDF." }, plan_file: planFile(text), runs: [{ id: 8, step: "plan", agent: "scout" }] });
const ask = (fields) => ({ id: 3, task: 3, key: "ENG-412", step: "plan", state: "open", revision: 1, since: ago(40), question: "Approve the plan for the invoice export?", options: ["approve", "revise"], recommendation: "approve", dismissable: false, ...fields });
const TODO = { kind: "todo", id: 5, what: "Renew the staging certificate", priority: "info", since: ago(30), turn: { party: "you", why: "a to-do" } };
const itemOf = (one) => ({ kind: "ask", id: one.id, task: one.task, key: one.key, step: one.step, what: one.question, since: one.since, priority: "warning", turn: { party: "you", why: "an ask waits" } });
const deskOf = (one) => ({ revision: 4, counts: {}, items: [itemOf(one), TODO], ranked: [itemOf(one), TODO], next: null });

const seeded = (one, read = null) => (cache) => {
  seedFlows(cache);
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(keyOf("views"), { factory: "shop", views: { default: { layout: { tabs: [] } } } });
  cache.setQueryData(keyOf("desk"), deskOf(one));
  cache.setQueryData(keyOf("asks"), { asks: [one], bands: [], older: { answered: 0, withdrawn: 0 } });
  cache.setQueryData(keyOf("queue"), { runner: "desktop", running: [], waiting: [], asleep: [], up_next: [] });
  cache.setQueryData(keyOf("tasks"), { tasks: [], older: 0 });
  cache.setQueryData(history(null).queryKey, { pages: [{ since: Date.now() - 9 * 3600_000, items: [], failures: [], more: false, next: null, revision: 1 }], pageParams: [null] });
  if (read) cache.setQueryData(["task", 3], read);
};

const Deck = () => (useSize() === "compact" ? <DeskPage /> : <><DeskList /><DeskDrawer /></>);

export default {
  title: "Desk/Asks",
  render: ({ href }) => <Framed href={href}><Deck /></Framed>,
  args: { href: "/?card=ask:3" },
  parameters: { layout: "fullscreen" },
};

const PLAN_ASK = ask({ approves_plan: true });
const heldReply = (one) => (request) => ({ ok: "held", ask: { ...one, pending: { call: request.body.call, answer: request.body.option, by: "serve", left_ms: 5000 } } });
const posts = (server) => server.sent.filter((request) => request.method === "POST" && request.path !== "/api/seen");

// A plan approval with no text: the card shows the whole plan, and approve goes on one tap, held 5 s for Undo.
export const PlanApproval = {
  globals: { viewport: { value: "phone" } },
  parameters: { seed: seeded(PLAN_ASK, task(PLAN)), server: { "POST /api/asks/3/answer": late({ ok: "held", ask: { ...PLAN_ASK, pending: { call: "c1", answer: "approve", by: "serve", left_ms: 5000 } } }) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    const approve = await page.findByRole("button", { name: /^approve/ });
    await later(600);
    await step("the dock takes a third of the screen at most", async () => {
      const dock = canvasElement.querySelector(".card .tdock");
      await expect(dock.getBoundingClientRect().height).toBeLessThanOrEqual(innerHeight * 0.34);
    });
    await step("one tap on approve sends it, held for Undo, while the reply is late", async () => {
      await tap(approve);
      await waitFor(() => expect(posts(server).map((request) => request.body)).toEqual([expect.objectContaining({ option: "approve", revision: 1, hold_ms: 5000 })]));
      server.release();
    });
  },
};

// The same on a wide screen: the list beside the card.
export const PlanApprovalWide = { globals: { viewport: { value: "wide" } }, parameters: { seed: seeded(PLAN_ASK, task(PLAN)) } };

// Another runner's plan approval: its plan comes with the ask, and its answer takes two taps.
const RUNNER_ASK = ask({ id: "laptop:3", approves_plan: true, runner: "laptop", submissions: [], plan_file: planFile(SHORT_PLAN, 3), last_seen: ago(1) });
export const AnotherRunnersPlan = {
  globals: { viewport: { value: "phone" } },
  args: { href: "/?card=ask:laptop%3A3" },
  parameters: { seed: seeded(RUNNER_ASK), server: { "POST /api/asks/laptop%3A3/answer": fail(409, { error: "a newer revision" }) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await page.findByText(/This ask belongs to laptop/);
    const approve = await page.findByRole("button", { name: /^approve/ });
    await later(600);
    await step("the first tap arms, the second sends, and a refusal says why", async () => {
      await tap(approve);
      await page.findByText(/Tap again to send/);
      await later(600);
      await tap(approve);
      await waitFor(() => expect(posts(server)).toHaveLength(1));
      await waitFor(() => expect(canvasElement.querySelector(".card .tdock .warnline")).not.toBeNull());
    });
  },
};

// An outside ask with a short question and the plan its asker attached: the plan follows what the
// agent asks, takes comments, and opens the options once read.
const ATTACHED_ASK = ask({ id: "cache.ship", task: null, key: null, step: null, question: "Ship the cache today?", text: "The plan is ready; the docs follow.", options: ["ship", "wait"], recommendation: "ship", approves_plan: true, plan_file: { ...planFile(SHORT_PLAN, "cache.ship"), step: null, run: null, files: [{ path: "/work/cache/docs/plan.md", text: SHORT_PLAN, truncated: false }] } });
export const AttachedPlan = {
  globals: { viewport: { value: "phone" } },
  args: { href: "/?card=ask:cache.ship" },
  parameters: { seed: seeded(ATTACHED_ASK) },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await page.findByText("Keep each failed export in the queue with its reason.");
    await waitFor(() => expect(page.getByRole("button", { name: /^ship/ })).not.toHaveAttribute("aria-disabled", "true"));
    const why = canvasElement.querySelector(".card #why");
    const plan = canvasElement.querySelector(".card #plan");
    await expect(why.compareDocumentPosition(plan) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  },
};

// The same on a wide screen.
export const AttachedPlanWide = { globals: { viewport: { value: "wide" } }, args: { href: "/?card=ask:cache.ship" }, parameters: { seed: seeded(ATTACHED_ASK) } };

// An ask whose picture does not load says so: the options wait until the person retries it or
// chooses to answer without it.
const SHOT = { path: ".priory/after.png", alt: "After: 24 results", kind: "image", media: "image/png", bytes: 84_000, width: 640, height: 400, duration_ms: null, url: `/api/asks/9/pictures/0?v=${"a".repeat(64)}`, reason: null };
const PICTURE_ASK = ask({ id: "page.ship", task: null, key: null, step: null, question: "Ship the paged results?", text: "![After: 24 results](.priory/after.png)", options: ["ship", "wait"], recommendation: "ship", pictures: [SHOT] });
export const PictureFailsToLoad = {
  globals: { viewport: { value: "phone" } },
  args: { href: "/?card=ask:page.ship" },
  parameters: { seed: seeded(PICTURE_ASK), server: { "GET /api/asks/9/pictures/0": fail(503) } },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    await page.findByText(/^Could not load it: .* answered 503\.$/);
    await waitFor(() => expect(page.getByRole("button", { name: /^ship/ })).toHaveAttribute("aria-disabled", "true"));
    await later(600);
    await step("Answer without it opens the options", async () => {
      await tap(page.getByRole("button", { name: "Answer without it" }));
      await waitFor(() => expect(page.getByRole("button", { name: /^ship/ })).not.toHaveAttribute("aria-disabled", "true"));
    });
  },
};

// Another runner's picture on its way locks the options from the first 202, with Answer without it.
const REMOTE_SHOT = { ...SHOT, url: `/api/asks/server:9/pictures/0?v=${"b".repeat(64)}` };
const REMOTE_PICTURE_ASK = { ...PICTURE_ASK, id: "server:9", runner: "server", pictures: [REMOTE_SHOT] };
export const PictureOnItsWay = {
  globals: { viewport: { value: "phone" } },
  args: { href: "/?card=ask:server:9" },
  parameters: { seed: seeded(REMOTE_PICTURE_ASK), server: { "GET /api/asks/server:9/pictures/0": fail(202, { fetching: "server", held: 0, parts: 0 }) } },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    await page.findByText("A picture of this ask is still on the way. Wait, or answer without it.");
    await waitFor(() => expect(page.getByRole("button", { name: /^ship/ })).toHaveAttribute("aria-disabled", "true"));
    await later(600);
    await step("Answer without it opens the options", async () => {
      await tap(page.getByRole("button", { name: "Answer without it" }));
      await waitFor(() => expect(page.getByRole("button", { name: /^ship/ })).not.toHaveAttribute("aria-disabled", "true"));
    });
  },
};

// A plan that cannot be read says so and offers Retry; the options wait for it.
export const PlanFailsToLoad = {
  globals: { viewport: { value: "phone" } },
  parameters: { seed: seeded(PLAN_ASK), server: { "GET /api/tasks/3": [fail(500, { error: "the state database is busy" }), task(SHORT_PLAN)] } },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    const retry = await page.findByRole("button", { name: "Retry" });
    await waitFor(() => expect(page.getByRole("button", { name: /^approve/ })).toHaveAttribute("aria-disabled", "true"));
    await later(600);
    await step("Retry reads the plan again, and the options open", async () => {
      await tap(retry);
      await page.findByText("Keep each failed export in the queue with its reason.");
      await waitFor(() => expect(page.getByRole("button", { name: /^approve/ })).not.toHaveAttribute("aria-disabled", "true"));
    });
  },
};

// A merge ask: merging cannot be undone, so its option arms on the first tap and sends on the second, with no hold.
const MERGE_ASK = ask({ step: "merge", risk: ["irreversible"], undoable: ["wait"], question: "Merge #279 into main?", text: "Screen readers now announce each glaze colour and which one is selected.\n\n- 4 files, 120 lines\n- 9 checks passed", options: ["merge", "wait"], recommendation: "merge", rationale: "CI is green on the head commit, and the review step passed." });
const MERGE_TASK = { id: 3, key: "ENG-412", title: "Add labels to the glaze samples", repo: "acme/shop", state: "asked", runs: [{ id: 9, step: "merge", agent: "porter" }] };
export const MergeAsk = {
  globals: { viewport: { value: "phone" } },
  parameters: { seed: seeded(MERGE_ASK), server: { "GET /api/tasks/3": MERGE_TASK, "POST /api/asks/3/answer": { ok: "answered", ask: { ...MERGE_ASK, state: "answered", answer: "merge" } } } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    const merge = await page.findByRole("button", { name: /^merge/ });
    await later(600);
    await step("the first tap arms, the second merges, with no hold", async () => {
      await tap(merge);
      await page.findByText(/Tap again to send/);
      await expect(posts(server)).toEqual([]);
      await later(600);
      await tap(page.getByRole("button", { name: /Confirm: merge/ }));
      await waitFor(() => expect(posts(server).map((request) => request.body)).toEqual([expect.objectContaining({ option: "merge" })]));
      await expect(posts(server)[0].body.hold_ms).toBeUndefined();
    });
  },
};

// Wait on the same ask lets nothing irreversible run, so the server lists it in undoable: one tap sends it, held 5 s for Undo.
export const WaitOnAMergeAsk = {
  globals: { viewport: { value: "phone" } },
  parameters: { seed: seeded(MERGE_ASK), server: { "GET /api/tasks/3": MERGE_TASK, "POST /api/asks/3/answer": late(heldReply(MERGE_ASK)) } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    const wait = await page.findByRole("button", { name: /^wait/ });
    await later(600);
    await step("one tap on wait sends it, held for Undo, while the reply is late", async () => {
      await tap(wait);
      await waitFor(() => expect(posts(server).map((request) => request.body)).toEqual([expect.objectContaining({ option: "wait", hold_ms: 5000 })]));
      await expect(page.queryByText(/Tap again to send/)).toBeNull();
      server.release();
    });
  },
};

// The same at 1440 px.
export const MergeAskWide = { ...MergeAsk, globals: { viewport: { value: "desktop" } }, play: undefined };

// The same on a phone, before any tap.
export const MergeAskUntapped = { ...MergeAsk, play: undefined };

// A command ask: the card shows the command, and its option runs it on the second tap.
const COMMAND_ASK = ask({ step: "deploy", question: "Deploy ENG-412 to staging?", options: ["deploy", "wait"], recommendation: "deploy", command: { argv: ["./deploy", "staging", "--service", "mailer"], target: "worktree", dir: "/srv/shop", runs: ["deploy"] } });
export const Command = {
  globals: { viewport: { value: "phone" } },
  parameters: { seed: seeded(COMMAND_ASK), server: { "POST /api/asks/3/answer": [late({ ok: "answered", ask: { ...COMMAND_ASK, state: "answered", answer: "deploy" } })] } },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    const deploy = await page.findByRole("button", { name: /^deploy/ });
    await later(600);
    await step("the first tap arms and shows the command, the second runs it", async () => {
      await tap(deploy);
      await page.findByText(/Tap again to run/);
      await later(600);
      await tap(await page.findByRole("button", { name: /Confirm: deploy/ }));
      await waitFor(() => expect(posts(server).map((request) => request.body)).toEqual([expect.objectContaining({ option: "deploy", run: true })]));
      server.release();
    });
  },
};

// A long command: armed, it stands full width above the options, which keep their places, and it
// scrolls inside its own block. Its three options share a row at 1440 px and stand in a column on a phone.
const SQL = "SELECT date_trunc('day', created_at AT TIME ZONE 'UTC') AS day, count(*) AS total, count(*) FILTER (WHERE is_error) AS failed FROM tool_calls WHERE created_at >= '2026-12-14' AND created_at < '2026-12-28' GROUP BY 1 ORDER BY 1";
const LONG_ASK = ask({ step: "measure", question: "Run this count on the read-only replica?", options: ["run it", "skip the table", "wait for the next export"], recommendation: "run it", command: { argv: ["prod-sql", SQL], target: "worktree", dir: "/srv/shop", runs: ["run it"] } });
const armsCommand = (column) => async ({ canvasElement, step }) => {
  const run = await within(canvasElement).findByRole("button", { name: /^run it/ });
  await later(600);
  await step(`the options stand ${column ? "in a column" : "in one row"}`, async () => {
    await expect((await dockOptions(canvasElement, 3)).column).toBe(column);
  });
  await step("the first tap shows the command above the options, as wide as the dock, and moves no option", async () => {
    await armsInPlace(canvasElement, run);
    const command = await commandAbove(canvasElement);
    await expect(command.getBoundingClientRect().width).toBeGreaterThan(canvasElement.querySelector(".card .tdock .drow").clientWidth - 2);
  });
};
export const LongCommand = { globals: { viewport: { value: "desktop" } }, parameters: { seed: seeded(LONG_ASK) }, play: armsCommand(false) };
export const LongCommandPhone = { ...LongCommand, globals: { viewport: { value: "phone" } }, play: armsCommand(true) };

// Three long options: a row has no room for them, so they stand in a column, each whole, with its
// digit from 600 px. Write an answer, Later and More go under them.
const LONG_OPTIONS = ask({ step: "implement", question: "Which way for the export queue?", options: ["move the export queue to the new worker pool", "keep the old pool and add a retry budget of two", "wait for the capacity review on Monday"], recommendation: "keep the old pool and add a retry budget of two" });
const longOptions = (keys) => async ({ canvasElement, step }) => {
  await step("every option stands in a column, and More goes under it", async () => {
    const { group, options } = await dockOptions(canvasElement, 3);
    await expect(group).toHaveClass("column");
    await expect(options[1].querySelector(".star")).toBeTruthy();
    await expect(options.map((option) => option.querySelector("kbd")?.checkVisibility() ?? false)).toEqual([keys, keys, keys]);
    const more = within(canvasElement).getByRole("button", { name: "More" });
    await expect(more.getBoundingClientRect().top).toBeGreaterThanOrEqual(group.getBoundingClientRect().bottom);
  });
};
export const LongOptions = { globals: { viewport: { value: "reader900" } }, parameters: { seed: seeded(LONG_OPTIONS) }, play: longOptions(true) };
export const LongOptionsDesktop = { ...LongOptions, globals: { viewport: { value: "desktop" } } };
export const LongOptionsPhone = { ...LongOptions, globals: { viewport: { value: "phone" } }, play: longOptions(false) };

// Two short options stay in one row, beside More.
const SHORT = ask({ step: "implement", question: "Retry the export now?", options: ["retry", "wait"], recommendation: "retry" });
const shortOptions = async ({ canvasElement }) => {
  const { group, column } = await dockOptions(canvasElement, 2);
  await expect(column).toBe(false);
  const more = within(canvasElement).getByRole("button", { name: "More" });
  await expect(Math.abs(more.getBoundingClientRect().top + more.offsetHeight / 2 - (group.getBoundingClientRect().top + group.offsetHeight / 2))).toBeLessThan(2);
};
export const ShortOptions = { globals: { viewport: { value: "desktop" } }, parameters: { seed: seeded(SHORT) }, play: shortOptions };
export const ShortOptionsPhone = { ...ShortOptions, globals: { viewport: { value: "phone" } } };

// Eight options on a phone: the column stops at half the reader, cut through an option so the
// person sees there is more, and scrolls inside the dock. A tap on an option far down answers it.
const EIGHT = ask({ step: "deploy", question: "Which region goes first?", options: ["eu-west-1, the busiest", "eu-central-1", "us-east-1", "us-west-2", "ap-south-1", "ap-northeast-1", "sa-east-1", "every region at once"], recommendation: "eu-west-1, the busiest" });
export const EightOptions = {
  globals: { viewport: { value: "phone" } },
  parameters: { seed: seeded(EIGHT), server: { "POST /api/asks/3/answer": heldReply(EIGHT) } },
  play: async ({ canvasElement, server, step }) => {
    const { group, options } = await dockOptions(canvasElement, 8);
    await step("the column scrolls, cut through an option, and leaves half the reader to the ask", async () => {
      await expect(group).toHaveClass("column");
      await expect(group.scrollHeight).toBeGreaterThan(group.clientHeight);
      const bottom = group.getBoundingClientRect().bottom;
      const cut = options.find((option) => option.getBoundingClientRect().top < bottom && option.getBoundingClientRect().bottom > bottom);
      await expect(cut).toBeTruthy();
      const card = canvasElement.querySelector(".card");
      await expect(canvasElement.querySelector(".card .tdock").offsetHeight).toBeLessThanOrEqual(card.clientHeight / 2 + 1);
    });
    await step("the last option scrolls into view and answers on one tap", async () => {
      options[7].scrollIntoView({ block: "nearest" });
      await later(600);
      await tap(options[7]);
      await waitFor(() => expect(posts(server).map((request) => request.body.option)).toEqual(["every region at once"]));
    });
  },
};

// A review ask with pictures and links: two taps, never held, and its links in the rail on a wide screen.
const REVIEW_ASK = ask({ step: "review", review: true, question: "Do the new pictures look right?", text: "The panel at 390 px and 1280 px, light and dark.\n\n![The card at 390 px](https://example.com/390.png)", options: ["looks right", "change it"], recommendation: "looks right", links: [{ title: "Screenshots, light and dark", url: "https://example.com/shots" }, { title: "The approved mockup", url: "https://example.com/mockup" }] });
const reviewTwice = async ({ canvasElement, server, step }) => {
  const page = within(canvasElement);
  const looks = await page.findByRole("button", { name: /^looks right/ });
  await later(600);
  await step("the first tap arms, the second sends, with no hold", async () => {
    await tap(looks);
    await page.findByText(/Tap again to send/);
    await expect(posts(server)).toEqual([]);
    await later(600);
    await tap(page.getByRole("button", { name: /Confirm: looks right/ }));
    await waitFor(() => expect(posts(server).map((request) => request.body)).toEqual([expect.objectContaining({ option: "looks right" })]));
    await expect(posts(server)[0].body.hold_ms).toBeUndefined();
  });
};
export const ReviewAsk = {
  globals: { viewport: { value: "phone" } },
  parameters: { seed: seeded(REVIEW_ASK), server: { "POST /api/asks/3/answer": { ok: "answered", ask: { ...REVIEW_ASK, state: "answered", answer: "looks right" } } } },
  play: reviewTwice,
};

// The same at 1440 px: the rail lists the links beside the text.
export const ReviewAskWide = {
  ...ReviewAsk,
  globals: { viewport: { value: "desktop" } },
  play: async (context) => {
    const rail = await within(context.canvasElement).findByRole("complementary", { name: "On this turn" });
    await expect(within(rail).getByRole("link", { name: "The approved mockup" })).toHaveAttribute("href", "https://example.com/mockup");
    await reviewTwice(context);
  },
};

// Five options, too many for a phone's row: they stand in a column, the recommended one starred,
// and one tap answers with the hold, as in a row.
const FIVE = ask({ step: "implement", question: "Which staging cluster should the search tests use?", text: "The default cluster refused the connection twice.", options: ["staging-a", "staging-b", "staging-c, with the older index", "skip the integration tests", "wait an hour and ask again"], recommendation: "staging-b" });
export const FiveOptions = {
  globals: { viewport: { value: "phone" } },
  parameters: { seed: seeded(FIVE), server: { "POST /api/asks/3/answer": heldReply(FIVE) } },
  play: async ({ canvasElement, server, step }) => {
    const { group, options } = await dockOptions(canvasElement, 5);
    await step("every option stands in a column, the recommended one starred", async () => {
      await expect(group).toHaveClass("column");
      await expect(group.querySelectorAll(".star")).toHaveLength(1);
      await expect(options[1].querySelector(".star")).toBeTruthy();
    });
    await step("one tap answers with the hold", async () => {
      await later(600);
      await tap(options[4]);
      await waitFor(() => expect(posts(server).map((request) => request.body.option)).toEqual(["wait an hour and ask again"]));
    });
  },
};

// A long text with pictures, as an agent writes it, under the agent's name.
export const LongTextWithPictures = {
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(await page.findByText(/Three customers asked for a per-month file/)).toBeInTheDocument();
    await expect(page.getByText(/Keeping both doubles the dialog's tests/)).toBeVisible();
    const text = canvasElement.querySelector(".rtext");
    await expect(text.getBoundingClientRect().width).toBeLessThanOrEqual(680);
  },
  parameters: { seed: seeded(ask({ step: "implement", question: "Keep the old export dialog for a release?", text: `${"The new dialog streams each invoice, so an export of 400 invoices holds under 300 MB. ".repeat(4)}\n\n![The old dialog](https://example.com/old.png)\n\n![The new dialog](https://example.com/new.png)\n\n${"Three customers asked for a per-month file, and the new dialog gives it. ".repeat(3)}`, tradeoff: "Keeping both doubles the dialog's tests for one release.", what_waits: "The release notes.", options: ["keep both", "new only"], recommendation: "new only" })) },
};

// A plan approval with a picture and a video in what the agent asks. The reader takes its full width
// for a plan, and the rail lists the plan's headings. Storybook serves no chart bundle, so the demo's
// pictures and Chart.test.jsx show the plan's chart.
async function shotOf(count) {
  const canvas = new OffscreenCanvas(640, 400);
  const pen = canvas.getContext("2d");
  pen.fillStyle = "#eef1f5";
  pen.fillRect(0, 0, 640, 400);
  pen.fillStyle = "#b8c2ce";
  for (let at = 0; at < count; at += 1) pen.fillRect(16 + (at % 6) * 101, 16 + Math.floor(at / 6) * 92, 93, 84);
  return canvas.convertToBlob({ type: "image/png" });
}
const MEDIA = [
  { path: ".priory/after.png", alt: "After: 24 results, with Next", kind: "image", media: "image/png", bytes: 84_000, width: 640, height: 400, duration_ms: null, url: `/api/asks/3/pictures/0?v=${"c".repeat(64)}`, reason: null },
  { path: ".priory/walk.mp4", alt: "Paging forward through three pages", kind: "video", media: "video/mp4", bytes: 5_000_000, width: null, height: null, duration_ms: 126_000, url: `/api/asks/3/pictures/1?v=${"d".repeat(64)}`, reason: null },
];
const CHART_PLAN = ["# Plan: page the search results", "The results page shows 12 rows and no way on. It will show 24, with Next and Previous.", "| Rows | Now | After |\n| --- | --- | --- |\n| On a page | 12 | 24 |\n| Ways on | none | Next, Previous |", "## How I prove it", "A story pages forward at 390 and 1280 px."].join("\n\n");
const CHART_ASK = ask({ approves_plan: true, question: "Approve the plan for paged search results?", text: "The page after the change, and a walk through three pages:\n\n![After: 24 results, with Next](.priory/after.png)\n\n![Paging forward through three pages](.priory/walk.mp4)", pictures: MEDIA });
export const PlanWithPictures = {
  globals: { viewport: { value: "desktop" } },
  parameters: { seed: seeded(CHART_ASK, task(CHART_PLAN)), server: { "/api/asks/3/pictures/0": () => shotOf(24) } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(await page.findByRole("img", { name: "After: 24 results, with Next" })).toBeInTheDocument();
    await expect(page.getByRole("button", { name: /^Play video Paging forward through three pages/ })).toBeVisible();
    await expect(canvasElement.querySelector(".rtext table")).not.toBeNull();
    await expect(canvasElement.querySelector(".reading")).toHaveClass("wide");
    const rail = page.getByRole("complementary", { name: "On this turn" });
    await waitFor(() => expect(within(rail).getByRole("button", { name: "How I prove it" })).toBeVisible());
  },
};

// The same on a phone.
export const PlanWithPicturesOnAPhone = { ...PlanWithPictures, globals: { viewport: { value: "phone" } }, play: undefined };

// Two answers held at once: Z takes back the one given last, whose Undo shows Z, then the one before.
const FIRST = ask({ step: "implement", question: "Which staging cluster for the search tests?", options: ["staging-a", "staging-b"], recommendation: "staging-b" });
const SECOND = ask({ id: 4, task: 4, key: "ENG-413", step: "implement", question: "Retry the flaky export test?", options: ["retry", "skip"], recommendation: "retry" });
const marked = (element) => [...element.querySelectorAll(".sent")].filter((strip) => strip.querySelector('[aria-keyshortcuts="Z"]')).map((strip) => strip.dataset.ask);
const deletes = (server) => server.sent.filter((request) => request.method === "DELETE").map((request) => request.path.split("/")[3]);
// The Desk as the app draws it, following the address as the person moves between cards, with its keys.
const Following = ({ href }) => {
  const [at, setAt] = useState(href);
  useLayoutEffect(() => {
    const kept = location.href;
    address.replace(href);
    const stop = address.subscribe(() => setAt(`${address.location.pathname}${address.location.search}`));
    document.addEventListener("keydown", deskKey);
    return () => {
      stop();
      document.removeEventListener("keydown", deskKey);
      globalThis.history.replaceState(null, "", kept);
    };
  }, [href]);
  return <Framed href={at}><Deck /></Framed>;
};
export const UndoTheLastAnswer = {
  render: ({ href }) => <Following href={href} />,
  globals: { viewport: { value: "wide" } },
  parameters: {
    seed: (cache) => {
      seeded(FIRST)(cache);
      const items = [itemOf(FIRST), itemOf(SECOND), TODO];
      cache.setQueryData(keyOf("desk"), { revision: 4, counts: {}, items, ranked: items, next: null });
      cache.setQueryData(keyOf("asks"), { asks: [FIRST, SECOND], bands: [], older: { answered: 0, withdrawn: 0 } });
    },
    server: {
      "POST /api/asks/3/answer": heldReply(FIRST), "POST /api/asks/4/answer": heldReply(SECOND),
      "DELETE /api/asks/4/answer/*": late({ ok: "withdrawn", ask: SECOND }), "DELETE /api/asks/3/answer/*": fail(500, { error: "the state is locked" }),
    },
  },
  play: async ({ canvasElement, server, step }) => {
    const page = within(canvasElement);
    await step("answer the first ask, then the second", async () => {
      await later(650);
      await tap(await page.findByRole("button", { name: /^staging-b/ }));
      address.push("/?card=ask:4");
      await waitFor(() => expect(canvasElement.querySelector("#card-q")?.textContent).toMatch(/Retry the flaky export test/));
      await later(650);
      await tap(await page.findByRole("button", { name: /^retry/ }));
      await waitFor(() => expect(posts(server).map((request) => request.path)).toEqual(["/api/asks/3/answer", "/api/asks/4/answer"]));
      await waitFor(() => expect(marked(canvasElement)).toEqual(["4"]));
    });
    await step("Z takes back the second, while its reply is late, and Z moves to the first", async () => {
      await pressKey("z");
      await waitFor(() => expect(deletes(server)).toEqual(["4"]));
      server.release();
      await waitFor(() => expect(marked(canvasElement)).toEqual(["3"]));
    });
    await step("a failed Undo says why, and the strip stays", async () => {
      await pressKey("z");
      await waitFor(() => expect(page.getByText(/Could not undo: the state is locked/)).toBeVisible());
      await expect(canvasElement.querySelector('.sent[data-ask="3"]')).toBeTruthy();
    });
  },
};
