// The task rows' key and meta lines, for the pages' checks. A key never truncates (DESIGN.md, Tasks):
// each part that does not fit moves whole to the next line.

// The seed's schedule key, 46 characters.
export const LONG_KEY = "schedule:mutation-cleanup@2026-12-25T01:00:00Z";

// What `path` answers the page, as JSON.
export const READ = (path) => `fetch(${JSON.stringify(path)}, { headers: { Authorization: "Bearer demo-token" } }).then((reply) => reply.json())`;

// Every task row's meta line: the parts that overlap or pass the row's edge, a step word that breaks,
// and a key part that breaks inside though it fits the line. It fails when no row shows `key` whole.
export const ROWS = (key = LONG_KEY) => `(() => {
  const bad = [];
  const lines = [...document.querySelectorAll("#app .trow[data-href] > .meta")];
  if (!lines.some((line) => line.querySelector(".key")?.textContent === ${JSON.stringify(key)})) return "no row shows " + ${JSON.stringify(key)};
  const linesOf = (node) => {
    const range = document.createRange();
    range.selectNodeContents(node);
    return new Set([...range.getClientRects()].filter((rect) => rect.width > 0).map((rect) => Math.round(rect.top))).size;
  };
  for (const line of lines) {
    const key = line.querySelector(".key")?.textContent;
    const parts = [...line.children];
    const width = line.getBoundingClientRect().width;
    const edge = line.getBoundingClientRect().right + 0.5;
    const boxes = parts.map((part) => [...part.getClientRects()]);
    const meets = (one, two) => Math.min(one.right, two.right) - Math.max(one.left, two.left) > 0.5 && Math.min(one.bottom, two.bottom) - Math.max(one.top, two.top) > 0.5;
    boxes.forEach((part, at) => {
      if (part.some((box) => box.right > edge)) bad.push(key + ": " + parts[at].textContent + " passes the edge");
      for (const other of boxes.slice(at + 1)) {
        if (part.some((box) => other.some((next) => meets(box, next)))) bad.push(key + ": " + parts[at].textContent + " overlaps");
      }
    });
    for (const part of line.querySelectorAll(".key > span")) {
      if (linesOf(part) > 1 && part.getBoundingClientRect().width < width - 1) bad.push(key + ": the key part " + part.textContent + " breaks though it fits");
    }
    const step = parts.find((part) => part.tagName === "SPAN" && !part.classList.contains("num"));
    const texts = step ? document.createTreeWalker(step, NodeFilter.SHOW_TEXT) : null;
    for (let text = texts?.nextNode(); text; text = texts.nextNode()) {
      for (const word of text.data.matchAll(/\\S+/g)) {
        const range = document.createRange();
        range.setStart(text, word.index);
        range.setEnd(text, word.index + word[0].length);
        const rows = new Set([...range.getClientRects()].filter((rect) => rect.width > 0).map((rect) => Math.round(rect.top)));
        if (rows.size > 1) bad.push(key + ": the step word " + word[0] + " breaks over " + rows.size + " lines");
      }
    }
  }
  return bad.length ? bad.slice(0, 5) : true;
})()`;

// Clicks the plain text of the first row in `list` that opens an address, as a person does, and
// says true once the page is at it. A row's link, button or menu acts on its own, so the click
// avoids them. It fails when the list draws no such row, or when no listener opens it.
export async function opensOnClick(evaluate, until, list) {
  const href = await evaluate(`(() => {
    const row = document.querySelector(${JSON.stringify(`${list} [data-href]`)});
    const text = row && [...row.querySelectorAll("*")].find((part) => !row.contains(part.closest("a, button, details")) && !part.children.length && part.textContent.trim());
    text?.click();
    return text ? row.dataset.href : null;
  })()`);
  if (!href) return `no row of ${list} opens an address`;
  await until(`location.pathname + location.search + location.hash === ${JSON.stringify(href)}`, `a click on the row to open ${href}`);
  return true;
}
