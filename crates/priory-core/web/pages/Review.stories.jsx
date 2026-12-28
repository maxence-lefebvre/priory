import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { clickAt, fling, pressKey, tap, wheelOver } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { history as address } from "../router.js";
import { ReviewPage } from "./Review.jsx";

// The review page over a story's server: a task with a pull request of six files, each kind the
// page draws, its description, and a second head for a push. Its reads are late, fail, or answer
// out of order in the stories that say so.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const PR = { repo: "acme/shop", number: 212, url: "https://github.com/acme/shop/pull/212", title: "Retry failed invoice emails with backoff", state: "open", checks: [{ name: "test", conclusion: "success" }, { name: "lint", conclusion: "success" }] };
const DIFF = { state: "ready", source: "pull_request", fetched: { at: ago(2), age_s: 120, error: null }, onto: "main", base: "b1b1b1b1", head: "a1f3c9e5", github: { head: "a1f3c9e5", compared: true, differs: [] }, files: 6, added: 64, deleted: 13, binary: 1 };
// The task owns a newer pull request of another branch too: the page reads #212, its own branch's.
const OTHER = { ...PR, number: 215, url: "https://github.com/acme/shop/pull/215", title: "Stack the docs on the retries" };
const TASK = { id: 1, key: "ENG-212", step: "approve-pr", state: "asleep", repo: "acme/shop", workflow: "implement", pull_request: OTHER, pull_requests: [OTHER, PR], own_pull_request: PR, diff: DIFF, asks: [{ id: 9, state: "open", question: "Merge pull request #212?" }] };
const PUSHED = { ...TASK, diff: { ...DIFF, head: "c0ffee42", added: 99, deleted: 50, github: { ...DIFF.github, head: "c0ffee42" } } };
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

const sectionOf = (canvas, path) => [...canvas.querySelectorAll(".dfile")].find((one) => one.getAttribute("aria-label") === path);
const drawnLines = (section) => section?.querySelector("diffs-container")?.shadowRoot?.querySelectorAll("[data-line]").length ?? 0;
const viewedKeys = () => Object.keys(JSON.parse(localStorage.getItem("priory.review.acme/shop#212") ?? '{"viewed":{}}').viewed);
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
    // A comment box another story left open would draw on this page too.
    localStorage.removeItem("priory.review.writing.acme/shop#212");
    localStorage.removeItem("priory.review.panel");
    // The tree's stories read with the Files tab open, as a person who opened it once does.
    localStorage.setItem("priory.review.tab", "files");
  },
};

