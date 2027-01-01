import { useState } from "react";
import { expect, waitFor, within } from "storybook/test";
import { fail, late } from "../.storybook/server.js";
import { holdTimers, later, tap, waitsHeld } from "../.storybook/hands.js";
import { PicturesOf } from "./Pictures.jsx";
import { Markdown } from "./Md.jsx";

// A screenshot the stories draw: a grid of `count` result rows, so before and after differ at a glance.
async function draw(count) {
  const canvas = new OffscreenCanvas(640, 400);
  const pen = canvas.getContext("2d");
  pen.fillStyle = "#f4f6f8";
  pen.fillRect(0, 0, 640, 400);
  pen.fillStyle = "#c9d1da";
  const side = Math.ceil(Math.sqrt(count * 1.6));
  for (let at = 0; at < count; at += 1) pen.fillRect(16 + (at % side) * (608 / side), 16 + Math.floor(at / side) * (368 / Math.ceil(count / side)), 608 / side - 8, 368 / Math.ceil(count / side) - 8);
  return canvas.convertToBlob({ type: "image/png" });
}

// Each screenshot is drawn once, before the first story renders, so a reply serves bytes at once:
// encoding a PNG takes over a second on a busy machine, longer than a story waits for the picture.
const drawn = new Map();
const shot = (count) => drawn.get(count);

const picture = (n, path, alt, more = {}) => ({ path, alt, kind: "image", media: "image/png", bytes: 84_000, width: 640, height: 400, duration_ms: null, url: `/api/asks/7/pictures/${n}?v=${String(n).repeat(64)}`, reason: null, ...more });
const BEFORE = picture(0, ".priory/before.png", "Before: 12 results on one page");
const AFTER = picture(1, ".priory/after.png", "After: 24 results, with Next");
const WALK = { ...picture(2, ".priory/walk.mp4", "Paging forward through three pages"), kind: "video", media: "video/mp4", bytes: 5_000_000, width: null, height: null, duration_ms: 126_000 };
const SVG = { ...picture(3, ".priory/icon.svg", "The new icon"), kind: null, media: null, bytes: null, width: null, height: null, url: null, reason: "an SVG or HTML file is refused: it can carry script" };
const PLAN = [
  "## Page the search results",
  "The results page shows 12 rows and no way on. It will show 24, with Next and Previous.",
  "![Before: 12 results on one page](.priory/before.png) ![After: 24 results, with Next](.priory/after.png)",
  "Paging forward keeps the filters:",
  "![Paging forward through three pages](.priory/walk.mp4)",
  "The icon:\n![The new icon](.priory/icon.svg)",
].join("\n\n");

const meta = {
  title: "Pictures",
  args: { text: PLAN, pictures: [BEFORE, AFTER, WALK, SVG], strict: true },
  loaders: [async () => {
    for (const count of [12, 24]) if (!drawn.has(count)) drawn.set(count, await draw(count));
  }],
  render: ({ text, pictures, strict }) => <div style={{ maxWidth: 960, padding: 16, background: "var(--bg)", containerType: "inline-size" }}><PicturesOf pictures={pictures}><Markdown text={text} strict={strict} /></PicturesOf></div>,
};
export default meta;

/** The pair side by side, the video waiting for a tap, and the refused icon saying why. */
export const Plan = {
  parameters: { server: { "/api/asks/7/pictures/0": () => shot(12), "/api/asks/7/pictures/1": () => shot(24) } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(await page.findByRole("button", { name: "Open large: Before: 12 results on one page" })).toBeVisible();
    await expect(await page.findByRole("button", { name: "Open large: After: 24 results, with Next" })).toBeVisible();
    await expect(page.getByText("Not shown: an SVG or HTML file is refused: it can carry script.")).toBeVisible();
    await expect(page.getByRole("button", { name: /^Play video Paging forward through three pages 2 min 6 s, 5.0 MB Loads when you play it$/ })).toBeVisible();
    await expect(canvasElement.querySelector("video")).toBeNull();
  },
};

