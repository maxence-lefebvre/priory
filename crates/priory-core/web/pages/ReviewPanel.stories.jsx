import { useEffect, useState } from "react";
import { expect, userEvent, waitFor, within } from "storybook/test";
import { letGo, middle, moveTo, pressAt, pressKey, tap } from "../.storybook/hands.js";
import { history as address } from "../router.js";
import { file, Following, forget, HEAD, keepTab, pickByKeys, routes, TASK, wait } from "./ReviewFixtures.jsx";

// The review page's panel: Files, Description, Guide and Screenshots as tabs of one panel that
// opens on request and closes again, its handle, the width this device keeps, and the strip that
// says what the guide does without moving the code.
// A person's reload: the page mounts again over the same address and the same device.
const Reloading = ({ href }) => {
  const [mount, setMount] = useState(0);
  useEffect(() => {
    globalThis.reloadReview = () => setMount((now) => now + 1);
    return () => delete globalThis.reloadReview;
  }, []);
  return <Following key={mount} id={1} href={mount ? `${address.location.pathname}${address.location.search}` : href} />;
};
const reload = () => globalThis.reloadReview();

const GUIDE_NONE = { state: "none", head: null, reason: "this factory names no agent to write a guide", video: { state: "none", reason: "no factory names a video tool" } };
const GUIDE_RUNNING = { id: 4, state: "running", source: "run", head: HEAD, current_head: HEAD, stale: false, reason: null, model: "haiku", asked: new Date().toISOString(), started: new Date().toISOString(), ended: null, guide: null, outside: [], unread: [], unlisted: 0, dropped: [], answers: {}, others: [], video: GUIDE_NONE.video };
const GUIDE_FAILED = { ...GUIDE_RUNNING, state: "failed", reason: "usage cap reached until 14:00" };

const panelOf = (canvasElement) => canvasElement.querySelector(".rvpanel");
const diffWidth = (canvasElement) => canvasElement.querySelector(".rvdiff").getBoundingClientRect().width;
const tabOf = (canvas, name) => canvas.getByRole("button", { name: new RegExp(`^${name}`) });
const handleOf = (canvas) => canvas.getByRole("separator", { name: "Width of the panel" });

export default {
  title: "Review panel",
  render: ({ href }) => <Reloading href={href} />,
  args: { href: "/review/1" },
  globals: { viewport: { value: "desktop" } },
  parameters: { layout: "fullscreen", server: routes({ "GET /api/tasks/1/guide": GUIDE_NONE }) },
  beforeEach: () => {
    forget();
    localStorage.removeItem("priory.review.style");
    return forget;
  },
};

/** The code takes the window; each tab opens the panel by a press or its key, and closes it again. */
export const OpensOnRequest = {
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await step("the review opens with no panel, and the code across the window", async () => {
      await waitFor(() => expect(canvasElement.querySelector(".dfile")).not.toBeNull());
      await expect(panelOf(canvasElement)).toBeNull();
      await expect(diffWidth(canvasElement)).toBeGreaterThan(1400);
      for (const name of ["Files", "Description", "Guide", "Screenshots"]) await expect(tabOf(canvas, name)).toHaveAttribute("aria-pressed", "false");
    });
    await step("F opens Files and F closes it; the address and the device keep the tab", async () => {
      document.activeElement?.blur?.();
      await userEvent.keyboard("f");
      await waitFor(() => expect(panelOf(canvasElement)?.getAttribute("aria-label")).toBe("Files"));
      await expect(tabOf(canvas, "Files")).toHaveAttribute("aria-pressed", "true");
      await expect(new URLSearchParams(address.location.search).get("place")).toBe("files");
      await expect(localStorage.getItem("priory.review.tab")).toBe("files");
      await expect(diffWidth(canvasElement)).toBeLessThan(1440 - 300);
      await userEvent.keyboard("f");
      await waitFor(() => expect(panelOf(canvasElement)).toBeNull());
      await expect(localStorage.getItem("priory.review.tab")).toBe("");
    });
    await step("a press on Description opens it, a press on Screenshots changes the tab, and a press on the open tab closes it", async () => {
      await tap(tabOf(canvas, "Description"));
      await waitFor(() => expect(panelOf(canvasElement)?.getAttribute("aria-label")).toBe("Description"));
      await canvas.findByText(/Failed invoice emails retry three times/);
      await tap(tabOf(canvas, "Screenshots"));
      await waitFor(() => expect(panelOf(canvasElement)?.getAttribute("aria-label")).toBe("Screenshots"));
      await tap(tabOf(canvas, "Screenshots"));
      await waitFor(() => expect(panelOf(canvasElement)).toBeNull());
    });
    await step("D opens the description, and Escape closes the panel before it leaves the page", async () => {
      await userEvent.keyboard("d");
      await waitFor(() => expect(panelOf(canvasElement)?.getAttribute("aria-label")).toBe("Description"));
      await userEvent.keyboard("{Escape}");
      await waitFor(() => expect(panelOf(canvasElement)).toBeNull());
      await expect(address.location.pathname).toBe("/review/1");
    });
    await step("Close closes it too, and the main act stands alone, with no red act beside it", async () => {
      await userEvent.click(tabOf(canvas, "Guide"));
      await canvas.findByText("No guide for this review");
      await userEvent.click(canvas.getByRole("button", { name: "Close the panel" }));
      await waitFor(() => expect(panelOf(canvasElement)).toBeNull());
      const bar = canvasElement.querySelector(".rvtitlebar");
      await expect([...bar.querySelectorAll(".btn")].map((one) => one.textContent)).toEqual(["AnswerA"]);
    });
  },
};

