import { expect, userEvent, waitFor, within } from "storybook/test";
import { holdTimers, later, pressKey, tap, waitsHeld } from "../.storybook/hands.js";
import { HOLD_MS } from "../asks.js";
import { SHOWN_MS } from "./Asks.jsx";
import { fail, late } from "../.storybook/server.js";
import { mark, probed } from "../.storybook/probe.js";
import { ago, Following, forget, keepTab, HEAD, line, wait, writes } from "./ReviewFixtures.jsx";
import { ID, PULL, PULL_REVIEW, pullRoutes } from "./ReviewPullFixtures.jsx";
import { ARMED_MS } from "../components/PullEnd.jsx";

// The end of a teammate's pull request: the person's drafts, and Approve, Request changes and
// Comment, each in their own name, held 5 s for Undo. Approve reads GitHub at the press, and one
// that may merge takes a second tap. A review the server or GitHub refused gives its drafts back.
const BASE = `/api/pulls/${ID}/review`;
const NEWER = "c0ffee4d";
const DRAFTS = [
  line(1, "crates/mailer/src/retry.rs", 10, 10, "Read this from config/mailer.toml, as the delays are."),
  line(2, "crates/mailer/src/lib.rs", 11, 12, "Keep send before retry: retry uses it.", { head: "0ld00000", place: { state: "moved", first: 12, last: 13 } }),
  line(3, "crates/mailer/src/lib.rs", 40, 40, "This helper went away; was that meant?", { head: "0ld00000", quote: "fn helper() {}", place: { state: "older", first: null, last: null } }),
];
const REVIEW = { ...PULL_REVIEW, drafts: DRAFTS };
const shut = (why) => ({ open: false, why });
const ends = (more) => ({ ...REVIEW.ends, ...more });
const END = `/review/${ID}?place=send`;
// TEMPORARY: the ends and what was sent, for the probe.
const endLook = (canvasElement, server) => ({
  ends: [...canvasElement.querySelectorAll("button")].filter((one) => / as octocat/.test(one.getAttribute("aria-label") ?? one.textContent)).map((one) => [one.textContent.slice(0, 80), one.getAttribute("aria-disabled"), one.getAttribute("aria-busy")]),
  sent: server?.sent.filter((one) => one.path.startsWith(BASE)).map((one) => `${one.method} ${one.path}`),
  notes: [...canvasElement.querySelectorAll('[role="status"], [role="alert"], .warnline')].map((one) => one.textContent.slice(0, 120)),
});
// The clock passes the ends' guard, which takes no tap for SHOWN_MS after the frame that drew them.
// Two frames first, so the guard's own frame, which its effect asks for after the draw, comes before.
const pastGuard = async () => {
  for (let frame = 0; frame < 2; frame += 1) await new Promise(requestAnimationFrame);
  await later(SHOWN_MS);
};
const routes = (more = {}) => pullRoutes(PULL, { [`GET ${BASE}`]: REVIEW, ...more });

// A server that holds the review it is sent for 5 s, then names what came of it, `outcome(body)`.
// An undo in the hold withdraws it. Each story, in light and in dark, starts with nothing sent.
const story = { sent: null, reads: 0 };
const holding = (outcome, more = {}) => {
  return routes({
    [`POST ${BASE}`]: (request) => {
      story.sent = { body: request.body, due: Date.now() + 5000 };
      return { ok: "held" };
    },
    [`DELETE ${BASE}/*`]: () => {
      story.sent = null;
      return { ok: "undone" };
    },
    [`GET ${BASE}`]: () => {
      const { sent } = story;
      if (!sent) return REVIEW;
      const held = { call: sent.body.call, due: new Date(sent.due).toISOString(), summary: "", ask: null, event: sent.body.event, comments: DRAFTS };
      return Date.now() < sent.due ? { ...REVIEW, drafts: [], held } : outcome(sent.body);
    },
    ...more,
  });
};
const refused = (why) => (body) => ({ ...REVIEW, sent: [{ call: body.call, outcome: "refused", why, ended: ago(0), summary: "", ask: null, event: body.event, agent: null, comments: DRAFTS, github: { state: "none", url: null, why: null, tries: 0, next_try: null, login: "octocat" } }] });

