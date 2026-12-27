import { useLayoutEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { middle, pressKey, tap } from "../.storybook/hands.js";
import { fail, late } from "../.storybook/server.js";
import { history as address } from "../router.js";
import { ReviewPage } from "./Review.jsx";

// The review page's comments over a story's server: a task with two files, two screenshots and an
// open ask whose Merge runs a command, and the person's drafts on it. Writes are late, fail, or
// answer out of order in the stories that say so.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const soon = (ms) => new Date(Date.now() + ms).toISOString();
const HEAD = "a1f3c9e5";
const PR = { repo: "acme/shop", number: 212, url: "https://github.com/acme/shop/pull/212", title: "Retry failed invoice emails with backoff", state: "open", checks: [{ name: "test", conclusion: "success" }] };
const DIFF = { state: "ready", source: "pull_request", fetched: { at: ago(2), age_s: 120, error: null }, onto: "main", base: "b1b1b1b1", head: HEAD, github: { head: HEAD, compared: true, differs: [] }, files: 2, added: 26, deleted: 1, binary: 0 };
const shotItem = (id, caption, more) => ({ id, run: 7, kind: "image", caption, commit_sha: HEAD, bytes: 1000, sha256: "0", created: ago(30), approved: false, viewport: { width: 390, height: 600 }, scheme: "light", before: null, ...more });
const ASK = { id: 9, task: 1, state: "open", revision: 2, question: "Merge pull request #212?", options: ["Send back", "Merge"], recommendation: "Merge", command: { argv: ["gh", "pr", "merge", "212"], runs: ["Merge"] } };
const TASK = {
  id: 1, key: "ENG-212", step: "approve-pr", state: "asleep", repo: "acme/shop", workflow: "implement", pull_request: PR, pull_requests: [PR], own_pull_request: PR, diff: DIFF, asks: [ASK],
  results: [{ run: 7, step: "implement", outcome: "done", attachments: [shotItem(31, "order page, main", { commit_sha: "9d02b1c0" }), shotItem(32, "order page", { before: 31 }), shotItem(33, "settings page")] }],
};
const file = (path, more) => ({ path, old_path: null, readable: true, status: "modified", similarity: null, old_mode: "100644", new_mode: "100644", old_blob: `o-${path}`, new_blob: `n-${path}`, added: 0, deleted: 0, binary: false, ...more });
const FILES = { state: "ready", total: 2, cut: false, files: [file("crates/mailer/src/retry.rs", { status: "added", old_blob: null, added: 24 }), file("crates/mailer/src/lib.rs", { added: 2, deleted: 1 })] };
const RETRY = Array.from({ length: 24 }, (_, i) => ({ kind: "add", old: null, new: i + 1, text: i === 9 ? "    pub const MAX_ATTEMPTS: u8 = 3;" : `    let delay_${i} = Duration::from_secs(${i * 5});` }));
const HUNKS = {
  "crates/mailer/src/retry.rs": [{ old_start: 0, old_lines: 0, new_start: 1, new_lines: 24, header: "", lines: RETRY }],
  "crates/mailer/src/lib.rs": [{ old_start: 10, old_lines: 3, new_start: 10, new_lines: 4, header: "pub mod mailer;", lines: [
    { kind: "context", old: 10, new: 10, text: "pub mod queue;" },
    { kind: "delete", old: 11, new: null, text: "pub mod send;" },
    { kind: "add", old: null, new: 11, text: "pub mod retry;" },
    { kind: "add", old: null, new: 12, text: "pub mod send;" },
    { kind: "context", old: 12, new: 13, text: "pub mod worker;" },
  ] }],
};
const hunks = (request) => {
  const path = new URLSearchParams(request.path.split("?")[1]).get("path");
  return { state: "ready", path, cut: false, next: null, binary: false, too_large: false, hunks: HUNKS[path] ?? [] };
};
const line = (id, path, first, last, body, more) => ({ id, kind: "line", head: HEAD, body, at: ago(5), path, side: "RIGHT", first, last, quote: "x", place: { state: "same", first, last }, ...more });
const DRAFTS = [
  line(1, "crates/mailer/src/retry.rs", 10, 10, "Read this from config/mailer.toml, as the delays are."),
  line(2, "crates/mailer/src/lib.rs", 11, 12, "Keep send before retry: retry uses it.", { head: "0ld00000", place: { state: "moved", first: 11, last: 12 } }),
  line(3, "crates/mailer/src/lib.rs", 40, 40, "This helper went away; was that meant?", { head: "0ld00000", quote: "fn helper() {}", place: { state: "older", first: null, last: null } }),
  { id: 4, kind: "shot", head: HEAD, body: "Say when the next try is, as a time.", at: ago(3), evidence: 32, x: 0.7, y: 0.45 },
];
const REVIEW = { state: "ready", repo: "acme/shop", pull_request: 212, head: HEAD, diff_reason: null, login: "sam-acme", drafts: DRAFTS, held: null, sent: [], waits: { ask: 9, revision: 2, question: ASK.question, says: "the comments go with your answer to this ask" }, caps: { drafts: 200, text: 4096, review: 60000 } };
// A picture of an order page, drawn as SVG: the story's screenshots.
const picture = (title, tone) => `<svg xmlns="http://www.w3.org/2000/svg" width="390" height="600" viewBox="0 0 390 600"><rect width="390" height="600" fill="#f7f7f5"/><rect width="390" height="44" fill="#26365e"/><text x="16" y="28" font-family="sans-serif" font-size="17" fill="#fff">Acme Shop</text><text x="16" y="92" font-family="sans-serif" font-size="22" font-weight="700" fill="#111">${title}</text><text x="16" y="250" font-family="sans-serif" font-size="15" fill="#111">Invoice email</text><rect x="250" y="232" width="124" height="26" rx="13" fill="${tone}"/></svg>`;
const image = (svg) => () => new Response(new Blob([svg], { type: "image/svg+xml" }), { status: 200 });
const routes = (more = {}, id = "1") => ({
  [`GET /api/tasks/${id}`]: TASK,
  [`GET /api/tasks/${id}/files`]: FILES,
  [`GET /api/tasks/${id}/diff`]: hunks,
  [`GET /api/tasks/${id}/description`]: { repo: "acme/shop", number: 212, title: PR.title, url: PR.url, state: "ready", source: "github", body: "Failed invoice emails retry three times.", cut: false, head: HEAD, at: ago(2) },
  "GET /api/tasks/1/review": REVIEW,
  "GET /api/evidence/31": image(picture("Order 2026-1184", "#f6c6c6")),
  "GET /api/evidence/32": image(picture("Order 2026-1184", "#f6dfa0")),
  "GET /api/evidence/33": image(picture("Settings", "#cfe3cf")),
  "POST /api/tasks/1/review/drafts": { ok: "draft 5 kept on acme/shop#212" },
  ...more,
});

const Following = ({ href, id }) => {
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
  return <Framed href={at}><ReviewPage id={id} /></Framed>;
};

const sectionOf = (canvas, path) => [...canvas.querySelectorAll(".dfile")].find((one) => one.getAttribute("aria-label") === path);
const codeOf = (section) => section?.querySelector("diffs-container")?.shadowRoot?.querySelector("code[data-code]");
const writes = (server, path, method = "POST") => server.sent.filter((request) => request.method === method && request.path.split("?")[0] === path);
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
// Picks line 10 of retry.rs, then line 11 with Shift and the arrow, by keyboard alone.
const pickByKeys = async (canvasElement) => {
  const code = await waitFor(() => {
    const found = codeOf(sectionOf(canvasElement, "crates/mailer/src/retry.rs"));
    expect(found).toBeTruthy();
    return found;
  }, { timeout: 8000 });
  code.focus();
  // Each press waits for the line it moved to, as a person reads the line before the next.
  for (let at = 1; at <= 10; at += 1) {
    await userEvent.keyboard("{ArrowDown}");
    await waitFor(() => expect(address.location.search).toContain(`line=${at}`));
  }
  await userEvent.keyboard("{Shift>}{ArrowDown}{/Shift}");
  await waitFor(() => expect(address.location.search).toContain("line=11"));
};

const forget = () => {
  localStorage.removeItem("priory.review.acme/shop#212");
  localStorage.removeItem("priory.review.writing.acme/shop#212");
  for (const key of Object.keys(localStorage)) if (/^priory\.review\.(summary|answer|carried)\./.test(key)) localStorage.removeItem(key);
};

export default {
  title: "Review comments",
  render: ({ href, id = 1 }) => <Following href={href} id={id} />,
  args: { href: "/review/1?file=crates%2Fmailer%2Fsrc%2Fretry.rs" },
  globals: { viewport: { value: "desktop" } },
  parameters: { layout: "fullscreen", server: routes() },
  // What a story leaves on this device, such as a box it left open, never reaches the next story.
  beforeEach: () => {
    forget();
    return forget;
  },
};

/** Drafts in the diff, in the tree's counts and in one list; a draft whose lines a push took says so. */
export const Drafts = {
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await step("the tree counts the drafts on each file, and on its folder", async () => {
      await waitFor(() => expect(canvasElement.querySelector('[data-path="crates/mailer/src/lib.rs"] .ftdrafts')?.textContent).toBe("2"));
      await expect(canvasElement.querySelector('[data-path="crates/mailer/src/retry.rs"] .ftdrafts').getAttribute("aria-label")).toBe("1 draft");
    });
    await step("each draft shows between its lines, and a moved one says where it came from", async () => {
      await waitFor(() => expect(canvas.getByText("Read this from config/mailer.toml, as the delays are.")).toBeVisible(), { timeout: 8000 });
      await waitFor(() => expect(canvas.getByText(/A push moved it here from lines 11 to 12/)).toBeTruthy(), { timeout: 8000 });
    });
    await step("a draft on lines a push took away sits above the file's lines, with its quote, never on other lines", async () => {
      await waitFor(() => expect(canvas.getByText(/On an older commit/)).toBeTruthy());
      await expect(canvas.getByText("fn helper() {}")).toBeTruthy();
    });
    await step("the list holds every draft, and a draft in it opens its lines", async () => {
      const list = within(canvas.getByRole("region", { name: "Your drafts" }));
      await expect(list.getAllByRole("button")).toHaveLength(4);
      await userEvent.click(list.getByText("Keep send before retry: retry uses it."));
      await waitFor(() => expect(address.location.search).toContain("file=crates%2Fmailer%2Fsrc%2Flib.rs"));
    });
  },
};

