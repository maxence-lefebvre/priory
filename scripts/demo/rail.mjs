// Checks the abbot rail's drag (DESIGN.md, Abbot panel) on the demo that `serve.sh` serves, with
// the daemon's content security policy in force: a held press with no move opens the abbot, a held
// press then a move drags it while the others make way, a quick swipe scrolls, Escape puts the row
// back, Alt+Up and Alt+Down reorder, and a drag leaves no page-wide style behind. It answers the
// order's read and save itself, since the demo has no daemon to save it, and the events wait, so it
// can bring another device's order or refuse a save in the middle of a drag.
// Usage: PLAYWRIGHT=/path/to/playwright-core/index.mjs node scripts/demo/rail.mjs [chromium|firefox|webkit]
// Chromium checks touch on a 1024 px touch screen and a mouse at 1280 px, then that a 390 px phone
// keeps More's Edit order. Firefox and WebKit check the mouse only: Playwright sends touch only to
// Chromium. With $WEB set to crates/priory-core/web, the page loads that folder's bundle and app.css
// in place of the server's, as refresh.mjs does. $BASE replaces http://127.0.0.1:7391.
import { readFileSync } from "node:fs";
import { join } from "node:path";

const playwright = await import(process.env.PLAYWRIGHT ?? "playwright");
const engine = process.argv[2] ?? "chromium";
const BASE = process.env.BASE ?? "http://127.0.0.1:7391";
const browser = await playwright[engine].launch();
let failed = 0;
const check = (name, ok, detail = "") => {
  if (!ok) failed++;
  console.log(`${ok ? "ok  " : "FAIL"} ${name}${detail ? `: ${detail}` : ""}`);
};

async function open({ width, height, touch = false, reducedMotion = "no-preference" }) {
  // No service worker: its fetches would pass by the routes below in Firefox and WebKit.
  const context = await browser.newContext({ viewport: { width, height }, hasTouch: touch, reducedMotion, serviceWorkers: "block" });
  await context.addInitScript(() => localStorage.setItem("priory.token", "demo-token"));
  const web = process.env.WEB;
  if (web) {
    await context.route(/\/app\.(js|css)$/, (route) => {
      const css = route.request().url().endsWith(".css");
      route.fulfill({ contentType: css ? "text/css" : "text/javascript", body: readFileSync(join(web, css ? "app.css" : "dist/app.js")) });
    });
  }
  // The demo has no daemon to save the order, so its writes answer 503: keep the order here. While
  // `gate` is set, a save waits for it, then is refused.
  const server = { order: [], gate: null };
  await context.route("**/api/abbots/order", async (route) => {
    const json = (status, body) => route.fulfill({ status, contentType: "application/json", body: JSON.stringify(body) });
    if (route.request().method() !== "POST") return json(200, { order: server.order });
    if (!server.gate) {
      server.order = route.request().postDataJSON().order;
      return json(200, { ok: true });
    }
    await server.gate;
    json(500, { error: "refused by the check" });
  });
  // The events wait answers only on `moved()`: the page then reads what is on screen again. After an
  // answer, the page waits 5 s before its next wait, so `moved()` waits for that one.
  let waits = [];
  let revision = 1_000_000;
  await context.route("**/api/events?*", (route) => waits.push(route));
  server.moved = async () => {
    for (let tries = 0; !waits.length && tries < 100; tries++) await new Promise((resolve) => setTimeout(resolve, 100));
    revision++;
    for (const wait of waits.splice(0)) wait.fulfill({ contentType: "application/json", body: JSON.stringify({ revision }) });
  };
  /** Refuses the saves from now on, once the returned function is called. */
  server.refuse = () => {
    let open;
    server.gate = new Promise((resolve) => (open = resolve));
    return () => {
      server.gate = null;
      open();
    };
  };
  const page = await context.newPage();
  const errors = [];
  page.on("console", (message) => message.type() === "error" && errors.push(message.text()));
  page.on("pageerror", (error) => errors.push(error.message));
  await page.goto(`${BASE}/`, { waitUntil: "load" });
  return { context, page, errors, server };
}

