import { ROWS, opensOnClick } from "../cells.mjs";

// What the page reads once the revision moves, sorted.
export const reads = [
  ["/work", "/api/desk /api/queue /api/reports/unread /api/runs?live=1 /api/tasks"],
  ["/work?view=turn", "/api/desk /api/queue /api/reports/unread /api/runs?live=1 /api/tasks"],
  ["/tasks/1", "/api/asks /api/desk /api/reports/unread /api/tasks /api/tasks/1"],
];

// Work's groups By turn, each a list of task rows.
const GROUPS = ["#work-agents", "#work-room", "#work-world", "#work-you"];
const ROOM = 'document.querySelector("#work-room .scroll")';
const MENU = 'document.querySelector("#work-room .move")';
const OPEN = `${MENU}.getAttribute("aria-expanded") === "true"`;
const OPTION = 'document.querySelector("[role=menu] [data-action=move]")';
const HELD = '({ row: document.querySelector("#work-room .row[data-href]") })';
const DOWN = '["/api/desk", "/api/asks", "/api/views", "/api/tasks", "/api/queue"]';

// The room group's rows by band, as the page draws them: "today:62,4 later:7,60,61".
const BANDS = '[...document.querySelectorAll("#work-room [role=list]")].map((list) => `${list.getAttribute("aria-label").slice(5)}:${[...list.children].filter((row) => !row.hidden).map((row) => row.dataset.taskId).join()}`).join(" ")';
// A page that drew no error: none thrown, and no "Could not draw this page".
const WHOLE = '({ errors, broken: document.body.innerText.includes("Could not draw this page") })';
const key = (name, code = name, more = {}) => ({ type: "keyDown", key: name, code, ...more });

