// Runs every story in headless Chromium: `corepack pnpm web:stories`. PRIORY_CHROMIUM names a
// Chromium already on the machine, so Playwright downloads none.
import process from "node:process";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";
import { storybookTest } from "@storybook/addon-vitest/vitest-plugin";
import { playwright } from "@vitest/browser-playwright";
import { commands } from "./.storybook/commands.js";

const executablePath = process.env.PRIORY_CHROMIUM || undefined;

export default defineConfig({
  test: {
    projects: [
      {
        plugins: [storybookTest({ configDir: fileURLToPath(new URL(".storybook", import.meta.url)) })],
        test: {
          name: "storybook",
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
      },
    ],
  },
});
