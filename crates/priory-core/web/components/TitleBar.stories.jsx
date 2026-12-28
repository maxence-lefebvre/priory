import { expect, userEvent, within } from "storybook/test";
import { TitleBar } from "./TitleBar.jsx";

// The title bar each page opens with (DESIGN.md, Title bar): a page's title and its facts, a back
// link and the title on a page under another, and a task's back bar with its key alone.
export default {
  title: "TitleBar",
  component: TitleBar,
  render: (args) => <TitleBar {...args} />,
  parameters: { layout: "fullscreen" },
};

const bar = (canvas) => canvas.querySelector(".titlebar");

/** A page's title: 26 px on a wide screen, the size every page title shares. */
export const Page = {
  args: { title: "History", children: <span className="meta">12 tasks ended today</span> },
  globals: { viewport: { value: "desktop" } },
  play: async ({ canvasElement }) => {
    const title = within(bar(canvasElement)).getByRole("heading", { level: 1, name: "History" });
    await expect(getComputedStyle(title).fontSize).toBe("26px");
  },
};

/** A page under another leads back to it, and Tab reaches the back link first. */
export const Back = {
  args: { title: "Runbooks", back: { href: "/work", label: "Work" }, children: <span className="meta">2 runbooks, 7 steps left</span> },
  globals: { viewport: { value: "wide" } },
  play: async ({ canvasElement }) => {
    document.body.focus();
    await userEvent.tab();
    await expect(document.activeElement).toBe(within(bar(canvasElement)).getByRole("link", { name: "Work" }));
  },
};

/** A task's back bar: the way back and the task's key, with the title in the page under it. */
export const TaskBack = {
  args: { back: { href: "/work", label: "Work" }, crumb: <span className="tkey mono">ENG-320</span>, kind: "titlebarback" },
  globals: { viewport: { value: "tablet" } },
  play: async ({ canvasElement }) => {
    await expect(bar(canvasElement).querySelector("h1")).toBeNull();
    await expect(bar(canvasElement).textContent).toBe("WorkENG-320");
  },
};

export const Phone = { ...Back, globals: { viewport: { value: "phone" } } };