export async function check({ hooked, evaluate, until, sleep, change, screen, page }) {
  const press = async (name, code, more) => {
    await page("Input.dispatchKeyEvent", key(name, code, more));
    await page("Input.dispatchKeyEvent", { ...key(name, code, more), type: "keyUp" });
  };
  // Lifts the first row of band `from` and carries it over the first row of band `to`; `release` drops it.
  const carry = async (from, to, release = true) => {
    const at = await evaluate(`(() => { const box = (band) => document.querySelector(\`#work-room [role=list][aria-label="Band \${band}"] [role=listitem]:not([hidden])\`).getBoundingClientRect(); const a = box(${JSON.stringify(from)}), b = box(${JSON.stringify(to)}); return { x: a.x + 80, y: a.y + 20, to: b.y + 12 }; })()`);
    await page("Input.dispatchMouseEvent", { type: "mousePressed", x: at.x, y: at.y, button: "left", buttons: 1, clickCount: 1 });
    await sleep(300);
    for (let step = 1; step <= 12; step++) {
      await page("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y + ((at.to - at.y) * step) / 12, button: "left", buttons: 1 });
      await sleep(40);
    }
    await sleep(400);
    if (release) await page("Input.dispatchMouseEvent", { type: "mouseReleased", x: at.x, y: at.to, button: "left", buttons: 0, clickCount: 1 });
  };
  await screen(1440, 900);
  const ROOM_READY = 'document.querySelectorAll("#work-room [role=list]").length > 1';
  // A drag into another band: React draws the row there, the page keeps working, and the move names the band.
  for (const [how, hook] of [["accepted", { accept: true }], ["refused", { reply: { error: "refused by the check" } }], ["answered late", { accept: true, postMs: 3000 }]]) {
    await hooked(`a drag into another band that the server ${how === "refused" ? "refuses" : how === "accepted" ? "accepts" : "answers late"} draws the row where the answer puts it, with no error`, "/work?view=turn", ROOM_READY, hook, async () => {
      await sleep(1500);
      const before = await evaluate(BANDS);
      const id = await evaluate('document.querySelector("#work-room [role=list][aria-label=\'Band later\'] [role=listitem]:not([hidden])").dataset.taskId');
      const band = `document.querySelector('#work-room [data-task-id="${id}"]')?.dataset.band`;
      await carry("later", "today");
      await until("posts.length", "the move");
      const flying = await evaluate(band);
      await sleep(how === "answered late" ? 4000 : 1500);
      const found = await evaluate(`({ ...${WHOLE}, posts, bands: ${BANDS}, band: ${band} })`);
      const sent = found.posts.length === 1 && found.posts[0][1].band === "today";
      const where = how === "refused" ? found.bands === before : found.band === "today";
      const meanwhile = how !== "answered late" || flying === "today";
      return sent && where && meanwhile && !found.errors.length && !found.broken ? true : { ...found, before, flying };
    });
  }
  await hooked("Esc during a drag into another band puts the row back in its band, sends nothing, and Alt+Up on it still works", "/work?view=turn", ROOM_READY, { reply: { error: "refused by the check" } }, async () => {
    await sleep(1500);
    const before = await evaluate(BANDS);
    await carry("later", "today", false);
    await press("Escape", "Escape", { windowsVirtualKeyCode: 27 });
    await sleep(800);
    const back = await evaluate(BANDS);
    await evaluate('document.querySelector("#work-room [role=list][aria-label=\'Band later\'] [role=listitem]:nth-child(2) .meta a").focus()');
    await press("ArrowUp", "ArrowUp", { modifiers: 1, windowsVirtualKeyCode: 38 });
    await sleep(800);
    const found = await evaluate(`({ ...${WHOLE}, posts })`);
    return back === before && found.posts.length === 1 && !found.errors.length && !found.broken ? true : { ...found, before, back };
  });
  // A task with a place in the queue stays in it, whatever its turn: ENG-231 has an open ask.
  await hooked("a queued task whose turn is not the room's keeps its place, its Move and its whole sentence", "/work?view=turn", ROOM_READY, {}, async () => {
    const found = await evaluate('(() => { const row = [...document.querySelectorAll("#work-room [role=listitem]")].find((each) => each.querySelector(".mk.you")); return row ? { move: Boolean(row.querySelector(".move")), words: row.querySelector(".turn .party").getBoundingClientRect().width > 1, place: row.querySelector(".num").innerText } : null; })()');
    return found?.move && found.words && found.place.startsWith("#") ? true : found;
  });
  // An open Move menu sends the revision the queue has now, not the one it drew with.
  await hooked("a Move picked after the queue changed sends the newest revision", "/work?view=turn", MENU, { reply: { error: "refused by the check" } }, async () => {
    await sleep(1500);
    await evaluate(`${MENU}.click()`);
    await until(`${OPEN} && ${OPTION}`, "the Move menu to open");
    await evaluate("reads.length = 0");
    change();
    await until('reads.includes("/api/tasks")', "Work to read again");
    await sleep(1500);
    const now = await evaluate('fetch("/api/tasks", { headers: { Authorization: "Bearer demo-token" } }).then((reply) => reply.json()).then((body) => body.revision)');
    await evaluate(`${OPTION}.click()`);
    await until("posts.length", "the move");
    const sent = await evaluate("posts[0][1].revision");
    return sent === now ? true : { sent, now };
  });
  // Work's keys act on Work only: J and K stay the asks', and M changes no other page's address.
  for (const [path, ready] of [["/history", 'document.querySelector("#app .feed, #app .row")'], ["/tasks/3", 'document.getElementById("say")'], ["/abbots/bonjour", 'document.querySelector("#app h1")']]) {
    await hooked(`M on ${path} leaves its address alone`, path, ready, {}, async () => {
      await sleep(1000);
      await evaluate("document.activeElement?.blur()");
      const before = await evaluate("location.pathname + location.search");
      await press("m", "KeyM");
      await sleep(600);
      const after = await evaluate("location.pathname + location.search");
      return after === before || { before, after };
    });
  }
  // The Desk's All list draws turns, whose rows open the turn in the reader.
  await hooked("J on the Desk's All list opens the first turn", "/?list=all", 'document.querySelector("#app .list [href^=\'/?card=\']")', {}, async () => {
    await sleep(1000);
    const first = await evaluate('document.querySelector("#app .list [href^=\'/?card=\']").getAttribute("href")');
    await evaluate("document.activeElement?.blur()");
    await press("j", "KeyJ");
    await until('location.search.startsWith("?card=")', "J to open a card");
    const opened = await evaluate("location.pathname + location.search");
    return opened === first || { first, opened };
  });
  // A view file that draws Work in a column: one Work, as on a phone, whose keys need the focus in it.
  const COLUMN = { layout: { columns: [{ panel: "queue" }, { rows: [{ panel: "runs" }, { panel: "workflow" }] }] } };
  await hooked("a view file's column draws Work once, without the reader, and M acts only with the focus in it", "/", 'document.querySelector("#app .work .fcard")', COLUMN, async () => {
    await sleep(1500);
    const drawn = await evaluate('({ works: document.querySelectorAll("#app .work").length, floors: document.querySelectorAll("#app .floor").length, wide: Boolean(document.querySelector(".wide-board")) })');
    await evaluate("document.activeElement?.blur()");
    await press("m", "KeyM");
    await sleep(500);
    const away = await evaluate("location.search");
    await evaluate('document.querySelector("#app .work .fcard").focus()');
    await press("m", "KeyM");
    await sleep(500);
    const inside = await evaluate("location.search");
    return drawn.works === 1 && drawn.floors === 1 && !drawn.wide && !away.includes("view=turn") && inside.includes("view=turn") ? true : { ...drawn, away, inside };
  });
  for (const [width, height] of [[320, 800], [390, 844], [1280, 800]]) {
    await screen(width, height);
    await hooked(`at ${width} px, no part of a Work row's meta line overlaps another or passes its edge, and no step word or key part that fits breaks`, "/work?view=turn", 'document.querySelector("#app .row[data-href]")', {}, async () => {
      await sleep(500);
      return evaluate(ROWS());
    });
  }
  // On a phone a click on a row opens its task's page.
  await screen(390, 844);
  // The world's rows sit in folds by kind, which a tap on a kind's head opens.
  const unfold = async (list) => {
    await evaluate(`document.querySelector("${list} details.wkind:not([open]) > summary")?.click()`);
    await until(`document.querySelector("${list} [data-href]")`, `a row of ${list}`);
  };
  for (const list of GROUPS) {
    await hooked(`on a phone, a click on a row of ${list} opens its address`, "/work?view=turn", `document.querySelector("${list} :is([data-href], summary)")`, {}, async () => {
      if (list === "#work-world") await unfold(list);
      return opensOnClick(evaluate, until, list);
    });
  }
  // On a wide screen it opens the side pane, which replaces the address.
  await screen(1440, 900);
  await hooked("on a wide screen, a click on a row opens its task in the reader", "/work?view=turn", 'document.querySelector("#work-world :is([data-pane], summary)")', {}, async () => {
    await unfold("#work-world");
    const id = await evaluate('(() => { const row = document.querySelector("#work-world [data-pane]"); row.querySelector(".ti").click(); return row.dataset.pane; })()');
    await until(`new URLSearchParams(location.search).get("task") === ${JSON.stringify(id)}`, "the pane's address");
    await until('document.querySelector(".wpane #task")', "the pane's task");
    return true;
  });
  await hooked("Work keeps its rows, a facet's focus and the queue's scroll through a refresh", "/work?view=turn", `${ROOM}?.querySelector(".row[data-href]")`, {}, async () => {
    await sleep(1500);
    await evaluate(`globalThis.held = ${HELD}; document.querySelector("#app button.facet").focus(); ${ROOM}.scrollTop = 20; reads.length = 0`);
    const scroll = await evaluate(`${ROOM}.scrollTop`);
    change();
    await until('reads.includes("/api/tasks")', "Work to read again");
    await sleep(1000);
    const found = await evaluate(`({ same: ${HELD}.row === held.row, focus: document.activeElement.matches("button.facet"), scroll: ${ROOM}.scrollTop })`);
    return found.same && found.focus && found.scroll === scroll ? true : { ...found, before: scroll };
  });
  await hooked("the queue keeps an open Move menu and its focus through a refresh", "/work?view=turn", MENU, {}, async () => {
    await sleep(1500);
    await evaluate(`${MENU}.click()`);
    await until(OPEN, "the Move menu to open");
    await evaluate(`globalThis.held = ${HELD}; globalThis.menu = ${MENU}; reads.length = 0`);
    change();
    await until('reads.includes("/api/queue")', "the queue to read again");
    await sleep(1000);
    const found = await evaluate(`({ same: ${HELD}.row === held.row && ${MENU} === menu, open: ${OPEN}, focus: Boolean(document.activeElement.closest("[role=menu]")) })`);
    return found.same && found.open && found.focus ? true : found;
  });
  await hooked("a refused Move says why under its row, closes its menu and gives its button the focus; Esc closes a menu", "/work?view=turn", MENU, { reply: { error: "refused by the check" } }, async () => {
    await sleep(1500);
    await evaluate(`${MENU}.click()`);
    await until(`${OPEN} && ${OPTION}`, "the Move menu to open");
    await evaluate(`${OPTION}.click()`);
    await until('document.querySelector("#work-room .note.warn")', "the refusal");
    const sent = await evaluate(`({ posts, open: ${OPEN}, focus: document.activeElement?.id, note: document.querySelector("#work-room .note.warn").innerText, menu: ${MENU}.id })`);
    await evaluate(`${MENU}.click()`);
    await until(OPEN, "the Move menu to open again");
    await page("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await sleep(300);
    const closed = await evaluate(`!(${OPEN}) && document.activeElement === ${MENU}`);
    const moved = sent.posts.length === 1 && sent.posts[0][0].endsWith("/move") && typeof sent.posts[0][1].revision === "number";
    return moved && !sent.open && sent.focus === sent.menu && sent.note.startsWith("The state changed since this page loaded.") && closed ? true : { ...sent, closed };
  });
  // A refusal that lands before the drop settles, as the hook's does, still draws the row back.
  await hooked("a drag the server refuses puts the row back where it was", "/work?view=turn", 'document.querySelectorAll("#work-room [role=listitem]").length > 2', { reply: { error: "refused by the check" } }, async () => {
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
  await hooked("Work whose first read fails says why in its place, and draws its rows once it reads", "/work?view=turn", 'document.querySelector("#app .pagestate")', { cold: true, fails: ["/api/tasks"] }, async () => {
    const said = await evaluate('document.querySelector("#app .pagestate")?.innerText ?? ""');
    await evaluate("hook.fails = []");
    await until('document.querySelector("#app .row[data-href]")', "the rows");
    return said.startsWith("Could not load tasks") && said.includes("Details: GET /api/tasks, 500.") ? true : said;
  });
  await hooked("offline, Work keeps its rows and says it reconnects", "/work?view=turn", `${ROOM}?.querySelector(".row[data-href]")`, {}, async () => {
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
  await hooked("offline on a phone, the reconnecting strip sits under the page's top bar", "/work?view=turn", 'document.querySelector("#app .row[data-href]")', {}, async () => {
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
  // On the floor, J moves the focus from card to card and opens each in the reader.
  await hooked("J on the floor focuses the next card and opens it in the reader", "/work", 'document.querySelectorAll("#app .fcard[data-pane]").length > 1', {}, async () => {
    await sleep(1500);
    await evaluate("document.activeElement?.blur()");
    await press("j", "KeyJ");
    await sleep(300);
    await press("j", "KeyJ");
    await until('document.querySelector(".wpane #task")', "the reader");
    const found = await evaluate('({ card: document.activeElement?.matches(".fcard"), pane: document.activeElement?.dataset.pane, task: new URLSearchParams(location.search).get("task") })');
    return found.card && found.pane === found.task ? true : found;
  });
  await hooked("on a wide screen, a click on a card opens its task in the reader, and Esc closes it", "/work", 'document.querySelector("#app .fcard[data-pane]")', {}, async () => {
    const id = await evaluate('(() => { const card = document.querySelector("#app .fcard[data-pane]"); card.click(); return card.dataset.pane; })()');
    await until(`new URLSearchParams(location.search).get("task") === ${JSON.stringify(id)}`, "the reader's address");
    await until('document.querySelector(".wpane #task")', "the reader's task");
    await evaluate('document.querySelector(".wpane .wclose").focus()');
    await press("Escape", "Escape", { windowsVirtualKeyCode: 27 });
    await until('!new URLSearchParams(location.search).get("task")', "the reader to close");
    return true;
  });
  // A task's page, which Work's rows open.
  await screen(390, 844);
  await hooked("on a phone, Rebase and resolve conflicts puts its line after the draft in Say, which grows to show it whole, and a refresh keeps the text and the focus", "/tasks/16", 'document.querySelector("#app .conflict .rebase")', {}, async () => {
    await sleep(1000);
    const type = `const say = document.getElementById("say"); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set.call(say, "Keep the model."); say.dispatchEvent(new Event("input", { bubbles: true }))`;
    await evaluate(`${type}; document.querySelector("#app .conflict .rebase").click(); reads.length = 0`);
    change();
    await until('reads.includes("/api/tasks/16")', "the task to read again");
    await sleep(1000);
    const found = await evaluate('({ text: document.getElementById("say").value, focus: document.activeElement?.id, caret: document.getElementById("say").selectionStart, whole: document.getElementById("say").scrollHeight <= document.getElementById("say").clientHeight + 1 })');
    const line = "Update #251 to the latest main and resolve the conflicts. Rebase, or merge main if this repository forbids force-pushes. Then run the checks again.";
    return found.text === `Keep the model.\n${line}` && found.focus === "say" && found.caret === found.text.length && found.whole ? true : found;
  });
  await screen(1440, 900);
}