/** A pick by keyboard, C, a late save that lands, and the box that keeps its words after a failure. */
export const WriteByKeys = {
  parameters: { server: routes({ "POST /api/tasks/1/review/drafts": [late(fail(500, { error: "the daemon is restarting" })), { ok: "draft 5 kept" }] }) },
  play: async ({ canvasElement, step, server }) => {
    const canvas = within(canvasElement);
    await step("Shift and the arrow pick two lines, and C opens the box below them", async () => {
      await pickByKeys(canvasElement);
      await pressKey("c");
      await waitFor(() => expect(canvas.getByRole("group", { name: "Comment on lines 10 to 11" })).toBeVisible());
    });
    await step("a save that fails keeps the words and says so; Save again sends the same call", async () => {
      await userEvent.type(canvas.getByRole("textbox", { name: "Comment on lines 10 to 11" }), "Name the limit in the config.");
      await userEvent.keyboard("{Control>}{Enter}{/Control}");
      await waitFor(() => expect(writes(server, "/api/tasks/1/review/drafts")).toHaveLength(1));
      await expect(canvas.getByRole("button", { name: /Saving/ })).toBeDisabled();
      server.release();
      await waitFor(() => expect(canvas.getByText(/Not saved: The daemon is restarting. Your words stay here./)).toBeVisible());
      await expect(canvas.getByRole("textbox", { name: "Comment on lines 10 to 11" })).toHaveValue("Name the limit in the config.");
      await userEvent.click(canvas.getByRole("button", { name: /Save again/ }));
      await waitFor(() => expect(canvas.queryByRole("group", { name: "Comment on lines 10 to 11" })).toBeNull());
      const [first, second] = writes(server, "/api/tasks/1/review/drafts");
      await expect(second.body.call).toBe(first.body.call);
      await expect(second.body).toMatchObject({ head: HEAD, path: "crates/mailer/src/retry.rs", side: "RIGHT", first: 10, last: 11, body: "Name the limit in the config." });
      await expect(second.body.quote.split("\n")).toHaveLength(2);
    });
  },
};

/** The library's "+" opens the box by mouse; Esc cancels it, and Edit and Delete act on a draft. */
export const PlusAndEdit = {
  parameters: { server: routes({ "POST /api/tasks/1/review/drafts/1/delete": late({ ok: "draft 1 deleted" }) }) },
  play: async ({ canvasElement, step, server }) => {
    const canvas = within(canvasElement);
    await step("the + is a named button, larger than the library's own", async () => {
      await pickByKeys(canvasElement);
      const plus = await waitFor(() => {
        // The library places it at the picked lines once they are drawn.
        const found = sectionOf(canvasElement, "crates/mailer/src/retry.rs").querySelector(".dfplus");
        expect(found?.getBoundingClientRect().width).toBeGreaterThanOrEqual(24);
        return found;
      });
      await expect(plus.getAttribute("aria-label")).toBe("Comment on these lines");
      await userEvent.click(plus);
      await waitFor(() => expect(canvas.getByRole("group", { name: /Comment on lines/ })).toBeVisible());
      await pressKey("Escape");
      await waitFor(() => expect(canvas.queryByRole("group", { name: /Comment on lines/ })).toBeNull());
    });
    await step("Edit opens the draft's words in the box; Delete waits on its reply and says it is deleting", async () => {
      // The card in the diff, not the line in the list of drafts.
      const card = await waitFor(() => canvas.getAllByText("Read this from config/mailer.toml, as the delays are.").map((text) => text.closest(".draft")).find(Boolean), { timeout: 8000 });
      await userEvent.click(within(card).getByRole("button", { name: "Delete" }));
      await waitFor(() => expect(within(card).getByRole("button", { name: "Deleting" })).toBeDisabled());
      server.release();
      await waitFor(() => expect(writes(server, "/api/tasks/1/review/drafts/1/delete")).toHaveLength(1));
    });
  },
};

