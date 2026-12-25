// The key and step cells of a wide table, for the pages' checks. A key and a step never truncate
// (DESIGN.md, Tasks): each part that does not fit moves whole to the next line.

// The seed's schedule key, 46 characters, and a step longer than its column.
export const LONG_KEY = "schedule:mutation-cleanup@2026-12-25T01:00:00Z";
export const LONG_STEP = "approve-implementation";

// What `path` answers the page, as JSON.
export const READ = (path) => `fetch(${JSON.stringify(path)}, { headers: { Authorization: "Bearer demo-token" } }).then((reply) => reply.json())`;

// Every shown key and step cell of `table`: the ones that cut their text, pass their edge or hold two
// parts that overlap. It also fails when no key cell shows `key` whole, so an empty table cannot pass.
export const CELLS = (table, key = LONG_KEY) => `(() => {
  const bad = [];
  const cells = [...document.querySelectorAll(${JSON.stringify(`${table} tbody tr:not(.grp) td:is(.mono, .wf)`)})]
    .filter((cell) => getComputedStyle(cell).visibility !== "hidden");
  // A folded step sits after the key, in its cell.
  const keyOf = (cell) => cell.textContent.slice(0, cell.textContent.length - (cell.querySelector(".third")?.textContent.length ?? 0));
  if (!cells.some((cell) => cell.classList.contains("mono") && keyOf(cell) === ${JSON.stringify(key)})) return "no cell shows " + ${JSON.stringify(key)};
  for (const cell of cells) {
    const edge = cell.getBoundingClientRect().right + 0.5;
    if (cell.scrollWidth > cell.clientWidth) bad.push(cell.textContent + " is cut");
    const texts = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
    for (let text = texts.nextNode(); text; text = texts.nextNode()) {
      const range = document.createRange();
      range.selectNodeContents(text);
      if ([...range.getClientRects()].some((box) => box.right > edge)) bad.push(cell.textContent + " passes its edge");
    }
    const parts = [...cell.querySelectorAll(".part")].map((part) => part.getBoundingClientRect());
    parts.forEach((one, at) => parts.slice(at + 1).forEach((other) => {
      if (one.left < other.right - 0.5 && other.left < one.right - 0.5 && one.top < other.bottom - 0.5 && other.top < one.bottom - 0.5) bad.push(cell.textContent + " has parts that overlap");
    }));
  }
  return bad.length ? [...new Set(bad)].slice(0, 5) : true;
})()`;
