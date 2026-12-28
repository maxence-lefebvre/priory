import { expect, waitFor } from "storybook/test";
import { history as address } from "../router.js";
import { file, Following, forget, keepTab, line, REVIEW, routes, sectionOf, TASK } from "./ReviewFixtures.jsx";

// Long lines on the review page: every line wraps in both layouts, keeps one number and its row,
// and copies whole. Split draws while each side has 320 px, unless the person picked a layout.
const words = (count, salt) => Array.from({ length: count }, (_, i) => ["retry", "invoice", "email", "backoff", "queue"][(i + salt) % 5]).join(" ");
const sized = (length, salt) => `    let ${words(80, salt)}`.slice(0, length - 2).padEnd(length - 2, "x") + ";";
const LONG = {
  57: sized(57, 0),
  120: sized(120, 1),
  400: sized(400, 2),
  tabs: `\t\tif ${words(14, 3)} { return; }`,
  word: `    const TOKEN: &str = "${"a1b2c3d4".repeat(40)}";`,
};
const WRAP = [
  { kind: "context", old: 1, new: 1, text: LONG[57] },
  { kind: "delete", old: 2, new: null, text: LONG[120].replace("retry", "resend") },
  { kind: "add", old: null, new: 2, text: LONG[120] },
  { kind: "add", old: null, new: 3, text: LONG[400] },
  { kind: "add", old: null, new: 4, text: LONG.tabs },
  { kind: "add", old: null, new: 5, text: LONG.word },
  { kind: "context", old: 3, new: 6, text: "}" },
];
const BIG = Array.from({ length: 5000 }, (_, i) => ({ kind: "add", old: null, new: i + 1, text: i % 7 === 3 ? sized(120, i) : `    let delay_${i + 1} = backoff(${i});` }));
const HUNKS = {
  "src/wrap.rs": [{ old_start: 1, old_lines: 3, new_start: 1, new_lines: 6, header: "fn send()", lines: WRAP }],
  "src/big.rs": [{ old_start: 0, old_lines: 0, new_start: 1, new_lines: 5000, header: "", lines: BIG }],
};
const FILES = { state: "ready", total: 2, cut: false, files: [file("src/wrap.rs", { added: 4, deleted: 1 }), file("src/big.rs", { status: "added", old_blob: null, added: 5000 })] };
const hunks = (request) => {
  const path = new URLSearchParams(request.path.split("?")[1]).get("path");
  return { state: "ready", path, cut: false, next: null, binary: false, too_large: false, hunks: HUNKS[path] ?? [] };
};
const DRAFTS = [
  line(1, "src/wrap.rs", 3, 3, "Split this line."),
  line(2, "src/wrap.rs", 5, 5, "Name the token.", { head: "0ld00000", place: { state: "moved", first: 5, last: 5 } }),
];
const server = routes({
  "GET /api/tasks/1": { ...TASK, diff: { ...TASK.diff, files: 2, added: 5004, deleted: 1 } },
  "GET /api/tasks/1/files": FILES,
  "GET /api/tasks/1/diff": hunks,
  "GET /api/tasks/1/review": { ...REVIEW, drafts: DRAFTS },
});

const shadowOf = (canvasElement, path) => sectionOf(canvasElement, path)?.querySelector("diffs-container")?.shadowRoot;
const linesOf = (shadow, side = "") => [...(shadow?.querySelectorAll(`[data-code]${side} [data-line]`) ?? [])];
const drawn = (canvasElement, path, count) => waitFor(() => {
  const shadow = shadowOf(canvasElement, path);
  expect(linesOf(shadow).length).toBeGreaterThanOrEqual(count);
  return shadow;
}, { timeout: 10000 });
const frames = (count = 2) => new Promise((resolve) => {
  const next = (left) => (left ? requestAnimationFrame(() => next(left - 1)) : resolve());
  next(count);
});
const lineAt = (shadow, number) => linesOf(shadow).find((one) => one.dataset.line === String(number) && one.dataset.lineType !== "change-deletion" && !(one.dataset.lineType === "context" && one.closest("[data-deletions]")));

