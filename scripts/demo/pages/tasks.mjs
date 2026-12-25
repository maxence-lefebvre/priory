// What the page reads once the revision moves, sorted.
export const reads = [
  ["/tasks", "/api/abbots/order /api/desk /api/runs?live=1 /api/tasks"],
  ["/tasks/1", "/api/abbots/order /api/asks /api/desk /api/tasks /api/tasks/1"],
];

// A refresh, a failed read or a lost connection keeps the very row elements.
const LIST = 'document.querySelector("#app .list .scroll")';
const HELD = `({ row: ${LIST}?.querySelector("tr[data-href]") })`;
// Every row's line 1 on Tasks: the parts that overlap, pass the row's edge, or split a step's word, and
// whether the seed's 46-character key shows.
const LINE1 = `(() => {
  const bad = [];
  const rows = [...document.querySelectorAll("#app .row[data-href]")];
  if (!rows.some((row) => row.querySelector(".l1 .mono")?.textContent.length === 46)) return "no row shows a 46-character key";
  for (const row of rows) {
    const line = row.querySelector(".l1");
    const key = line.querySelector(".mono")?.textContent;
    const parts = [...line.children].filter((part) => !part.classList.contains("sr")).flatMap((part) => part.classList.contains("parts") ? [...part.children] : [part]);
    // A part wrapped over lines has one box a line, and only those boxes may not overlap.
    const boxes = parts.map((part) => [...part.getClientRects()]);
    const edge = line.getBoundingClientRect().right + 0.5;
    const meets = (one, two) => Math.min(one.right, two.right) - Math.max(one.left, two.left) > 0.5 && Math.min(one.bottom, two.bottom) - Math.max(one.top, two.top) > 0.5;
    boxes.forEach((part, at) => {
      if (part.some((box) => box.right > edge)) bad.push(key + ": " + parts[at].textContent + " passes the edge");
      for (const other of boxes.slice(at + 1)) {
        if (part.some((box) => other.some((next) => meets(box, next)))) bad.push(key + ": " + parts[at].textContent + " overlaps");
      }
    });
    const step = parts.find((part) => !["age", "aside", "mono"].some((name) => part.classList.contains(name)));
    const texts = document.createTreeWalker(step, NodeFilter.SHOW_TEXT);
    for (let text = texts.nextNode(); text; text = texts.nextNode()) {
      for (const word of text.data.matchAll(/\\S+/g)) {
        const range = document.createRange();
        range.setStart(text, word.index);
        range.setEnd(text, word.index + word[0].length);
        const lines = new Set([...range.getClientRects()].filter((rect) => rect.width > 0).map((rect) => Math.round(rect.top)));
        if (lines.size > 1) bad.push(key + ": the step word " + word[0] + " breaks over " + lines.size + " lines");
      }
    }
  }
  return bad.length ? bad.slice(0, 5) : true;
})()`;

// Every key and step cell of the Tasks table: the ones that cut their text or pass their edge, and
// whether the seed's 46-character key shows.
const CELLS = `(() => {
  const bad = [];
  const cells = [...document.querySelectorAll("#app .tbl.tasks tr[data-href] td:is(.mono, .wf)")];
  if (!cells.some((cell) => cell.classList.contains("mono") && cell.textContent.length === 46)) return "no cell shows a 46-character key";
  for (const cell of cells) {
    const edge = cell.getBoundingClientRect().right + 0.5;
    if (cell.scrollWidth > cell.clientWidth) bad.push(cell.textContent + " is cut");
    const texts = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
    for (let text = texts.nextNode(); text; text = texts.nextNode()) {
      const range = document.createRange();
      range.selectNodeContents(text);
      if ([...range.getClientRects()].some((box) => box.right > edge)) bad.push(cell.textContent + " passes its edge");
    }
  }
  return bad.length ? bad.slice(0, 5) : true;
})()`;

export async function check({ hooked, evaluate, until, sleep, change, screen }) {
  await screen(1280, 800);
  await hooked("at 1280 px, no key or step of the Tasks table is cut or passes its cell", "/tasks", `${LIST}?.querySelector("tr[data-href]")`, {}, async () => {
    await sleep(500);
    return evaluate(CELLS);
  });
  for (const [width, height] of [[320, 800], [390, 844]]) {
    await screen(width, height);
    await hooked(`at ${width} px, no part of a task row's line 1 overlaps another or passes its edge, and no step word breaks`, "/tasks", 'document.querySelector("#app .row[data-href]")', {}, async () => {
      await sleep(500);
      return evaluate(LINE1);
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
  await screen(1440, 900);
}
