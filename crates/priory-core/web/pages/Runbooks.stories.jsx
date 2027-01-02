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
// Framework move: a standalone runbook that its migration's script counts, halfway, with one unit
// set aside, and the same runbook once its newest count timed out.
// Its ten groups as the server joins them, halfway: Billing stopped, Search the person's turn, and
// No group last.
const stackOf = (numbers, status) => ({ pull_requests: numbers.map((number) => `acme/api#${number}`), top: `acme/api#${numbers.at(-1)}`, url: `https://github.com/acme/api/pull/${numbers.at(-1)}`, status, draft: status === "draft" });
const ROLE = { failed: "stopped", blocked: "stopped", done: "done", running: "running", held: "held" };
const task = (key, state, step, runner = null, since = ago(30)) => ({ id: runner ? null : 40, key, runner, state, step, since, pull_request: null, role: ROLE[state] ?? "waiting", stops: ROLE[state] === "stopped" });
const group = (key, title, state, [total, merged, inPull, left], extra = {}) => ({ key, title, issue: `github:acme/api#${401 + title.length}`, state, total, merged, in_pull_request: inPull, left, set_aside: [], pull_requests: [], tasks: [], stacks: [], ...extra });
const GROUPS = [
  group("billing", "Billing", "stopped", [40, 22, 12, 6], { tasks: [task("cli:billing-2", "failed", "build", null, ago(3 * 1440))], stacks: [stackOf([531, 532, 533], "CI running")] }),
  group("search", "Search", "yours", [31, 14, 9, 8], { issue: "linear:ENG-412", tasks: [task("cli:search-3", "running", "review")], stacks: [stackOf([547, 548], "ready to review")] }),
  group("orders", "Orders", "running", [34, 20, 6, 7], { set_aside: [{ name: "LegacyExport", reason: "Deleted by another pull request, never ported.", until: "2027-02-01", pull_request: "acme/api#540" }], tasks: [task("cli:orders-4", "running", "build")], stacks: [stackOf([552], "CI running")] }),
  group("reports", "Reports", "running", [24, 12, 6, 6], { tasks: [task("cli:reports-2", "running", "review")], stacks: [stackOf([556], "CI running")] }),
  group("inventory", "Inventory", "running", [26, 10, 4, 12], { tasks: [task("cli:inventory-1", "running", "build", "the second runner")], stacks: [stackOf([559], "CI running")] }),
  group("notifications", "Notifications", "running", [22, 14, 4, 4], { tasks: [task("cli:notifications-2", "running", "build")], stacks: [stackOf([561], "CI running")] }),
  group("shipping", "Shipping", "next", [20, 11, 0, 9], { tasks: [task("cli:shipping-3", "done", "merge")] }),
  group("admin", "Admin", "next", [18, 0, 0, 18]),
  group("webhooks", "Webhooks", "next", [13, 0, 0, 13]),
  group("accounts", "Accounts", "done", [28, 28, 0, 0]),
  { key: "unknown", title: "No group", state: "unknown", total: 0, merged: 0, in_pull_request: 0, left: 0, set_aside: [], pull_requests: [], tasks: [], stacks: [] },
];
const COUNT = {
  unit: "operation", units: "operations", started: ago(12), commit: "3f2a1c9e8d7b6a5f4e3d2c1b0a9f8e7d6c5b4a39", branch: "main", changed: ago(240),
  total: 256, merged: 131, in_pull_request: 41, left: 83, set_aside: 1, groups: GROUPS, failed: null,
};
const standalone = (key, title, count) => ({
  runbook: { key: `runbook:${key}`, title, issue: "github:acme/api#400", task: null, by: "the person", opened: ago(9000), closed: null, talk: null },
  done: 0, total: 1, updated: ago(60), notes: [], count,
  steps: [{ position: 1, id: "s1a2b3c-1", kind: "command", operation: "command", title: "Backfill order numbers before the Orders group merges", status: "to do", gates: [], entries: [], pull_requests: [] }],
});
const FRAMEWORK = standalone("framework-move", "Framework move", COUNT);
const FAILED = standalone("framework-late", "Framework move, failed count", { ...COUNT, started: ago(120), failed: { started: ago(10), commit: COUNT.commit, branch: "main", reason: "It timed out after 120 s." } });
const RUNBOOKS = { runbooks: [book(1, "Invoice exports"), book(2, "Quota limits"), book(3, "Customer onboarding emails"), PICKUP, FRAMEWORK, FAILED] };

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

const tally = (canvas) => canvas.querySelector(".rbtally");