/** The tree, the viewed marks, the filter, the layout and the description, each by its key or a click. */
export const Ready = {
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await step("the diff says where it comes from and how old it is", async () => {
      await canvas.findByText(/From the pull request on GitHub, fetched/);
    });
    await step("the head names the pull request of the task's own branch", async () => {
      await expect(canvasElement.querySelector(".rvtitlebar").textContent).toContain("#212");
      await userEvent.keyboard("d");
      await waitFor(() => expect(canvasElement.querySelector(".prpin").textContent).toContain("acme/shop#212"));
      await userEvent.keyboard("f");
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
      await expect(viewedKeys()).toHaveLength(1);
      await expect(viewedKeys()[0].startsWith("crates/mailer/src/lib.rs\u0000")).toBe(true);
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
    await step("D opens the description, Read all of it opens its sections and its fold, and Back returns", async () => {
      canvasElement.querySelector(".rvfiles").focus?.();
      document.activeElement?.blur?.();
      await userEvent.keyboard("d");
      await userEvent.click(await canvas.findByRole("button", { name: /Read all of it/ }));
      await waitFor(() => expect(canvas.getByRole("button", { name: /Back to the diff/ })).toBeVisible());
      await expect(canvas.getByRole("button", { name: "Testing" })).toBeVisible();
      // The time is when GitHub last changed the pull request, not when Priory read it.
      await expect([...canvasElement.querySelectorAll(".ctx")].map((line) => line.textContent)).toContain("#212 from GitHub, last changed there 2 min ago, head a1f3c9e");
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
    await waitFor(() => expect(canvasElement.querySelector('.rvfilestab [aria-busy="true"]')).not.toBeNull());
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
    await userEvent.keyboard("d");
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
    // The head and the totals are the diff's on screen, not the push's.
    await expect(canvasElement.querySelector(".rvchips").textContent).toContain("+64 -13");
    await expect(canvasElement.querySelector(".rvchips").textContent).toContain("a1f3c9e");
    await userEvent.click(show);
    await waitFor(() => expect(reads(server, "/api/tasks/1/files").some((request) => request.path.includes("head=c0ffee42"))).toBe(true));
    await waitFor(() => expect(canvas.queryByRole("button", { name: "Show the new push" })).toBeNull());
  },
};

/** A phone opens on the code; each tab is a sheet over it, and a file picked in Files closes the sheet on that file. */
export const Phone = {
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await step("the code is the first place, with no sheet over it, and the tab bar is hidden", async () => {
      await waitFor(() => expect(diffShown(canvasElement)).toBe(true));
      await expect(canvasElement.querySelector(".rvpanel")).toBeNull();
      await expect(canvasElement.querySelector(".tabbar")).toBeNull();
    });
    await step("Description is a sheet over the code, and a second tap closes it", async () => {
      await tap(canvas.getByRole("button", { name: /^Description/ }));
      await waitFor(() => expect(canvasElement.querySelector(".rvpanel.over").textContent).toContain("Failed invoice emails retry three times"));
      await tap(canvas.getByRole("button", { name: /^Description/ }));
      await waitFor(() => expect(canvasElement.querySelector(".rvpanel")).toBeNull());
    });
    await step("a tap on Files shows the tree, folded by folder, and a tap on a file opens it in the diff", async () => {
      await tap(canvas.getByRole("button", { name: /^Files/ }));
      await waitFor(() => expect(canvasElement.querySelector('[data-path="Cargo.lock"]')).toBeVisible());
      await expect(canvasElement.querySelector('.rvpanel [data-path="crates/mailer/src"]')).not.toBeNull();
      await tap(canvasElement.querySelector('[data-path="crates/mailer/src/lib.rs"]'));
      await waitFor(() => expect(canvasElement.querySelector(".rvpanel")).toBeNull());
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

/** The task's detail answers busy while the person reads: the diff on screen stays. */
export const DetailBusy = {
  parameters: { server: routes({ "GET /api/tasks/1": [TASK, { ...TASK, diff: { state: "busy", reason: "other diffs are being read" } }] }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(rowNames(canvasElement)).toContain("Cargo.lock"));
    server.refresh();
    await waitFor(() => expect(reads(server, "/api/tasks/1").length).toBeGreaterThan(1));
    await wait(300);
    await expect(canvas.queryByText(/There is no diff to review/)).toBeNull();
    await expect(rowNames(canvasElement)).toContain("Cargo.lock");
  },
};

// A file of 9,000 lines, then two of one changed line each.
const LONG = {
  state: "ready", total: 3, cut: false,
  files: [file("a/long.rs", { added: 9000 }), file("b/named.rs", { added: 1, deleted: 1 }), file("c/after.rs", { added: 1, deleted: 1 })],
};
const ONE = [{ old_start: 1, old_lines: 1, new_start: 1, new_lines: 1, header: "", lines: [{ kind: "delete", old: 1, new: null, text: "let a = 1;" }, { kind: "add", old: null, new: 1, text: "let a = 2;" }] }];
const LONG_HUNKS = { "a/long.rs": [{ old_start: 0, old_lines: 0, new_start: 1, new_lines: 9000, header: "", lines: lines(9000, 1) }], "b/named.rs": ONE, "c/after.rs": ONE };
const longHunks = (request) => {
  const path = new URLSearchParams(request.path.split("?")[1]).get("path");
  const page = { state: "ready", path, cut: false, next: null, binary: false, too_large: false, hunks: LONG_HUNKS[path] ?? [] };
  // The long file takes the server a while, so its lines land while the address holds its file in view.
  return path === "a/long.rs" ? wait(1500).then(() => page) : page;
};

/** The address names a file below a long one: it and the file after it draw their lines. */
export const BelowALongFile = {
  args: { href: "/review/1?file=b%2Fnamed.rs" },
  parameters: { server: routes({ "GET /api/tasks/1/files": LONG, "GET /api/tasks/1/diff": longHunks }) },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(drawnLines(sectionOf(canvasElement, "a/long.rs"))).toBeGreaterThan(0), { timeout: 8000 });
    // The address keeps its file in view for 3 s while the long one draws above it.
    await wait(3500);
    await waitFor(() => expect(drawnLines(sectionOf(canvasElement, "b/named.rs"))).toBeGreaterThan(0));
    await waitFor(() => expect(drawnLines(sectionOf(canvasElement, "c/after.rs"))).toBeGreaterThan(0));
  },
};

/** After a scroll, V, ] and the bar act on the file at the top of the diff, and a held V marks once. */
export const KeysOnScreen = {
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(rowNames(canvasElement)).toContain("Cargo.lock"));
    // The files that draw lines have drawn, so no height above the third changes after the scroll.
    for (const path of ["crates/mailer/src/lib.rs", "crates/mailer/src/retry.rs", "docs/<img src=x onerror=alert(1)>.md"]) {
      await waitFor(() => expect(drawnLines(sectionOf(canvasElement, path))).toBeGreaterThan(0), { timeout: 5000 });
    }
    const scroller = canvasElement.querySelector(".rvfiles");
    const third = sectionOf(canvasElement, "docs/<img src=x onerror=alert(1)>.md");
    await waitFor(() => {
      // As a person scrolls: the wheel comes first.
      scroller.dispatchEvent(new WheelEvent("wheel", { deltaY: 100 }));
      scroller.scrollTop += third.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
      expect(canvasElement.querySelector(".rvwhere").textContent).toContain("file 3 of 6");
    });
    scroller.focus();
    await userEvent.keyboard("{v>4}");
    await waitFor(() => expect(viewedKeys()).toHaveLength(1));
    await expect(viewedKeys()[0].startsWith("docs/<img src=x onerror=alert(1)>.md\u0000")).toBe(true);
    await userEvent.keyboard("]");
    await waitFor(() => expect(address.location.search).toContain("file=scripts%2Frun.sh"));
  },
};

// Two names that are not UTF-8 read as one path, and a deleted file has a folder's path.
const TWINS = {
  state: "ready", total: 4, cut: false,
  files: [
    file("bad\uFFFD.txt", { readable: false, old_blob: "a1", new_blob: "b1" }),
    file("bad\uFFFD.txt", { readable: false, old_blob: "a2", new_blob: "b2" }),
    file("tool", { status: "deleted", deleted: 3 }),
    file("tool/run.sh", { status: "added", added: 3 }),
  ],
};

/** Each file draws once, and each row stays one row after a fold and a filter. */
export const SamePaths = {
  parameters: { server: routes({ "GET /api/tasks/1/files": TWINS }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(rowNames(canvasElement)).toEqual(["tool", "tool/run.sh", "bad\uFFFD.txt", "bad\uFFFD.txt", "tool"]));
    await expect([...canvasElement.querySelectorAll(".dfile")].map((one) => one.dataset.file)).toEqual(["file:3", "file:0", "file:1", "file:2"]);
    await userEvent.click(canvasElement.querySelector('[data-key="folder:tool"]'));
    await waitFor(() => expect(rowNames(canvasElement)).toEqual(["tool", "bad\uFFFD.txt", "bad\uFFFD.txt", "tool"]));
    await userEvent.click(canvasElement.querySelector('[data-key="folder:tool"]'));
    await userEvent.type(canvas.getByRole("searchbox", { name: "Filter files" }), "tool");
    await waitFor(() => expect(rowNames(canvasElement)).toEqual(["tool", "tool/run.sh", "tool"]));
  },
};

// A Markdown file whose lines hold the highlighter for good.
const SLOW = { state: "ready", total: 1, cut: false, files: [file("docs/slow.md", { added: 300 })] };
const SLOW_LINE = `a ${"~".repeat(978)}`;
const slowHunks = () => ({ state: "ready", path: "docs/slow.md", cut: false, next: null, binary: false, too_large: false,
  hunks: [{ old_start: 0, old_lines: 0, new_start: 1, new_lines: 300, header: "", lines: Array.from({ length: 300 }, (_, i) => ({ kind: "add", old: null, new: i + 1, text: SLOW_LINE })) }] });

/** The highlighter does not finish a file: past its deadline the file draws without colours, and says so. */
export const SlowColours = {
  parameters: { server: routes({ "GET /api/tasks/1/files": SLOW, "GET /api/tasks/1/diff": slowHunks }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/Colouring this file took too long, so it shows without colours/, {}, { timeout: 20000 });
    await waitFor(() => expect(drawnLines(sectionOf(canvasElement, "docs/slow.md"))).toBeGreaterThan(0));
  },
};

const ORDER = ["crates/mailer/src/lib.rs", "crates/mailer/src/retry.rs", "docs/<img src=x onerror=alert(1)>.md", "scripts/run.sh", "web/public/logo.png", "Cargo.lock"];
const rowOf = (canvas, path) => canvas.querySelector(`[role="treeitem"][data-path="${CSS.escape(path)}"]`);

// A click on each file in the tree, then V away from the tree, marks that file: the last files, which
// cannot reach the top of the diff, too. Then ] walks every file in order and never bounces back.
const lastFiles = (phone) => async ({ canvasElement }) => {
  const canvas = within(canvasElement);
  // Opens the Files sheet unless it is open: a second tap on its tab would close it.
  const files = async () => {
    if (!phone) return;
    const tab = await canvas.findByRole("button", { name: /^Files/ });
    if (tab.getAttribute("aria-pressed") !== "true") await tap(tab);
  };
  await files();
  await waitFor(() => expect(rowOf(canvasElement, "Cargo.lock")).not.toBeNull());
  for (const path of ORDER.slice(2)) {
    await files();
    await (phone ? tap(rowOf(canvasElement, path)) : userEvent.click(rowOf(canvasElement, path)));
    await wait(1500);
    document.activeElement?.blur?.();
    await userEvent.keyboard("v");
    await waitFor(() => expect(viewedKeys()).toHaveLength(1));
    await expect(viewedKeys()[0].split("\u0000")[0]).toBe(path);
    if (!phone) await expect(canvasElement.querySelector(".rvwhere").textContent).toContain(`file ${ORDER.indexOf(path) + 1} of 6`);
    await userEvent.keyboard("v");
    await waitFor(() => expect(viewedKeys()).toHaveLength(0));
  }
  await files();
  await (phone ? tap(rowOf(canvasElement, ORDER[0])) : userEvent.click(rowOf(canvasElement, ORDER[0])));
  document.activeElement?.blur?.();
  for (const path of ORDER.slice(1)) {
    await userEvent.keyboard("]");
    await waitFor(() => expect(new URLSearchParams(address.location.search).get("file")).toBe(path));
    await wait(400);
    await expect(new URLSearchParams(address.location.search).get("file")).toBe(path);
  }
};

/** At 1440 px: a click on each of the last files, then V, marks it, and ] walks to the end. */
export const LastFilesDesk = { globals: { viewport: { value: "desktop" } }, play: lastFiles(false) };

/** At 390 px: the same, with the tree in its own place. */
export const LastFilesPhone = { globals: { viewport: { value: "phone" } }, play: lastFiles(true) };

/** The clone holds a commit GitHub does not show yet: the source line says so. */
export const CloneAhead = {
  parameters: { server: routes({ "GET /api/tasks/1": { ...TASK, diff: { ...DIFF, github: { head: "9b1e07c2", compared: true, differs: ["commit 4f2a9c01d3e7 is in the clone and not on GitHub yet: this is the pushed head 9b1e07c2aa44"] } } } }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/Commit 4f2a9c01d3e7 is in the clone and not on GitHub yet: this is the pushed head 9b1e07c2aa44\. Fetched/);
  },
};

/** The first fetch runs: the page draws its head at once, says so in the diff's place, and shows the diff once it is ready. */
export const FirstFetch = {
  parameters: { server: routes({ "GET /api/tasks/1": [{ ...TASK, diff: { state: "busy", reason: "the first fetch of this repository from GitHub runs since 10:02" } }, TASK] }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Fetching the diff from GitHub. It shows here when it is ready.");
    await expect(canvas.getByRole("link", { name: "Task" })).toHaveAttribute("href", "/tasks/1");
    await expect(canvas.queryByText(/files viewed/)).toBeNull();
    await waitFor(() => expect(rowNames(canvasElement)).toContain("Cargo.lock"), { timeout: 6000 });
  },
};

/** The task reads late: the page says what it loads. */
export const LateTask = {
  parameters: { server: routes({ "GET /api/tasks/1": late(TASK) }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Loading the review of task 1…");
    server.release();
    await waitFor(() => expect(rowNames(canvasElement)).toContain("Cargo.lock"));
  },
};

const lineAt = (section, line) => section?.querySelector("diffs-container")?.shadowRoot?.querySelector(`[data-code] [data-line="${line}"]`);
const inView = (element, root) => {
  const box = element.getBoundingClientRect();
  const frame = root.getBoundingClientRect();
  return box.top >= frame.top && box.bottom <= frame.bottom;
};

/** An address with a line scrolls to it, and a click on a line in another file leaves the scroll where it is. */
export const LineInView = {
  args: { href: "/review/1?file=a%2Flong.rs&line=338" },
  parameters: { server: routes({ "GET /api/tasks/1/files": LONG, "GET /api/tasks/1/diff": longHunks }) },
  play: async ({ canvasElement }) => {
    const long = () => sectionOf(canvasElement, "a/long.rs");
    await waitFor(() => expect(canvasElement.querySelector(".rvfiles")).not.toBeNull());
    const root = canvasElement.querySelector(".rvfiles");
    await waitFor(() => expect(lineAt(long(), 338) && inView(lineAt(long(), 338), root)).toBe(true), { timeout: 8000 });
    // The person opens the next file, scrolls back into the long one and clicks a line there.
    await userEvent.click(rowOf(canvasElement, "b/named.rs"));
    await wait(800);
    root.dispatchEvent(new WheelEvent("wheel", { deltaY: -4000 }));
    root.scrollTop -= 4000;
    await wait(300);
    const before = root.scrollTop;
    const line = await waitFor(() => {
      const shown = [...long().querySelector("diffs-container").shadowRoot.querySelectorAll("[data-code] [data-line]")].find((one) => inView(one, root));
      expect(shown).toBeTruthy();
      return shown;
    });
    line.click();
    await waitFor(() => expect(address.location.search).toContain("file=a%2Flong.rs"));
    await wait(600);
    await expect(Math.abs(root.scrollTop - before)).toBeLessThan(4);
  },
};

// Twelve files of 60 lines: the diff is long enough that a person's scroll moves through it.
const STEPS = Array.from({ length: 12 }, (_, i) => `src/step_${i + 1}.rs`);
const MANY = { state: "ready", total: STEPS.length, cut: false, files: STEPS.map((path) => file(path, { added: 60 })) };
const manyHunks = (request) => {
  const path = new URLSearchParams(request.path.split("?")[1]).get("path");
  return { state: "ready", path, cut: false, next: null, binary: false, too_large: false, hunks: [{ old_start: 0, old_lines: 0, new_start: 1, new_lines: 60, header: "", lines: lines(60, 1) }] };
};
const manyRoutes = routes({ "GET /api/tasks/1/files": MANY, "GET /api/tasks/1/diff": manyHunks });
// The stories over these files read how scrolls and keys move between files, one row a line, as unified
// draws them: a split at 1440 px wraps each of their lines.
const oneRow = () => localStorage.setItem("priory.review.style", "unified");
// Forty files of 8 lines: a fling's last slow pixels still cross from one file to the next.
const SHORTS = Array.from({ length: 40 }, (_, i) => `src/short_${i + 1}.rs`);
const SHORT = { state: "ready", total: SHORTS.length, cut: false, files: SHORTS.map((path) => file(path, { added: 8 })) };
const shortHunks = (request) => {
  const path = new URLSearchParams(request.path.split("?")[1]).get("path");
  return { state: "ready", path, cut: false, next: null, binary: false, too_large: false, hunks: [{ old_start: 0, old_lines: 0, new_start: 1, new_lines: 8, header: "", lines: lines(8, 1) }] };
};
const scrollerOf = (canvas) => canvas.querySelector(".rvfiles, .rvplace:not([hidden])");
// The file the bar names, or on a phone, which has no bar, the file at the top of the diff.
const barPath = (canvas) => {
  const bar = canvas.querySelector(".rvwhere");
  if (bar) return bar.textContent.split(", file ")[0];
  const edge = scrollerOf(canvas).getBoundingClientRect().top + 1;
  return [...canvas.querySelectorAll(".dfile")].find((one) => one.getBoundingClientRect().bottom > edge)?.getAttribute("aria-label");
};
const onScreen = (section, root) => {
  const box = section.getBoundingClientRect();
  const frame = root.getBoundingClientRect();
  return box.bottom > frame.top + 1 && box.top < frame.bottom;
};
// Waits for every file to be listed and the two on screen to draw their lines.
const drawnAll = async (canvas) => {
  await waitFor(() => expect(canvas.querySelectorAll(".dfile")).toHaveLength(STEPS.length));
  for (const path of STEPS.slice(0, 2)) await waitFor(() => expect(drawnLines(sectionOf(canvas, path))).toBeGreaterThan(0), { timeout: 8000 });
  return scrollerOf(canvas);
};
// Once the scroll settles, the file the bar names is on screen, and V marks or unmarks that file.
// A busy machine can stall a smooth scroll and let it move on later: a press during which the
// scroll moved is undone and tried again, so the check reads the bar and V at one place.
const agrees = async (canvas, root) => {
  for (let tries = 0; tries < 3; tries += 1) {
    const seen = [];
    await waitFor(() => {
      seen.push(root.scrollTop);
      expect(seen.length >= 4 && seen.slice(-4).every((one) => one === seen.at(-1))).toBe(true);
    }, { interval: 150, timeout: 8000 });
    // The bar reads the file a frame after the scroll ends: the check waits for the bar and the
    // screen to agree, then holds that file on screen while V marks it.
    let named;
    await waitFor(() => {
      named = barPath(canvas);
      expect(onScreen(sectionOf(canvas, named), root)).toBe(true);
    }, { interval: 50, timeout: 400 });
    const at = root.scrollTop;
    const before = new Set(viewedKeys());
    await pressKey("v");
    const changed = () => {
      const after = new Set(viewedKeys());
      return [...before, ...after].filter((key) => before.has(key) !== after.has(key)).map((key) => key.split("\u0000")[0]);
    };
    await waitFor(() => expect(changed()).toHaveLength(1));
    if (root.scrollTop === at) {
      await expect(changed()).toEqual([named]);
      return named;
    }
    // The scroll moved under the press: the marked file's own Viewed box takes the mark back off.
    const marked = changed()[0];
    sectionOf(canvas, marked).querySelector(".dfviewed input").click();
    await waitFor(() => expect(changed()).toHaveLength(0));
    console.warn(`agrees: the scroll moved during V, which marked ${marked}; trying again`);
  }
  throw new Error("the scroll kept moving under V");
};

// A click on a file's header, after a click on its row chose it, puts the focus in the diff.
const chooseThenHeader = async (canvas, path) => {
  await userEvent.click(rowOf(canvas, path));
  await wait(800);
  await clickAt(sectionOf(canvas, path).querySelector(".dfpath"));
};

/** PageDown 40 times from a chosen file: after every 10, V marks the file the bar names, on screen. */
export const PageDownMany = {
  globals: { viewport: { value: "desktop" } },
  parameters: { server: manyRoutes },
  beforeEach: oneRow,
  play: async ({ canvasElement }) => {
    const root = await drawnAll(canvasElement);
    await chooseThenHeader(canvasElement, STEPS[2]);
    const seen = [];
    for (let press = 1; press <= 40; press += 1) {
      await pressKey("PageDown");
      if (press % 10 === 0) seen.push(await agrees(canvasElement, root));
    }
    // The page moved on from the chosen file and reached the end of the diff.
    await expect(seen[0]).not.toBe(STEPS[2]);
    await expect(seen.at(-1)).toBe(barPath(canvasElement));
  },
};

/** Space and End from a chosen file each leave it behind, and V follows the bar. */
export const SpaceAndEnd = {
  globals: { viewport: { value: "desktop" } },
  parameters: { server: manyRoutes },
  beforeEach: oneRow,
  play: async ({ canvasElement }) => {
    const root = await drawnAll(canvasElement);
    await chooseThenHeader(canvasElement, STEPS[1]);
    await pressKey(" ");
    await pressKey(" ");
    await expect(await agrees(canvasElement, root)).not.toBe(SHORTS[1]);
    await chooseThenHeader(canvasElement, STEPS[2]);
    await pressKey("End");
    const named = await agrees(canvasElement, root);
    await expect(named).not.toBe(STEPS[2]);
    await expect(STEPS.indexOf(named)).toBeGreaterThan(7);
  },
};

/** Focus that moves into a later file, by Tab or a screen reader's scrollIntoView, moves the current file. */
export const FocusAndScrollIntoView = {
  globals: { viewport: { value: "desktop" } },
  parameters: { server: manyRoutes },
  beforeEach: oneRow,
  play: async ({ canvasElement }) => {
    const root = await drawnAll(canvasElement);
    await chooseThenHeader(canvasElement, STEPS[0]);
    // Tab walks the files' Viewed boxes until the focus reaches the seventh file's.
    const box = sectionOf(canvasElement, STEPS[6]).querySelector(".dfviewed input");
    for (let press = 0; press < 40 && document.activeElement !== box; press += 1) await pressKey("Tab");
    await expect(document.activeElement).toBe(box);
    await clickAt(sectionOf(canvasElement, barPath(canvasElement) ?? STEPS[6]).querySelector(".dfpath"));
    await expect(await agrees(canvasElement, root)).not.toBe(STEPS[0]);
    await chooseThenHeader(canvasElement, STEPS[1]);
    sectionOf(canvasElement, STEPS[8]).querySelector(".dfpath").scrollIntoView({ block: "start" });
    await expect(await agrees(canvasElement, root)).toBe(STEPS[8]);
  },
};

// How long the page scrolls on after a finger's swipe of `distance` px in `ms` lifts.
const flingFor = async (root, distance, ms) => {
  await fling(root, distance, ms);
  const lifted = performance.now();
  let last = root.scrollTop;
  let moved = lifted;
  while (performance.now() - moved < 400) {
    await wait(50);
    if (root.scrollTop !== last) moved = performance.now();
    last = root.scrollTop;
  }
  return moved - lifted;
};

/**
 * At 390 px, a finger's fling from a chosen file, which scrolls on after the finger lifts: the
 * current file follows it.
 */
export const FlingOnPhone = {
  globals: { viewport: { value: "phone" } },
  parameters: { server: routes({ "GET /api/tasks/1/files": SHORT, "GET /api/tasks/1/diff": shortHunks }) },
  args: { href: "/review/1?file=src%2Fshort_2.rs" },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(canvasElement.querySelectorAll(".dfile")).toHaveLength(SHORTS.length));
    await waitFor(() => expect(drawnLines(sectionOf(canvasElement, SHORTS[1]))).toBeGreaterThan(0), { timeout: 8000 });
    const root = scrollerOf(canvasElement);
    // The address's align has ended, so only the finger moves the diff.
    await wait(3500);
    const from = root.scrollTop;
    // A swipe's momentum varies with the machine's load: the story swipes again, faster, until one
    // scrolls on for over 1 s. A busy machine may give none, and the swipes still move the diff.
    let lasted = 0;
    for (const [distance, ms] of [[600, 100], [400, 80], [700, 100], [600, 80], [800, 120]]) {
      if (lasted > 1000) break;
      lasted = await flingFor(root, distance, ms);
    }
    await expect(root.scrollTop).toBeGreaterThan(from + 300);
    await expect(await agrees(canvasElement, root)).not.toBe(SHORTS[1]);
  },
};

/** A click on a row, then a wheel away: V and ] in the tree act on the file the bar names, also after an arrow. */
export const TreeThenWheel = {
  globals: { viewport: { value: "desktop" } },
  parameters: { server: manyRoutes },
  beforeEach: oneRow,
  play: async ({ canvasElement }) => {
    const root = await drawnAll(canvasElement);
    await userEvent.click(rowOf(canvasElement, STEPS[2]));
    await wait(800);
    await wheelOver(root, 1600);
    await expect(document.activeElement.closest(".ftlist")).not.toBeNull();
    const named = await agrees(canvasElement, root);
    await expect(named).not.toBe(STEPS[2]);
    await pressKey("]");
    await waitFor(() => expect(new URLSearchParams(address.location.search).get("file")).toBe(STEPS[STEPS.indexOf(named) + 1]));
    // Arrows that move the tree's row leave V on the file the bar names.
    await pressKey("ArrowDown");
    await expect(await agrees(canvasElement, root)).toBe(barPath(canvasElement));
  },
};

/** A wheel, then a click on the last file within 0.5 s: the clicked file is the current one. */
export const WheelThenLastFile = {
  globals: { viewport: { value: "desktop" } },
  parameters: { server: manyRoutes },
  beforeEach: oneRow,
  play: async ({ canvasElement }) => {
    const root = await drawnAll(canvasElement);
    // The click lands while the wheel's smooth scroll still moves the diff.
    const from = root.scrollTop;
    await wheelOver(root, 2400);
    await waitFor(() => expect(root.scrollTop).not.toBe(from), { interval: 5 });
    await userEvent.click(rowOf(canvasElement, STEPS.at(-1)));
    document.activeElement?.blur?.();
    await expect(await agrees(canvasElement, root)).toBe(STEPS.at(-1));
  },
};

// A file of 3,000 lines that the server sends in pages of 2,000.
const PAGED = { state: "ready", total: 1, cut: false, files: [file("a/paged.rs", { added: 3000 })] };
const pagedHunks = (request) => {
  const query = new URLSearchParams(request.path.split("?")[1]);
  const second = query.get("from") === "2000";
  const [from, count] = second ? [2001, 1000] : [1, 2000];
  return { state: "ready", path: query.get("path"), cut: false, next: second ? null : 2000, binary: false, too_large: false, hunks: [{ old_start: 0, old_lines: 0, new_start: from, new_lines: count, header: "", lines: lines(count, from) }] };
};

/** The address names a line past the first 2,000: the page says that it is not drawn, until read on. */
export const LinePastThePage = {
  args: { href: "/review/1?file=a%2Fpaged.rs&line=2500" },
  parameters: { server: routes({ "GET /api/tasks/1/files": PAGED, "GET /api/tasks/1/diff": pagedHunks }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/Line 2500 is past the lines drawn: read on to reach it\./, {}, { timeout: 8000 });
    await userEvent.click(canvas.getByRole("button", { name: "Read on: the next 2,000 lines" }));
    await waitFor(() => expect(canvas.queryByText(/Line 2500 is past the lines drawn/)).toBeNull());
  },
};

/** GitHub could not be read and the clone is ahead: the source line says both. */
export const CloneAheadAndFailed = {
  parameters: { server: routes({ "GET /api/tasks/1": { ...TASK, diff: { ...DIFF, fetched: { ...DIFF.fetched, error: "gh timed out after 10 s" }, github: { head: "9b1e07c2", compared: true, differs: ["commit 4f2a9c01d3e7 is in the clone and not on GitHub yet"] } } } }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/GitHub could not be read: gh timed out after 10 s\. Commit 4f2a9c01d3e7 is in the clone and not on GitHub yet\. Fetched/);
  },
};

const diffShown = (canvas) => {
  const place = scrollerOf(canvas);
  return Boolean(place && !place.hidden && place.querySelector(".dfile") && place.getBoundingClientRect().height > 0);
};

/** At 390 px, an address that names the description opens its sheet; Close and Escape each give the code back. */
export const PhoneToTheDiff = {
  globals: { viewport: { value: "phone" } },
  args: { href: "/review/1?place=description" },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(canvasElement.querySelector(".rvpanel.over")).not.toBeNull());
    await tap(canvas.getByRole("button", { name: "Close the panel" }));
    await waitFor(() => expect(new URLSearchParams(address.location.search).get("place")).toBe("diff"));
    await waitFor(() => expect(diffShown(canvasElement)).toBe(true));
    await tap(canvas.getByRole("button", { name: /^Description/ }));
    await waitFor(() => expect(canvas.getByRole("button", { name: /^Description/ })).toHaveAttribute("aria-pressed", "true"));
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(canvasElement.querySelector(".rvpanel")).toBeNull());
    await waitFor(() => expect(diffShown(canvasElement)).toBe(true));
  },
};

