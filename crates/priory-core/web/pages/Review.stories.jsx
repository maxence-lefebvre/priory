import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { history as address } from "../router.js";
import { ReviewPage } from "./Review.jsx";

// The review page over a story's server: a task with a pull request of six files, each kind the
// page draws, its description, and a second head for a push. Its reads are late, fail, or answer
// out of order in the stories that say so.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const PR = { repo: "acme/shop", number: 212, url: "https://github.com/acme/shop/pull/212", title: "Retry failed invoice emails with backoff", state: "open", checks: [{ name: "test", conclusion: "success" }, { name: "lint", conclusion: "success" }] };
const DIFF = { state: "ready", source: "pull_request", fetched: { at: ago(2), age_s: 120, error: null }, onto: "main", base: "b1b1b1b1", head: "a1f3c9e5", github: { head: "a1f3c9e5", compared: true, differs: [] }, files: 6, added: 64, deleted: 13, binary: 1 };
const TASK = { id: 1, key: "ENG-212", step: "approve-pr", state: "asleep", repo: "acme/shop", workflow: "implement", pull_request: PR, diff: DIFF, asks: [{ id: 9, state: "open", question: "Merge pull request #212?" }] };
const PUSHED = { ...TASK, diff: { ...DIFF, head: "c0ffee42", github: { ...DIFF.github, head: "c0ffee42" } } };
const file = (path, more) => ({ path, old_path: null, readable: true, status: "modified", similarity: null, old_mode: "100644", new_mode: "100644", old_blob: `o-${path}`, new_blob: `n-${path}`, added: 0, deleted: 0, binary: false, ...more });
const FILES = {
  state: "ready", total: 6, cut: false,
  files: [
    file("crates/mailer/src/retry.rs", { status: "added", old_blob: null, added: 24 }),
    file("crates/mailer/src/lib.rs", { added: 2, deleted: 1 }),
    file("docs/<img src=x onerror=alert(1)>.md", { status: "added", old_blob: null, added: 3 }),
    file("web/public/logo.png", { binary: true }),
    file("scripts/run.sh", { new_mode: "100755" }),
    file("Cargo.lock", { added: 35, deleted: 12 }),
  ],
};
const lines = (count, at) => Array.from({ length: count }, (_, i) => ({ kind: "add", old: null, new: at + i, text: i % 4 ? `    let delay_${i} = Duration::from_secs(${i * 5});` : `// try ${i}` }));
const HUNKS = {
  "crates/mailer/src/retry.rs": [{ old_start: 0, old_lines: 0, new_start: 1, new_lines: 24, header: "", lines: lines(24, 1) }],
  "crates/mailer/src/lib.rs": [{ old_start: 10, old_lines: 3, new_start: 10, new_lines: 4, header: "pub mod mailer;", lines: [
    { kind: "context", old: 10, new: 10, text: "pub mod queue;" },
    { kind: "delete", old: 11, new: null, text: "pub mod send;" },
    { kind: "add", old: null, new: 11, text: "pub mod retry;" },
    { kind: "add", old: null, new: 12, text: "pub mod send;" },
    { kind: "context", old: 12, new: 13, text: "pub mod worker;" },
  ] }],
  "docs/<img src=x onerror=alert(1)>.md": [{ old_start: 0, old_lines: 0, new_start: 1, new_lines: 3, header: "", lines: [
    { kind: "add", old: null, new: 1, text: "# <script>alert('name')</script>" },
    { kind: "add", old: null, new: 2, text: "" },
    { kind: "add", old: null, new: 3, text: "<b>bold</b> stays text." },
  ] }],
};
const hunks = (request) => {
  const path = new URLSearchParams(request.path.split("?")[1]).get("path");
  return { state: "ready", path, cut: false, next: null, binary: false, too_large: false, hunks: HUNKS[path] ?? [] };
};
const BODY = [
  "Failed invoice emails retry three times, after 1, 5 and 25 minutes.",
  "",
  "### What changed",
  "",
  "- `crates/mailer/src/retry.rs` holds the backoff.",
  "- A bounce stops the retries at once.",
  "",
  "### Testing",
  "",
  "<details><summary>The test log</summary>",
  "",
  "```",
  "test retry::backoff ... ok",
  "```",
  "",
  "</details>",
].join("\n");
const DESCRIPTION = { repo: "acme/shop", number: 212, title: PR.title, url: PR.url, state: "ready", source: "github", body: BODY, cut: false, head: "a1f3c9e5", at: ago(2) };
const routes = (more = {}) => ({
  "GET /api/tasks/1": TASK,
  "GET /api/tasks/1/files": FILES,
  "GET /api/tasks/1/diff": hunks,
  "GET /api/tasks/1/description": DESCRIPTION,
  ...more,
});

// The page as the app draws it, following the router: opening a file or a place moves the address.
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

