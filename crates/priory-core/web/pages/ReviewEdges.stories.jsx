import { expect, userEvent, waitFor, within } from "storybook/test";
import { pressKey, tap } from "../.storybook/hands.js";
import { history as address } from "../router.js";
import { fail, late } from "../.storybook/server.js";
import { ago, ASK, DRAFTS, file, FILES, Following, forget, keepTab, HEAD, hunks, pickByKeys, REVIEW, routes, TASK, wait } from "./ReviewFixtures.jsx";

// Faults that reviews of the review page found: words a person could lose, words that misled, and
// the end on a small phone.
const WRITING = "priory.review.writing.acme/shop#212";
const SUMMARY = "priory.review.summary.1.acme/shop#212";
const BOX = (path, line, text) => ({ kind: "line", key: null, path, range: { side: "RIGHT", first: line, last: line, quote: "x" }, head: HEAD, text, edit: null });
// What another tab of the same review writes: the browser tells this tab with a storage event.
const otherTab = (key, value) => {
  const text = value == null ? null : JSON.stringify(value);
  if (text == null) localStorage.removeItem(key);
  else localStorage.setItem(key, text);
  dispatchEvent(new StorageEvent("storage", { key, newValue: text, storageArea: localStorage }));
};
const DONE = { agent: { prompt: null, unheard: null }, github: { state: "none", url: null, why: null, tries: 0, next_try: null, login: "sam-acme" } };

export default {
  title: "Review edges",
  render: ({ href, id = 1 }) => <Following href={href} id={id} />,
  args: { href: "/review/1?file=crates%2Fmailer%2Fsrc%2Fretry.rs" },
  globals: { viewport: { value: "desktop" } },
  parameters: { layout: "fullscreen", server: routes() },
  beforeEach: () => {
    forget();
    keepTab("files");
    return forget;
  },
};

/** Esc closes an empty box; a box with words closes with "Bring it back", which returns the words. */
export const EscTakesBack = {
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await pickByKeys(canvasElement);
    await step("an empty box closes, with nothing to bring back", async () => {
      await pressKey("c");
      await canvas.findByRole("textbox", { name: "Comment on lines 10 to 11" });
      await pressKey("Escape");
      await waitFor(() => expect(canvas.queryByRole("group", { name: /Comment on lines/ })).toBeNull());
      await expect(canvas.queryByRole("button", { name: "Bring it back" })).toBeNull();
    });
    await step("a box with words closes, and Bring it back returns them", async () => {
      await pressKey("c");
      await userEvent.type(await canvas.findByRole("textbox", { name: "Comment on lines 10 to 11" }), "The cap should come from config, as the delays do.");
      await pressKey("Escape");
      await waitFor(() => expect(canvas.queryByRole("group", { name: /Comment on lines/ })).toBeNull());
      await expect(canvas.getByText("Comment closed.")).toBeVisible();
      await userEvent.click(canvas.getByRole("button", { name: "Bring it back" }));
      const field = await canvas.findByRole("textbox", { name: "Comment on lines 10 to 11" });
      await expect(field).toHaveValue("The cap should come from config, as the delays do.");
      await waitFor(() => expect(field).toHaveFocus());
      await expect(canvas.queryByText("Comment closed.")).toBeNull();
    });
  },
};

/** Words another tab of the same review keeps show here, so neither tab writes over the other's. */
export const OtherTabWords = {
  beforeEach: () => localStorage.setItem(WRITING, JSON.stringify(BOX("crates/mailer/src/retry.rs", 10, "Half"))),
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await step("the comment being written", async () => {
      await canvas.findByRole("textbox", { name: "Comment on line 10" }, { timeout: 8000 });
      otherTab(WRITING, BOX("crates/mailer/src/retry.rs", 10, "Half, and the rest from the other tab"));
      await waitFor(() => expect(canvas.getByRole("textbox", { name: "Comment on line 10" })).toHaveValue("Half, and the rest from the other tab"));
      await userEvent.type(canvas.getByRole("textbox", { name: "Comment on line 10" }), ".");
      await expect(JSON.parse(localStorage.getItem(WRITING)).text).toBe("Half, and the rest from the other tab.");
    });
    await step("the end's summary", async () => {
      await pressKey("Escape");
      await pressKey("a");
      await canvas.findByText("What your answer sends");
      otherTab(SUMMARY, "Written in the other tab.");
      await waitFor(() => expect(canvas.getByRole("textbox", { name: /Summary/ })).toHaveValue("Written in the other tab."));
    });
  },
};

