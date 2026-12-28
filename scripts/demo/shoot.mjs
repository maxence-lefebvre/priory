// Retakes the web view's screenshots from the demo `serve.sh` serves.
// Usage: [PORT=N] PLAYWRIGHT=/path/to/playwright-core/index.mjs node scripts/demo/shoot.mjs OUT_DIR
// scripts/demo/shots.sh runs it with the web view's own Playwright, against a demo it starts.
// $SET picks the list below, docs by default. $SHOTS, a JSON list of rows, replaces it. A row's last field can be a CSS selector
// to scroll into view. An optional seventh field lists keys to press before the shot, such as ["?"]. With $WEB set to crates/priory-core/web, the page loads that folder's bundle,
// app.css, boot.js, tokens and Cobalt's fonts in place of the server's, as refresh.mjs does. PRIORY_CHROMIUM names a Chromium to use.
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const { chromium } = await import(process.env.PLAYWRIGHT ?? "playwright");
const out = process.argv[2] ?? "docs/images";
mkdirSync(out, { recursive: true });

// name, path, width, height, mode, pixels to scroll[, keys to press]
const sets = {
  // The README's Desk, from desk.sql: its open card is ask 1.
  desk: [
    ["web-view-desk-1440-light", "/?card=ask:1", 1440, 900, "light", 0],
    ["web-view-desk-1440-dark", "/?card=ask:1", 1440, 900, "dark", 0],
    ["web-view-desk-390-light", "/?card=ask:1", 390, 844, "light", 0],
  ],
  // Every other page, from seed.sql.
  docs: [
    ["web-view-ask-390-light", "/asks/1", 390, 844, "light", 0],
    ["web-view-plan-ask-1440-light", "/asks/91", 1440, 900, "light", "#app h4"],
    ["web-view-task-1440-light", "/tasks/8", 1440, 900, "light", 0],
    ["web-view-work-1440-light", "/work", 1440, 900, "light", 0],
    ["web-view-work-390-dark", "/work", 390, 844, "dark", 0],
    ["web-view-history-1440-light", "/history", 1440, 900, "light", 0],
    ["web-view-history-390-dark", "/history", 390, 844, "dark", 0],
    ["web-view-inbox-1440-light", "/history?kind=unrouted", 1440, 900, "light", 0],
    ["web-view-inbox-390-dark", "/history?kind=unrouted", 390, 844, "dark", 0],
    ["web-view-costs-1440-light", "/history?lens=costs", 1440, 900, "light", 0],
    ["web-view-costs-390-dark", "/history?lens=costs", 390, 844, "dark", 0],
    ["web-view-settings-1440-light", "/menu", 1440, 900, "light", 0],
    ["web-view-settings-390-dark", "/menu", 390, 844, "dark", 0],
    ["web-view-settings-factory-390-light", "/menu?group=factory", 390, 844, "light", 0],
    ["web-view-flows-390-dark", "/menu/workflows", 390, 844, "dark", 0],
    ["web-view-journals-390-light", "/menu/journals", 390, 844, "light", 0],
    ["web-view-journal-390-dark", "/journals/daily-report", 390, 844, "dark", 0],
    ["web-view-journal-documents-390-light", "/journals/daily-report/documents", 390, 844, "light", 0],
    ["web-view-journal-1440-light", "/menu/journals/weekly-retro", 1440, 900, "light", 0],
    ["web-view-abbot-plan-1440-light", "/abbots/lookout#plan", 1440, 900, "light", 0],
    ["web-view-abbot-watching-390-dark", "/abbots/lookout#watching", 390, 844, "dark", 0],
    ["web-view-runbooks-1440-light", "/work/runbooks/2", 1440, 900, "light", 0],
    ["web-view-runbooks-390-light", "/work/runbooks/2", 390, 844, "light", 0],
    ["web-view-review-teammate-1440-light", "/review/example/shop/215?place=guide", 1440, 900, "light", 0],
    ["web-view-review-teammate-390-dark", "/review/example/shop/215?place=guide", 390, 844, "dark", 0],
    ["web-view-runbook-keys-1280-light", "/work/runbooks/review-the-order-history", 1280, 800, "light", 0, ["j", "j"]],
    ["web-view-runbook-keys-1280-dark", "/work/runbooks/review-the-order-history", 1280, 800, "dark", 0, ["j", "j", "x"]],
  ],
};
const shots = process.env.SHOTS ? JSON.parse(process.env.SHOTS) : sets[process.env.SET ?? "docs"];

const browser = await chromium.launch({ executablePath: process.env.PRIORY_CHROMIUM || undefined });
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
    // The frame's files and the tokens and fonts they name, so a server without Cobalt draws it.
    const served = {
      "/app.js": "dist/app.js", "/app.css": "app.css", "/boot.js": "boot.js",
      "/tokens/structure.css": "../../../design/tokens/structure.css", "/tokens/themes.css": "../../../design/tokens/themes.css",
      "/fonts/geist-400-700.woff2": "../../../design/fonts/geist-400-700.woff2", "/fonts/geist-mono-400-600.woff2": "../../../design/fonts/geist-mono-400-600.woff2",
    };
    const types = { js: "text/javascript", css: "text/css", woff2: "font/woff2" };
    await context.route((url) => url.pathname in served, (route) => {
      const file = served[new URL(route.request().url()).pathname];
      route.fulfill({ contentType: types[file.split(".").pop()], body: readFileSync(join(web, file)) });
    });
  }
  const page = await context.newPage();
  await page.goto(`http://127.0.0.1:${process.env.PORT ?? 7391}${path}`, { waitUntil: "load" });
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