// The checks every size makes on src/wrap.rs, drawn in `layout`.
const wraps = (layout) => async ({ canvasElement, step }) => {
  const shadow = await drawn(canvasElement, "src/wrap.rs", 7);
  const pre = shadow.querySelector("pre");
  await step(`the file draws ${layout}, with its lines wrapped`, async () => {
    await waitFor(() => expect(pre.dataset.diffType).toBe(layout === "split" ? "split" : "single"));
    await expect(pre.dataset.overflow).toBe("wrap");
  });
  await step("no line and no side scrolls sideways", async () => {
    await expect(pre.scrollWidth).toBeLessThanOrEqual(pre.clientWidth + 1);
    for (const one of linesOf(shadow)) await expect(one.scrollWidth).toBeLessThanOrEqual(one.clientWidth + 1);
    await expect(lineAt(shadow, 3).getBoundingClientRect().height).toBeGreaterThan(60);
    await expect(lineAt(shadow, 5).getBoundingClientRect().height).toBeGreaterThan(40);
  });
  await step("each line keeps one number, on its first row", async () => {
    for (const side of layout === "split" ? ["[data-deletions]", "[data-additions]"] : [""]) {
      const lines = linesOf(shadow, side);
      const numbers = [...shadow.querySelectorAll(`[data-code]${side} [data-column-number]`)];
      await expect(numbers.length).toBe(lines.length);
      for (const [at, one] of lines.entries()) await expect(Math.abs(numbers[at].getBoundingClientRect().top - one.getBoundingClientRect().top)).toBeLessThan(1);
    }
  });
  await step("a wrapped line's next rows sit past its own indent", async () => {
    const tabs = lineAt(shadow, 4);
    await expect(tabs.dataset.lead).toBe("4");
    const style = getComputedStyle(tabs);
    await expect(parseFloat(style.paddingInlineStart) + parseFloat(style.textIndent)).toBeLessThan(parseFloat(style.paddingInlineStart));
  });
  if (layout === "split") {
    await step("both sides of a row stay level", async () => {
      const rows = new Map();
      for (const one of linesOf(shadow)) {
        const row = one.dataset.lineIndex.split(",")[1];
        const box = one.getBoundingClientRect();
        if (rows.has(row)) {
          await expect(Math.abs(rows.get(row).top - box.top)).toBeLessThan(1);
          await expect(Math.abs(rows.get(row).height - box.height)).toBeLessThan(1);
        } else rows.set(row, box);
      }
    });
  }
  await step("a copy of a wrapped line gives the line, with no break", async () => {
    const range = document.createRange();
    range.selectNodeContents(lineAt(shadow, 3));
    getSelection().removeAllRanges();
    getSelection().addRange(range);
    await expect(getSelection().toString()).toBe(LONG[400]);
    getSelection().removeAllRanges();
  });
  await step("a comment and a draft a push moved draw under their wrapped lines", async () => {
    for (const [key, number] of [["d1", 3], ["d2", 5]]) {
      const host = await waitFor(() => {
        const found = [...sectionOf(canvasElement, "src/wrap.rs").querySelectorAll(".dfnotehost")].find((one) => one.querySelector(`[data-draft="${key.slice(1)}"]`) || one.textContent.includes(number === 3 ? "Split this line." : "Name the token."));
        expect(found?.getBoundingClientRect().height).toBeGreaterThan(0);
        return found;
      });
      const below = lineAt(shadow, number).getBoundingClientRect().bottom;
      await expect(Math.abs(host.getBoundingClientRect().top - below)).toBeLessThan(16);
    }
  });
};

export default {
  title: "Review wraps",
  render: ({ href }) => <Following href={href} id={1} />,
  args: { href: "/review/1?file=src%2Fwrap.rs" },
  parameters: { layout: "fullscreen", server },
  beforeEach: () => {
    forget();
    localStorage.removeItem("priory.review.style");
    return () => localStorage.removeItem("priory.review.style");
  },
};

// The Files panel open at `width` px, which a wide screen holds at 52% of the window at most.
const panel = (width) => () => {
  keepTab("files");
  localStorage.setItem("priory.review.panel", String(width));
};

