import { CELLS, ROWS } from "../cells.mjs";

// What the page reads once the revision moves, sorted.
export const reads = [
  ["/tasks", "/api/abbots/order /api/desk /api/runs?live=1 /api/tasks"],
  ["/tasks/1", "/api/abbots/order /api/asks /api/desk /api/tasks /api/tasks/1"],
];

// A refresh, a failed read or a lost connection keeps the very row elements.
const LIST = 'document.querySelector("#app .list .scroll")';
const HELD = `({ row: ${LIST}?.querySelector("tr[data-href]") })`;
export async function check({ hooked, evaluate, until, sleep, change, screen }) {
  await screen(1280, 800);
  await hooked("at 1280 px, no key or step of the Tasks table is cut, passes its cell or overlaps another part", "/tasks", `${LIST}?.querySelector("tr[data-href]")`, {}, async () => {
    await sleep(500);
    return evaluate(CELLS("#app .tbl.tasks"));
  });
  for (const [width, height] of [[320, 800], [390, 844]]) {
    await screen(width, height);
    await hooked(`at ${width} px, no part of a task row's meta line overlaps another or passes its edge, and no step word or key part that fits breaks`, "/tasks", 'document.querySelector("#app .row[data-href]")', {}, async () => {
      await sleep(500);
      return evaluate(ROWS());
    });
  }
  await screen(1440, 900);
  await hooked("Tasks keeps its rows, a facet's focus and its scroll through a refresh", "/tasks", `${LIST}?.querySelector("tr[data-href]")`, {}, async () => {
    await sleep(1500);
    await evaluate(`globalThis.held = ${HELD}; document.querySelector("#app .facet summary").focus(); ${LIST}.scrollTop = 20; reads.length = 0`);
    const scroll = await evaluate(`${LIST}.scrollTop`);
    change();
    await until('reads.includes("/api/tasks")', "Tasks to read again");
    await sleep(1000);
    const found = await evaluate(`({ same: ${HELD}.row === held.row, focus: document.activeElement.matches(".facet summary"), scroll: ${LIST}.scrollTop })`);
    return found.same && found.focus && found.scroll === scroll ? true : { ...found, before: scroll };
  });
  await hooked("Tasks whose first read fails says why in the list's place, and draws its rows once it reads", "/tasks", 'document.querySelector("#app .pagestate")', { cold: true, fails: ["/api/tasks"] }, async () => {
    const said = await evaluate('document.querySelector("#app .pagestate")?.innerText ?? ""');
    await evaluate("hook.fails = []");
    await until(`${LIST}?.querySelector("tr[data-href]")`, "the rows");
    return said.startsWith("Could not load tasks") && said.includes("Details: GET /api/tasks, 500.") ? true : said;
  });
  await hooked("offline, Tasks keeps its rows and says it reconnects", "/tasks", `${LIST}?.querySelector("tr[data-href]")`, {}, async () => {
    await sleep(1500);
    await evaluate(`globalThis.held = ${HELD}; hook.fails = ["/api/desk", "/api/asks", "/api/views", "/api/tasks"]`);
    change();
    await until('document.querySelector(".conn")?.innerText === "reconnecting"', "the session to fail");
    await sleep(1000);
    const found = await evaluate(`({ same: ${HELD}.row === held.row, stale: document.querySelector(".stale")?.innerText ?? "" })`);
    await evaluate("hook.fails = []");
    await until('!document.querySelector(".conn")', "the session to heal");
    return found.same && found.stale.startsWith("Reconnecting") ? true : found;
  });
  await screen(390, 844);
  await hooked("offline on a phone, the reconnecting strip sits under the page's top bar", "/tasks", 'document.querySelector("#app .row[data-href]")', {}, async () => {
    await sleep(1500);
    await evaluate('hook.fails = ["/api/desk", "/api/asks", "/api/views", "/api/tasks"]');
    change();
    await until('document.querySelector("#app > .stale")', "the strip");
    const found = await evaluate('({ top: document.querySelector("#app .top").getBoundingClientRect().bottom, strip: document.querySelector("#app > .stale").getBoundingClientRect().top })');
    await evaluate("hook.fails = []");
    await until('!document.querySelector(".conn")', "the session to heal");
    return found.strip >= found.top ? true : found;
  });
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