/** Drives one rail with a mouse, or with touch through the DevTools protocol. */
async function rail(page, context, touch) {
  const cdp = touch ? await context.newCDPSession(page) : null;
  // WebKit leaves a placeholder copy of the lifted row in the list: skip it.
  const row = (n) => page.locator(".rail a.abbot:not([data-dnd-placeholder])").nth(n);
  const at = async (n) => {
    const box = await row(n).boundingBox();
    return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  };
  const touchAt = (type, point) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: point ? [point] : [] });
  const down = (point) => (touch ? touchAt("touchStart", point) : page.mouse.move(point.x, point.y).then(() => page.mouse.down()));
  const to = (point) => (touch ? touchAt("touchMove", point) : page.mouse.move(point.x, point.y));
  const up = () => (touch ? touchAt("touchEnd") : page.mouse.up());
  // Moves in steps, and returns the most rail rows seen animating at once.
  const glide = async (from, end, steps, pause) => {
    let most = 0;
    for (let step = 1; step <= steps; step++) {
      await to({ x: from.x + ((end.x - from.x) * step) / steps, y: from.y + ((end.y - from.y) * step) / steps });
      await page.waitForTimeout(pause);
      most = Math.max(most, await page.evaluate(() => new Set(document.getAnimations().filter((animation) => animation.playState === "running" && !animation.effect?.target?.hasAttribute("data-dnd-dragging") && animation.effect?.target?.closest?.(".rail")).map((animation) => animation.effect.target)).size));
    }
    return most;
  };
  const names = () => page.locator(".rail a.abbot:not([data-dnd-placeholder]) .name").allTextContents();
  const ids = async () => (await page.locator(".rail a.abbot:not([data-dnd-placeholder])").evaluateAll((rows) => rows.map((row) => row.getAttribute("href")))).map((href) => decodeURIComponent(href.split("/").pop()));
  const focused = () => page.evaluate(() => document.activeElement?.closest?.(".rail a.abbot")?.getAttribute("href")?.split("/").pop() ?? document.activeElement?.tagName);
  // Holds row `from` and drags it onto row `onto`, and lets go unless `hold`.
  const drag = async (from, onto, hold = false) => {
    const start = await at(from);
    const end = await at(onto);
    await down(start);
    await page.waitForTimeout(200);
    await glide(start, { x: start.x, y: end.y + (onto > from ? 8 : -8) }, 12, 50);
    await page.waitForTimeout(300);
    if (!hold) {
      await up();
      await page.waitForTimeout(500);
    }
  };
  const saves = [];
  page.on("request", (request) => request.method() === "POST" && request.url().endsWith("/api/abbots/order") && saves.push(request.postDataJSON().order));
  const sheets = () => page.evaluate(() => document.adoptedStyleSheets.length);
  return { row, at, down, to, up, glide, names, ids, focused, drag, saves, sheets };
}

// Page-wide rules a drag must take away: a rule that matches outside a dragged row.
const leftovers = (page) => page.evaluate(() => document.adoptedStyleSheets.flatMap((sheet) => [...sheet.cssRules].map((rule) => rule.cssText)).filter((text) => /user-select|cursor/.test(text) && !text.includes("[data-dnd")));
const selectable = (page) => page.evaluate(() => getComputedStyle(document.querySelector("main") ?? document.body).userSelect !== "none");
const policy = (errors) => errors.filter((text) => /Content Security Policy|Refused to/i.test(text));
// What dnd-kit's own Accessibility plugin adds: a second live region, which would say each drag twice.
const dndSpeaks = (page) => page.locator("[id^='dnd-kit-announcement'], [id^='dnd-kit-description'], .rail [aria-roledescription]").count();
/** `list` with `id` moved to place `to`, as the rail's drop moves it. */
const moveById = (list, id, to) => {
  const rest = list.filter((each) => each !== id);
  rest.splice(Math.min(to, rest.length), 0, id);
  return list.includes(id) ? rest : list;
};
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

