// Each story gets its own cache, filled by its `seed`, whose reads never answer, so a story shows
// only its seeded data. `place` is the Place a page reads its size and address from.
import { useState } from "react";
import { QueryClientProvider } from "@tanstack/react-query";
import { client } from "../queries.js";
import { Place } from "../pages/place.js";
import "../app.css";

const Seeded = ({ seed, children }) => {
  const [cache] = useState(() => {
    const fresh = client({ api: () => new Promise(() => {}) });
    seed?.(fresh);
    return fresh;
  });
  return <QueryClientProvider client={cache}>{children}</QueryClientProvider>;
};

export default {
  globalTypes: {
    theme: {
      description: "Theme",
      toolbar: { title: "Theme", items: ["graphite", "indigo", "ink", "parchment", "abbey", "slate"], dynamicTitle: true },
    },
    mode: {
      description: "Light or dark",
      toolbar: { title: "Mode", items: ["system", "light", "dark"], dynamicTitle: true },
    },
  },
  initialGlobals: { theme: "graphite", mode: "system" },
  decorators: [
    (Story, { globals, parameters }) => {
      document.documentElement.dataset.theme = globals.theme;
      document.documentElement.dataset.mode = globals.mode;
      const story = <Seeded seed={parameters.seed}><Story /></Seeded>;
      return parameters.place ? <Place.Provider value={parameters.place}>{story}</Place.Provider> : story;
    },
  ],
};