const LOCK = file("Cargo.lock", { added: 1, deleted: 1 });
const LOCK_HUNKS = [{ old_start: 2, old_lines: 1, new_start: 2, new_lines: 1, header: "", lines: [{ kind: "delete", old: 2, new: null, text: 'version = "0.1.0"' }, { kind: "add", old: null, new: 2, text: 'version = "0.2.0"' }] }];
/** A box restored on a generated file shows with its lines, not behind "Show its changed lines". */
export const BoxOnGeneratedFile = {
  args: { href: "/review/1?file=Cargo.lock" },
  parameters: {
    server: routes({
      "GET /api/tasks/1/files": { ...FILES, total: 3, files: [...FILES.files, LOCK] },
      "GET /api/tasks/1/diff": (request) => (new URLSearchParams(request.path.split("?")[1]).get("path") === "Cargo.lock" ? { state: "ready", path: "Cargo.lock", cut: false, next: null, binary: false, too_large: false, hunks: LOCK_HUNKS } : hunks(request)),
    }),
  },
  beforeEach: () => localStorage.setItem(WRITING, JSON.stringify(BOX("Cargo.lock", 2, "Why this bump?"))),
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(canvas.getByRole("textbox", { name: "Comment on line 2" })).toBeVisible(), { timeout: 8000 });
    await expect(canvas.getByRole("textbox", { name: "Comment on line 2" })).toHaveValue("Why this bump?");
    await expect(canvas.queryByRole("button", { name: "Show its 2 changed lines" })).toBeNull();
  },
};

/** An undo whose reply drops while the send is still in flight never says "Undone" on its own. */
export const UndoWhileSending = {
  parameters: { server: routes({ "POST /api/tasks/1/review": late({ ok: "held" }), "DELETE /api/tasks/1/review/*": fail(0) }) },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement, server }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("button", { name: /^Send back with/ }, { timeout: 8000 });
    await wait(700);
    await userEvent.click(canvas.getByRole("button", { name: /^Send back with/ }));
    await userEvent.click(await canvas.findByRole("button", { name: /Undo/ }));
    await waitFor(() => expect(server.sent.filter((request) => request.method === "DELETE")).toHaveLength(1));
    await canvas.findByText(/Not confirmed/);
    await wait(500);
    await expect(canvas.queryByText(/Undone/)).toBeNull();
    server.release();
  },
};