/** At 1280 px with the panel at its widest, a side of a split would hold less than 320 px, so the diff draws unified. */
export const At1280 = { globals: { viewport: { value: "wide" } }, beforeEach: panel(2000), play: wraps("unified") };

/** At 1440 px each side has 346 px: split draws, and its long lines wrap. */
export const At1440 = { globals: { viewport: { value: "desktop" } }, play: wraps("split") };

/** At 1920 px each side has 586 px: split draws. */
export const At1920 = { globals: { viewport: { value: "full" } }, play: wraps("split") };

/** A phone draws unified and wraps, as it did. */
export const Phone = { globals: { viewport: { value: "phone" } }, play: wraps("unified") };

/** A person who pressed Split gets split at 1280 px too, wrapped, and the choice stays. */
export const PickedSplit = {
  globals: { viewport: { value: "wide" } },
  beforeEach: () => localStorage.setItem("priory.review.style", "split"),
  play: async (context) => {
    await wraps("split")(context);
    await expect(localStorage.getItem("priory.review.style")).toBe("split");
  },
};

// The first line whose bottom shows in the diff's scroll, and how far its top sits from the edge.
const topOf = (canvasElement) => {
  const root = canvasElement.querySelector(".rvfiles");
  const edge = root.getBoundingClientRect().top;
  const found = linesOf(shadowOf(canvasElement, "src/big.rs")).find((one) => one.getBoundingClientRect().bottom > edge);
  return found && { line: found.dataset.line, top: found.getBoundingClientRect().top - edge };
};

/** A jump lands on line 4,000 of a 5,000-line file; a scroll moves every line by its distance, and a narrower diff keeps the line at the top. */
export const FiveThousandLines = {
  globals: { viewport: { value: "full" } },
  beforeEach: panel(600),
  args: { href: `/review/1?file=src%2Fbig.rs&line=4000&side=new` },
  play: async ({ canvasElement, step }) => {
    const root = await waitFor(() => {
      const found = canvasElement.querySelector(".rvfiles");
      expect(found).toBeTruthy();
      return found;
    });
    await step("a jump to line 4,000 shows it", async () => {
      await waitFor(() => {
        const target = lineAt(shadowOf(canvasElement, "src/big.rs"), 4000);
        const box = target?.getBoundingClientRect();
        const view = root.getBoundingClientRect();
        expect(box && box.top >= view.top && box.bottom <= view.bottom).toBe(true);
      }, { timeout: 10000 });
      await expect(address.location.search).toContain("line=4000");
    });
    await step("each scroll moves the line at the top by just that much", async () => {
      await frames(4);
      for (let at = 0; at < 40; at += 1) {
        const before = topOf(canvasElement);
        root.scrollTop += 240;
        await frames(3);
        const target = lineAt(shadowOf(canvasElement, "src/big.rs"), before.line);
        await expect(Math.abs(target.getBoundingClientRect().top - root.getBoundingClientRect().top - (before.top - 240))).toBeLessThan(2);
      }
    });
    await step("a narrower diff keeps the line at the top", async () => {
      root.scrollTop += 120;
      // The line at the top is read once the scroll has been still for a moment.
      await new Promise((resolve) => setTimeout(resolve, 300));
      const before = topOf(canvasElement);
      canvasElement.style.width = "1180px";
      await waitFor(() => expect(shadowOf(canvasElement, "src/big.rs").querySelector("pre").dataset.diffType).toBe("single"));
      await waitFor(() => {
        const target = lineAt(shadowOf(canvasElement, "src/big.rs"), before.line);
        expect(Math.abs(target.getBoundingClientRect().top - root.getBoundingClientRect().top - before.top)).toBeLessThan(2);
      });
      await new Promise((resolve) => setTimeout(resolve, 300));
      const target = lineAt(shadowOf(canvasElement, "src/big.rs"), before.line);
      await expect(Math.abs(target.getBoundingClientRect().top - root.getBoundingClientRect().top - before.top)).toBeLessThan(2);
      canvasElement.style.width = "";
    });
  },
};
