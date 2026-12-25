import { CELLS, LONG_KEY, LONG_STEP, READ } from "../cells.mjs";

// What the page reads once the revision moves, sorted.
export const reads = [
  ["/runs", "/api/abbots/order /api/desk /api/runs"],
];

// A refresh, a failed read or a lost connection keeps the very row elements.
const LIST = 'document.querySelector("#app .list .scroll")';
const HELD = `({ row: ${LIST}?.querySelector("tr[data-href]") })`;
export async function check({ open, hooked, evaluate, until, sleep, change, screen }) {
  await screen(1440, 900);
  await hooked("Runs keeps its rows, an open facet and its scroll through a refresh", "/runs", `${LIST}?.querySelector("tr[data-href]")`, {}, async () => {
    await sleep(1500);
    await evaluate(`globalThis.held = ${HELD}; document.querySelector("#app details.facet").open = true; ${LIST}.scrollTop = 20; reads.length = 0`);
    const scroll = await evaluate(`${LIST}.scrollTop`);
    change();
    await until('reads.includes("/api/runs")', "Runs to read again");
    await sleep(1000);
    const found = await evaluate(`({ same: ${HELD}.row === held.row, open: document.querySelector("#app details.facet").open, scroll: ${LIST}.scrollTop })`);
    return found.same && found.open && found.scroll === scroll ? true : { ...found, before: scroll };
  });
  await hooked("a row of Runs opens its task at the run", "/runs", `${LIST}?.querySelector("tr[data-href] td:nth-child(4)")`, {}, async () => {
    const href = await evaluate(`${LIST}.querySelector("tr[data-href]").dataset.href`);
    await evaluate(`${LIST}.querySelector("tr[data-href] td:nth-child(4)").click()`);
    await until('location.pathname.startsWith("/tasks/")', "the task");
    return (await evaluate("location.pathname + location.hash")) === href || href;
  });
  await hooked("Runs whose first read fails says why in the list's place, and draws its rows once it reads", "/runs", 'document.querySelector("#app .pagestate")', { cold: true, fails: ["/api/runs"] }, async () => {
    const said = await evaluate('document.querySelector("#app .pagestate")?.innerText ?? ""');
    await evaluate("hook.fails = []");
    await until(`${LIST}?.querySelector("tr[data-href]")`, "the rows");
    return said.startsWith("Could not load runs") && said.includes("Details: GET /api/runs, 500.") ? true : said;
  });
  await hooked("offline, Runs keeps its rows and says it reconnects", "/runs", `${LIST}?.querySelector("tr[data-href]")`, {}, async () => {
    await sleep(1500);
    await evaluate(`globalThis.held = ${HELD}; hook.fails = ["/api/desk", "/api/asks", "/api/views", "/api/runs"]`);
    change();
    await until('document.querySelector(".conn")?.innerText === "reconnecting"', "the session to fail");
    await sleep(1000);
    const found = await evaluate(`({ same: ${HELD}.row === held.row, stale: document.querySelector(".stale")?.innerText ?? "" })`);
    await evaluate("hook.fails = []");
    await until('!document.querySelector(".conn")', "the session to heal");
    return found.same && found.stale.startsWith("Reconnecting") ? true : found;
  });
  // A run of a schedule task, at a step longer than its column.
  await open("/runs", 'document.querySelector("#app nav")');
  const runs = await evaluate(READ("/api/runs"));
  Object.assign(runs.runs[0], { key: LONG_KEY, step: LONG_STEP });
  await screen(1280, 800);
  await hooked("at 1280 px, no key or step of the Runs table is cut, passes its cell or overlaps another part", "/runs", `${LIST}?.querySelector("tr[data-href]")`, { answers: { "/api/runs": runs } }, async () => {
    await sleep(1000);
    return evaluate(CELLS("#app .list .tbl"));
  });
  await screen(1440, 900);
}
