import { expect, userEvent, waitFor, within } from "storybook/test";
import { tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { history as address } from "../router.js";
import { useState } from "react";
import { ago, DIFF, Following, forget, keepTab, HEAD, routes as taskRoutes, wait } from "./ReviewFixtures.jsx";
import { DESCRIPTION, ID, PULL, pullRoutes } from "./ReviewPullFixtures.jsx";

// The review page of a pull request no task holds: a teammate's. It reads the pull request, its
// files, diff, description, guide and review under /api/pulls/, and starts no guide by itself. Its
// guide is in ReviewPullGuide.stories.jsx, and its end in ReviewPullEnd.stories.jsx.
const reads = (server, path) => server.sent.filter((request) => request.method === "GET" && request.path.split("?")[0] === path);

export default {
  title: "Review of a teammate's pull request",
  render: ({ href, id = ID }) => <Following href={href} id={id} />,
  args: { href: `/review/${ID}` },
  globals: { viewport: { value: "desktop" } },
  parameters: { layout: "fullscreen", server: pullRoutes() },
  beforeEach: () => {
    forget();
    keepTab("description");
    return forget;
  },
};

// The page reads the pull request once, its files, description, guide and review, and nothing of a
// task's. A page left open reads nothing more.
const readsOnce = async ({ canvasElement, server, step }) => {
  const canvas = within(canvasElement);
  await step("the pull request, its author and its files", async () => {
    await canvas.findByRole("heading", { name: PULL.title }, { timeout: 8000 });
    await expect(canvas.getByText("by sam-teammate")).toBeVisible();
    await expect(canvas.getByText("No task holds this pull request, so there is no ask and no agent.")).toBeVisible();
    await canvas.findByText(/A push since then shows when you reload the page/);
  });
  await step("no answer, and no guide starts by itself: the end is its review's", async () => {
    await expect(canvas.queryByRole("button", { name: /Answer/ })).toBeNull();
    await expect(canvas.getByRole("button", { name: /Your review/ })).toBeVisible();
    await waitFor(() => expect(reads(server, `/api/pulls/${ID}/guide`)).toHaveLength(1));
    await expect(server.sent.filter((request) => request.method === "POST" || request.path.startsWith("/api/tasks"))).toEqual([]);
    await waitFor(() => expect(reads(server, `/api/pulls/${ID}/review`)).toHaveLength(1));
  });
  await step("an idle page reads the pull request no more", async () => {
    await wait(2500);
    await expect(reads(server, `/api/pulls/${ID}`)).toHaveLength(1);
    await expect(server.sent.some((request) => request.path.startsWith("/api/tasks"))).toBe(false);
  });
};

/** A teammate's open pull request at 1440 px: split, its description beside it. */
export const Read = { play: readsOnce };

/** The same at 1280 px. */
export const ReadWide = { globals: { viewport: { value: "wide" } }, play: readsOnce };

/** On a phone: Diff, Files, Description and Guide. */
export const ReadPhone = {
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await step("the code first, with a Guide tab, and the description a tap away", async () => {
      await canvas.findByRole("heading", { name: PULL.title }, { timeout: 8000 });
      await expect(canvas.getByRole("button", { name: /^Guide/ })).toBeVisible();
      await expect(canvas.getByRole("button", { name: "Drafts, 0" })).toBeVisible();
      await tap(canvas.getByRole("button", { name: /^Description/ }));
      await waitFor(() => expect(address.location.search).toContain("place=description"));
      await canvas.findByText(/by sam-teammate/);
      // The sheet was an entry of its own, so closing it goes back to the diff, as Back does.
      await tap(canvas.getByRole("button", { name: /^Description/ }));
      await waitFor(() => expect(address.location.search).not.toContain("place=description"));
      await waitFor(() => expect(canvas.queryByText(/by sam-teammate/)).toBeNull());
    });
  },
};

