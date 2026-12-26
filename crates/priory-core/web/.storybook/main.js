// Storybook for the web view's components: `corepack pnpm web:storybook`, or `web:storybook:build`
// for the static site in storybook-static/. The design folder serves the tokens and fonts the server
// serves, and dist/diff the diff library at the path the server gives it (build.mjs, DIFF_HASH).
import { readFileSync } from "node:fs";

const DIFF_HASH = readFileSync(new URL("../dist/diff.hash", import.meta.url), "utf8").trim();

export default {
  framework: "@storybook/react-vite",
  addons: ["@storybook/addon-a11y"],
  stories: ["../components/*.stories.jsx", "../pages/*.stories.jsx"],
  staticDirs: [
    { from: "../../../../design/tokens", to: "/tokens" },
    { from: "../../../../design/fonts", to: "/fonts" },
    { from: "../dist/diff", to: `/diff.${DIFF_HASH}` },
  ],
  viteFinal: (config) => ({ ...config, define: { ...config.define, DIFF_HASH: JSON.stringify(DIFF_HASH) } }),
  core: { disableTelemetry: true },
};