export default {
  title: "Review of a teammate's pull request, its end",
  render: ({ href, id = ID }) => <Following href={href} id={id} />,
  args: { href: END },
  globals: { viewport: { value: "desktop" } },
  parameters: { layout: "fullscreen", server: routes() },
  // The stories hold the page's waits, the hold's end and an armed Approve's lapse, and move the clock past them.
  beforeEach: () => {
    forget();
    holdTimers();
    keepTab("description");
    story.sent = null;
    story.reads = 0;
    return forget;
  },
};

/** The drafts on the diff and in one list, and A opens the end. */
export const Drafts = {
  args: { href: `/review/${ID}?file=crates%2Fmailer%2Fsrc%2Fretry.rs` },
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await step("each draft sits on its lines, and the list holds every one", async () => {
      await waitFor(() => expect(canvas.getByText("Read this from config/mailer.toml, as the delays are.")).toBeVisible(), { timeout: 8000 });
      await expect(within(canvas.getByRole("region", { name: "Your drafts" })).getAllByRole("button")).toHaveLength(3);
    });
    await step("A opens what the review sends", async () => {
      await pressKey("a");
      await waitFor(() => expect(canvas.getByText("What your review sends")).toBeVisible());
    });
  },
};

const threeEnds = async ({ canvasElement, step }) => {
  const page = within(canvasElement);
  await step("GitHub gets one review as octocat, and each comment says where it goes", async () => {
    await page.findByText(/To GitHub: one review with 3 comments/, {}, { timeout: 8000 });
  });
  const canvas = within(canvasElement.querySelector(".rvend").parentElement);
  await step("each comment says where it goes", async () => {
    await expect(canvas.getByText("On acme/shop#212, posted as octocat, the login this Priory uses.")).toBeVisible();
    await expect(canvas.getByText("A push moved its lines: it goes on lines 12 to 13.")).toBeVisible();
    await expect(canvas.getByText(/On an older commit: a push changed these lines/)).toBeVisible();
  });
  await step("three ends, each naming the login and the head", async () => {
    await expect(canvas.getByRole("button", { name: /^Approve as octocat/ })).toHaveTextContent("Approves head a1f3c9e, with 3 comments. 5 s to undo.");
    await expect(canvas.getByRole("button", { name: /^Request changes as octocat/ })).toHaveTextContent("On head a1f3c9e, with 3 comments. 5 s to undo.");
    await expect(canvas.getByRole("button", { name: /^Comment as octocat/ })).toHaveTextContent("3 comments, no verdict. 5 s to undo.");
    await expect(canvas.queryByText("To the agent")).toBeNull();
  });
};

/** The end at 1440 px: the drafts, where each goes, and the three ends. */
export const End = { play: threeEnds };

/** The end on a phone: the ends stack above the foot. */
export const EndPhone = { globals: { viewport: { value: "phone" } }, play: threeEnds };

// Taps an end, then checks the send's body and the strip's words, and undoes it.
const sendsHeld = (name, event, holds) => async ({ canvasElement, server, step }) => {
  const canvas = within(canvasElement);
  await step(`${name} reads the gates, then sends ${event}, held 5 s`, async () => {
    const button = await canvas.findByRole("button", { name: new RegExp(`^${name} as octocat`) }, { timeout: 8000 });
    await pastGuard();
    await tap(button);
    await waitFor(() => expect(writes(server, BASE)).toHaveLength(1));
    await expect(writes(server, BASE)[0].body).toMatchObject({ head: HEAD, drafts: [1, 2, 3], hold_ms: 5000, event });
    await expect(writes(server, BASE)[0].body.merges).toBeUndefined();
    await waitFor(() => expect(canvas.getByText(new RegExp(`^${holds} with 3 comments\\. Nothing goes to GitHub for \\d s\\.`))).toBeVisible());
  });
  await step("Undo withdraws it by its call, and the drafts come back", async () => {
    await tap(canvas.getByRole("button", { name: /Undo/ }));
    const [sent] = writes(server, BASE);
    await waitFor(() => expect(writes(server, `${BASE}/${sent.body.call}`, "DELETE")).toHaveLength(1));
    await canvas.findByText(/^Undone: /);
  });
};
const undoable = { [`GET ${BASE}/merges`]: { merges: null } };