/** A late reply keeps the box's height, so the words under it stay where they are once it loads. */
export const LateReply = {
  args: { text: "![Before: 12 results on one page](.priory/before.png)\n\nThe words under it.", pictures: [BEFORE] },
  parameters: { server: { "/api/asks/7/pictures/0": late(() => shot(12)) } },
  play: async ({ canvasElement, server }) => {
    const page = within(canvasElement);
    const words = page.getByText("The words under it.");
    const waiting = await page.findByRole("img", { name: "Before: 12 results on one page" });
    await expect(waiting).toHaveAttribute("aria-busy", "true");
    const before = words.getBoundingClientRect().top;
    await expect(waiting.getBoundingClientRect().height).toBeGreaterThan(100);
    // The read starts after the box draws, and a slow machine may read again, so each try releases what waits.
    await waitFor(() => {
      server.release();
      expect(canvasElement.querySelector(".picbox img")?.complete).toBe(true);
    }, { timeout: 5000 });
    await expect(Math.abs(words.getBoundingClientRect().top - before)).toBeLessThan(2);
  },
};

/** A failed reply says why and offers Retry, which loads it. */
export const FailedReply = {
  args: { text: "![Before: 12 results on one page](.priory/before.png)", pictures: [BEFORE] },
  parameters: { server: { "/api/asks/7/pictures/0": [fail(503), () => shot(12)] } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(await page.findByText("Could not load it: /api/asks/7/pictures/0 answered 503.")).toBeVisible();
    await tap(page.getByRole("button", { name: "Retry" }));
    await expect(await page.findByRole("button", { name: "Open large: Before: 12 results on one page" })).toBeVisible();
  },
};

/** A tap on the picture opens it large, at the zoom that fits, and Close returns the focus to Open large. */
export const OpenLarge = {
  args: { text: "![Before: 12 results on one page](.priory/before.png)", pictures: [BEFORE] },
  parameters: { server: { "/api/asks/7/pictures/0": () => shot(12) } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await tap(await page.findByRole("button", { name: "Open large: Before: 12 results on one page" }));
    const dialog = await within(document.body).findByRole("dialog", { name: "Before: 12 results on one page" });
    await expect(within(dialog).getByRole("slider", { name: "Zoom" })).toBeVisible();
    await tap(within(dialog).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(document.activeElement).toHaveTextContent("Open large"));
  },
};

/** A video loads only once it plays: late, it says so, then shows its player; failed, a tap tries again. */
export const VideoPlays = {
  args: { text: "![Paging forward through three pages](.priory/walk.mp4)", pictures: [WALK] },
  parameters: { server: { "/api/asks/7/pictures/2": [fail(503), late(new Blob([], { type: "video/mp4" }))] } },
  play: async ({ canvasElement, server }) => {
    const page = within(canvasElement);
    await expect(server.sent.filter((sent) => sent.path.includes("/pictures/"))).toHaveLength(0);
    await tap(page.getByRole("button", { name: /^Play video/ }));
    await expect(await page.findByText(/Could not load it: .* answered 503\. Tap to try again\./)).toBeVisible();
    await tap(page.getByRole("button", { name: /^Play video/ }));
    await expect(await page.findByText("Loading the video")).toBeVisible();
    await waitFor(() => {
      server.release();
      expect(canvasElement.querySelector("video")).not.toBeNull();
    }, { timeout: 5000 });
    await expect(canvasElement.querySelector("video").autoplay).toBe(true);
  },
};

// A second of silence as a WAV file: a player reads it with no error, so its `autoplay` and `paused` stay to read.
function silence() {
  const rate = 8000;
  const head = new DataView(new ArrayBuffer(44));
  const text = (at, word) => [...word].forEach((letter, n) => head.setUint8(at + n, letter.charCodeAt(0)));
  text(0, "RIFF");
  head.setUint32(4, 36 + rate, true);
  text(8, "WAVEfmt ");
  head.setUint32(16, 16, true);
  head.setUint16(20, 1, true);
  head.setUint16(22, 1, true);
  head.setUint32(24, rate, true);
  head.setUint32(28, rate, true);
  head.setUint16(32, 1, true);
  head.setUint16(34, 8, true);
  text(36, "data");
  head.setUint32(40, rate, true);
  return new Blob([head, new Uint8Array(rate).fill(128)], { type: "audio/wav" });
}