async function drags(label, { width, touch }) {
  const { context, page, errors } = await open({ width, height: 900, touch });
  await page.locator(".rail a.abbot").first().waitFor();
  const r = await rail(page, context, touch);
  const before = await r.sheets();

  // A held press, released with no move, opens the abbot.
  const first = await r.row(0).getAttribute("href");
  await r.down(await r.at(0));
  await page.waitForTimeout(300);
  await r.up();
  await page.waitForURL(`**${first}`, { timeout: 3000 }).catch(() => {});
  check(`${label}: a held press with no move opens the abbot`, new URL(page.url()).pathname === first, page.url());
  check(`${label}: and starts no drag`, r.saves.length === 0);

  // A press held 150 ms, then moved, lifts the row; the rows it passes slide aside; the drop saves.
  const order = await r.names();
  const from = await r.at(0);
  const past = await r.at(2);
  const passed = await r.row(1).boundingBox();
  await r.down(from);
  await page.waitForTimeout(200);
  // 50 ms a step: headless WebKit runs its animation frames late when the moves come faster.
  const sliding = await r.glide(from, { x: from.x, y: past.y + 8 }, 12, 50);
  await page.waitForTimeout(300);
  const lifted = await page.locator(".rail a.abbot[data-dnd-dragging]").count();
  const moved = await page.locator(".rail a.abbot", { hasText: order[1] }).boundingBox();
  const during = await r.sheets();
  const wide = (await leftovers(page)).length;
  check(`${label}: the held row lifts`, lifted === 1);
  check(`${label}: dnd-kit adds no live region of its own`, (await dndSpeaks(page)) === 0);
  check(`${label}: the rows it passes slide aside`, sliding > 0 && moved.y < passed.y - 20, `${sliding} rows animated, ${passed.y} to ${moved.y}`);
  await r.up();
  await page.waitForTimeout(500);
  const dropped = [order[1], order[2], order[0], ...order.slice(3)];
  check(`${label}: the drop saves the new order`, JSON.stringify(await r.names()) === JSON.stringify(dropped) && r.saves.length === 1, (await r.names()).join(", "));
  check(`${label}: the live region says where it went`, (await page.locator("#announce").textContent()) === `${order[0]} moved to position 3 of ${order.length}.`);
  check(`${label}: the drag added its sheets, with its page-wide rules`, during > before && wide > 0, `${before} to ${during}, ${wide} page-wide rules`);
  check(`${label}: a drop leaves no page-wide style`, (await leftovers(page)).length === 0, (await leftovers(page)).join(" "));
  check(`${label}: text can be selected after a drop`, await selectable(page));
  const kept = await r.sheets();

  // Alt+Down and Alt+Up move the focused abbot, keep its focus and save each move.
  const shown = await r.names();
  const focused = () => page.evaluate(() => document.activeElement?.querySelector(".name")?.textContent);
  check(`${label}: the dragged abbot keeps the focus after the drop`, (await focused()) === order[0], await r.focused());
  await r.row(0).focus();
  await page.keyboard.press("Alt+ArrowDown");
  await page.waitForTimeout(300);
  check(`${label}: Alt+Down moves the focused abbot`, (await r.names())[1] === shown[0] && r.saves.length === 2);
  check(`${label}: and keeps its focus`, (await focused()) === shown[0]);
  await page.keyboard.press("Alt+ArrowUp");
  await page.waitForTimeout(300);
  check(`${label}: Alt+Up moves it back`, JSON.stringify(await r.names()) === JSON.stringify(shown) && r.saves.length === 3 && (await focused()) === shown[0]);

  // A short window, so the rail scrolls: a quick swipe, a move within the first 150 ms, scrolls it
  // and lifts nothing, and a drag to its bottom edge scrolls it under the row.
  await page.setViewportSize({ width, height: 520 });
  await page.waitForTimeout(300);
  const scroller = page.locator(".rail");
  const top = () => scroller.evaluate((el) => el.scrollTop);
  const start = await r.at(0);
  if (touch) {
    await r.down(start);
    await r.glide(start, { x: start.x, y: start.y - 120 }, 6, 10);
    await r.up();
  } else {
    await r.down(start);
    await r.glide(start, { x: start.x, y: start.y - 60 }, 4, 10);
    await r.up();
    await page.mouse.wheel(0, 120);
  }
  await page.waitForTimeout(400);
  check(`${label}: a quick swipe scrolls the rail`, (await top()) > 0, `scrolled ${await top()} px`);
  check(`${label}: and lifts nothing`, r.saves.length === 3 && JSON.stringify(await r.names()) === JSON.stringify(shown));
  await scroller.evaluate((el) => (el.scrollTop = 0));
  await page.waitForTimeout(200);
  const box = await scroller.boundingBox();
  const edge = await r.at(0);
  await r.down(edge);
  await page.waitForTimeout(200);
  await r.glide(edge, { x: edge.x, y: box.y + box.height - 4 }, 12, 25);
  await page.waitForTimeout(1200);
  check(`${label}: a drag at the edge scrolls the rail`, (await top()) > 0, `scrolled ${await top()} px`);
  await page.keyboard.press("Escape");
  await page.waitForTimeout(300);
  await r.up();
  await page.waitForTimeout(400);
  check(`${label}: Escape puts the row back and saves nothing`, JSON.stringify(await r.names()) === JSON.stringify(shown) && r.saves.length === 3);
  check(`${label}: the sheets stop growing after the first drag`, (await r.sheets()) === kept, `${kept} to ${await r.sheets()}`);

  check(`${label}: the console shows no policy error`, policy(errors).length === 0, policy(errors).join(" / "));
  if (errors.length) console.log(`     other console errors: ${errors.join(" / ")}`);
  await context.close();
}