/** Approve, with no auto-merge and no merge queue: one tap, held 5 s, and Undo. */
export const ApproveHeld = { parameters: { server: holding(refused("withdrawn"), undoable) }, play: sendsHeld("Approve", "APPROVE", "Approving") };

/** Request changes, held, on a phone, where the strip sits above the ends. */
export const RequestChangesHeldPhone = { globals: { viewport: { value: "phone" } }, parameters: { server: holding(refused("withdrawn"), undoable) }, play: sendsHeld("Request changes", "REQUEST_CHANGES", "Requesting changes") };

/** Comment, held. */
export const CommentHeld = { parameters: { server: holding(refused("withdrawn"), undoable) }, play: sendsHeld("Comment", "COMMENT", "Commenting") };

/** Auto-merge is on: the first tap on Approve arms it and names what will happen, and the second sends it. */
export const ApproveMayMerge = {
  parameters: { server: routes({ [`GET ${BASE}/merges`]: late({ merges: "auto-merge is on" }), [`POST ${BASE}`]: { ok: "held" } }) },
  play: async ({ canvasElement, server, step }) => {
    const canvas = within(canvasElement);
    await step("the first tap reads GitHub, and sends nothing while it reads", async () => {
      const button = await canvas.findByRole("button", { name: /^Approve as octocat/ }, { timeout: 8000 });
      await pastGuard();
      await tap(button);
      await waitFor(() => expect(server.sent.filter((one) => one.path === `${BASE}/merges`)).toHaveLength(1));
      await expect(button).toHaveAttribute("aria-busy", "true");
      server.release();
    });
    await step("Approve arms: it says what may happen, and nothing went", async () => {
      await waitFor(() => expect(canvas.getByRole("button", { name: /^Tap again: approve as octocat/ })).toHaveTextContent("Auto-merge is on, so this may merge it at once. Then 5 s to undo."));
      await expect(writes(server, BASE)).toHaveLength(0);
    });
    await step("the second tap sends the approval, with merges", async () => {
      await tap(canvas.getByRole("button", { name: /^Tap again: approve as octocat/ }));
      await waitFor(() => expect(writes(server, BASE)).toHaveLength(1));
      await expect(writes(server, BASE)[0].body).toMatchObject({ event: "APPROVE", merges: true });
    });
  },
};

/** An armed Approve disarms by itself, so a later tap reads GitHub again. */
export const ArmedApproveDisarms = {
  parameters: { server: routes({ [`GET ${BASE}/merges`]: { merges: "it is in a merge queue" } }) },
  play: probed(async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    const approve = await canvas.findByRole("button", { name: /^Approve as octocat/ }, { timeout: 8000 });
    await pastGuard();
    mark("tap", () => endLook(canvasElement, server));
    await tap(approve);
    mark("tapped", () => endLook(canvasElement, server));
    await canvas.findByText("It is in a merge queue, so this may merge it at once. Then 5 s to undo.");
    mark("armed", () => endLook(canvasElement, server));
    await waitFor(() => expect(waitsHeld()).toBe(1));
    await later(ARMED_MS);
    await waitFor(() => expect(canvas.getByRole("button", { name: /^Approve as octocat/ })).toBeVisible());
    mark("disarmed", () => endLook(canvasElement, server));
    await expect(writes(server, BASE)).toHaveLength(0);
  }, ({ canvasElement, server }) => endLook(canvasElement, server)),
};