// A click on a row, then arrows in the tree and `then`: V marks the file the bar names, never the row.
const arrowsThen = (then) => async ({ canvasElement }) => {
  const root = await drawnAll(canvasElement);
  await userEvent.click(rowOf(canvasElement, STEPS[5]));
  await wait(800);
  for (let press = 0; press < 3; press += 1) await pressKey("ArrowDown");
  await expect(document.activeElement.dataset.path).toBe(STEPS[8]);
  await then(root);
  await expect(document.activeElement.closest(".ftlist")).not.toBeNull();
  await expect(await agrees(canvasElement, root)).toBe(barPath(canvasElement));
};

/** Arrows in the tree after a click on a row, then a wait: V marks the bar's file, not the focused row. */
export const TreeArrowsThenWait = {
  globals: { viewport: { value: "desktop" } },
  parameters: { server: manyRoutes },
  beforeEach: oneRow,
  play: async (context) => {
    await arrowsThen(() => wait(1500))(context);
    await expect(barPath(context.canvasElement)).toBe(STEPS[5]);
    await expect(viewedKeys().map((one) => one.split("\u0000")[0])).toEqual([STEPS[5]]);
  },
};

/** Arrows in the tree, then a 2 px scroll of the diff: V still marks the bar's file. */
export const TreeArrowsThenScroll = {
  globals: { viewport: { value: "desktop" } },
  parameters: { server: manyRoutes },
  beforeEach: oneRow,
  play: arrowsThen(async (root) => {
    root.scrollTop += 2;
    await wait(300);
  }),
};

/** At 390 px, a tap in Files, then a scroll on in the diff: Files shows the bar's file as current, not the tapped one. */
export const PhoneFilesFollow = {
  globals: { viewport: { value: "phone" } },
  parameters: { server: manyRoutes },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await tap(await canvas.findByRole("button", { name: /^Files/ }));
    await waitFor(() => expect(rowOf(canvasElement, STEPS[1])).not.toBeNull());
    await tap(rowOf(canvasElement, STEPS[1]));
    await waitFor(() => expect(diffShown(canvasElement)).toBe(true));
    await wait(800);
    const root = scrollerOf(canvasElement);
    root.scrollTop += 3000;
    await wait(500);
    const shown = barPath(canvasElement);
    await expect(shown).not.toBe(STEPS[1]);
    await tap(canvas.getByRole("button", { name: /^Files/ }));
    await waitFor(() => expect(canvasElement.querySelector('[role="treeitem"][aria-current="true"]')?.dataset.path).toBe(shown));
  },
};
