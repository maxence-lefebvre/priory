// Each story gets its own cache, filled by its `seed`. Its reads never answer, so a story shows
// only its seeded data, unless the story has a `server` (server.js): then it gets the app's own
// cache, emptied, signed in, which reads and writes through it, and its `play` finds it as
// `context.server`. `place` is the Place a page reads its size and address from.
import { useState } from "react";
import { QueryClientProvider } from "@tanstack/react-query";
import { client } from "../queries.js";
import { cache as appCache } from "../data.js";
import { session } from "../session.js";
import { chat } from "../chat.js";
import { answers } from "../pages/Asks.jsx";
import { Place } from "../pages/place.js";
import { resetClock } from "./hands.js";
import { serve } from "./server.js";
import "../app.css";

// Story files share one browser's storage and read it as they load, so no story leaves a kept key or draft to the next.
const KEPT = "priory.";
function forgetKept() {
  for (const key of Object.keys(localStorage)) if (key.startsWith(KEPT)) localStorage.removeItem(key);
  answers.set({ ...answers.get(), drafts: new Map(), notices: new Map(), writing: new Set() });
  chat.set({ ...chat.get(), drafts: new Map() });
}

const Seeded = ({ seed, server, children }) => {
  const [cache] = useState(() => {
    const fresh = server ? server.cache : client({ api: () => new Promise(() => {}) });
    seed?.(fresh);
    return fresh;
  });
  return <QueryClientProvider client={cache}>{children}</QueryClientProvider>;
};

// Sizes a story can run at, as `globals: { viewport: { value: "keyboard" } }`.
const size = (name, width, height) => ({ name, styles: { width: `${width}px`, height: `${height}px` }, type: width < 600 ? "mobile" : "desktop" });
const SIZES = { narrowest: size("Narrowest phone", 320, 640), phone: size("Phone", 390, 844), small: size("Small phone", 360, 740), keyboard: size("Phone, keyboard open", 390, 510), keyboardShort: size("Short phone, keyboard open", 390, 460),split: size("Two panes' narrowest", 600, 900), edge: size("Bottom bar's widest", 760, 1024), tablet: size("Tablet", 768, 1024), past: size("Top bar's narrowest", 761, 1024), splitWide: size("Two panes' widest", 1023, 768), wide: size("Wide", 1280, 800), reader900: size("A 900 px reader beside the list", 1289, 900), desktop: size("Desktop", 1440, 900), full: size("Full HD", 1920, 1080) };

export default {
  globalTypes: {
    theme: {
      description: "Theme",
      toolbar: { title: "Theme", items: ["cobalt", "graphite", "indigo", "ink", "parchment", "abbey", "slate"], dynamicTitle: true },
    },
    mode: {
      description: "Light or dark",
      toolbar: { title: "Mode", items: ["system", "light", "dark"], dynamicTitle: true },
    },
  },
  // `web:stories` runs each story in light and in dark (vitest.config.js).
  initialGlobals: { theme: "cobalt", mode: import.meta.env.STORY_MODE ?? "system" },
  // An a11y violation fails the story under `web:stories`. A story with a known larger fault sets
  // `a11y: { test: "todo" }` and names the fault beside it.
  parameters: { viewport: { options: SIZES }, a11y: { test: "error" } },
  // A narrow story runs on a touch screen under `web:stories` (hands.js), as a phone does.
  async beforeEach(context) {
    // The theme and mode are in place before the story draws, not set during its render.
    document.documentElement.dataset.theme = context.globals.theme;
    document.documentElement.dataset.mode = context.globals.mode;
    forgetKept();
    const seat = globalThis.priorySeat;
    const narrow = SIZES[context.globals.viewport?.value]?.type === "mobile";
    if (narrow) await seat?.touch(true);
    const real = globalThis.fetch;
    const signedIn = session.get();
    if (context.parameters.server) {
      context.server = serve(context.parameters.server, real);
      appCache.clear();
      context.server.cache = appCache;
      globalThis.fetch = context.server.fetch;
      session.set({ ...signedIn, token: "story", failed: null });
    }
    return async () => {
      globalThis.fetch = real;
      session.set(signedIn);
      forgetKept();
      resetClock();
      if (narrow) await seat?.touch(false);
    };
  },
  // The checks after the story, such as the a11y one that runs next, read the page as a frame drew
  // it. Until a frame decides which rows with `content-visibility: auto` are near the viewport,
  // each row lays out at its placeholder size, so a check that reads the page sooner finds rows
  // where no person sees them: a thread's last link under the dock.
  async afterEach() {
    await new Promise((drawn) => requestAnimationFrame(() => requestAnimationFrame(drawn)));
  },
  // A failure names the step it happened in.
  async runStep(label, play, context) {
    try {
      await play(context);
    } catch (error) {
      error.message = `step "${label}": ${error.message}`;
      throw error;
    }
  },
  decorators: [
    (Story, { globals, parameters, server }) => {
      document.documentElement.dataset.theme = globals.theme;
      document.documentElement.dataset.mode = globals.mode;
      const story = <Seeded seed={parameters.seed} server={server}><Story /></Seeded>;
      return parameters.place ? <Place.Provider value={parameters.place}>{story}</Place.Provider> : story;
    },
  ],
};