/** GitHub names a newer head than the diff on screen: Approve stops and says so, and the others still go. */
export const NewerHead = {
  parameters: { server: pullRoutes({ ...PULL, head: NEWER }, { [`GET ${BASE}`]: REVIEW }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    const approve = await canvas.findByRole("button", { name: /^Approve as octocat/ }, { timeout: 8000 });
    await expect(approve).toHaveTextContent("GitHub has a newer head, c0ffee4. Reload the page and read it before you approve.");
    await expect(approve).toHaveAttribute("aria-disabled", "true");
    await pastGuard();
    await tap(approve);
    await wait(300);
    await expect(server.sent.filter((one) => one.path.startsWith(BASE) && one.method === "POST")).toHaveLength(0);
    await expect(canvas.getByRole("button", { name: /^Comment as octocat/ })).not.toHaveAttribute("aria-disabled");
  },
};

/** A push GitHub had by the press: the server stops the approval, and the drafts stay. */
export const PushAtThePress = {
  parameters: { server: routes({ [`GET ${BASE}/merges`]: { merges: null }, [`POST ${BASE}`]: fail(409, { error: "A push came: head c0ffee4. Show it before you approve." }) }) },
  play: probed(async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    const approve = await canvas.findByRole("button", { name: /^Approve as octocat/ }, { timeout: 8000 });
    await pastGuard();
    mark("tap", () => endLook(canvasElement, server));
    await tap(approve);
    mark("tapped", () => endLook(canvasElement, server));
    await canvas.findByText("Not sent: A push came: head c0ffee4. Show it before you approve. Your drafts stay here.");
    await expect(writes(server, BASE)).toHaveLength(1);
    await expect(canvas.getByText(/To GitHub: one review with 3 comments/)).toBeVisible();
  }, ({ canvasElement, server }) => endLook(canvasElement, server)),
};

const givenBack = (why, shown, summary = null) => probed(async ({ canvasElement, step, server }) => {
  const canvas = within(canvasElement);
  await step("the approval is held", async () => {
    if (summary) {
      await userEvent.click(await canvas.findByRole("button", { name: "Add a summary" }, { timeout: 8000 }));
      await userEvent.type(canvas.getByRole("textbox", { name: /Summary/ }), summary);
    }
    const approve = await canvas.findByRole("button", { name: /^Approve as octocat/ }, { timeout: 8000 });
    await pastGuard();
    mark("tap", () => endLook(canvasElement, server));
    await tap(approve);
    mark("tapped", () => endLook(canvasElement, server));
    await canvas.findByText(/^Approving with 3 comments/);
    mark("held", () => endLook(canvasElement, server));
    await expect(story.sent.body.login).toBe("octocat");
  });
  // The page sets its wait for the hold's end once the hold draws, then reads what came of it 700 ms after.
  await step("the hold ends", async () => {
    await waitFor(() => expect(waitsHeld()).toBe(1));
    await later(HOLD_MS + 700);
  });
  await step("at the end of the hold, the review stops, says why, and its drafts are back", async () => {
    await canvas.findByText(`Not sent: ${why}. Your drafts and your words stay here.`, {}, { timeout: 9000 });
    await expect(canvas.getByText("Your last review did not reach GitHub")).toBeVisible();
    await expect(canvas.getByText(`${shown} Its comments are drafts again, below, as they were.`)).toBeVisible();
    await expect(canvas.getByText(/To GitHub: one review with 3 comments/)).toBeVisible();
    await expect(canvas.getByRole("button", { name: /^Approve as octocat/ })).toBeVisible();
    if (summary) await expect(canvas.getByRole("textbox", { name: /Summary/ })).toHaveValue(summary);
  });
}, ({ canvasElement, server }) => endLook(canvasElement, server));
const PUSHED = "A push came: head c0ffee4. Show it before you approve";
const REFUSED = "GitHub refused the review: 422, Can not approve your own pull request";

/** A push lands during the hold: the approval stops before the post, and its drafts come back. */
export const ApprovalStoppedByAPush = { parameters: { server: holding(refused(PUSHED), undoable) }, play: givenBack(PUSHED, `${PUSHED}.`) };

// Applied at the end of its hold, then posting, then refused by GitHub, read by read.
const posted = (body) => (++story.reads < 2 ? { ...refused("")(body), drafts: [], sent: [{ ...refused("")(body).sent[0], outcome: "applied", why: null, github: { state: "posting", url: null, why: null, tries: 1, next_try: null, login: "octocat" } }] } : refused(REFUSED)(body));