/** The end lists what goes where, and one tap sends the comments with the answer under 5 s of undo. */
export const SendAndUndo = {
  parameters: { server: routes({ "POST /api/tasks/1/review": { ok: "held" }, "DELETE /api/tasks/1/review/*": { ok: "undone" } }) },
  play: async ({ canvasElement, step, server }) => {
    const canvas = within(canvasElement);
    await step("A opens the end: GitHub gets the comments on code as sam-acme, the agent gets the note too", async () => {
      await canvas.findByText("Read this from config/mailer.toml, as the delays are.", {}, { timeout: 8000 });
      await pressKey("a");
      await waitFor(() => expect(canvas.getByText("What your answer sends")).toBeVisible());
      await expect(canvas.getByText(/To GitHub: one review with 3 comments/)).toBeVisible();
      await expect(canvas.getByText(/posted as sam-acme/)).toBeVisible();
      await expect(canvas.getByText(/this note, for the agent only/)).toBeVisible();
    });
    await step("one tap on Send back sends the drafts, the summary and the answer, held for undo", async () => {
      await userEvent.click(canvas.getByRole("button", { name: "Add a summary" }));
      await userEvent.type(canvas.getByRole("textbox", { name: /Summary/ }), "Two small things.");
      await wait(700);
      await userEvent.click(canvas.getByRole("button", { name: /^Send back with 3 comments and 1 note/ }));
      await waitFor(() => expect(writes(server, "/api/tasks/1/review")).toHaveLength(1));
      const [sent] = writes(server, "/api/tasks/1/review");
      await expect(sent.body).toMatchObject({ head: HEAD, drafts: [1, 2, 3, 4], summary: "Two small things.", hold_ms: 5000, answer: { ask: 9, revision: 2, option: "Send back", run: false } });
      await waitFor(() => expect(canvas.getByRole("button", { name: /Undo/ })).toBeVisible());
    });
    await step("Z undoes the comments and the answer together, by the send's call", async () => {
      await pressKey("z");
      const [sent] = writes(server, "/api/tasks/1/review");
      await waitFor(() => expect(writes(server, `/api/tasks/1/review/${sent.body.call}`, "DELETE")).toHaveLength(1));
      await waitFor(() => expect(canvas.getByText(/Undone: your answer and your 3 comments and 1 note, back as they were/)).toBeVisible());
    });
  },
};

/** An answer that runs a command takes two taps and no hold, and no key on the diff answers. */
export const MergeTakesTwoTaps = {
  parameters: { server: routes({ "POST /api/tasks/1/review": { ok: "sent" } }) },
  play: async ({ canvasElement, step, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("Read this from config/mailer.toml, as the delays are.", {}, { timeout: 8000 });
    await step("the keys 1 and 2 on the diff answer nothing", async () => {
      await pressKey("1");
      await pressKey("2");
      await wait(300);
      await expect(writes(server, "/api/tasks/1/review")).toHaveLength(0);
    });
    await step("the first tap arms Merge; the second sends it at once, with no hold", async () => {
      await userEvent.click(canvas.getByRole("button", { name: /^Answer/ }));
      const merge = await canvas.findByRole("button", { name: /^Merge with/ });
      await expect(merge.textContent).toContain("It cannot be undone");
      // New options take no tap for their first 600 ms.
      await wait(700);
      await userEvent.click(merge);
      await waitFor(() => expect(canvas.getByRole("button", { name: /^Tap again: Merge/ })).toBeVisible());
      await expect(writes(server, "/api/tasks/1/review")).toHaveLength(0);
      await wait(300);
      await userEvent.click(canvas.getByRole("button", { name: /^Tap again: Merge/ }));
      await waitFor(() => expect(writes(server, "/api/tasks/1/review")).toHaveLength(1));
      const [sent] = writes(server, "/api/tasks/1/review");
      await expect(sent.body.hold_ms).toBeUndefined();
      await expect(sent.body.answer).toMatchObject({ option: "Merge", run: true });
    });
  },
};

/** A review whose copy GitHub refused says so, keeps the comments, and posts again. */
export const PostFailed = {
  parameters: {
    server: routes({
      "GET /api/tasks/1/review": { ...REVIEW, drafts: [], waits: null, sent: [{ call: "c-1", outcome: "applied", ended: ago(1), summary: "", ask: 9, why: null, agent: { prompt: 104, unheard: null }, comments: DRAFTS.slice(0, 2), github: { state: "failed", url: null, why: "403, the token cannot write to pull requests of acme/shop", tries: 3, next_try: null, login: "sam-acme" } }] },
      "POST /api/tasks/1/review/c-1/retry": [fail(503, { error: "no daemon" }), { ok: "posting" }],
    }),
  },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, step, server }) => {
    const canvas = within(canvasElement);
    await step("the agent has the comments, GitHub does not, and why", async () => {
      await canvas.findByText("The agent has your answer. GitHub does not have the review.");
      await expect(canvas.getByText(/GitHub refused the review as sam-acme: 403, the token cannot write/)).toBeVisible();
      await expect(canvas.getByText("Delivered to the agent")).toBeVisible();
    });
    await step("a retry that fails says so; the next one goes", async () => {
      await userEvent.click(canvas.getByRole("button", { name: "Post the review again" }));
      await canvas.findByText(/Could not post again: No priory daemon runs/);
      await userEvent.click(canvas.getByRole("button", { name: "Post the review again" }));
      await waitFor(() => expect(writes(server, "/api/tasks/1/review/c-1/retry")).toHaveLength(2));
    });
  },
};

/** Screenshots open large, before and after, with pins; a click or Enter pins a note. */
export const Screenshots = {
  args: { href: "/review/1?place=shots" },
  play: async ({ canvasElement, step, server }) => {
    const canvas = within(canvasElement);
    await step("before and after show side by side, each a named button, with the pin on the after", async () => {
      const after = await canvas.findByRole("button", { name: /^after, 1 of 2, order page, 390 light/ });
      await expect(canvas.getByRole("button", { name: /^before, 1 of 2, order page, main/ })).toBeTruthy();
      await waitFor(() => expect(after.querySelector("img")).toBeTruthy());
      await expect(after.querySelector(".pin").textContent).toBe("1");
      await expect(within(canvasElement.querySelector(".shotnotes")).getByText("Say when the next try is, as a time.")).toBeVisible();
    });
    await step("Enter pins a note at the cross the arrows moved, and the note saves as a draft", async () => {
      const after = canvas.getByRole("button", { name: /^after/ });
      after.focus();
      await pressKey("ArrowRight");
      await pressKey("Enter");
      await userEvent.type(await canvas.findByRole("textbox", { name: "A note on this point" }), "The badge is too pale.");
      await userEvent.click(canvas.getByRole("button", { name: /Save draft/ }));
      await waitFor(() => expect(writes(server, "/api/tasks/1/review/drafts")).toHaveLength(1));
      const [saved] = writes(server, "/api/tasks/1/review/drafts");
      await expect(saved.body).toMatchObject({ evidence: 32, y: 0.5, body: "The badge is too pale." });
      await expect(saved.body.x).toBeCloseTo(0.52);
    });
    await step("] moves to the next screenshot, which has no before", async () => {
      await pressKey("]");
      await canvas.findByRole("button", { name: /^after, 2 of 2, settings page/ });
    });
  },
};

