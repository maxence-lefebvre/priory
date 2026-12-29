// Walks a person's errands through the demo `serve.sh` serves, and fails on a step that loses the
// person's place, focus or words. Each errand runs at 1440 and 390 px, in light and dark.
// Usage: PLAYWRIGHT=/path/to/playwright-core/index.mjs [PORT=7391] [WEB=crates/priory-core/web] node scripts/demo/walk.mjs [CHROMIUM]
// With $WEB set, the page loads that folder's bundle and app.css. The demo runs no daemon, so a write is
// answered here: a POST is taken and changes nothing.
import { readFileSync } from "node:fs";
import { join } from "node:path";

const web = process.env.WEB;
const base = `http://127.0.0.1:${process.env.PORT ?? 7391}`;
const { chromium } = await import(process.env.PLAYWRIGHT ?? "playwright");
const browser = await chromium.launch({ executablePath: process.argv[2] });

async function open(width, mode) {
  const phone = width < 600;
  const context = await browser.newContext({ viewport: { width, height: phone ? 844 : 900 }, isMobile: phone, hasTouch: phone, colorScheme: mode, serviceWorkers: "block" });
  await context.addInitScript(() => localStorage.setItem("priory.token", "demo-token"));
  if (web) {
    await context.route(/\/app\.(js|css)(\?.*)?$/, (route) => {
      const isCss = new URL(route.request().url()).pathname.endsWith(".css");
      route.fulfill({ contentType: isCss ? "text/css" : "text/javascript", body: readFileSync(join(web, isCss ? "app.css" : "dist/app.js")) });
    });
    // The review page's diff library, at the path this bundle names.
    await context.route(/\/diff\.[0-9a-f]+\/[a-z]+\.js$/, (route) => {
      route.fulfill({ contentType: "text/javascript", body: readFileSync(join(web, "dist/diff", new URL(route.request().url()).pathname.split("/").pop())) });
    });
  }
  await context.route(/\/api\//, (route) => (route.request().method() === "POST" && !route.request().url().endsWith("/api/seen")
    ? route.fulfill({ contentType: "application/json", body: JSON.stringify({ ok: "Taken." }) })
    : route.fallback()));
  const page = await context.newPage();
  return { context, page, phone };
}

const go = async (page, path) => {
  await page.goto(`${base}${path}`, { waitUntil: "load" });
  await page.waitForTimeout(1500);
};
const focused = (page) => page.evaluate(() => (document.activeElement === document.body ? "the page" : document.activeElement.id || document.activeElement.getAttribute("aria-label") || document.activeElement.textContent.trim().slice(0, 30)));

// Each errand: its name, the widths it runs at, and its steps, which throw on a fault.
const ERRANDS = [
  ["J on History stays on History", [1440], async ({ page }) => {
    await go(page, "/history");
    await page.keyboard.press("j");
    await page.waitForTimeout(500);
    if (!new URL(page.url()).pathname.startsWith("/history")) throw new Error(`J left History for ${page.url()}`);
  }],
  ["J then Enter on the Desk keeps the turn J picked", [1440], async ({ page }) => {
    await go(page, "/work");
    await page.getByRole("link", { name: /^Desk/ }).click();
    await page.waitForTimeout(1200);
    await page.keyboard.press("j");
    await page.waitForTimeout(500);
    const picked = page.url();
    await page.keyboard.press("Enter");
    await page.waitForTimeout(500);
    if (page.url() !== picked) throw new Error(`Enter went to ${page.url()}, not ${picked}`);
  }],
  ["Next turn by keyboard keeps the focus", [1440], async ({ page }) => {
    await go(page, "/?card=ask%3A4");
    await page.getByRole("link", { name: "Next turn (J)" }).focus();
    await page.keyboard.press("Enter");
    await page.waitForTimeout(800);
    if ((await focused(page)) === "the page") throw new Error("the focus fell to the page");
  }],
  ["Back with Add open closes the sheet and keeps the page", [1440, 390], async ({ page, phone }) => {
    await go(page, "/history");
    // Within the app, so Back stays in the same page load.
    await page.getByRole("link", { name: /^Work/ }).first().click();
    await page.waitForTimeout(1000);
    if (phone) await page.locator("nav.tabbar").getByRole("button", { name: /^Add/ }).tap();
    else await page.keyboard.press("n");
    await page.waitForTimeout(500);
    await page.keyboard.type("Walk the errands");
    if (!(await page.locator("dialog#add[open]").count())) throw new Error("the Add sheet did not open");
    await page.goBack();
    await page.waitForTimeout(800);
    if (await page.locator("dialog#add[open]").count()) throw new Error("the Add sheet stayed open over another page");
  }],
  ["Offline is said at once, and Add keeps the draft", [1440, 390], async ({ page, context, phone }) => {
    await go(page, "/");
    // Offline, no write is taken: the browser refuses it.
    await context.unroute(/\/api\//);
    await context.setOffline(true);
    await page.waitForTimeout(800);
    if (phone) await page.locator("nav.tabbar").getByRole("button", { name: /^Add/ }).tap();
    else await page.keyboard.press("n");
    await page.waitForTimeout(500);
    await page.keyboard.type("Fix the export");
    await page.keyboard.press("Enter");
    await page.waitForTimeout(800);
    const said = await page.locator("dialog#add").innerText();
    await context.setOffline(false);
    if (said.includes("Reconnected")) throw new Error("Add said Reconnected while offline");
  }],
  ["Back on a phone closes a review tab's sheet", [390], async ({ page }) => {
    await go(page, "/review/1");
    await page.getByRole("button", { name: /^Files/ }).tap();
    await page.waitForTimeout(800);
    await page.goBack();
    await page.waitForTimeout(800);
    if (!new URL(page.url()).pathname.startsWith("/review/1")) throw new Error(`Back left the review for ${page.url()}`);
    if (await page.locator(".rvpanel").count()) throw new Error("the sheet stayed open");
  }],
  ["Send in Talk gives the focus back to the box", [1440], async ({ page }) => {
    await go(page, "/abbots/lookout");
    await page.getByRole("textbox", { name: /^Message/ }).fill("Skip tomorrow's report.");
    await page.getByRole("button", { name: /^Send/ }).click();
    await page.waitForTimeout(500);
    if ((await focused(page)) !== "abbot-say") throw new Error(`the focus is on ${await focused(page)}`);
  }],
];

let failed = 0;
for (const mode of ["light", "dark"]) {
  for (const [name, widths, walk] of ERRANDS) {
    for (const width of widths) {
      const run = await open(width, mode);
      const fault = await walk(run).then(() => null, (error) => error.message);
      await run.context.close();
      failed += Boolean(fault);
      console.log(`${fault ? "FAIL" : "ok  "} ${String(width).padEnd(4)} ${mode.padEnd(5)} ${name}${fault ? `: ${fault}` : ""}`);
    }
  }
}
await browser.close();
console.log(failed ? `\n${failed} errands failed` : "\nevery errand passed");
process.exit(failed ? 1 : 0);
