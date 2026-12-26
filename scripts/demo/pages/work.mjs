import { ROWS, opensOnClick } from "../cells.mjs";

// What the page reads once the revision moves, sorted.
export const reads = [
  ["/work", "/api/abbots/order /api/desk /api/queue /api/runbooks /api/runs?live=1 /api/tasks"],
  ["/tasks/1", "/api/abbots/order /api/asks /api/desk /api/tasks /api/tasks/1"],
];

// Work's groups by turn, each a list of task rows.
const GROUPS = ["#work-agents", "#work-room", "#work-world", "#work-you"];
const ROOM = 'document.querySelector("#work-room .scroll")';
const MENU = 'document.querySelector("#work-room details.move")';
const HELD = '({ row: document.querySelector("#work-room .row[data-href]") })';
const DOWN = '["/api/desk", "/api/asks", "/api/views", "/api/tasks", "/api/queue"]';

export async function check({ hooked, evaluate, until, sleep, change, screen, page }) {
  for (const [width, height] of [[320, 800], [390, 844], [1280, 800]]) {
    await screen(width, height);
    await hooked(`at ${width} px, no part of a Work row's meta line overlaps another or passes its edge, and no step word or key part that fits breaks`, "/work", 'document.querySelector("#app .row[data-href]")', {}, async () => {
      await sleep(500);
      return evaluate(ROWS());
    });
  }
  // On a phone a click on a row opens its task's page.
  await screen(390, 844);
  for (const list of GROUPS) {
    await hooked(`on a phone, a click on a row of ${list} opens its address`, "/work", `document.querySelector("${list} [data-href]")`, {}, () => opensOnClick(evaluate, until, list));
  }
  // On a wide screen it opens the side pane, which replaces the address.
  await screen(1440, 900);
  await hooked("on a wide screen, a click on a row opens its task in the side pane", "/work", 'document.querySelector("#work-world [data-pane]")', {}, async () => {
    const id = await evaluate('(() => { const row = document.querySelector("#work-world [data-pane]"); row.querySelector(".ti").click(); return row.dataset.pane; })()');
    await until(`new URLSearchParams(location.search).get("task") === ${JSON.stringify(id)}`, "the pane's address");
    await until('document.querySelector(".wpane #task")', "the pane's task");
    return true;
  });
  await hooked("Work keeps its rows, a facet's focus and the queue's scroll through a refresh", "/work", `${ROOM}?.querySelector(".row[data-href]")`, {}, async () => {
    await sleep(1500);
    await evaluate(`globalThis.held = ${HELD}; document.querySelector("#app .facet summary").focus(); ${ROOM}.scrollTop = 20; reads.length = 0`);
    const scroll = await evaluate(`${ROOM}.scrollTop`);
    change();
    await until('reads.includes("/api/tasks")', "Work to read again");
    await sleep(1000);
    const found = await evaluate(`({ same: ${HELD}.row === held.row, focus: document.activeElement.matches(".facet summary"), scroll: ${ROOM}.scrollTop })`);
    return found.same && found.focus && found.scroll === scroll ? true : { ...found, before: scroll };
  });
  await hooked("the queue keeps an open Move menu and its focus through a refresh", "/work", MENU, {}, async () => {
    await sleep(1500);
    await evaluate(`${MENU}.querySelector("summary").click()`);
    await until(`${MENU}.open`, "the Move menu to open");
    await evaluate(`globalThis.held = ${HELD}; globalThis.menu = ${MENU}; menu.querySelector("summary").focus(); reads.length = 0`);
    change();
    await until('reads.includes("/api/queue")', "the queue to read again");
    await sleep(1000);
    const found = await evaluate(`({ same: ${HELD}.row === held.row && ${MENU} === menu, open: menu.open, focus: document.activeElement === menu.querySelector("summary") })`);
    return found.same && found.open && found.focus ? true : found;
  });
  await hooked("a refused Move says why under its row, closes its menu and gives its button the focus; Esc closes a menu", "/work", MENU, { reply: { error: "refused by the check" } }, async () => {
    await sleep(1500);
    await evaluate(`${MENU}.querySelector("summary").click()`);
    await until(`${MENU}.open && ${MENU}.querySelector(".pick button")`, "the Move menu to open");
    await evaluate(`${MENU}.querySelector(".pick button").click()`);
    await until('document.querySelector("#work-room .note.warn")', "the refusal");
    const sent = await evaluate(`({ posts, open: ${MENU}.open, focus: document.activeElement?.id, note: document.querySelector("#work-room .note.warn").innerText, menu: ${MENU}.querySelector("summary").id })`);
    await evaluate(`${MENU}.querySelector("summary").click()`);
    await until(`${MENU}.open`, "the Move menu to open again");
    await page("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await sleep(300);
    const closed = await evaluate(`!${MENU}.open && document.activeElement === ${MENU}.querySelector("summary")`);
    const moved = sent.posts.length === 1 && sent.posts[0][0].endsWith("/move") && typeof sent.posts[0][1].revision === "number";
    return moved && !sent.open && sent.focus === sent.menu && sent.note.startsWith("The state changed since this page loaded.") && closed ? true : { ...sent, closed };
  });
  // A refusal that lands before the drop settles, as the hook's does, still draws the row back.
  await hooked("a drag the server refuses puts the row back where it was", "/work", 'document.querySelectorAll("#work-room [role=listitem]").length > 2', { reply: { error: "refused by the check" } }, async () => {
    await sleep(1500);
    const at = await evaluate('(() => { const rows = [...document.querySelectorAll("#work-room [role=listitem]")]; const box = (row) => row.getBoundingClientRect(); return { x: box(rows[0]).x + 80, y: box(rows[0]).y + 20, to: box(rows[2]).y + 20, before: rows.map((row) => row.dataset.taskId).join() }; })()');
    await page("Input.dispatchMouseEvent", { type: "mousePressed", x: at.x, y: at.y, button: "left", buttons: 1, clickCount: 1 });
    await sleep(300);
    for (let step = 1; step <= 10; step++) {
      await page("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y + ((at.to - at.y) * step) / 10, button: "left", buttons: 1 });
      await sleep(30);
    }
    await page("Input.dispatchMouseEvent", { type: "mouseReleased", x: at.x, y: at.to, button: "left", buttons: 0, clickCount: 1 });
    await until("posts.length", "the move");
    await sleep(1500);
    const after = await evaluate('[...document.querySelectorAll("#work-room [role=listitem]")].map((row) => row.dataset.taskId).join()');
    return after === at.before || { ...at, after };
  });
  await hooked("Work whose first read fails says why in its place, and draws its rows once it reads", "/work", 'document.querySelector("#app .pagestate")', { cold: true, fails: ["/api/tasks"] }, async () => {
    const said = await evaluate('document.querySelector("#app .pagestate")?.innerText ?? ""');
    await evaluate("hook.fails = []");
    await until('document.querySelector("#app .row[data-href]")', "the rows");
    return said.startsWith("Could not load tasks") && said.includes("Details: GET /api/tasks, 500.") ? true : said;
  });
  await hooked("offline, Work keeps its rows and says it reconnects", "/work", `${ROOM}?.querySelector(".row[data-href]")`, {}, async () => {
    await sleep(1500);
    await evaluate(`globalThis.held = ${HELD}; hook.fails = ${DOWN}`);
    change();
    await until('document.querySelector(".conn")?.innerText === "reconnecting"', "the session to fail");
    await sleep(1000);
    const found = await evaluate(`({ same: ${HELD}.row === held.row, stale: document.querySelector(".stale")?.innerText ?? "" })`);
    await evaluate("hook.fails = []");
    await until('!document.querySelector(".conn")', "the session to heal");
    return found.same && found.stale.startsWith("Reconnecting") ? true : found;
  });
  await screen(390, 844);
  await hooked("offline on a phone, the reconnecting strip sits under the page's top bar", "/work", 'document.querySelector("#app .row[data-href]")', {}, async () => {
    await sleep(1500);
    await evaluate(`hook.fails = ${DOWN}`);
    change();
    await until('document.querySelector("#app > .stale")', "the strip");
    const found = await evaluate('({ top: document.querySelector("#app .top").getBoundingClientRect().bottom, strip: document.querySelector("#app > .stale").getBoundingClientRect().top })');
    await evaluate("hook.fails = []");
    await until('!document.querySelector(".conn")', "the session to heal");
    return found.strip >= found.top ? true : found;
  });
  await screen(1440, 900);
}