/** GitHub refuses the review after the hold: its comments turn back into drafts, its summary stays, and the end says why. */
export const RefusedByGitHub = {
  parameters: { server: holding(posted, undoable) },
  play: givenBack(REFUSED, `${REFUSED}.`, "Ship it once CI passes."),
};

/** The same refusal on a phone. */
export const RefusedByGitHubPhone = { ...RefusedByGitHub, globals: { viewport: { value: "phone" } } };

// An end GitHub would not take draws no button: its why shows once, and what is possible stays.
const onlyComment = (why) => async ({ canvasElement }) => {
  const canvas = within(canvasElement);
  await canvas.findByRole("button", { name: /^Comment as octocat/ }, { timeout: 8000 });
  await expect(canvas.queryByRole("button", { name: /Approve|Request changes/ })).toBeNull();
  await expect(canvas.getAllByText(why)).toHaveLength(1);
};

/** The person opened it: GitHub takes no verdict from its author, so only Comment shows. */
export const OwnPullRequest = {
  parameters: { server: routes({ [`GET ${BASE}`]: { ...REVIEW, author: "octocat", ends: ends({ approve: shut("octocat opened acme/shop#212, and GitHub takes no verdict from its author. Comment on it instead"), request_changes: shut("octocat opened acme/shop#212, and GitHub takes no verdict from its author. Comment on it instead") }) } }) },
  play: onlyComment("octocat opened acme/shop#212, and GitHub takes no verdict from its author. Comment on it instead."),
};

/** A merged pull request takes a comment and no verdict. */
export const Merged = {
  parameters: { server: pullRoutes({ ...PULL, state: "merged" }, { [`GET ${BASE}`]: { ...REVIEW, pull_state: "merged", ends: ends({ approve: shut("acme/shop#212 is merged: a verdict gates nothing now. Comment on it instead"), request_changes: shut("acme/shop#212 is merged: a verdict gates nothing now. Comment on it instead") }) } }) },
  play: onlyComment("acme/shop#212 is merged: a verdict gates nothing now. Comment on it instead."),
};

const LOCKED = "The conversation of acme/shop#212 is locked: only its collaborators may review it";
const NO_LOGIN = "gh on this runner names no login: run gh auth login there, then read the page again";
const AWAY = "GitHub did not answer. Read it again in a minute";
const allShut = (why) => ({ comment: shut(why), approve: shut(why), request_changes: shut(why), merges: null });

