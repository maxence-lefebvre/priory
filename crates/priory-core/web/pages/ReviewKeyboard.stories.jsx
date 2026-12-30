import { expect, userEvent, waitFor, within } from "storybook/test";
import { history as address } from "../router.js";
import { codeOf, forget, Following, keepTab, routes, sectionOf } from "./ReviewFixtures.jsx";

// A review by keyboard alone: the page hands the lines the focus, so the arrows and C act at once,
// words typed into a comment stay its own, and the end takes the focus on its heading.
export default {
  title: "Review keyboard",
  render: ({ href }) => <Following href={href} id={1} />,
  args: { href: "/review/1" },
  globals: { viewport: { value: "desktop" } },
  parameters: { layout: "fullscreen", server: routes() },
  beforeEach: () => {
    forget();
    keepTab("files");
    return forget;
  },
};

const focusedLines = (canvasElement, path) => {
  const section = sectionOf(canvasElement, path);
  const host = section?.querySelector("diffs-container");
  return Boolean(host) && document.activeElement === host && host.shadowRoot.activeElement === codeOf(section);
};

/** After load and after ], the lines take the focus; Down and C open a comment, which takes the words typed. */
export const LinesTakeTheFocus = {
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await step("the first file's lines have the focus once they draw", async () => {
      await waitFor(() => expect(focusedLines(canvasElement, "crates/mailer/src/lib.rs")).toBe(true), { timeout: 8000 });
    });
    await step("] opens the next file and hands its lines the focus", async () => {
      await userEvent.keyboard("]");
      await waitFor(() => expect(address.location.search).toContain("file=crates%2Fmailer%2Fsrc%2Fretry.rs"));
      await waitFor(() => expect(focusedLines(canvasElement, "crates/mailer/src/retry.rs")).toBe(true), { timeout: 8000 });
    });
    await step("Down picks a line, and C opens its comment with the focus", async () => {
      await userEvent.keyboard("{ArrowDown}");
      await waitFor(() => expect(address.location.search).toContain("line="));
      await userEvent.keyboard("c");
      await waitFor(() => expect(document.activeElement.tagName).toBe("TEXTAREA"));
    });
    await step("words typed go into the comment and fire no page key", async () => {
      const before = address.location.search;
      await userEvent.keyboard("fix the stable sort, then add a test");
      await expect(document.activeElement.value).toBe("fix the stable sort, then add a test");
      await expect(address.location.search).toBe(before);
      await expect(canvas.queryByRole("heading", { name: /What your (answer|review) sends/ })).toBeNull();
    });
  },
};

/** A opens the end with the focus on its heading, and the verdicts sit a few Tab stops past it. */
export const EndTakesTheFocus = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(focusedLines(canvasElement, "crates/mailer/src/lib.rs")).toBe(true), { timeout: 8000 });
    await userEvent.keyboard("a");
    const heading = await canvas.findByRole("heading", { name: "What your answer sends" }, { timeout: 8000 });
    await waitFor(() => expect(document.activeElement).toBe(heading));
  },
};