const PINS = [...DRAFTS, { id: 5, kind: "shot", head: HEAD, body: "The toggle is cut off.", at: ago(2), evidence: 33, x: 0.3, y: 0.2 }];
const LONG_ASK = { ...ASK, options: ["Send back for a second pass", "Merge", "Close the pull request"], question: "Merge pull request #212, or send it back for a second pass?" };
const phoneEnd = {
  parameters: {
    server: routes({
      "GET /api/tasks/1": { ...TASK, asks: [LONG_ASK] },
      "GET /api/tasks/1/review": { ...REVIEW, drafts: PINS, waits: { ...REVIEW.waits, question: LONG_ASK.question } },
      "POST /api/tasks/1/review": late({ ok: "held" }),
    }),
  },
  args: { href: "/review/1?file=crates%2Fmailer%2Fsrc%2Fretry.rs" },
  play: async ({ canvasElement, step, server }) => {
    const canvas = within(canvasElement);
    await step("a tap on Drafts opens the end, which shows the question it answers", async () => {
      await tap(await canvas.findByRole("button", { name: "Drafts, 5" }, { timeout: 8000 }));
      await canvas.findByText("What your answer sends");
      await expect(within(canvasElement.querySelector(".rvend")).getByText(LONG_ASK.question)).toBeVisible();
    });
    await step("each pin keeps the number its picture shows", async () => {
      const rows = [...canvasElement.querySelectorAll(".rvend .outrow")].map((row) => row.textContent);
      await expect(rows.filter((row) => /pin 1/.test(row))).toHaveLength(2);
      await expect(rows.some((row) => /pin 2/.test(row))).toBe(false);
    });
    await step("no option clips its words", async () => {
      for (const option of canvasElement.querySelectorAll(".rvendacts .opt")) await expect(option.scrollHeight).toBeLessThanOrEqual(option.clientHeight + 1);
    });
    await step("the undo strip covers no row of the foot", async () => {
      await wait(700);
      await tap(canvas.getByRole("button", { name: /^Send back for a second pass with/ }));
      const strip = (await canvas.findByRole("button", { name: /Undo/ })).closest(".rvundo").getBoundingClientRect();
      const foot = canvasElement.querySelector(".rvendacts").getBoundingClientRect();
      await expect(strip.bottom).toBeLessThanOrEqual(foot.top + 1);
      server.release();
    });
  },
};
/** The end at 390x844. */
export const PhoneEnd = { ...phoneEnd, globals: { viewport: { value: "phone" } } };
/** The end at 360x740. */
export const SmallPhoneEnd = { ...phoneEnd, globals: { viewport: { value: "small" } } };
/** The end at 390x510, the keyboard open. */
export const KeyboardPhoneEnd = { ...phoneEnd, globals: { viewport: { value: "keyboard" } } };

/** A phone's end goes back to the diff, and its back link says so. */
export const PhoneEndBack = {
  globals: { viewport: { value: "phone" } },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("What your answer sends", {}, { timeout: 8000 });
    await expect(canvas.queryByRole("button", { name: "The description" })).toBeNull();
    await tap(canvas.getByRole("button", { name: "The diff" }));
    await waitFor(() => expect(address.location.search).not.toContain("place=send"));
    await waitFor(() => expect(canvasElement.querySelector(".review.places .rvplace:not([hidden]) .dfile")).toBeTruthy());
  },
};

/** A summary goes to GitHub with no comment on code: the end says so. */
export const SummaryOnlyToGitHub = {
  parameters: { server: routes({ "GET /api/tasks/1/review": { ...REVIEW, drafts: DRAFTS.slice(3) } }) },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByText("What your answer sends", {}, { timeout: 8000 });
    await expect(canvas.queryByText(/To GitHub/)).toBeNull();
    await userEvent.click(canvas.getByRole("button", { name: "Add a summary" }));
    await userEvent.type(canvas.getByRole("textbox", { name: /Summary/ }), "The badge needs more contrast.");
    await canvas.findByText("To GitHub: one review with its summary");
  },
};

/** A summary-only review GitHub refused posts again, and has no comment to copy. */
export const SummaryOnlyNotPosted = {
  parameters: {
    server: routes({
      "GET /api/tasks/1/review": { ...REVIEW, drafts: [], waits: null, sent: [{ call: "c-2", outcome: "applied", ended: ago(1), summary: "The badge needs more contrast.", ask: null, why: null, comments: DRAFTS.slice(3), ...DONE, github: { state: "failed", url: null, why: "403, the token cannot write to pull requests of acme/shop", tries: 3, next_try: null, login: "sam-acme" } }] },
    }),
  },
  args: { href: "/review/1?place=send" },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await canvas.findByRole("button", { name: "Post the review again" }, { timeout: 8000 });
    await expect(canvas.queryByRole("button", { name: /^Copy/ })).toBeNull();
  },
};
