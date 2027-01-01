// What the page reads once the revision moves, sorted.
export const reads = [
  ["/history?lens=costs", "/api/attention /api/costs?by=task /api/costs?by=workflow /api/desk /api/reports/unread"],
];

const PICK = (by) => `(() => { const pick = document.querySelector("#costs-split select"); pick.value = "${by}"; pick.dispatchEvent(new Event("change", { bubbles: true })); })()`;

export async function check({ hooked, evaluate, until, sleep, change, screen }) {
  await screen(1440, 900);
  await hooked("Costs reads only the split picked, and keeps its tables and the split through a refresh", "/history?lens=costs", 'document.querySelector("#costs-split select")', {}, async () => {
    await sleep(1500);
    await evaluate(`reads.length = 0; ${PICK("agent")}`);
    await until('document.getElementById("costs-split")?.firstChild.textContent === "This week by agent"', "the agent split");
    const picked = await evaluate("reads.slice()");
    await evaluate('globalThis.table = document.querySelector("#costs-split table"); reads.length = 0');
    change();
    await until("reads.length", "a read after the move");
    await sleep(1500);
    const found = await evaluate('({ reads: reads.slice().sort(), kept: document.querySelector("#costs-split table") === table, split: document.querySelector("#costs-split select").value })');
    await evaluate(PICK("workflow"));
    return picked.join() === "/api/costs?by=agent" && found.kept && found.split === "agent" && found.reads.join(" ") === "/api/attention /api/costs?by=agent /api/costs?by=task /api/costs?by=workflow /api/desk /api/reports/unread" ? true : { picked, ...found };
  });
  await hooked("a failed Costs read keeps the last spend, says why, and Retry reads it again", "/history?lens=costs", 'document.querySelector("#app .note.warn")', { fails: ["/api/costs?by=workflow"] }, async () => {
    const before = await evaluate('({ spend: Boolean(document.querySelector("[data-costs] .ctbl")), alert: document.querySelector("#app .note.warn")?.innerText, padded: getComputedStyle(document.querySelector("#app [data-costs] > .note.warn")).paddingTop })');
    await evaluate('hook.fails.length = 0; reads.length = 0; [...document.querySelectorAll("#app .note.warn button")].find((each) => each.textContent === "Retry").click()');
    await until('!document.querySelector("#app .note.warn")', "the alert to go");
    // The rail's first avatar read can land after the reset, and is no read of Retry's.
    const read = await evaluate("reads.filter((path) => !path.endsWith('/avatar')).sort().join(' ')");
    return before.spend && before.alert.startsWith("Could not load costs: /api/costs?by=workflow answered 500.") && before.padded === "10px" && read === "/api/attention /api/costs?by=workflow" ? true : { ...before, read };
  });
  await hooked("offline, Costs reads neither of its own, says no alert, and reads them once it reconnects", "/history?lens=costs", 'document.querySelector("[data-costs] .ctbl")', {}, async () => {
    await sleep(1500);
    await evaluate(`hook.fails = [${DOWN}]; reads.length = 0`);
    change();
    await until('document.querySelector(".conn")?.innerText === "reconnecting"', "the session to fail");
    await sleep(6000);
    const offline = await evaluate(`({ own: reads.filter((path) => ${OWN}.includes(path)), alert: Boolean(document.querySelector("#app [role=alert]")), asof: document.querySelector("#app [data-costs] > .note.asof") && getComputedStyle(document.querySelector("#app [data-costs] > .note.asof")).paddingTop })`);
    await evaluate("hook.fails = []; reads.length = 0");
    await until(`${OWN}.every((path) => reads.includes(path))`, "the reads once it reconnects");
    return !offline.own.length && !offline.alert && offline.asof === "6px" ? true : offline;
  });
  await hooked("Costs names the offline machine once, and a refresh moves neither the chart nor its days", "/history?lens=costs", 'document.querySelector("[data-costs] .wday")', {}, async () => {
    await sleep(1500);
    await evaluate('globalThis.column = document.querySelector(".wday"); globalThis.columnTop = column.getBoundingClientRect().top; globalThis.dayRow = document.querySelector(".byday tbody tr"); reads.length = 0');
    change();
    await until('reads.some((path) => path.startsWith("/api/costs"))', "Costs to read again");
    await sleep(1500);
    const found = await evaluate('({ offline: document.querySelectorAll(".offline").length, kept: column.isConnected && dayRow.isConnected, moved: column.getBoundingClientRect().top - columnTop })');
    return found.offline === 1 && found.kept && found.moved === 0 ? true : found;
  });
}

// What a network that went down fails: the reads an answer depends on, and this page's own.
const OWN = JSON.stringify(["/api/attention", "/api/costs?by=workflow"]);
const DOWN = '"/api/desk", "/api/asks", "/api/views", "/api/attention", "/api/costs?by=workflow"';
