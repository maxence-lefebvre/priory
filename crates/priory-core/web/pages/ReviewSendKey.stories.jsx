import { expect, userEvent, waitFor, within } from "storybook/test";
import { clickAt, holdKey, releaseKey } from "../.storybook/hands.js";
import { ASK, forget, Following, keepTab, routes, TASK, wait, writes } from "./ReviewFixtures.jsx";

// Ctrl Enter in the review's written answer presses "Send the answer", with its Undo or its second press.
export default {
  title: "Review send key",
  render: ({ href, id = 1 }) => <Following href={href} id={id} />,
  args: { href: "/review/1?place=send" },
  globals: { viewport: { value: "desktop" } },
  parameters: { layout: "fullscreen" },
  beforeEach: () => {
    forget();
    keepTab("files");
    return forget;
  },
};

async function writeAnswer(canvas, text) {
  await canvas.findByText(/To GitHub: one review with 3 comments/, {}, { timeout: 8000 });
  await userEvent.click(canvas.getByRole("button", { name: "Write an answer" }));
  const field = canvas.getByRole("textbox", { name: /Your answer/ });
  await userEvent.type(field, text);
  // The browser's keys reach the story's frame once a real click gives it the focus.
  await clickAt(field);
  await waitFor(() => expect(field).toHaveFocus());
  await wait(700);
}

async function ctrlEnter({ held = false } = {}) {
  await holdKey("Control");
  await holdKey("Enter");
  if (held) {
    await wait(400);
    await holdKey("Enter");
  }
  await releaseKey("Enter");
  await releaseKey("Control");
}

/** The key sends the answer once, held for 5 s, and Undo takes it back. */
export const KeySendsAndUndoTakesItBack = {
  parameters: { server: routes({ "POST /api/tasks/1/review": { ok: "held" }, "DELETE /api/tasks/1/review/*": { ok: "undone" } }) },
  play: async ({ canvasElement, step, server }) => {
    const canvas = within(canvasElement);
    await writeAnswer(canvas, "Rename the limit.");
    await step("Ctrl Enter sends the answer once, held for undo", async () => {
      await ctrlEnter();
      await waitFor(() => expect(writes(server, "/api/tasks/1/review")).toHaveLength(1));
      await expect(writes(server, "/api/tasks/1/review")[0].body).toMatchObject({ hold_ms: 5000, answer: { text: "Rename the limit." } });
    });
    await step("Undo takes it back", async () => {
      await userEvent.click(await canvas.findByRole("button", { name: /Undo/ }));
      await canvas.findByText(/Undone/);
      await expect(writes(server, "/api/tasks/1/review")).toHaveLength(1);
    });
  },
};

/** An answer that cannot be undone takes two presses: a held key is one, a second Ctrl Enter sends. */
export const IrreversibleAnswerTakesTwoKeys = {
  parameters: { server: routes({ "GET /api/tasks/1": { ...TASK, asks: [{ ...ASK, risk: ["irreversible"] }] }, "POST /api/tasks/1/review": { ok: "sent" } }) },
  play: async ({ canvasElement, step, server }) => {
    const canvas = within(canvasElement);
    await writeAnswer(canvas, "Merge it after the release.");
    await step("Ctrl Enter held down arms the answer and sends nothing", async () => {
      await ctrlEnter({ held: true });
      await wait(400);
      await expect(writes(server, "/api/tasks/1/review")).toHaveLength(0);
    });
    await step("a second Ctrl Enter sends it, with no hold", async () => {
      await ctrlEnter();
      await waitFor(() => expect(writes(server, "/api/tasks/1/review")).toHaveLength(1));
      await expect(writes(server, "/api/tasks/1/review")[0].body.hold_ms).toBeUndefined();
    });
  },
};