/** A merged pull request says so, beside its diff. */
export const Merged = {
  parameters: { server: pullRoutes({ ...PULL, state: "merged" }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("heading", { name: PULL.title }, { timeout: 8000 });
    await expect(canvas.getByText("Merged")).toBeVisible();
  },
};

/** A closed pull request says so. */
export const Closed = {
  globals: { viewport: { value: "phone" } },
  parameters: { server: pullRoutes({ ...PULL, state: "closed" }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("heading", { name: PULL.title }, { timeout: 8000 });
    await expect(canvas.getByText("Closed")).toBeVisible();
  },
};

const unknown = async ({ canvasElement }) => {
  const canvas = within(canvasElement);
  await canvas.findByRole("heading", { name: "Priory does not know other/thing" }, { timeout: 8000 });
  await expect(canvas.getByText("No factory names this repository, so Priory read nothing of other/thing#4 from GitHub.")).toBeVisible();
  await expect(canvas.getByRole("link", { name: "Open it on GitHub" })).toHaveAttribute("href", "https://github.com/other/thing/pull/4");
};

/** A repository no factory names: the server refused it before any GitHub read. */
export const UnknownRepository = {
  args: { href: "/review/other/thing/4", id: "other/thing/4" },
  parameters: { server: { "GET /api/pulls/other/thing/4": fail(404, { error: "Priory does not know other/thing: no factory names it." }) } },
  play: unknown,
};

export const UnknownRepositoryPhone = { ...UnknownRepository, globals: { viewport: { value: "phone" } } };

/** A number GitHub has no pull request for. */
export const UnknownNumber = {
  parameters: { server: pullRoutes({ ...PULL, read: "missing", reason: "GitHub has no pull request #212 in acme/shop. Check the number.", title: undefined, diff: null }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("heading", { name: "No pull request acme/shop#212" }, { timeout: 8000 });
    await expect(canvas.getByText("GitHub has no pull request #212 in acme/shop. Check the number.")).toBeVisible();
    await expect(canvas.queryByRole("button", { name: "Read it again" })).toBeNull();
  },
};

/** A pull request Priory's login may not read. */
export const Unreadable = {
  globals: { viewport: { value: "phone" } },
  parameters: { server: pullRoutes({ ...PULL, read: "refused", reason: "GitHub refused Priory's login a read of acme/shop#212: give that login read access to acme/shop.", diff: null }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("heading", { name: "GitHub refused the read" }, { timeout: 8000 });
    await expect(canvas.getByText(/give that login read access to acme\/shop/)).toBeVisible();
  },
};

const AWAY = { ...PULL, read: "away", reason: "GitHub did not answer. Read it again in a minute.", title: undefined, diff: { state: "failed", reason: "GitHub did not answer. Read it again in a minute." } };

/** GitHub away, with no earlier fetch: Read it again reads the pull request again, late, then it shows. */
export const GitHubAway = {
  parameters: { server: pullRoutes([AWAY, late(PULL)]) },
  play: async ({ canvasElement, server, step }) => {
    const canvas = within(canvasElement);
    await step("what is true, and what to do", async () => {
      await canvas.findByRole("heading", { name: "GitHub did not answer" }, { timeout: 8000 });
      await expect(canvas.getByText("Priory has no earlier fetch of this pull request to show.")).toBeVisible();
    });
    await step("Read it again, which answers late", async () => {
      await tap(canvas.getByRole("button", { name: "Read it again" }));
      await waitFor(() => expect(reads(server, `/api/pulls/${ID}`)).toHaveLength(2));
      server.release();
      await canvas.findByRole("heading", { name: PULL.title }, { timeout: 8000 });
    });
  },
};

/** GitHub away, with an earlier fetch: its diff shows with its age and why it is not newer. */
export const GitHubAwayEarlierDiff = {
  parameters: { server: pullRoutes({ ...AWAY, diff: { ...DIFF, fetched: { at: ago(180), age_s: 10800, error: "Priory could not fetch the diff from GitHub" } } }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/GitHub could not be read: Priory could not fetch the diff from GitHub/, {}, { timeout: 8000 });
    await expect(canvas.getAllByText("acme/shop#212").length).toBeGreaterThan(0);
  },
};

/** The first fetch of the repository runs: the page reads the pull request again until it ends. */
export const FirstFetch = {
  parameters: { server: pullRoutes([{ ...PULL, diff: { state: "busy", reason: "fetching the diff from GitHub: read it again in a few seconds" } }, PULL]) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Fetching the diff from GitHub. It shows here when it is ready.", {}, { timeout: 8000 });
    // The frame shows at once: the title, the author and the description need no git.
    await expect(canvas.getByRole("heading", { name: PULL.title })).toBeVisible();
    await expect(canvas.getByText(/by sam-teammate/)).toBeVisible();
    await canvas.findByText(/Failed invoice emails retry/, {}, { timeout: 8000 });
    await expect(canvas.queryByText(/being fetched/)).toBeNull();
    await wait(2500);
    await expect(reads(server, `/api/pulls/${ID}`)).toHaveLength(2);
    await canvas.findAllByText("lib.rs", {}, { timeout: 8000 });
    await expect(canvas.queryByText(/Fetching the diff/)).toBeNull();
  },
};

/** The first fetch on a phone: the description's sheet shows at once, and stays open when the diff comes. */
export const FirstFetchPhone = {
  globals: { viewport: { value: "phone" } },
  args: { href: `/review/${ID}?place=description`, id: ID },
  parameters: { server: pullRoutes([{ ...PULL, diff: { state: "busy", reason: "fetching the diff from GitHub" } }, PULL]) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/Failed invoice emails retry/, {}, { timeout: 8000 });
    await expect(canvas.getByRole("heading", { name: PULL.title })).toBeVisible();
    await expect(canvas.getByRole("button", { name: /^Description/ })).toHaveAttribute("aria-pressed", "true");
    await waitFor(() => expect(reads(server, `/api/pulls/${ID}`)).toHaveLength(2), { timeout: 8000 });
    await wait(500);
    await expect(canvas.getByRole("button", { name: /^Description/ })).toHaveAttribute("aria-pressed", "true");
    await expect(canvas.getByText(/Failed invoice emails retry/)).toBeVisible();
  },
};

/** The read fails: the page says why and offers a retry, which reads it. */
export const FailedRead = {
  parameters: { server: pullRoutes([fail(0), PULL]) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await tap(await canvas.findByRole("button", { name: "Retry" }, { timeout: 8000 }));
    await canvas.findByRole("heading", { name: PULL.title }, { timeout: 8000 });
  },
};

/** A task holds the pull request: the address becomes the task's review, with its ask. */
export const HeldByATask = {
  parameters: { server: { ...taskRoutes(), [`GET /api/pulls/${ID}`]: { repo: "acme/shop", number: 212, task: 1, key: "ENG-212" } } },
  play: async ({ server }) => {
    await waitFor(() => expect(address.location.pathname).toBe("/review/1"), { timeout: 8000 });
    await expect(server.sent.some((request) => request.path.startsWith(`/api/pulls/${ID}/`))).toBe(false);
  },
};

/** GitHub away on a phone, before a retry: what is true, what to do, and the way to GitHub. */
export const GitHubAwayPhone = {
  globals: { viewport: { value: "phone" } },
  parameters: { server: pullRoutes(AWAY) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("heading", { name: "GitHub did not answer" }, { timeout: 8000 });
    await expect(canvas.getByRole("button", { name: "Read it again" })).toBeEnabled();
    await expect(canvas.getByRole("link", { name: "Back" })).toHaveAttribute("href", "/");
  },
};

/** GitHub names a newer head than the diff's, as for a push before the merge that no read fetched: the page says so. */
export const HeadLags = {
  parameters: { server: pullRoutes({ ...PULL, state: "merged", head: "9b1e07c2aa44d5e6f7a8b9c0d1e2f3a4b5c6d7e8" }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/The pull request on GitHub is at/, {}, { timeout: 8000 });
    await expect(canvas.getByText(/Priory has not fetched the newer head/)).toBeVisible();
    await expect(canvas.getByText("9b1e07c")).toBeVisible();
  },
};

const WRITING = "priory.review.writing.acme/shop#212";
const WORDS = { kind: "line", key: null, path: "crates/mailer/src/retry.rs", range: { side: "RIGHT", first: 10, last: 10, quote: "x" }, head: HEAD, text: "Half a comment", edit: null };

/** Words left in the comment box come back with it, and its foot names GitHub alone: no agent reads them. */
export const WordsKept = {
  beforeEach: () => {
    localStorage.setItem(WRITING, JSON.stringify(WORDS));
    return () => localStorage.removeItem(WRITING);
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("heading", { name: PULL.title }, { timeout: 8000 });
    await waitFor(() => expect(canvas.getByRole("textbox", { name: "Comment on line 10" })).toHaveValue("Half a comment"), { timeout: 8000 });
    await expect(canvas.getByText("Kept as a draft until you send. GitHub gets it as octocat.")).toBeVisible();
    await expect(canvas.queryByText(/The agent gets it/)).toBeNull();
  },
};

/** A refusal offers Read it again; once access is given, the read shows the pull request. */
export const UnreadableRetry = {
  parameters: { server: pullRoutes([{ ...PULL, read: "refused", reason: "GitHub refused Priory's login a read of acme/shop#212: give that login read access to acme/shop.", diff: null }, PULL]) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await tap(await canvas.findByRole("button", { name: "Read it again" }, { timeout: 8000 }));
    await canvas.findByRole("heading", { name: PULL.title }, { timeout: 8000 });
  },
};

/** A fetch that failed offers Read it again, which reads the pull request and its diff again. */
export const FailedFetchRetry = {
  parameters: { server: pullRoutes([{ ...PULL, diff: { state: "failed", reason: "Priory could not fetch the diff from GitHub" } }, PULL]) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/Priory could not fetch the diff from GitHub/, {}, { timeout: 8000 });
    await tap(canvas.getByRole("button", { name: "Read it again" }));
    await canvas.findByRole("heading", { name: PULL.title }, { timeout: 8000 });
  },
};

// The page, closed and opened again in the same tab: the reads it holds stay in the tab's cache.
const Reopened = ({ href, id }) => {
  const [open, setOpen] = useState(true);
  return (
    <>
      <button type="button" onClick={() => setOpen((now) => !now)}>{open ? "Close the page" : "Open the page"}</button>
      {open ? <Following href={href} id={id} /> : null}
    </>
  );
};

/** Closed and opened again in the same tab, the page reads the pull request and its description again: a new title shows. */
export const ReopenedReadsAgain = {
  render: ({ href, id = ID }) => <Reopened href={href} id={id} />,
  parameters: { server: pullRoutes([PULL, { ...PULL, title: "Retry failed invoice emails, capped" }], { [`GET /api/pulls/${ID}/description`]: [DESCRIPTION, { ...DESCRIPTION, body: "Capped at three tries." }] }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("heading", { name: PULL.title }, { timeout: 8000 });
    await userEvent.click(canvas.getByRole("button", { name: "Close the page" }));
    await userEvent.click(canvas.getByRole("button", { name: "Open the page" }));
    await canvas.findByRole("heading", { name: "Retry failed invoice emails, capped" }, { timeout: 8000 });
    await expect(reads(server, `/api/pulls/${ID}`)).toHaveLength(2);
    await waitFor(() => expect(reads(server, `/api/pulls/${ID}/description`)).toHaveLength(2));
  },
};