const VIDEO_PATH = "/api/asks/7/pictures/2";
const reads = (server) => server.sent.filter((sent) => sent.path.startsWith(VIDEO_PATH)).length;
const players = (canvasElement) => [...canvasElement.querySelectorAll("video")];

// The ask's text under a button that takes it off the page and puts it back, as opening another ask and coming back does.
function Leaving({ children }) {
  const [shown, setShown] = useState(true);
  return <><button type="button" onClick={() => setShown(!shown)}>{shown ? "Open another ask" : "Come back"}</button>{shown ? children : null}</>;
}

/** Back on the ask, a video that played shows its player paused, with no second read. */
export const VideoBackPaused = {
  args: { text: "![Paging forward through three pages](.priory/walk.mp4)", pictures: [WALK] },
  parameters: { server: { [VIDEO_PATH]: () => silence() } },
  render: (args, context) => <Leaving>{meta.render(args, context)}</Leaving>,
  play: async ({ canvasElement, server }) => {
    const page = within(canvasElement);
    await tap(page.getByRole("button", { name: /^Play video/ }));
    await waitFor(() => expect(players(canvasElement)).toHaveLength(1));
    await expect(players(canvasElement)[0].autoplay).toBe(true);
    await tap(page.getByRole("button", { name: "Open another ask" }));
    await expect(players(canvasElement)).toHaveLength(0);
    await tap(page.getByRole("button", { name: "Come back" }));
    await waitFor(() => expect(players(canvasElement)).toHaveLength(1));
    const [player] = players(canvasElement);
    await expect(player.autoplay).toBe(false);
    await expect(player.paused).toBe(true);
    await expect(reads(server)).toBe(1);
  },
};

/** Back on the ask after a failed read, the tap that tries again plays the video. */
export const VideoBackRetryPlays = {
  args: { text: "![Paging forward through three pages](.priory/walk.mp4)", pictures: [WALK] },
  parameters: { server: { [VIDEO_PATH]: [fail(503), () => silence()] } },
  render: (args, context) => <Leaving>{meta.render(args, context)}</Leaving>,
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await tap(page.getByRole("button", { name: /^Play video/ }));
    await expect(await page.findByText(/answered 503\. Tap to try again\./)).toBeVisible();
    await tap(page.getByRole("button", { name: "Open another ask" }));
    await tap(page.getByRole("button", { name: "Come back" }));
    await expect(await page.findByText(/answered 503\. Tap to try again\./)).toBeVisible();
    await tap(page.getByRole("button", { name: /^Play video/ }));
    await waitFor(() => expect(players(canvasElement)).toHaveLength(1));
    await expect(players(canvasElement)[0].autoplay).toBe(true);
  },
};

/** The same video twice on a page: a tap on one plays that one, and the other shows its player paused. */
export const VideoTwice = {
  args: { text: "![Paging forward through three pages](.priory/walk.mp4)\n\nAgain:\n\n![Paging forward through three pages](.priory/walk.mp4)", pictures: [WALK] },
  parameters: { server: { [VIDEO_PATH]: () => silence() } },
  play: async ({ canvasElement, server }) => {
    const page = within(canvasElement);
    await tap(page.getAllByRole("button", { name: /^Play video/ })[0]);
    await waitFor(() => expect(players(canvasElement)).toHaveLength(2));
    const [first, second] = players(canvasElement);
    await expect(first.autoplay).toBe(true);
    await expect(second.autoplay).toBe(false);
    await expect(second.paused).toBe(true);
    await expect(reads(server)).toBe(1);
  },
};

/** On a phone, the pair stacks and each picture fits the width. */
export const Phone = { ...Plan, globals: { viewport: { value: "phone" } } };

// A plan at `.priory/shots/plan.md`: one picture beside it shows, one is missing, one is a symlink at the root.
const refused = (n, path, alt, reason) => ({ ...picture(n, path, alt), kind: null, media: null, bytes: null, width: null, height: null, url: null, reason });
const BESIDE = [
  { ...BEFORE, path: "before.png" },
  refused(1, "after.png", "After: 24 results, with Next", "there is no file after.png in .priory/shots/"),
  refused(2, "icon.png", "The new icon", "put the file itself in .priory/shots/, not a symlink or a file outside .priory/"),
];