/** On a phone, the box sits under its lines and stays above the keyboard. */
export const PhoneKeyboard = {
  globals: { viewport: { value: "keyboard" } },
  args: { href: "/review/1?file=crates%2Fmailer%2Fsrc%2Fretry.rs&place=diff" },
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await step("a tap on a line, then the +, opens the box under the line", async () => {
      const code = await waitFor(() => {
        const found = codeOf(sectionOf(canvasElement, "crates/mailer/src/retry.rs"));
        expect(found).toBeTruthy();
        return found;
      }, { timeout: 8000 });
      const number = code.closest("[data-diff]")?.querySelector('[data-column-number="12"]') ?? code.parentElement.querySelector('[data-column-number="12"]');
      const line = number ?? code.querySelector('[data-line="12"]');
      // A finger taps what the screen shows: the line scrolls into the room above the keyboard first.
      line.scrollIntoView({ block: "center" });
      await tap(line);
      const plus = await waitFor(() => {
        const found = sectionOf(canvasElement, "crates/mailer/src/retry.rs").querySelector(".dfplus");
        expect(found?.getBoundingClientRect().width).toBeGreaterThan(0);
        return found;
      });
      await tap(plus);
      await waitFor(() => expect(canvas.getByRole("group", { name: /Comment on line/ })).toBeVisible());
    });
    await step("the box and its line show inside the room left above the keyboard", async () => {
      const box = canvas.getByRole("group", { name: /Comment on line/ });
      await waitFor(() => {
        const rect = box.getBoundingClientRect();
        expect(rect.bottom).toBeLessThanOrEqual(innerHeight);
        expect(rect.top).toBeGreaterThan(0);
      });
    });
  },
};

/** A task another runner holds keeps its comments there: the + says so, and nothing is read here. */
export const OtherRunner = {
  args: { href: "/review/laptop:ENG-212?file=crates%2Fmailer%2Fsrc%2Fretry.rs", id: "laptop:ENG-212" },
  parameters: { server: routes({}, "laptop:ENG-212") },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await pickByKeys(canvasElement);
    await pressKey("c");
    await canvas.findByText(/This task runs on runner laptop: its drafts and its diff stay there/);
    // No dead button: the gutter has no "+" here.
    await expect(sectionOf(canvasElement, "crates/mailer/src/retry.rs").querySelector(".dfplus")).toBeNull();
    await expect(server.sent.some((request) => request.path.endsWith("/review"))).toBe(false);
  },
};

/** Offline and a merged pull request each say what a person can do. */
export const OfflineAndMerged = {
  parameters: { server: routes({ "GET /api/tasks/1": { ...TASK, asks: [], own_pull_request: { ...PR, state: "merged" } }, "GET /api/tasks/1/review": { ...REVIEW, waits: null } }) },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/acme\/shop#212 is merged. Comments still reach the agent/);
    globalThis.dispatchEvent(new Event("offline"));
    await canvas.findByText("You are offline. What you write stays in its box: save it once you are back.");
    await expect(canvas.getByRole("button", { name: /^Send 3 comments and 1 note/ })).toBeEnabled();
    globalThis.dispatchEvent(new Event("online"));
    await waitFor(() => expect(canvas.queryByText(/You are offline/)).toBeNull());
  },
};

/** A review in its hold, read after a reload or from another device, keeps its undo here too. */
export const HeldAfterReload = {
  parameters: {
    server: routes({
      "GET /api/tasks/1/review": [{ ...REVIEW, drafts: [], held: { call: "c-9", due: soon(4000), summary: "", ask: 9, comments: DRAFTS.slice(0, 3) } }, { ...REVIEW, held: null }],
      "DELETE /api/tasks/1/review/*": late({ ok: "undone" }),
    }),
  },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/Sending your answer and your 3 comments/);
    await userEvent.click(canvas.getByRole("button", { name: /Undo/ }));
    await waitFor(() => expect(writes(server, "/api/tasks/1/review/c-9", "DELETE")).toHaveLength(1));
    server.release();
    await canvas.findByText(/Undone: your answer and your 3 comments, back as they were/);
  },
};

// Each comment of the end's list lies inside its scrolling box, or the box says how many lie below.
const listShown = (canvasElement) => {
  const box = canvasElement.querySelector(".rvend").getBoundingClientRect();
  return [...canvasElement.querySelectorAll(".rvend .outrow")].filter((row) => row.getBoundingClientRect().bottom <= box.bottom).length;
};

/**
 * The end before a send, at 1440x900: the Files column gives its width, the three comments and the
 * note all show above the options, and the recommended option is drawn as the Desk draws it.
 */
export const End = {
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await step("the whole list fits, with no Files column", async () => {
      await canvas.findByText(/To GitHub: one review with 3 comments/, {}, { timeout: 8000 });
      await expect(canvas.getByText(/posted as sam-acme/)).toBeVisible();
      await expect(canvasElement.querySelector(".rvtree")).not.toBeVisible();
      await waitFor(() => expect(listShown(canvasElement)).toBe(4));
      await expect(canvas.queryByRole("button", { name: /more below/ })).toBeNull();
    });
    await step("the recommended option is marked, as on the Desk", async () => {
      const merge = canvas.getByRole("button", { name: /^Merge with 3 comments and 1 note/ });
      await expect(merge).toHaveClass("rec-opt");
      await expect(merge).toHaveTextContent("Recommended.");
    });
    await step("the summary says where it goes", async () => {
      await expect(canvas.getByText(/GitHub shows it as the review's text, and the agent reads it first/)).toBeVisible();
    });
  },
};

/** "Rebase and resolve conflicts" writes the answer the person still sends, and sends nothing. */
export const EndRebase = {
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, step, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/To GitHub: one review with 3 comments/, {}, { timeout: 8000 });
    await step("Rebase writes the answer and sends nothing", async () => {
      await userEvent.click(canvas.getByRole("button", { name: "Rebase and resolve conflicts" }));
      const field = canvas.getByRole("textbox", { name: /Your answer/ });
      await waitFor(() => expect(field).toHaveFocus());
      await expect(field.value).toMatch(/^Update #212 to the latest base branch and resolve the conflicts/);
      await expect(canvas.getByText(/It goes to the agent only, with the 3 comments and 1 note/)).toBeVisible();
      await expect(writes(server, "/api/tasks/1/review")).toHaveLength(0);
    });
  },
};

/** At 390x510 the list is longer than its box: it says how many lie below, and the options stay in reach. */
export const EndOnSmallPhone = {
  globals: { viewport: { value: "keyboard" } },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/To GitHub: one review with 3 comments/, {}, { timeout: 8000 });
    const more = await canvas.findByRole("button", { name: /more below/ });
    await expect(more).toHaveTextContent(String(4 - listShown(canvasElement)));
    const send = canvas.getByRole("button", { name: /^Send back with 3 comments and 1 note/ });
    await expect(send.getBoundingClientRect().bottom).toBeLessThanOrEqual(innerHeight);
    await userEvent.click(more);
    await waitFor(() => expect(listShown(canvasElement)).toBeGreaterThan(1));
  },
};

// The card of the draft that says `body`, in the diff, not its line in the list of drafts.
const cardOf = (canvas, body) => waitFor(() => {
  const found = canvas.getAllByText(body).map((text) => text.closest(".draft")).find(Boolean);
  expect(found).toBeTruthy();
  return found;
}, { timeout: 8000 });
const DRAFTS_PATH = "/api/tasks/1/review/drafts";
const PUSHED = { ...TASK, diff: { ...DIFF, head: "c0ffee42", github: { ...DIFF.github, head: "c0ffee42" } } };
const DONE = { agent: { prompt: null, unheard: null }, github: { state: "none", url: null, why: null, tries: 0, next_try: null, login: "sam-acme" } };

