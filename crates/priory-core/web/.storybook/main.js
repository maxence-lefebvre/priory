// Storybook for the web view's components: `corepack pnpm web:storybook`, or `web:storybook:build`
// for the static site in storybook-static/. The design folder serves the tokens and fonts the server serves.
export default {
  framework: "@storybook/react-vite",
  addons: ["@storybook/addon-a11y"],
  stories: ["../components/*.stories.jsx", "../pages/*.stories.jsx"],
  staticDirs: [
    { from: "../../../../design/tokens", to: "/tokens" },
    { from: "../../../../design/fonts", to: "/fonts" },
  ],
  core: { disableTelemetry: true },
};