/** The handle sets the panel's width by a drag or the arrow keys, between 255 px and 52% of the window, and the device keeps it. */
export const Handle = {
  beforeEach: () => keepTab("files"),
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    const handle = await waitFor(() => handleOf(canvas));
    const width = () => Math.round(panelOf(canvasElement).getBoundingClientRect().width);
    await step("the panel starts at 310 px", async () => {
      await expect(handle).toHaveAttribute("aria-valuenow", "310");
      await expect(width()).toBe(310);
    });
    await step("the arrows move it by 25 px, Home and End to its least and its most", async () => {
      // The tree draws first, so nothing takes the focus from the handle after this.
      await waitFor(() => expect(canvasElement.querySelector('.rvpanel [role="treeitem"]')).not.toBeNull());
      await wait(500);
      handle.focus();
      await expect(document.activeElement).toBe(handle);
      await userEvent.keyboard("{ArrowRight}");
      await waitFor(() => expect(handle).toHaveAttribute("aria-valuenow", "335"));
      await userEvent.keyboard("{ArrowLeft}");
      await userEvent.keyboard("{ArrowLeft}");
      await waitFor(() => expect(handle).toHaveAttribute("aria-valuenow", "285"));
      await userEvent.keyboard("{Home}");
      await waitFor(() => expect(handle).toHaveAttribute("aria-valuenow", "255"));
      await userEvent.keyboard("{End}");
      await waitFor(() => expect(handle).toHaveAttribute("aria-valuenow", String(Math.round(innerWidth * 0.52))));
      await expect(width()).toBe(Math.round(innerWidth * 0.52));
      await expect(document.activeElement).toBe(handle);
    });
    await step("a drag sets it, and stops at 255 px", async () => {
      const from = middle(handleOf(canvas));
      await pressAt(from);
      await moveTo({ x: from.x - 200, y: from.y });
      await moveTo({ x: from.x - 300, y: from.y });
      await letGo();
      await waitFor(() => expect(handleOf(canvas)).toHaveAttribute("aria-valuenow", String(Math.round(innerWidth * 0.52) - 300)));
      const now = middle(handleOf(canvas));
      await pressAt(now);
      await moveTo({ x: 40, y: now.y });
      await letGo();
      await waitFor(() => expect(handleOf(canvas)).toHaveAttribute("aria-valuenow", "255"));
      await expect(localStorage.getItem("priory.review.panel")).toBe("255");
    });
    await step("a reload keeps the width and the tab", async () => {
      reload();
      await waitFor(() => expect(handleOf(canvas)).toHaveAttribute("aria-valuenow", "255"));
      await expect(width()).toBe(255);
      await expect(panelOf(canvasElement).getAttribute("aria-label")).toBe("Files");
    });
  },
};