/** Each picture that shows none says where its file belongs, with no machine path. */
export const Refused = {
  args: { text: "## Page the search results\n\n![Before: 12 results on one page](before.png) ![After: 24 results, with Next](after.png)\n\nThe icon:\n\n![The new icon](icon.png)", pictures: BESIDE },
  parameters: { server: { "/api/asks/7/pictures/0": () => shot(12) } },
  globals: { viewport: { value: "wide" } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(await page.findByRole("button", { name: "Open large: Before: 12 results on one page" })).toBeVisible();
    await expect(page.getByText("Not shown: there is no file after.png in .priory/shots/.")).toBeVisible();
    await expect(page.getByText("Not shown: put the file itself in .priory/shots/, not a symlink or a file outside .priory/.")).toBeVisible();
  },
};

export const RefusedPhone = { ...Refused, globals: { viewport: { value: "phone" } } };

// Another runner's picture, which this machine fetches over the log when the page reads it.
const REMOTE = { ...BEFORE, url: `/api/asks/server:4/pictures/0?v=${"4".repeat(64)}` };
const REMOTE_PATH = "/api/asks/server:4/pictures/0";
const remote = { args: { text: "![Before: 12 results on one page](.priory/before.png)\n\nThe words under it.", pictures: [REMOTE] } };
const desktop = { globals: { viewport: { value: "desktop" } } };
const phone = { globals: { viewport: { value: "phone" } } };

// The owner's last alive message, 12 minutes before the story draws.
const away = () => {
  const seen = new Date(Date.now() - 12 * 60000).toISOString();
  return fail(503, { error: `the picture is on server, last seen ${seen}: it cannot be read now`, runner: "server", last_seen: seen });
};

/** While its runner is away, the picture says where it is and when that runner was last seen, with Retry, as FailedReply's does. */
export const Away = {
  ...remote,
  ...desktop,
  parameters: { server: { [REMOTE_PATH]: away } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(await page.findByText("This picture is on server, last seen 12 min ago. It cannot be read now.")).toBeVisible();
    await expect(page.getByRole("button", { name: "Retry" })).toBeVisible();
  },
};

/** Bytes that do not match the post keep the caption and say why. */
export const Mismatch = {
  ...remote,
  ...desktop,
  parameters: { server: { [REMOTE_PATH]: fail(422, { error: "what server sent is not the picture this ask named" }) } },
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    await expect(await page.findByText("Not shown: what server sent is not the picture this ask named.")).toBeVisible();
    await expect(page.getByText("Before: 12 results on one page")).toBeVisible();
  },
};

const fetching = fail(202, { fetching: "server" });

/** After a second of fetching, the box says where the picture comes from, keeps its height, then the picture loads in place. */
export const Fetching = {
  ...remote,
  ...desktop,
  parameters: { server: { [REMOTE_PATH]: [fetching, fetching, fetching, () => shot(12)] } },
  // The story moves the clock: the box's second and the reads' waits end when it says.
  beforeEach: holdTimers,
  play: async ({ canvasElement }) => {
    const page = within(canvasElement);
    const words = page.getByText("The words under it.");
    await expect(await page.findByRole("img", { name: "Before: 12 results on one page" })).toHaveAttribute("aria-busy", "true");
    const before = words.getBoundingClientRect().top;
    await expect(page.queryByRole("status")).toBeNull();
    await later(1000);
    await expect(await page.findByRole("status")).toHaveTextContent("Fetching it from server");
    await expect(Math.abs(words.getBoundingClientRect().top - before)).toBeLessThan(2);
    // The server says it still fetches three times, and the reads wait 1, 2 and 4 s between them.
    for (const ms of [1000, 2000, 4000]) {
      await waitFor(() => expect(waitsHeld()).toBe(1));
      await later(ms);
    }
    await expect(await page.findByRole("button", { name: "Open large: Before: 12 results on one page" })).toBeVisible();
  },
};

export const AwayPhone = { ...Away, ...phone };
export const MismatchPhone = { ...Mismatch, ...phone };
export const FetchingPhone = { ...Fetching, ...phone };