/** A locked conversation: no end, one sentence, and no button that does nothing. */
export const Locked = {
  parameters: { server: routes({ [`GET ${BASE}`]: { ...REVIEW, ends: allShut(LOCKED) } }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(`${LOCKED}.`, {}, { timeout: 8000 });
    await expect(canvas.queryByRole("button", { name: /as octocat/ })).toBeNull();
  },
};

/** gh names no login on the runner: what is true, and what to do there. */
export const UnknownLogin = {
  globals: { viewport: { value: "phone" } },
  parameters: { server: routes({ [`GET ${BASE}`]: { ...REVIEW, login: null, ends: allShut(NO_LOGIN) } }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("gh on this runner names no login: run gh auth login there, then read the page again.", {}, { timeout: 8000 });
    await expect(canvas.getByText("On acme/shop#212, posted as the runner's gh login, which gh did not name.")).toBeVisible();
    await expect(canvas.queryByRole("button", { name: /^(Approve|Request changes|Comment) as/ })).toBeNull();
  },
};

/** GitHub did not answer the read of the ends: Read it again reads the review again, and the ends show. */
export const GitHubDidNotAnswer = {
  parameters: { server: routes({ [`GET ${BASE}`]: [{ ...REVIEW, ends: allShut(AWAY) }, REVIEW] }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await tap(await canvas.findByRole("button", { name: "Read it again" }, { timeout: 8000 }));
    await canvas.findByRole("button", { name: /^Approve as octocat/ }, { timeout: 8000 });
    await expect(server.sent.filter((one) => one.method === "GET" && one.path === BASE)).toHaveLength(2);
  },
};

/** No drafts and no summary: Approve still goes, and the others say what they need. */
export const NothingWritten = {
  parameters: { server: routes({ [`GET ${BASE}`]: { ...REVIEW, drafts: [] } }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(await canvas.findByRole("button", { name: /^Approve as octocat/ }, { timeout: 8000 })).toHaveTextContent("Approves head a1f3c9e. 5 s to undo.");
    await expect(canvas.getByRole("button", { name: /^Comment as octocat/ })).toHaveAttribute("aria-disabled", "true");
    await expect(canvas.getByRole("button", { name: /^Request changes as octocat/ })).toHaveTextContent("Write a comment or a summary first.");
    await userEvent.click(canvas.getByRole("button", { name: "Add a summary" }));
    await userEvent.type(canvas.getByRole("textbox", { name: /Summary/ }), "Looks right.");
    await expect(canvas.getByRole("button", { name: /^Comment as octocat/ })).toHaveTextContent("Your summary, no verdict. 5 s to undo.");
  },
};

/** The review reached GitHub: the end says so and links to it. */
// A post that timed out: GitHub may have it, and the post reads GitHub for it, read by read.
const UNSURE = { call: "c-1", outcome: "applied", why: null, ended: ago(1), summary: "", ask: null, event: "APPROVE", agent: null, comments: DRAFTS, github: { state: "unsure", url: null, why: "gh timed out", tries: 1, next_try: ago(-1), login: "octocat" } };

/** GitHub may have the review: no retry, which it would refuse, and the page reads on until the copy is found. */
export const GitHubMayHaveIt = {
  parameters: { server: routes({ [`GET ${BASE}`]: () => (++story.reads < 3 ? { ...REVIEW, drafts: [], sent: [UNSURE] } : { ...REVIEW, drafts: [], sent: [{ ...UNSURE, github: { ...UNSURE.github, state: "posted", url: `${PULL.url}#pullrequestreview-1` } }] }) }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("GitHub may have the review", {}, { timeout: 8000 });
    await expect(canvas.queryByRole("button", { name: /Post the review again/ })).toBeNull();
    await canvas.findByText("Posted on GitHub", {}, { timeout: 9000 });
  },
};

/** The last review is posting: the ends stay shut until GitHub has it or refuses it, so no second send posts it twice. */
export const LastReviewOnItsWay = {
  parameters: { server: routes({ [`GET ${BASE}`]: { ...REVIEW, sent: [{ ...UNSURE, github: { ...UNSURE.github, state: "posting", why: null } }] } }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Your last review is still on its way to GitHub. Send again once it is posted or refused.", {}, { timeout: 8000 });
    for (const name of [/^Approve as octocat/, /^Request changes as octocat/, /^Comment as octocat/]) {
      await expect(canvas.getByRole("button", { name })).toHaveAttribute("aria-disabled", "true");
    }
  },
};

/** The post stopped with no read able to say whether GitHub took it: beside the ends, the page says GitHub may have it and links to the pull request. */
export const MayBeOnGitHub = {
  parameters: { server: routes({ [`GET ${BASE}`]: { ...REVIEW, sent: [{ ...UNSURE, github: { ...UNSURE.github, state: "failed", why: "for 30 minutes: gh timed out", next_try: null } }] } }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/^GitHub may have your last review: no read could say whether the post landed\./, {}, { timeout: 8000 });
    await expect(canvas.getByRole("link", { name: "Look on the pull request" })).toHaveAttribute("href", PULL.url);
    await expect(canvas.getByRole("button", { name: /^Comment as octocat/ })).not.toHaveAttribute("aria-disabled", "true");
  },
};

export const Posted = {
  parameters: { server: routes({ [`GET ${BASE}`]: { ...REVIEW, drafts: [], sent: [{ call: "c-1", outcome: "applied", why: null, ended: ago(1), summary: "", ask: null, event: "APPROVE", agent: null, comments: DRAFTS, github: { state: "posted", url: `${PULL.url}#pullrequestreview-1`, why: null, tries: 1, next_try: null, login: "octocat" } }] } }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Posted on GitHub", {}, { timeout: 8000 });
    await expect(canvas.getByRole("link", { name: /Open the review on GitHub/ })).toHaveAttribute("href", `${PULL.url}#pullrequestreview-1`);
  },
};

