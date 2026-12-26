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
const RUNBOOKS = { runbooks: [book(1, "Invoice exports"), book(2, "Quota limits"), book(3, "Customer onboarding emails")] };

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

// The selected tab lies whole inside the strip, clear of New runbook, once the fonts have drawn.
const inView = (canvas) => waitFor(() => whole(canvas));
const whole = (canvas) => {
  const strip = canvas.querySelector('[role="tablist"]').getBoundingClientRect();
  const tab = canvas.querySelector('[role="tab"][aria-selected="true"]').getBoundingClientRect();
  expect(tab.left).toBeGreaterThanOrEqual(strip.left - 0.5);
  expect(tab.right).toBeLessThanOrEqual(strip.right + 0.5);
};

/** A phone opens the second runbook, then taps the third: each selected tab shows whole. */
export const PhoneTabs = {
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement, step: part }) => {
    await waitFor(() => expect(canvasElement.querySelector('[role="tab"][aria-selected="true"]')?.textContent).toMatch(/^Quota limits/));
    await part("the tab the address names shows whole when the page opens", () => inView(canvasElement));
    await part("a tapped tab shows whole once it is selected", async () => {
      // The person swipes until the third tab peeks out 40 px, and taps the part that shows.
      const list = canvasElement.querySelector('[role="tablist"]');
      const third = canvasElement.querySelectorAll('[role="tab"]')[2];
      list.scrollLeft += third.getBoundingClientRect().left - (list.getBoundingClientRect().right - 40);
      const peek = third.getBoundingClientRect();
      await tap({ x: peek.left + 15, y: peek.top + peek.height / 2 });
      await waitFor(() => expect(canvasElement.querySelector('[role="tab"][aria-selected="true"]')?.textContent).toMatch(/^Customer onboarding/));
      await inView(canvasElement);
    });
  },
};
