import { useState } from "react";
import { expect, waitFor } from "storybook/test";
import { Framed } from "../.storybook/framed.jsx";
import { tap } from "../.storybook/hands.js";
import { keyOf } from "../queries.js";
import { runbooks } from "../reads/runbooks.js";
import { Runbooks } from "./Runbooks.jsx";

// Runbooks over seeded reads, whose reads never answer: three going batches whose tabs are wider
// than a phone, so the tab strip scrolls beside New runbook.
const ago = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString();
const step = (position, title, status) => ({ position, kind: "stack", title, status, entries: [{ entry: `e${position}`, issue: `ENG-${280 + position}`, title, task: null, key: null, stage: "planned" }], pull_requests: [] });
const book = (id, title) => ({ batch: { id, key: `batch:2026-12-2${id}-1`, title, repo: "example/shop", lane: null, went: ago(600) }, done: 0, total: 2, updated: ago(60), steps: [step(1, "Add the model", "to do"), step(2, "Show a banner", "to do")] });
// Studio pickup: one step merged, one stopped on a failing check, and one that waits on the person.
const pull = (number, state, checks) => ({ pull_request: `github:example/shop#${number}`, number, url: `https://github.com/example/shop/pull/${number}`, title: null, state, review: state === "open" ? "approved" : null, checks });
const PICKUP = {
  ...book(4, "Studio pickup"), done: 1, total: 3,
  steps: [
    { ...step(1, "Store opening hours", "merged"), id: "s4-1", gates: [], pull_requests: [pull(275, "merged", [])] },
    { ...step(2, "Reserve a collection slot", "capacity failing"), id: "s4-2", gates: [], pull_requests: [pull(277, "open", [{ name: "test", conclusion: "success" }]), pull(278, "open", [{ name: "capacity", conclusion: "failure" }])] },
    { ...step(3, "Checkout", "ready to review"), id: "s4-3", gates: [], entries: [{ entry: "e3", issue: "ENG-318", title: "Offer pickup at checkout", task: 318, key: "ENG-318", stage: "waiting" }], pull_requests: [pull(281, "open", [])] },
  ],
};
const RUNBOOKS = { runbooks: [book(1, "Invoice exports"), book(2, "Quota limits"), book(3, "Customer onboarding emails"), PICKUP] };

const seed = (cache) => {
  cache.setQueryData(keyOf("links"), []);
  cache.setQueryData(runbooks().queryKey, RUNBOOKS);
};

// A tab's tap changes the address, as the app's router does.
const Navigated = ({ start }) => {
  const [href, setHref] = useState(start);
  const follow = (event) => {
    const tab = event.target.closest('a[role="tab"]');
    if (!tab) return;
    event.preventDefault();
    setHref(tab.getAttribute("href"));
  };
  return <div style={{ display: "contents" }} onClickCapture={follow}><Framed href={href}><Runbooks /></Framed></div>;
};

export default {
  title: "Runbooks",
  render: ({ href }) => <Navigated start={href} />,
  args: { href: "/work/runbooks/2" },
  parameters: { layout: "fullscreen", seed },
};

const rungs = (canvas) => [...canvas.querySelectorAll(".rbsteps > .rung")];

/** A runbook with a stopped step: its rungs say each state in words, and the list beside says how many steps are done. */
export const StoppedStep = {
  args: { href: "/work/runbooks/4" },
  globals: { viewport: { value: "desktop" } },
  play: async ({ canvasElement, step: part }) => {
    await waitFor(() => expect(rungs(canvasElement)).toHaveLength(3));
    await part("each rung names its state in words, so colour never says it alone", async () => {
      await expect(rungs(canvasElement).map((rung) => rung.querySelector(".rword").textContent)).toEqual(["Merged", "Capacity failing", "Ready to review"]);
      await expect(rungs(canvasElement).map((rung) => rung.dataset.state)).toEqual(["done", "stopped", "yours"]);
      await expect(canvasElement.querySelector(".rbook .lstate").textContent).toBe("1 of 3 steps done, step 2 has stopped");
    });
    await part("each rung is a 26 px arch, and the steps are one list", async () => {
      for (const node of canvasElement.querySelectorAll(".rbsteps .rnode")) await expect(node.getBoundingClientRect().height).toBe(26);
      await expect(canvasElement.querySelector(".rbsteps").tagName).toBe("OL");
    });
    await part("the list beside says how many steps each runbook has done", async () => {
      const tab = canvasElement.querySelector('[role="tab"][aria-selected="true"]');
      await expect(tab.textContent).toBe("Studio pickup1 of 3 steps done");
    });
    await part("each step's menu is reachable from the keyboard", async () => {
      const menu = canvasElement.querySelector(".rbsteps .menu");
      menu.focus();
      await expect(document.activeElement).toBe(menu);
      await tap(menu);
      await waitFor(() => expect(canvasElement.querySelector(".emenu")).not.toBeNull());
    });
  },
};

export const StoppedStepPhone = { ...StoppedStep, globals: { viewport: { value: "phone" } }, play: async ({ canvasElement }) => waitFor(() => expect(rungs(canvasElement)).toHaveLength(3)) };

/** A phone lists the runbooks above the open one's steps, one a row with its count, as the prototype does; a tap opens another. */
export const PhoneTabs = {
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement, step: part }) => {
    await waitFor(() => expect(canvasElement.querySelector('[role="tab"][aria-selected="true"]')?.textContent).toMatch(/^Quota limits/));
    const tabs = () => [...canvasElement.querySelectorAll('[role="tab"]')];
    await part("each runbook is a row of its own, whole, above the steps", async () => {
      const boxes = tabs().map((tab) => tab.getBoundingClientRect());
      for (const [at, box] of boxes.entries()) {
        await expect(box.left).toBe(boxes[0].left);
        await expect(box.right).toBeLessThanOrEqual(innerWidth);
        if (at) await expect(box.top).toBeGreaterThanOrEqual(boxes[at - 1].bottom);
        await expect(tabs()[at].querySelector(".rbdone .segments")).toBeVisible();
      }
      await expect(canvasElement.querySelector(".rbsteps").getBoundingClientRect().top).toBeGreaterThan(boxes.at(-1).bottom);
    });
    await part("a tapped runbook opens", async () => {
      const third = tabs()[2].getBoundingClientRect();
      await tap({ x: third.left + 15, y: third.top + third.height / 2 });
      await waitFor(() => expect(canvasElement.querySelector('[role="tab"][aria-selected="true"]')?.textContent).toMatch(/^Customer onboarding/));
    });
  },
};
