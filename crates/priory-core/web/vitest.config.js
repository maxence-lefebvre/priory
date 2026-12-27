// Runs every story in headless Chromium: `corepack pnpm web:stories`. PRIORY_CHROMIUM names a
// Chromium already on the machine, so Playwright downloads none.
import process from "node:process";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";
import { storybookTest } from "@storybook/addon-vitest/vitest-plugin";
import { playwright } from "@vitest/browser-playwright";
import { commands } from "./.storybook/commands.js";

const executablePath = process.env.PRIORY_CHROMIUM || undefined;

// Each story runs once in light and once in dark, since the a11y checks' colors differ.
export default defineConfig({
  test: {
    projects: ["light", "dark"].map((mode) => ({
      plugins: [storybookTest({ configDir: fileURLToPath(new URL(".storybook", import.meta.url)) })],
      define: { "import.meta.env.STORY_MODE": JSON.stringify(mode) },
      test: {
        name: `storybook-${mode}`,
        setupFiles: [".storybook/vitest.setup.js"],
        browser: {
          enabled: true,
          headless: true,
          screenshotFailures: false,
          commands,
          provider: playwright({ launchOptions: { executablePath } }),
          instances: [{ browser: "chromium" }],
        },
      },
    })),
  },
});