const reads = (server, path) => server.sent.filter((request) => request.path.split("?")[0] === path);
const rowNames = (canvas) => [...canvas.querySelectorAll('[role="treeitem"]')].map((row) => row.dataset.path);
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

export default {
  title: "Review",
  render: ({ href }) => <Following href={href} />,
  args: { href: "/review/1" },
  globals: { viewport: { value: "wide" } },
  parameters: { layout: "fullscreen", server: routes() },
  beforeEach: () => {
    localStorage.removeItem("priory.review.acme/shop#212");
    localStorage.removeItem("priory.review.style");
  },
};

/** The tree, the viewed marks, the filter, the layout and the description, each by its key or a click. */
export const Ready = {
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await step("the diff says where it comes from and how old it is", async () => {
      await canvas.findByText(/From the pull request on GitHub, fetched/);
    });
    await step("the tree lists folders first, the markup in a name as text", async () => {
      await waitFor(() => expect(rowNames(canvasElement)).toContain("Cargo.lock"));
      await expect(rowNames(canvasElement)[0]).toBe("crates/mailer/src");
      await expect(canvas.getAllByText("<img src=x onerror=alert(1)>.md").length).toBeGreaterThan(0);
      await expect(canvasElement.querySelector("img")).toBeNull();
    });
    await step("a click folds a folder, and Fold all folds every one", async () => {
      await userEvent.click(canvasElement.querySelector('[data-path="crates/mailer/src"]'));
      await waitFor(() => expect(rowNames(canvasElement)).not.toContain("crates/mailer/src/lib.rs"));
      await userEvent.click(canvas.getByRole("button", { name: "Fold all" }));
      await waitFor(() => expect(canvas.getByRole("button", { name: "Unfold all" })).toBeVisible());
      await userEvent.click(canvas.getByRole("button", { name: "Unfold all" }));
      await waitFor(() => expect(rowNames(canvasElement)).toContain("crates/mailer/src/lib.rs"));
    });
    await step("V marks the file on screen viewed, and the count and the device keep it", async () => {
      await userEvent.keyboard("v");
      await waitFor(() => expect(canvasElement.querySelector(".rvcount").textContent).toBe("1 of 6 files viewed"));
      await expect(Object.keys(JSON.parse(localStorage.getItem("priory.review.acme/shop#212")).viewed)).toEqual(["crates/mailer/src/lib.rs"]);
    });
    await step("] opens the next file and names it in the address", async () => {
      await userEvent.keyboard("]");
      await waitFor(() => expect(address.location.search).toContain("file=crates%2Fmailer%2Fsrc%2Fretry.rs"));
      await waitFor(() => expect(canvasElement.querySelector('[data-path="crates/mailer/src/retry.rs"]').getAttribute("aria-current")).toBe("true"));
    });
    await step("/ filters the files, and Escape clears the filter", async () => {
      await userEvent.keyboard("/");
      await waitFor(() => expect(document.activeElement).toBe(canvas.getByRole("searchbox", { name: "Filter files" })));
      await userEvent.keyboard("lock");
      await waitFor(() => expect(rowNames(canvasElement)).toEqual(["Cargo.lock"]));
      await userEvent.keyboard("{Escape}");
      await waitFor(() => expect(rowNames(canvasElement)).toHaveLength(10));
    });
    await step("the layout is kept on the device", async () => {
      await userEvent.click(canvas.getByRole("radio", { name: "Unified" }));
      await expect(localStorage.getItem("priory.review.style")).toBe("unified");
      await userEvent.click(canvas.getByRole("radio", { name: "Split" }));
      await expect(localStorage.getItem("priory.review.style")).toBe("split");
    });
    await step("D opens all of the description, its sections and its fold open, and D returns", async () => {
      canvasElement.querySelector(".rvfiles").focus?.();
      await userEvent.click(canvas.getByRole("button", { name: /Read all of it/ }));
      await waitFor(() => expect(canvas.getByRole("button", { name: /Back to the diff/ })).toBeVisible());
      await expect(canvas.getByRole("button", { name: "Testing" })).toBeVisible();
      await expect(canvas.getByText(/GitHub folds what follows/)).toBeVisible();
      await userEvent.click(canvas.getByRole("button", { name: /Back to the diff/ }));
      await waitFor(() => expect(canvas.getByRole("button", { name: /Read all of it/ })).toBeVisible());
    });
    await step("A file named in the description opens in the diff", async () => {
      await userEvent.click(canvas.getByRole("button", { name: /Read all of it/ }));
      await userEvent.click(await canvas.findByRole("button", { name: "crates/mailer/src/retry.rs" }));
      await waitFor(() => expect(address.location.search).toContain("file=crates%2Fmailer%2Fsrc%2Fretry.rs"));
    });
  },
};

/** Each kind of file says what it is in place of lines it does not have. */
export const FileKinds = {
  args: { href: "/review/1?file=web%2Fpublic%2Flogo.png" },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/A binary file/);
    await canvas.findByText(/Only its mode changed, from 100644 to 100755/);
    await canvas.findByText(/A generated file, which a tool writes/);
  },
};