/**
 * The order changes during a drag: another device saves one, or the save of the drag before is
 * refused. The rail then shows the order it saved, moves the dragged abbot and no other, keeps the
 * focus on it, and leaves the page's own Escape alone.
 */
async function races(label) {
  const { context, page, server } = await open({ width: 1280, height: 900 });
  await page.goto(`${BASE}/asks/3`, { waitUntil: "load" });
  await page.locator(".rail a.abbot").first().waitFor();
  const r = await rail(page, context, false);

  // Escape cancels a drag on an open ask, and keeps the ask open.
  const start = await r.ids();
  await r.drag(0, 2, true);
  await page.keyboard.press("Escape");
  await r.up();
  await page.waitForTimeout(600);
  check(`${label}: Escape during a drag keeps the ask open`, new URL(page.url()).pathname === "/asks/3", page.url());
  check(`${label}: and the focus on the abbot`, (await r.focused()) === start[0], await r.focused());
  check(`${label}: and puts the row back`, same(await r.ids(), start) && r.saves.length === 0, (await r.ids()).join(" "));

  // Another device's order arrives during a drag, then Escape: the rail shows that order.
  const before = await r.ids();
  await r.drag(0, 2, true);
  const newer = [before.at(-1), ...before.slice(0, -1)];
  server.order = newer;
  await server.moved();
  await page.waitForTimeout(800);
  await page.keyboard.press("Escape");
  await r.up();
  await page.waitForTimeout(600);
  check(`${label}: another device's order during a drag, then Escape, shows that order`, same(await r.ids(), newer) && r.saves.length === 0, (await r.ids()).join(" "));

  // Another device's order arrives during a drag, then the drop: the dragged abbot moves onto it.
  const now = await r.ids();
  const dragged = now[0];
  await r.drag(0, 2, true);
  const third = [now.at(-1), ...now.slice(0, -1)];
  server.order = third;
  await server.moved();
  await page.waitForTimeout(800);
  await r.up();
  await page.waitForTimeout(600);
  const kept = moveById(third, dragged, 2);
  check(`${label}: another device's order during a drag, then a drop, moves only the dragged abbot onto it`, same(await r.ids(), kept) && same(r.saves.at(-1), kept) && same(server.order, kept), `${(await r.ids()).join(" ")}, saved ${r.saves.at(-1)?.join(" ")}`);
  check(`${label}: the focus stays on the dragged abbot`, (await r.focused()) === dragged, await r.focused());
  const menu = await page.locator(`.rail a.abbot[href$="/${dragged}"]`).evaluate((row) => row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })));
  check(`${label}: its context menu opens from the keyboard after the drag`, menu);
  const shown = await r.ids();
  await page.keyboard.press("Alt+ArrowUp");
  await page.waitForTimeout(300);
  const raised = moveById(shown, dragged, 1);
  check(`${label}: Alt+Up moves it right after the drag`, same(await r.ids(), raised) && (await r.focused()) === dragged, (await r.ids()).join(" "));

  // The save of one drag is refused while the next is held: the rail ends on the order it saved last.
  const saved = await r.ids();
  const release = server.refuse();
  await r.drag(0, 2);
  const lifted = await r.ids();
  const second = lifted[2];
  await r.drag(2, 1, true);
  release();
  await page.waitForTimeout(600);
  await r.up();
  await page.waitForTimeout(600);
  const last = moveById(saved, second, 1);
  check(`${label}: a save refused during the next drag ends on the order saved last`, same(await r.ids(), last) && same(server.order, last), `${(await r.ids()).join(" ")}, saved ${server.order.join(" ")}`);

  // A drop back in its own place saves nothing, so another device's move of that abbot stays.
  const place = await r.ids();
  await r.drag(0, 0, true);
  const elsewhere = [...place.slice(1), place[0]];
  server.order = elsewhere;
  await server.moved();
  await page.waitForTimeout(800);
  const count = r.saves.length;
  await r.up();
  await page.waitForTimeout(600);
  check(`${label}: a drop in its own place keeps another device's move of it`, same(await r.ids(), elsewhere) && r.saves.length === count && same(server.order, elsewhere), (await r.ids()).join(" "));
  await context.close();
}