/** A push shown while a comment is written: the comment saves with the head its lines were picked on. */
export const CommentAfterPush = {
  parameters: { server: routes({ "GET /api/tasks/1": [TASK, PUSHED] }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await pickByKeys(canvasElement);
    await pressKey("c");
    await userEvent.type(await canvas.findByRole("textbox", { name: "Comment on lines 10 to 11" }), "Name the limit.");
    server.refresh();
    await userEvent.click(await canvas.findByRole("button", { name: "Show the new push" }));
    await waitFor(() => expect(canvas.queryByRole("button", { name: "Show the new push" })).toBeNull());
    await userEvent.click(await canvas.findByRole("button", { name: /Save draft/ }, { timeout: 8000 }));
    await waitFor(() => expect(writes(server, DRAFTS_PATH)).toHaveLength(1));
    await expect(writes(server, DRAFTS_PATH)[0].body).toMatchObject({ head: HEAD, first: 10, last: 11, body: "Name the limit." });
  },
};

/** Another box never takes the words of the one being written: the page asks to save or cancel it first. */
export const AnotherBoxKeepsWords = {
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    const said = "Read this from config/mailer.toml, as the delays are.";
    await step("an edit keeps its words when C opens another box", async () => {
      await userEvent.click(within(await cardOf(canvas, said)).getByRole("button", { name: "Edit" }));
      const box = await canvas.findByRole("textbox", { name: /Edit your draft/ });
      await userEvent.type(box, " Soon.");
      await pickByKeys(canvasElement);
      await pressKey("c");
      await canvas.findByText(/Save or cancel the comment you are writing first/);
      await expect(canvas.getByRole("textbox", { name: /Edit your draft/ })).toHaveValue(`${said} Soon.`);
      await expect(canvas.queryByRole("group", { name: "Comment on lines 10 to 11" })).toBeNull();
      await userEvent.click(within(canvas.getByRole("group", { name: /Edit your draft/ })).getByRole("button", { name: "Cancel" }));
    });
    await step("a half-written comment keeps its words when Edit opens a draft", async () => {
      // Lines 10 to 11 are still picked.
      await pressKey("c");
      await userEvent.type(await canvas.findByRole("textbox", { name: "Comment on lines 10 to 11" }), "Half");
      await userEvent.click(within(await cardOf(canvas, said)).getByRole("button", { name: "Edit" }));
      await canvas.findByText(/Save or cancel the comment you are writing first/);
      await expect(canvas.getByRole("textbox", { name: "Comment on lines 10 to 11" })).toHaveValue("Half");
      await expect(canvas.queryByRole("textbox", { name: /Edit your draft/ })).toBeNull();
    });
  },
};

/** The summary and the written answer outlive a visit to the diff, and an Undo brings them back. */
export const EndKeepsWords = {
  parameters: { server: routes({ "POST /api/tasks/1/review": { ok: "held" }, "DELETE /api/tasks/1/review/*": { ok: "undone" } }) },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, step, server }) => {
    const canvas = within(canvasElement);
    const kept = async () => {
      await expect(await canvas.findByRole("textbox", { name: /Summary/ })).toHaveValue("Two small things.");
      await expect(canvas.getByRole("textbox", { name: /Your answer/ })).toHaveValue("Rename the limit.");
    };
    await canvas.findByText(/To GitHub: one review with 3 comments/, {}, { timeout: 8000 });
    await step("a draft opened from the list, then A, finds both as they were", async () => {
      await userEvent.click(canvas.getByRole("button", { name: "Add a summary" }));
      await userEvent.type(canvas.getByRole("textbox", { name: /Summary/ }), "Two small things.");
      await userEvent.click(canvas.getByRole("button", { name: "Write an answer" }));
      await userEvent.type(canvas.getByRole("textbox", { name: /Your answer/ }), "Rename the limit.");
      await userEvent.click(canvas.getByRole("button", { name: "crates/mailer/src/retry.rs line 10" }));
      await waitFor(() => expect(canvas.queryByText(/To GitHub: one review/)).toBeNull());
      await pressKey("a");
      await kept();
    });
    await step("a send, then Undo, finds both as they were", async () => {
      await wait(700);
      await userEvent.click(canvas.getByRole("button", { name: /^Send the answer/ }));
      await waitFor(() => expect(writes(server, "/api/tasks/1/review")).toHaveLength(1));
      await expect(writes(server, "/api/tasks/1/review")[0].body).toMatchObject({ summary: "Two small things.", answer: { text: "Rename the limit." } });
      await userEvent.click(await canvas.findByRole("button", { name: /Undo/ }));
      await canvas.findByText(/Undone/);
      await kept();
    });
  },
};

/** An edit whose draft goes away stays on screen as a new comment, with the draft's head. */
export const EditOutlivesDraft = {
  parameters: { server: routes({ "GET /api/tasks/1/review": [REVIEW, { ...REVIEW, drafts: DRAFTS.slice(1) }] }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    const said = "Read this from config/mailer.toml, as the delays are.";
    await userEvent.click(within(await cardOf(canvas, said)).getByRole("button", { name: "Edit" }));
    await userEvent.type(await canvas.findByRole("textbox", { name: /Edit your draft/ }), " Soon.");
    server.refresh();
    await waitFor(() => expect(canvas.getByRole("textbox", { name: "Comment on line 10" })).toHaveValue(`${said} Soon.`), { timeout: 8000 });
    await userEvent.click(canvas.getByRole("button", { name: /Save draft/ }));
    await waitFor(() => expect(writes(server, DRAFTS_PATH)).toHaveLength(1));
    await expect(writes(server, DRAFTS_PATH)[0].body).toMatchObject({ head: HEAD, path: "crates/mailer/src/retry.rs", first: 10, last: 10, quote: "x", body: `${said} Soon.` });
    await expect(server.sent.some((request) => request.path.endsWith("/delete"))).toBe(false);
  },
};

let edited = false;
/** Words typed while an edit saves stay in the box, which then edits the draft the save made. */
export const EditTypedWhileSaving = {
  parameters: {
    server: routes({
      "GET /api/tasks/1/review": () => (edited ? { ...REVIEW, drafts: [line(5, "crates/mailer/src/retry.rs", 10, 10, "Read this from config/mailer.toml, as the delays are. Soon."), ...DRAFTS.slice(1)] } : REVIEW),
      "POST /api/tasks/1/review/drafts": [late(() => {
        edited = true;
        return { ok: "draft 5 kept on acme/shop#212" };
      }), { ok: "draft 6 kept on acme/shop#212" }],
      "POST /api/tasks/1/review/drafts/*": { ok: "deleted" },
    }),
  },
  play: async ({ canvasElement, server }) => {
    edited = false;
    const canvas = within(canvasElement);
    const said = "Read this from config/mailer.toml, as the delays are.";
    await userEvent.click(within(await cardOf(canvas, said)).getByRole("button", { name: "Edit" }));
    const box = await canvas.findByRole("textbox", { name: /Edit your draft/ });
    await userEvent.type(box, " Soon.");
    await userEvent.keyboard("{Control>}{Enter}{/Control}");
    await waitFor(() => expect(writes(server, DRAFTS_PATH)).toHaveLength(1));
    await userEvent.type(box, " Later.");
    server.release();
    await waitFor(() => expect(writes(server, "/api/tasks/1/review/drafts/1/delete")).toHaveLength(1));
    await waitFor(() => expect(canvas.getAllByText(`${said} Soon.`).length).toBeGreaterThan(0), { timeout: 8000 });
    await expect(canvas.getByRole("textbox", { name: /Edit your draft/ })).toHaveValue(`${said} Soon. Later.`);
    await userEvent.click(canvas.getByRole("button", { name: /Save draft/ }));
    await waitFor(() => expect(writes(server, "/api/tasks/1/review/drafts/5/delete")).toHaveLength(1));
    await expect(writes(server, DRAFTS_PATH)[1].body.body).toBe(`${said} Soon. Later.`);
  },
};

/** A draft that arrives on the same file while the person types keeps the focus in the box. */
export const FocusKept = {
  parameters: { server: routes({ "GET /api/tasks/1/review": [REVIEW, { ...REVIEW, drafts: [...DRAFTS, line(6, "crates/mailer/src/retry.rs", 3, 3, "Why five seconds?")] }] }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await pickByKeys(canvasElement);
    await pressKey("c");
    const box = await canvas.findByRole("textbox", { name: "Comment on lines 10 to 11" });
    await userEvent.type(box, "ab");
    server.refresh();
    await waitFor(() => expect(canvas.getAllByText("Why five seconds?").length).toBeGreaterThan(0), { timeout: 8000 });
    await wait(300);
    await expect(canvas.getByRole("textbox", { name: "Comment on lines 10 to 11" })).toHaveFocus();
    await userEvent.keyboard("a");
    await expect(canvas.getByRole("textbox", { name: "Comment on lines 10 to 11" })).toHaveValue("aba");
    await expect(address.location.search).not.toContain("place=send");
  },
};

/** Options that a new revision redrew take no tap at once, and a change to the drafts disarms Merge. */
export const OptionsGuarded = {
  parameters: {
    server: routes({
      "GET /api/tasks/1": [TASK, { ...TASK, asks: [{ ...ASK, revision: 3, options: ["Delete", "Send back"], recommendation: null }] }],
      "GET /api/tasks/1/review": [REVIEW, { ...REVIEW, waits: { ...REVIEW.waits, revision: 3 } }],
      "POST /api/tasks/1/review": { ok: "held" },
    }),
  },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("button", { name: /^Send back with/ }, { timeout: 8000 });
    await wait(700);
    server.refresh();
    const first = await waitFor(() => {
      const found = canvasElement.querySelector('.rvendacts [data-option="0"]');
      expect(found?.textContent).toMatch(/^Delete/);
      return found;
    });
    await userEvent.click(first);
    await wait(300);
    await expect(writes(server, "/api/tasks/1/review")).toHaveLength(0);
  },
};

/** An armed Merge disarms when a draft arrives from another device: its second tap sends nothing. */
export const MergeDisarms = {
  parameters: {
    server: routes({
      "GET /api/tasks/1/review": [REVIEW, { ...REVIEW, drafts: [...DRAFTS, line(5, "crates/mailer/src/retry.rs", 3, 3, "From the phone.")] }],
      "POST /api/tasks/1/review": { ok: "sent" },
    }),
  },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("button", { name: /^Merge with 3 comments/ }, { timeout: 8000 });
    await wait(700);
    await userEvent.click(canvas.getByRole("button", { name: /^Merge with 3 comments/ }));
    await canvas.findByRole("button", { name: /^Tap again: Merge/ });
    server.refresh();
    await canvas.findByRole("button", { name: /^Merge with 4 comments/ });
    await expect(canvas.queryByRole("button", { name: /^Tap again/ })).toBeNull();
    await expect(writes(server, "/api/tasks/1/review")).toHaveLength(0);
  },
};

