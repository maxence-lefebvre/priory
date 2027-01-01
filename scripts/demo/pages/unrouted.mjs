// What the page reads once the revision moves, sorted.
export const reads = [
  ["/history?kind=unrouted", "/api/desk /api/inbox?unrouted=1 /api/reports/unread"],
];

// A Subscribe's note, the list's scroll and the button's element outlive a refresh. History shows the
// events as a record, so the Desk's card of them, which acts, holds the Subscribe.
const CARD = "/?card=unrouted%3Aevents";
const SCROLL = '[...document.querySelectorAll("#app .scroll")].find((scroll) => scroll.querySelector(".ugroup"))';
const SUBSCRIBE = '[...document.querySelectorAll(".routeform button")].find((button) => button.textContent.startsWith("Subscribe"))';
export async function check({ open, evaluate, until, sleep, change, report }) {
  await open(CARD, `document.querySelector(".ugroup") && ${SUBSCRIBE}`);
  await sleep(1500);
  await evaluate(`globalThis.subscribeSeen = ${SUBSCRIBE}; subscribeSeen.click()`);
  await until('subscribeSeen.closest(".ugroup").querySelector(".note")', "the Subscribe note");
  await evaluate(`${SCROLL}.scrollTop = 30; reads.length = 0`);
  const scroll = await evaluate(`${SCROLL}.scrollTop`);
  change();
  await until('reads.includes("/api/inbox?unrouted=1")', "the unrouted events to read again");
  await sleep(1000);
  const found = await evaluate(`({ same: subscribeSeen.isConnected, note: subscribeSeen.closest(".ugroup")?.querySelector(".note")?.textContent, scroll: ${SCROLL}.scrollTop })`);
  report(found.same && Boolean(found.note) && found.scroll === scroll, "the Desk's unrouted events keep a Subscribe's note, its button and its scroll through a refresh", JSON.stringify(found));
}