const WORDS = "Name the limit in the config.";
const boxOf = (canvas) => canvas.queryByRole("textbox", { name: "Comment on lines 10 to 11" });

/** An unsent comment outlives the panel opening and closing, a change of tab and a reload. */
export const DraftThroughThePanel = {
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await step("a box with words on lines 10 to 11", async () => {
      await pickByKeys(canvasElement);
      await pressKey("c");
      await userEvent.type(await waitFor(() => {
        const box = boxOf(canvas);
        expect(box).toBeTruthy();
        return box;
      }), WORDS);
    });
    await step("the panel opens, changes tab and closes: the box keeps its words", async () => {
      await userEvent.click(tabOf(canvas, "Files"));
      await waitFor(() => expect(panelOf(canvasElement)).not.toBeNull());
      await expect(boxOf(canvas)).toHaveValue(WORDS);
      await userEvent.click(tabOf(canvas, "Description"));
      await waitFor(() => expect(panelOf(canvasElement).getAttribute("aria-label")).toBe("Description"));
      await expect(boxOf(canvas)).toHaveValue(WORDS);
      await userEvent.click(canvas.getByRole("button", { name: "Close the panel" }));
      await waitFor(() => expect(panelOf(canvasElement)).toBeNull());
      await expect(boxOf(canvas)).toHaveValue(WORDS);
    });
    await step("a reload brings the box back with its words", async () => {
      reload();
      await waitFor(() => expect(boxOf(canvas)).toHaveValue(WORDS), { timeout: 8000 });
    });
  },
};

// 60 files in 12 folders, three levels deep.
const SIXTY = Array.from({ length: 60 }, (_, at) => file(`crates/part_${Math.floor(at / 10)}/src/${at % 2 ? "api" : "store"}/file_${at}.rs`, { added: at + 1, deleted: at % 3 }));
const sixty = routes({
  "GET /api/tasks/1": { ...TASK, diff: { ...TASK.diff, files: 60, added: 1830, deleted: 59 } },
  "GET /api/tasks/1/files": { state: "ready", total: 60, cut: false, files: SIXTY },
  "GET /api/tasks/1/diff": (request) => ({ state: "ready", path: new URLSearchParams(request.path.split("?")[1]).get("path"), cut: false, next: null, binary: false, too_large: false, hunks: [{ old_start: 1, old_lines: 1, new_start: 1, new_lines: 2, header: "", lines: [{ kind: "context", old: 1, new: 1, text: "use std::io;" }, { kind: "add", old: null, new: 2, text: "use std::fmt;" }] }] }),
  "GET /api/tasks/1/guide": GUIDE_NONE,
});
const folders = (canvasElement) => [...canvasElement.querySelectorAll('.rvpanel [role="treeitem"]')].filter((row) => row.classList.contains("folder"));

/** 60 files in many folders: the Files tab groups them by folder, each folds, and the count says how many are viewed. */
export const SixtyFiles = {
  parameters: { server: sixty },
  beforeEach: () => keepTab("files"),
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(folders(canvasElement).length).toBeGreaterThanOrEqual(6));
    await expect(canvasElement.querySelector(".rvtreehead").textContent).toBe("0 of 60 viewed");
    const before = canvasElement.querySelectorAll('.rvpanel [role="treeitem"]').length;
    await userEvent.click(folders(canvasElement)[0]);
    await waitFor(() => expect(canvasElement.querySelectorAll('.rvpanel [role="treeitem"]').length).toBeLessThan(before));
    await expect(canvas.getByRole("button", { name: /^Files/ })).toHaveAttribute("aria-pressed", "true");
  },
};

/** The same 60 files on a phone: the Files sheet keeps the folders, and a folder folds. */
export const SixtyFilesPhone = {
  globals: { viewport: { value: "phone" } },
  parameters: { server: sixty },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await tap(await canvas.findByRole("button", { name: /^Files/ }));
    await waitFor(() => expect(folders(canvasElement).length).toBeGreaterThanOrEqual(6));
    const before = canvasElement.querySelectorAll('.rvpanel [role="treeitem"]').length;
    await tap(folders(canvasElement)[0]);
    await waitFor(() => expect(canvasElement.querySelectorAll('.rvpanel [role="treeitem"]').length).toBeLessThan(before));
  },
};