/** An undo whose request drops keeps the strip and its Undo, with a note. */
let heldCall = null;
export const UndoDropped = {
  parameters: {
    server: routes({
      "POST /api/tasks/1/review": (request) => {
        heldCall = request.body.call;
        return { ok: "held" };
      },
      // The server still holds the review: the strip stays.
      "GET /api/tasks/1/review": () => (heldCall ? { ...REVIEW, drafts: [], held: { call: heldCall, due: soon(4000), summary: "", ask: 9, comments: DRAFTS.slice(0, 3) } } : REVIEW),
      "DELETE /api/tasks/1/review/*": fail(0),
    }),
  },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    heldCall = null;
    await canvas.findByRole("button", { name: /^Send back with/ }, { timeout: 8000 });
    await wait(700);
    await userEvent.click(canvas.getByRole("button", { name: /^Send back with/ }));
    await userEvent.click(await canvas.findByRole("button", { name: /Undo/ }));
    await waitFor(() => expect(server.sent.filter((request) => request.method === "DELETE")).toHaveLength(1));
    await canvas.findByText(/The connection dropped before Priory confirmed the undo/);
    await expect(canvas.getByRole("button", { name: /Undo/ })).toBeVisible();
  },
};

/** A save that timed out, then a delete, then Save again: the save goes with a new call, so it is stored. */
export const SaveAgainAfterDelete = {
  parameters: { server: routes({ "POST /api/tasks/1/review/drafts": [fail(504), { ok: "draft 6 kept" }], "POST /api/tasks/1/review/drafts/*": { ok: "deleted" } }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await pickByKeys(canvasElement);
    await pressKey("c");
    await userEvent.type(await canvas.findByRole("textbox", { name: "Comment on lines 10 to 11" }), "Name it.");
    await userEvent.keyboard("{Control>}{Enter}{/Control}");
    await canvas.findByText(/Not saved: The connection dropped/);
    await userEvent.click(within(await cardOf(canvas, "Read this from config/mailer.toml, as the delays are.")).getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(writes(server, "/api/tasks/1/review/drafts/1/delete")).toHaveLength(1));
    await userEvent.click(canvas.getByRole("button", { name: /Save again/ }));
    await waitFor(() => expect(writes(server, DRAFTS_PATH)).toHaveLength(2));
    const [first, second] = writes(server, DRAFTS_PATH);
    await expect(second.body.call).not.toBe(first.body.call);
  },
};

let dropped = null;
/** A send whose reply dropped, though the server holds it: the page finds the hold and shows its Undo. */
export const SendDropped = {
  parameters: {
    server: routes({
      "POST /api/tasks/1/review": (request) => {
        dropped = request.body.call;
        return fail(504);
      },
      "GET /api/tasks/1/review": () => (dropped ? { ...REVIEW, drafts: [], held: { call: dropped, due: soon(4000), summary: "", ask: 9, comments: DRAFTS.slice(0, 3) } } : REVIEW),
    }),
  },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement }) => {
    dropped = null;
    const canvas = within(canvasElement);
    await canvas.findByRole("button", { name: /^Send back with/ }, { timeout: 8000 });
    await wait(700);
    await userEvent.click(canvas.getByRole("button", { name: /^Send back with/ }));
    await canvas.findByText(/Sending your answer and your 3 comments/);
    await wait(300);
    await expect(canvas.queryByText(/Your drafts stay here|Not confirmed/)).toBeNull();
  },
};

let refusedCall = null;
/** A held answer the server refused says why once its hold ends. */
export const HeldRefused = {
  parameters: {
    server: routes({
      "POST /api/tasks/1/review": (request) => {
        refusedCall = request.body.call;
        return { ok: "held" };
      },
      "GET /api/tasks/1/review": () => (refusedCall ? { ...REVIEW, sent: [{ call: refusedCall, outcome: "refused", ended: ago(0), summary: "", ask: 9, why: "the ask was answered on the desk", comments: [], ...DONE }] } : REVIEW),
    }),
  },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement }) => {
    refusedCall = null;
    const canvas = within(canvasElement);
    await canvas.findByRole("button", { name: /^Send back with/ }, { timeout: 8000 });
    await wait(700);
    await userEvent.click(canvas.getByRole("button", { name: /^Send back with/ }));
    await canvas.findByText(/Not sent: The ask was answered on the desk/, {}, { timeout: 9000 });
  },
};