/** GitHub could not be read: the page says so, and shows the diff the daemon fetched last, with its age. */
export const GitHubUnread = {
  parameters: { server: routes({ "GET /api/tasks/1": { ...TASK, diff: { ...DIFF, fetched: { at: ago(14), age_s: 840, error: "GitHub refused the fetch" } } } }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/GitHub could not be read: GitHub refused the fetch\. This is the pull request on GitHub as fetched/);
    await waitFor(() => expect(rowNames(canvasElement)).toContain("Cargo.lock"));
  },
};

/** The files arrive late: the page shows where they will be, then the tree, and asks once. */
export const LateFiles = {
  parameters: { server: routes({ "GET /api/tasks/1/files": late(FILES) }) },
  play: async ({ canvasElement, server }) => {
    await waitFor(() => expect(canvasElement.querySelector('.rvtree [aria-busy="true"]')).not.toBeNull());
    server.release();
    await waitFor(() => expect(rowNames(canvasElement)).toContain("Cargo.lock"));
    await expect(reads(server, "/api/tasks/1/files")).toHaveLength(1);
  },
};

/** The files fail: the page says so and offers a retry, with no loop, and the retry lands. */
export const FailedFiles = {
  parameters: { server: routes({ "GET /api/tasks/1/files": [fail(500, { error: "the daemon is restarting" }), FILES] }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    const retry = await canvas.findAllByRole("button", { name: "Retry" });
    await wait(1500);
    await expect(reads(server, "/api/tasks/1/files")).toHaveLength(1);
    await userEvent.click(retry[0]);
    await waitFor(() => expect(rowNames(canvasElement)).toContain("Cargo.lock"));
    await expect(reads(server, "/api/tasks/1/files")).toHaveLength(2);
  },
};

/** The description answers after the files, then fails once: the diff never waits on it. */
export const DescriptionOutOfOrder = {
  parameters: { server: routes({ "GET /api/tasks/1/description": [late(fail(500, { error: "GitHub did not answer" })), DESCRIPTION] }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(rowNames(canvasElement)).toContain("Cargo.lock"));
    await expect(canvas.queryByText(/Failed invoice emails retry/)).toBeNull();
    server.release();
    await userEvent.click(await canvas.findByRole("button", { name: "Retry" }));
    await canvas.findByText(/Failed invoice emails retry three times/);
  },
};

/** A push while the person reads: a bar says so and nothing moves until they show it. */
export const PushInTheMiddle = {
  parameters: { server: routes({ "GET /api/tasks/1": [TASK, PUSHED] }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(rowNames(canvasElement)).toContain("Cargo.lock"));
    server.refresh();
    const show = await canvas.findByRole("button", { name: "Show the new push" });
    await expect(reads(server, "/api/tasks/1/files").every((request) => request.path.includes("head=a1f3c9e5"))).toBe(true);
    await userEvent.click(show);
    await waitFor(() => expect(reads(server, "/api/tasks/1/files").some((request) => request.path.includes("head=c0ffee42"))).toBe(true));
    await waitFor(() => expect(canvas.queryByRole("button", { name: "Show the new push" })).toBeNull());
  },
};

/** A phone shows one place at a time, each kept: the description first, then the files and the diff. */
export const Phone = {
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await step("the description is the first place, and the tab bar is hidden", async () => {
      await waitFor(() => expect(canvas.getByRole("radio", { name: "Description" })).toHaveAttribute("aria-checked", "true"));
      await expect(canvasElement.querySelector(".tabbar")).toBeNull();
    });
    await step("a tap on Files shows the tree, and a tap on a file opens it in the diff", async () => {
      await tap(canvas.getByRole("radio", { name: "Files" }));
      await waitFor(() => expect(canvasElement.querySelector('[data-path="Cargo.lock"]')).toBeVisible());
      await tap(canvasElement.querySelector('[data-path="crates/mailer/src/lib.rs"]'));
      await waitFor(() => expect(canvas.getByRole("radio", { name: "Diff" })).toHaveAttribute("aria-checked", "true"));
      await expect(address.location.search).toContain("file=crates%2Fmailer%2Fsrc%2Flib.rs");
    });
  },
};

/** A phone with its keyboard open keeps the filter and the rows above it. */
export const PhoneKeyboard = {
  globals: { viewport: { value: "keyboard" } },
  args: { href: "/review/1?place=files" },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const filter = await canvas.findByRole("searchbox", { name: "Filter files" });
    await tap(filter);
    await userEvent.keyboard("retry");
    await waitFor(() => expect(rowNames(canvasElement)).toEqual(["crates/mailer/src", "crates/mailer/src/retry.rs"]));
    await expect(filter.getBoundingClientRect().bottom).toBeLessThan(510);
  },
};
