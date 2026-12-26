// What the page reads once the revision moves, sorted.
export const reads = [
  ["/history", "/api/abbots/order /api/attention /api/costs?by=workflow /api/desk /api/history /api/reports"],
];

// A refresh keeps the feed's row elements, their place and the since line.
const FIRST = 'document.querySelector("#app .hrow")';
export async function check({ open, evaluate, until, sleep, change, report }) {
  await open("/history", FIRST);
  await sleep(1500);
  await evaluate(`globalThis.rowSeen = ${FIRST}; globalThis.rowTop = rowSeen.getBoundingClientRect().top; globalThis.sinceSeen = document.querySelector("#app .hhead h2").textContent; reads.length = 0`);
  change();
  await until('reads.some((path) => path.startsWith("/api/history"))', "History to read again");
  await sleep(1000);
  const found = await evaluate('({ same: rowSeen.isConnected, moved: rowSeen.getBoundingClientRect().top - rowTop, since: document.querySelector("#app .hhead h2").textContent === sinceSeen })');
  report(found.same && found.moved === 0 && found.since, "History keeps its rows, their place and its since line through a refresh", JSON.stringify(found));
}