/**
 * The focus the person puts somewhere during the drop's settle stays there: a search box clicked
 * right after a drop keeps every key typed into it, and a box focused before a touch drag keeps it.
 */
async function typing(label, { width, touch }) {
  const { context, page } = await open({ width, height: 900, touch });
  await page.goto(`${BASE}/tasks`, { waitUntil: "load" });
  await page.locator(".rail a.abbot").first().waitFor();
  const r = await rail(page, context, touch);
  const box = page.locator("input[data-search]");
  const boxed = () => page.evaluate(() => document.activeElement?.matches?.("input[data-search]") ?? false);
  // The first drag warms headless WebKit up.
  await r.drag(0, 1);
  await r.drag(0, 2, true);
  await r.up();
  await box.click();
  await page.keyboard.type("abcdefghijk", { delay: 30 });
  await page.waitForTimeout(500);
  check(`${label}: a search box clicked right after a drop keeps every key`, (await box.inputValue()) === "abcdefghijk" && (await boxed()), `"${await box.inputValue()}", focus on ${await r.focused()}`);
  if (touch) {
    await box.fill("");
    await box.focus();
    await r.drag(0, 2);
    check(`${label}: a box focused before a touch drag keeps the focus`, await boxed(), `focus on ${await r.focused()}`);
  }
  await context.close();
}

/** With reduced motion, the rows a drag passes reach their places with no transition. */
async function reduced() {
  const { context, page } = await open({ width: 1280, height: 900, reducedMotion: "reduce" });
  await page.locator(".rail a.abbot").first().waitFor();
  const r = await rail(page, context, false);
  const passed = (await r.names())[1];
  const was = (await r.row(1).boundingBox()).y;
  const from = await r.at(0);
  const past = await r.at(1);
  await r.down(from);
  await page.waitForTimeout(200);
  await r.glide(from, { x: from.x, y: past.y - 20 }, 6, 25);
  const running = await r.glide(past, { x: past.x, y: past.y + 30 }, 4, 25);
  const now = (await page.locator(".rail a.abbot", { hasText: passed }).boundingBox()).y;
  await r.up();
  await page.waitForTimeout(400);
  check("reduced motion: the rows a drag passes reach their places with no transition", running === 0 && now < was - 20, `${running} rows animated, ${was} to ${now}`);
  await context.close();
}

/** A phone has no rail: More's Abbots list keeps its Edit order buttons. */
async function phone() {
  const { context, page } = await open({ width: 390, height: 844, touch: true });
  await page.goto(`${BASE}/more`, { waitUntil: "load" });
  const edit = page.getByRole("button", { name: "Edit order" });
  await edit.waitFor({ timeout: 5000 }).catch(() => {});
  check("390 px: no rail, and More keeps Edit order", (await page.locator(".rail").count()) === 0 && (await edit.count()) === 1);
  await context.close();
}

if (engine === "chromium") {
  await drags("touch at 1024 px", { width: 1024, touch: true });
  await drags("mouse at 1280 px", { width: 1280, touch: false });
  await races("mouse at 1280 px");
  await typing("touch at 1024 px", { width: 1024, touch: true });
  await typing("mouse at 1280 px", { width: 1280, touch: false });
  await reduced();
  await phone();
} else {
  await drags(`${engine}, mouse at 1280 px`, { width: 1280, touch: false });
  await races(`${engine}, mouse at 1280 px`);
  await typing(`${engine}, mouse at 1280 px`, { width: 1280, touch: false });
}
await browser.close();
console.log(failed ? `${failed} checks failed` : "every check passed");
process.exit(failed ? 1 : 0);
