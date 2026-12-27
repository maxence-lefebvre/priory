import { expect, userEvent, waitFor, within } from "storybook/test";
import { tap } from "../.storybook/hands.js";
import { TerminalPane } from "./TerminalPane.jsx";

// A live run's terminal whose screen offers the keyboard. Its More is a menu under its button, at its
// right edge: arrow keys walk it, Esc and a tap outside close it and give the focus back to More.
const SCREEN = { run: 108, task: 8, width: 40, height: 3, cursor: null, lines: ["$ cargo test -p invoices", "41 passed, 0 failed", "$"], earlier: 0, cut: 0, redacted: 0, hash: "0000000000000000", scrollback: 0, keyboard: true };

export default {
  title: "TerminalPane",
  // The pane hands its keyboard sheet to the page's #keyboard dialog, which index.html holds.
  render: () => <><div id="app" style={{ padding: 16 }}><TerminalPane run={108} task={8} tmux="demo" end={null} /></div><dialog id="keyboard" className="sheet" aria-label="Keyboard" /></>,
  parameters: { server: { "/api/runs/108/screen": SCREEN } },
};

const menuOf = () => within(document.body).findByRole("menu");
const closed = () => waitFor(() => expect(within(document.body).queryByRole("menu")).toBeNull());
const inside = (element) => {
  const box = element.getBoundingClientRect();
  return box.left >= 0 && box.top >= 0 && box.right <= innerWidth && box.bottom <= innerHeight;
};

const moreStory = (viewport) => ({
  globals: { viewport: { value: viewport } },
  play: async ({ canvasElement, step }) => {
    const page = within(canvasElement);
    await page.findByText("41 passed, 0 failed");
    const more = page.getByRole("button", { name: "More" });
    await expect(more).toHaveAttribute("aria-haspopup", "menu");
    await step("a tap opens the menu under More, inside the screen and outside the pane's clip", async () => {
      await tap(more);
      const menu = await menuOf();
      await expect(within(menu).getAllByRole("menuitem").map((item) => item.textContent)).toEqual(["Take the keyboardSend keys straight into the pane", "Copy attach command"]);
      await waitFor(() => expect(inside(menu)).toBe(true));
      await expect(menu.getBoundingClientRect().top).toBeGreaterThanOrEqual(more.getBoundingClientRect().bottom);
      await expect(canvasElement.querySelector(".term").contains(menu)).toBe(false);
    });
    await step("a tap outside closes it", async () => {
      await tap({ x: 8, y: 8 });
      await closed();
    });
    await step("from the keyboard, the arrow keys walk it, and Esc gives the focus back to More", async () => {
      more.focus();
      await userEvent.keyboard("{Enter}");
      const items = within(await menuOf()).getAllByRole("menuitem");
      await waitFor(() => expect(items[0]).toHaveFocus());
      await userEvent.keyboard("{ArrowDown}");
      await waitFor(() => expect(items[1]).toHaveFocus());
      await userEvent.keyboard("{Escape}");
      await closed();
      await waitFor(() => expect(more).toHaveFocus());
    });
  },
});

/** More on a phone. */
export const MoreIsAMenu = moreStory("phone");

/** More above a phone's keyboard. */
export const MoreIsAMenuAboveTheKeyboard = moreStory("keyboard");

/** More on a desktop. */
export const MoreIsAMenuOnADesktop = moreStory("desktop");