/** A review whose post GitHub may have: the heading and the box say the same. */
export const PostUnsure = {
  parameters: {
    server: routes({
      "GET /api/tasks/1/review": { ...REVIEW, drafts: [], waits: null, sent: [{ call: "c-1", outcome: "applied", ended: ago(1), summary: "", ask: 9, why: null, agent: { prompt: 104, unheard: null }, comments: DRAFTS.slice(0, 2), github: { state: "unsure", url: null, why: null, tries: 1, next_try: soon(60000), login: "sam-acme" } }] },
    }),
  },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("The agent has your answer. GitHub may have the review.", {}, { timeout: 8000 });
    await expect(canvas.queryByText(/does not have the review/)).toBeNull();
  },
};

/** An answer written as the agent revises the ask stays, with a note that the question changed. */
export const AnswerOutlivesRevision = {
  parameters: {
    server: routes({
      "GET /api/tasks/1": [TASK, { ...TASK, asks: [{ ...ASK, revision: 3, question: "Merge pull request #212 now?" }] }],
      "GET /api/tasks/1/review": [REVIEW, { ...REVIEW, waits: { ...REVIEW.waits, revision: 3 } }],
    }),
  },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/To GitHub: one review with 3 comments/, {}, { timeout: 8000 });
    await userEvent.click(canvas.getByRole("button", { name: "Write an answer" }));
    await userEvent.type(canvas.getByRole("textbox", { name: /Your answer/ }), "Rename the limit.");
    server.refresh();
    await canvas.findByText(/You wrote this answer for revision 2/);
    await expect(canvas.getByRole("textbox", { name: /Your answer/ })).toHaveValue("Rename the limit.");
  },
};

/** A summary written with no ask open stays when an ask arrives. */
export const SummaryOutlivesAsk = {
  parameters: {
    server: routes({
      "GET /api/tasks/1": [{ ...TASK, asks: [] }, TASK],
      "GET /api/tasks/1/review": [{ ...REVIEW, waits: null }, REVIEW],
    }),
  },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/To GitHub: one review with 3 comments/, {}, { timeout: 8000 });
    await expect(canvas.getByText("What your review sends")).toBeVisible();
    await userEvent.click(canvas.getByRole("button", { name: "Add a summary" }));
    await userEvent.type(canvas.getByRole("textbox", { name: /Summary/ }), "Two small things.");
    server.refresh();
    await canvas.findByText("What your answer sends");
    await expect(canvas.getByRole("textbox", { name: /Summary/ })).toHaveValue("Two small things.");
  },
};

let laterCall = null;
let laterApplied = false;
/** "Answer later" keeps the answer it did not send, and words added to the summary during the hold. */
export const AnswerLaterKeepsWords = {
  parameters: {
    server: routes({
      "POST /api/tasks/1/review": (request) => {
        laterCall = request.body.call;
        return { ok: "held" };
      },
      "GET /api/tasks/1/review": () => (laterApplied ? { ...REVIEW, sent: [{ call: laterCall, outcome: "applied", ended: ago(0), summary: "Two things.", ask: null, why: null, comments: DRAFTS, ...DONE }] } : REVIEW),
    }),
  },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, server }) => {
    laterCall = null;
    laterApplied = false;
    const canvas = within(canvasElement);
    await canvas.findByText(/To GitHub: one review with 3 comments/, {}, { timeout: 8000 });
    await userEvent.click(canvas.getByRole("button", { name: "Add a summary" }));
    await userEvent.type(canvas.getByRole("textbox", { name: /Summary/ }), "Two things.");
    await userEvent.click(canvas.getByRole("button", { name: "Write an answer" }));
    await userEvent.type(canvas.getByRole("textbox", { name: /Your answer/ }), "Rename the limit.");
    await wait(700);
    await userEvent.click(canvas.getByRole("button", { name: /answer later$/ }));
    await waitFor(() => expect(writes(server, "/api/tasks/1/review")).toHaveLength(1));
    await expect(writes(server, "/api/tasks/1/review")[0].body.answer).toBeUndefined();
    await userEvent.type(canvas.getByRole("textbox", { name: /Summary/ }), " And one more.");
    // The hold ends and the review applies.
    laterApplied = true;
    server.refresh();
    await waitFor(() => expect(writes(server, "/api/tasks/1/review")).toHaveLength(1));
    await wait(500);
    await expect(canvas.getByRole("textbox", { name: /Summary/ })).toHaveValue("Two things. And one more.");
    await expect(canvas.getByRole("textbox", { name: /Your answer/ })).toHaveValue("Rename the limit.");
  },
};

/** An edit of a draft on an older commit, whose draft went away, stays on the page above the file's lines. */
export const BoxOffTheDiff = {
  parameters: { server: routes({ "GET /api/tasks/1/review": [REVIEW, { ...REVIEW, drafts: DRAFTS.filter((one) => one.id !== 3) }] }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    const said = "This helper went away; was that meant?";
    await userEvent.click(within(await cardOf(canvas, said)).getByRole("button", { name: "Edit" }));
    await userEvent.type(await canvas.findByRole("textbox", { name: /Edit your draft/ }), " Please say.");
    server.refresh();
    const box = await canvas.findByRole("textbox", { name: "Comment on line 40" }, { timeout: 8000 });
    await expect(box).toHaveValue(`${said} Please say.`);
    await waitFor(() => expect(box.getBoundingClientRect().height).toBeGreaterThan(20));
    await expect(canvas.getByText(/These lines are not in the diff on screen/)).toBeVisible();
  },
};

/** A double tap on "Write an answer" opens the box and sends nothing. */
export const DoubleTapWriteAnswer = {
  parameters: { server: routes({ "POST /api/tasks/1/review": { ok: "held" } }) },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/To GitHub: one review with 3 comments/, {}, { timeout: 8000 });
    await wait(700);
    const point = middle(canvas.getByRole("button", { name: "Write an answer" }));
    await tap(point);
    await tap(point);
    await wait(400);
    await expect(canvas.getByRole("textbox", { name: /Your answer/ })).toBeVisible();
    await expect(writes(server, "/api/tasks/1/review")).toHaveLength(0);
  },
};

let lateState = { call: null, phase: "none" };
/** A send whose reply dropped, whose read failed, then applied: the note says "Not confirmed", then "Sent". */
export const SendAppliedLate = {
  parameters: {
    server: routes({
      "POST /api/tasks/1/review": (request) => {
        lateState = { call: request.body.call, phase: "error" };
        return fail(504);
      },
      "GET /api/tasks/1/review": () => {
        if (lateState.phase === "error") return fail(500, { error: "the daemon is busy" });
        if (lateState.phase === "applied") return { ...REVIEW, drafts: [], sent: [{ call: lateState.call, outcome: "applied", ended: ago(0), summary: "", ask: 9, why: null, comments: DRAFTS, ...DONE }] };
        return REVIEW;
      },
    }),
  },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, server }) => {
    lateState = { call: null, phase: "none" };
    const canvas = within(canvasElement);
    await canvas.findByRole("button", { name: /^Send back with/ }, { timeout: 8000 });
    await wait(700);
    await userEvent.click(canvas.getByRole("button", { name: /^Send back with/ }));
    await canvas.findByText(/Not confirmed/);
    await wait(500);
    await expect(canvas.queryByText(/no record|Your drafts stay here/)).toBeNull();
    lateState.phase = "applied";
    server.refresh();
    await canvas.findByText(/Sent: your answer and your 3 comments/, {}, { timeout: 8000 });
  },
};

