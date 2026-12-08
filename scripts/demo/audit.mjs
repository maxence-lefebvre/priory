// Prints the numbers docs/design/ui-polish.md tracks, so each of its slices can show them before and after.
// Usage: PLAYWRIGHT=/path/to/playwright-core/index.mjs node scripts/demo/audit.mjs [CHROMIUM]
// It reads crates/priory-core/web/app.css, then opens each page of the demo `serve.sh` serves, at 1440 and
// 390 px. With $WEB set to crates/priory-core/web, the page loads that folder's bundle and app.css, as
// shoot.mjs does. CHROMIUM defaults to the browser Playwright installed.
import { readFileSync } from "node:fs";
import { join } from "node:path";

const web = process.env.WEB;
const css = readFileSync("crates/priory-core/web/app.css", "utf8");
// The sizes of DESIGN.md's type scale, in px.
const SCALE = [11, 12, 12.5, 13, 14, 15, 16, 17, 18, 20, 22, 28, 32, 34, 40];
const type = [...css.matchAll(/\bfont(?:-size)?:\s*([^;}]+)/g)].map((m) => m[1]).filter((v) => v.trim() !== "inherit");
const literal = type.filter((v) => !v.includes("var(--type") && /\d(\.\d+)?px/.test(v));
const offScale = [...new Set(literal.flatMap((v) => [...v.matchAll(/\b(\d+(?:\.\d+)?)px/g)].map((m) => +m[1])).filter((px) => !SCALE.includes(px)))];
const spacing = [...css.matchAll(/\b(?:padding|margin|gap|row-gap|column-gap)[a-z-]*:\s*([^;}]+)/g)].flatMap((m) => [...m[1].matchAll(/\b(\d+(?:\.\d+)?)px/g)].map((n) => +n[1]));
const radii = new Set([...css.matchAll(/border-radius:\s*([^;}]+)/g)].map((m) => m[1].trim()));
console.log("app.css");
console.log(`  type declarations with a literal size: ${literal.length} of ${type.length}`);
console.log(`  sizes off the type scale: ${offScale.sort((a, b) => a - b).join(", ") || "none"}`);
console.log(`  spacing px values off the 4 px grid: ${spacing.filter((px) => px % 4).length} of ${spacing.length}`);
console.log(`  border-radius forms: ${radii.size}`);
console.log(`  :hover rules: ${(css.match(/:hover/g) ?? []).length}`);
console.log(`  skeleton rules: ${(css.match(/skeleton/g) ?? []).length}`);

const { chromium } = await import(process.env.PLAYWRIGHT ?? "playwright");
const PAGES = ["/", "/asks", "/tasks", "/tasks/1", "/runs", "/inbox", "/queue", "/reports", "/workflow", "/costs", "/journals", "/memories", "/more", "/settings/appearance", "/terminal", "/batches/1", "/nowhere"];
const browser = await chromium.launch({ executablePath: process.argv[2] });
for (const [width, height] of [[1440, 900], [390, 844]]) {
  console.log(`\npages at ${width} px: title size, title left, content width, text sizes, control heights`);
  const titles = new Set();
  const heights = new Set();
  for (const path of PAGES) {
    const context = await browser.newContext({ viewport: { width, height }, isMobile: width < 600, hasTouch: width < 600 });
    await context.addInitScript(() => localStorage.setItem("priory.token", "demo-token"));
    if (web) {
      await context.route(/\/app\.(js|css)$/, (route) => {
        const isCss = route.request().url().endsWith(".css");
        route.fulfill({ contentType: isCss ? "text/css" : "text/javascript", body: readFileSync(join(web, isCss ? "app.css" : "dist/app.js")) });
      });
    }
    const page = await context.newPage();
    await page.goto(`http://127.0.0.1:7391${path}`, { waitUntil: "load" });
    await page.waitForTimeout(2500);
    const row = await page.evaluate(() => {
      const shown = (el) => { const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== "hidden"; };
      // The page's own title: its visible h1, or the top bar's title on a phone.
      const h1 = [...document.querySelectorAll("h1")].find((el) => shown(el) && !el.classList.contains("sr") && !el.closest(".drawer"));
      const region = h1?.closest("[role=region], .list, .panel, main") ?? document.body;
      const texts = [...region.querySelectorAll("*")].filter((el) => shown(el) && [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim()));
      const right = Math.max(...texts.map((el) => el.getBoundingClientRect().right));
      const left = Math.min(...texts.map((el) => el.getBoundingClientRect().left));
      // Appearance's theme previews draw scaled controls, and a radio or checkbox is no control height.
      const controls = [...region.querySelectorAll("button, a.btn, select, input:not([type=radio], [type=checkbox]), summary")]
        .filter((el) => shown(el) && [null, document.documentElement].includes(el.parentElement.closest("[data-theme]")));
      return {
        title: h1 ? getComputedStyle(h1).fontSize : "none",
        x: h1 ? Math.round(h1.getBoundingClientRect().left) : "-",
        width: texts.length ? Math.round(right - left) : 0,
        sizes: new Set(texts.map((el) => getComputedStyle(el).fontSize)).size,
        heights: [...new Set(controls.map((el) => Math.round(el.getBoundingClientRect().height)))].sort((a, b) => a - b).join("/"),
      };
    });
    if (row.title !== "none") titles.add(row.title);
    for (const h of row.heights.split("/").filter(Boolean)) heights.add(+h);
    console.log(`  ${path.padEnd(22)} ${row.title.padEnd(6)} ${String(row.x).padEnd(5)} ${String(row.width).padEnd(6)} ${String(row.sizes).padEnd(4)} ${row.heights}`);
    await context.close();
  }
  console.log(`  distinct title sizes: ${titles.size} (${[...titles].join(", ")})`);
  console.log(`  distinct control heights: ${heights.size} (${[...heights].sort((a, b) => a - b).join(", ")})`);
}
await browser.close();
