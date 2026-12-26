// Retakes the web view's screenshots from the demo `serve.sh` serves.
// Usage: PLAYWRIGHT=/path/to/playwright-core/index.mjs node scripts/demo/shoot.mjs OUT_DIR
// $SHOTS, a JSON list of the rows below, replaces the list. A row's last field can be a CSS selector
// to scroll into view. An optional seventh field lists keys to press before the shot, such as ["?"]. With $WEB set to crates/priory-core/web, the page loads that folder's bundle
// and app.css in place of the server's, as refresh.mjs does.
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const { chromium } = await import(process.env.PLAYWRIGHT ?? "playwright");
const out = process.argv[2] ?? "docs/images";
mkdirSync(out, { recursive: true });

// name, path, width, height, mode, pixels to scroll[, keys to press]
const shots = process.env.SHOTS ? JSON.parse(process.env.SHOTS) : [
  ["web-view-desk-ask-1440-light", "/asks/1", 1440, 900, "light", 0],
  ["web-view-desk-ask-1440-dark", "/asks/1", 1440, 900, "dark", 0],
  ["web-view-ask-390-light", "/asks/1", 390, 844, "light", 0],
  ["web-view-answer-bar-390-dark", "/asks/1", 390, 844, "dark", 900],
  ["web-view-batch-390-light", "/", 390, 844, "light", 600],
  ["web-view-history-1440-light", "/history", 1440, 900, "light", 0],
  ["web-view-history-390-dark", "/history", 390, 844, "dark", 0],
  ["web-view-inbox-1440-light", "/history?kind=unrouted", 1440, 900, "light", 0],
  ["web-view-inbox-390-dark", "/history?kind=unrouted", 390, 844, "dark", 0],
  ["web-view-tasks-1440-light", "/tasks", 1440, 900, "light", 0],
  ["web-view-tasks-390-dark", "/tasks", 390, 844, "dark", 0],
  ["web-view-tasks-running-1440-light", "/tasks?view=running", 1440, 900, "light", 0],
  ["web-view-tasks-running-390-dark", "/tasks?view=running", 390, 844, "dark", 0],
  ["web-view-queue-1440-light", "/queue", 1440, 900, "light", 0],
  ["web-view-flows-1440-light", "/menu/workflows", 1440, 900, "light", 0],
  ["web-view-flows-390-dark", "/menu/workflows", 390, 844, "dark", 0],
  ["web-view-costs-1440-light", "/history?lens=costs", 1440, 900, "light", 0],
  ["web-view-costs-390-dark", "/history?lens=costs", 390, 844, "dark", 0],
  ["web-view-plan-ask-1440-light", "/asks/91", 1440, 900, "light", 0],
  ["web-view-plan-ask-390-light", "/asks/91", 390, 844, "light", 0],
  ["web-view-journals-390-light", "/menu/journals", 390, 844, "light", 0],
  ["web-view-journal-390-dark", "/journals/daily-report", 390, 844, "dark", 0],
  ["web-view-journal-documents-390-light", "/journals/daily-report/documents", 390, 844, "light", 0],
  ["web-view-journal-1440-light", "/menu/journals/weekly-retro", 1440, 900, "light", 0],
  ["web-view-runbooks-1440-light", "/runbooks/2", 1440, 900, "light", 0],
  ["web-view-runbooks-390-light", "/runbooks/2", 390, 844, "light", 0],
];

const browser = await chromium.launch();
for (const [name, path, width, height, mode, scroll, keys = []] of shots) {
  const phone = width < 600;
  const context = await browser.newContext({
    viewport: { width, height },
    deviceScaleFactor: phone ? 2 : 1,
    isMobile: phone,
    hasTouch: phone,
    colorScheme: mode,
  });
  await context.addInitScript((mode) => {
    localStorage.setItem("priory.token", "demo-token");
    localStorage.setItem("priory.mode", mode);
  }, mode);
  const web = process.env.WEB;
  if (web) {
    await context.route(/\/app\.(js|css)$/, (route) => {
      const css = route.request().url().endsWith(".css");
      route.fulfill({ contentType: css ? "text/css" : "text/javascript", body: readFileSync(join(web, css ? "app.css" : "dist/app.js")) });
    });
  }
  const page = await context.newPage();
  await page.goto(`http://127.0.0.1:7391${path}`, { waitUntil: "load" });
  await page.waitForTimeout(2500);
  if (typeof scroll === "string") {
    await page.evaluate((selector) => document.querySelector(selector).scrollIntoView({ block: "center" }), scroll);
    await page.waitForTimeout(800);
  } else if (scroll) {
    await page.mouse.move(width / 2, height / 2);
    await page.mouse.wheel(0, scroll);
    await page.waitForTimeout(800);
  }
  for (const key of keys) await page.keyboard.press(key);
  if (keys.length) await page.waitForTimeout(500);
  await page.screenshot({ path: `${out}/${name}.png` });
  await context.close();
}
await browser.close();