/** A box restored after a reload leaves the focus where it was: it takes it only when the person opens it. */
export const RestoredBoxLeavesFocus = {
  beforeEach: () => {
    localStorage.setItem("priory.review.writing.acme/shop#212", JSON.stringify({ kind: "line", key: null, path: "crates/mailer/src/retry.rs", range: { side: "RIGHT", first: 10, last: 10, quote: "x" }, head: HEAD, text: "Half", edit: null }));
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const box = await canvas.findByRole("textbox", { name: "Comment on line 10" }, { timeout: 8000 });
    await waitFor(() => expect(box.isConnected).toBe(true));
    await wait(500);
    await expect(box).not.toHaveFocus();
  },
};

/** An undo whose reply dropped, though the server undid it: once a read shows the review gone, the strip goes. */
export const UndoDroppedButDone = {
  parameters: { server: routes({ "POST /api/tasks/1/review": { ok: "held" }, "DELETE /api/tasks/1/review/*": fail(0) }) },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("button", { name: /^Send back with/ }, { timeout: 8000 });
    await wait(700);
    await userEvent.click(canvas.getByRole("button", { name: /^Send back with/ }));
    await userEvent.click(await canvas.findByRole("button", { name: /Undo/ }));
    await waitFor(() => expect(server.sent.filter((request) => request.method === "DELETE")).toHaveLength(1));
    await canvas.findByText(/Undone: your answer and your 3 comments/);
    await expect(canvas.queryByRole("button", { name: /Undo/ })).toBeNull();
  },
};

/** While a save runs, words typed into its box never enable a second save. */
export const SaveOnce = {
  parameters: { server: routes({ "POST /api/tasks/1/review/drafts": late({ ok: "draft 5 kept on acme/shop#212" }) }) },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await pickByKeys(canvasElement);
    await pressKey("c");
    const box = await canvas.findByRole("textbox", { name: "Comment on lines 10 to 11" });
    await userEvent.type(box, "Name it.");
    await userEvent.keyboard("{Control>}{Enter}{/Control}");
    await waitFor(() => expect(writes(server, DRAFTS_PATH)).toHaveLength(1));
    await userEvent.type(box, " Now.");
    await expect(canvas.getByRole("button", { name: /Saving/ })).toBeDisabled();
    await userEvent.keyboard("{Control>}{Enter}{/Control}");
    await wait(300);
    await expect(writes(server, DRAFTS_PATH)).toHaveLength(1);
    server.release();
    await waitFor(() => expect(canvas.queryByRole("button", { name: /Saving/ })).toBeNull());
  },
};

// The page, with a control outside it that leaves it and comes back, as a person who opens
// another page during the hold and returns later.
const LeaveAndReturn = ({ href, id }) => {
  const [shown, setShown] = useState(true);
  return (
    <>
      <button type="button" onClick={() => setShown((now) => !now)}>{shown ? "Leave the page" : "Come back"}</button>
      {shown ? <Following href={href} id={id} /> : null}
    </>
  );
};

let awayCall = null;
let awayApplied = false;
/** A summary sent while the page was away does not go again with the next review. */
export const SummaryNotSentTwice = {
  render: ({ href, id = 1 }) => <LeaveAndReturn href={href} id={id} />,
  parameters: {
    server: routes({
      "POST /api/tasks/1/review": (request) => {
        awayCall ??= request.body.call;
        return { ok: "held" };
      },
      "GET /api/tasks/1/review": () => (awayApplied ? { ...REVIEW, sent: [{ call: awayCall, outcome: "applied", ended: ago(0), summary: "Two things.", ask: 9, why: null, comments: DRAFTS, ...DONE }] } : REVIEW),
    }),
  },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, server }) => {
    awayCall = null;
    awayApplied = false;
    const canvas = within(canvasElement);
    await canvas.findByText(/To GitHub: one review with 3 comments/, {}, { timeout: 8000 });
    await userEvent.click(canvas.getByRole("button", { name: "Add a summary" }));
    await userEvent.type(canvas.getByRole("textbox", { name: /Summary/ }), "Two things.");
    await wait(700);
    await userEvent.click(canvas.getByRole("button", { name: /^Send back with/ }));
    await waitFor(() => expect(writes(server, "/api/tasks/1/review")).toHaveLength(1));
    await userEvent.click(canvas.getByRole("button", { name: "Leave the page" }));
    // The hold ends and the review applies while the page is away.
    awayApplied = true;
    await userEvent.click(canvas.getByRole("button", { name: "Come back" }));
    await canvas.findByText(/To GitHub: one review with 3 comments/, {}, { timeout: 8000 });
    // The agent asks again: the page reads the review once more.
    server.refresh();
    await waitFor(() => expect(canvas.queryByRole("textbox", { name: /Summary/ })).toBeNull());
    await wait(700);
    await userEvent.click(canvas.getByRole("button", { name: /^Send back with/ }));
    await waitFor(() => expect(writes(server, "/api/tasks/1/review")).toHaveLength(2));
    await expect(writes(server, "/api/tasks/1/review")[1].body).not.toHaveProperty("summary");
  },
};

/** With four comments at 1440x900, a summary out of sight counts in "more below". */
export const SummaryCounted = {
  parameters: { server: routes({ "GET /api/tasks/1/review": { ...REVIEW, drafts: [...DRAFTS, line(5, "crates/mailer/src/retry.rs", 3, 3, "Why five seconds?")] } }) },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText(/To GitHub: one review with 4 comments/, {}, { timeout: 8000 });
    await userEvent.click(canvas.getByRole("button", { name: "Add a summary" }));
    await userEvent.type(canvas.getByRole("textbox", { name: /Summary/ }), "Four small things.");
    const list = canvasElement.querySelector(".rvend");
    list.scrollTop = 0;
    const out = (element) => element.getBoundingClientRect().bottom > list.getBoundingClientRect().bottom - 4;
    await waitFor(() => {
      const summary = canvas.getByRole("textbox", { name: /Summary/ }).closest("label");
      expect(out(summary)).toBe(true);
      const rows = [...list.querySelectorAll(".outrow")].filter(out).length;
      expect(canvas.getByRole("button", { name: /more below/ })).toHaveTextContent(`${rows + 1} more below`);
    });
  },
};

let lookCall = null;
/** While the page looks for a send whose reply dropped, the options and sends stay off. */
export const OffWhileLooking = {
  parameters: {
    server: routes({
      "POST /api/tasks/1/review": (request) => {
        lookCall ??= request.body.call;
        return fail(504);
      },
    }),
  },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, server }) => {
    lookCall = null;
    const canvas = within(canvasElement);
    await canvas.findByRole("button", { name: /^Send back with/ }, { timeout: 8000 });
    await wait(700);
    await userEvent.click(canvas.getByRole("button", { name: /^Merge with/ }));
    await wait(400);
    await userEvent.click(canvas.getByRole("button", { name: /^Tap again: Merge/ }));
    await canvas.findByText(/Not confirmed/);
    await expect(canvas.getByRole("button", { name: /^Merge with/ })).toHaveAttribute("aria-disabled", "true");
    await expect(canvas.getByRole("button", { name: /answer later$/ })).toBeDisabled();
    await wait(700);
    await userEvent.click(canvas.getByRole("button", { name: /^Merge with/ }));
    await wait(400);
    await userEvent.click(canvas.getByRole("button", { name: /^Merge with|^Tap again/ }));
    await wait(300);
    await expect(writes(server, "/api/tasks/1/review")).toHaveLength(1);
  },
};