/** On a phone a tab opens as a sheet with an entry of its own: Back closes it and stays on the review, and so does its Close. */
export const PhoneBackClosesTheSheet = {
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement, step }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(canvasElement.querySelector(".dfile")).not.toBeNull());
    await step("Files opens its sheet, and Back closes it on the review", async () => {
      await tap(await canvas.findByRole("button", { name: /^Files/ }));
      await waitFor(() => expect(panelOf(canvasElement)).not.toBeNull());
      address.back();
      await waitFor(() => expect(panelOf(canvasElement)).toBeNull());
      await expect(address.location.pathname).toBe("/review/1");
    });
    await step("Description opens, and its Close leaves no entry for Back to open again", async () => {
      await tap(await canvas.findByRole("button", { name: /^Description/ }));
      await waitFor(() => expect(panelOf(canvasElement)).not.toBeNull());
      await tap(within(panelOf(canvasElement)).getByRole("button", { name: "Close the panel" }));
      await waitFor(() => expect(panelOf(canvasElement)).toBeNull());
      await expect(new URLSearchParams(address.location.search).get("place")).toBeNull();
    });
  },
};

const stripTop = (canvasElement) => Math.round(canvasElement.querySelector(".rvstrip").getBoundingClientRect().bottom);
const firstFileTop = (canvasElement) => Math.round(canvasElement.querySelector(".dfile").getBoundingClientRect().top);

/** A guide being written: the strip says so, and when it fails it says that in a word, with the way to see why; no line of the code moves. */
export const GuideWrittenThenFailed = {
  parameters: { server: routes({ "GET /api/tasks/1/guide": [GUIDE_RUNNING, GUIDE_FAILED] }) },
  play: async ({ canvasElement, server, step }) => {
    const canvas = within(canvasElement);
    await step("the strip says the guide is being written", async () => {
      await within(await waitFor(() => {
        const strip = canvasElement.querySelector(".rvstrip");
        expect(strip).not.toBeNull();
        return strip;
      })).findByText("Writing the guide");
      await waitFor(() => expect(canvasElement.querySelector(".dfile")).not.toBeNull());
    });
    const before = { strip: stripTop(canvasElement), file: firstFileTop(canvasElement) };
    await step("it fails: the strip says so in words, and nothing below it moved", async () => {
      server.refresh?.();
      await within(canvasElement.querySelector(".rvstrip")).findByText("The guide failed", {}, { timeout: 8000 });
      await expect(stripTop(canvasElement)).toBe(before.strip);
      await expect(firstFileTop(canvasElement)).toBe(before.file);
    });
    await step("See why opens the Guide tab, which says why", async () => {
      await userEvent.click(canvas.getByRole("button", { name: "See why" }));
      await canvas.findByText("The guide could not be written");
      await canvas.findByText(/Usage cap reached until 14:00/);
    });
  },
};

/** No guide asked for: the strip holds only the files viewed, and the Guide tab says why there is none. */
export const NoGuide = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(canvasElement.querySelector(".rvstrip .rvcount")?.textContent).toBe("0 of 2 files viewed"));
    await expect(canvasElement.querySelector(".rvguideword")).toBeNull();
    await userEvent.click(tabOf(canvas, "Guide"));
    await canvas.findByText("No guide for this review");
  },
};

/** A task with no screenshots has no Screenshots tab, and S opens nothing. */
export const NoScreenshots = {
  parameters: { server: routes({ "GET /api/tasks/1": { ...TASK, results: [] }, "GET /api/tasks/1/guide": GUIDE_NONE }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await waitFor(() => expect(canvasElement.querySelector(".dfile")).not.toBeNull());
    await expect(canvas.queryByRole("button", { name: /^Screenshots/ })).toBeNull();
    document.activeElement?.blur?.();
    await userEvent.keyboard("s");
    await wait(300);
    await expect(panelOf(canvasElement)).toBeNull();
  },
};