/** A counted runbook answers "where are we?" first: the answer without the unit set aside, a bar hidden from screen readers, its key in words, and when it was counted. */
export const Counted = {
  args: { href: "/work/runbooks/framework-move" },
  globals: { viewport: { value: "desktop" } },
  play: async ({ canvasElement, step: part }) => {
    await waitFor(() => expect(tally(canvasElement)).not.toBeNull());
    await part("the answer leaves out the one unit set aside, and the key says each part in words", async () => {
      await expect(tally(canvasElement).querySelector(".canswer").textContent).toBe("131 of 255 operations merged");
      await expect([...tally(canvasElement).querySelectorAll(".ckey li")].map((item) => item.textContent)).toEqual(["131 merged", "41 in a pull request", "83 left", "1 set aside"]);
      await expect(tally(canvasElement).querySelector(".cbar").getAttribute("aria-hidden")).toBe("true");
      await expect(tally(canvasElement).querySelectorAll(".cbar span")).toHaveLength(4);
    });
    await part("it says when and on which commit it was counted", async () => {
      await expect(tally(canvasElement).querySelector(".cwhen").textContent).toMatch(/^Counted at \d\d:\d\d on main 3f2a1c9, 12 min ago\.$/);
    });
    await part("the count sits between the header and the steps", async () => {
      const { bottom } = tally(canvasElement).getBoundingClientRect();
      await expect(canvasElement.querySelector(".rbsteps").getBoundingClientRect().top).toBeGreaterThan(bottom);
    });
  },
};

export const CountedPhone = { ...Counted, globals: { viewport: { value: "phone" } } };

/** A count whose newest run failed says so over the numbers, with their own time, and never as current. */
export const CountFailed = {
  args: { href: "/work/runbooks/framework-late" },
  globals: { viewport: { value: "desktop" } },
  play: async ({ canvasElement, step: part }) => {
    await waitFor(() => expect(tally(canvasElement)).not.toBeNull());
    await part("the box names the failed run and how old the numbers under it are", async () => {
      await expect(tally(canvasElement).querySelector(".cfail").textContent).toMatch(/^The count at \d\d:\d\d failed\. It timed out after 120 s\. These numbers are from \d\d:\d\d, 2 h ago\.$/);
      await expect(tally(canvasElement).classList.contains("failed")).toBe(true);
    });
    await part("no Counted at line reads the old count as current", async () => {
      await expect(tally(canvasElement).querySelector(".cwhen")).toBeNull();
    });
  },
};

export const CountFailedPhone = { ...CountFailed, globals: { viewport: { value: "phone" } } };

const groupRows = (canvas) => [...canvas.querySelectorAll(".rbgroups .cgrung, .rbgroups .cgtable tbody tr")];

/** The groups under the count: the banner names the stuck one, the rows go stuck and your turn first, No group last, and Open group moves to the row. */
export const Groups = {
  args: { href: "/work/runbooks/framework-move" },
  globals: { viewport: { value: "wide" } },
  play: async ({ canvasElement, step: part }) => {
    await waitFor(() => expect(groupRows(canvasElement)).toHaveLength(11));
    const banner = canvasElement.querySelector(".cstuck");
    await part("the banner sits between the count and the groups, and names the stopped group", async () => {
      await expect(banner.textContent).toMatch(/^Billing is stopped\. cli:billing-2 failed at build on .+\. Its stack of 3 waits, top api#533\.Open group$/);
      await expect(banner.getBoundingClientRect().top).toBeGreaterThan(tally(canvasElement).getBoundingClientRect().bottom);
      await expect(canvasElement.querySelector(".rbgroups h3").getBoundingClientRect().top).toBeGreaterThan(banner.getBoundingClientRect().bottom);
    });
    await part("a stack links to its top pull request, never to GitHub's page of the stack", async () => {
      await expect(banner.querySelector("a").getAttribute("href")).toBe("https://github.com/acme/api/pull/533");
    });
    await part("the rows go stuck and your turn first, then No group last", async () => {
      await expect(groupRows(canvasElement).map((row) => row.dataset.state)).toEqual(["stopped", "yours", "running", "running", "running", "running", "next", "next", "next", "done", "unknown"]);
    });
    await part("Open group moves to the group's row and focuses it", async () => {
      await tap(banner.querySelector("button"));
      await waitFor(() => expect(document.activeElement?.id).toBe("cgroup-billing"));
    });
  },
};

export const GroupsPhone = {
  ...Groups,
  globals: { viewport: { value: "phone" } },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(groupRows(canvasElement)).toHaveLength(11));
    await expect(canvasElement.querySelector(".rbgroups .cgtable")).toBeNull();
  },
};

/** On a failed count the groups' bars turn grey and their states stay live, and the head says so. */
export const GroupsCountFailed = {
  args: { href: "/work/runbooks/framework-late" },
  globals: { viewport: { value: "wide" } },
  play: async ({ canvasElement }) => {
    await waitFor(() => expect(groupRows(canvasElement)).toHaveLength(11));
    await expect(canvasElement.querySelector(".rbgroups h3 span").textContent).toMatch(/^Counts from \d\d:\d\d, states live$/);
    await expect(canvasElement.querySelector(".rbgroups").classList.contains("failed")).toBe(true);
    await expect(groupRows(canvasElement)[0].dataset.state).toBe("stopped");
  },
};
