// What the page reads once the revision moves, sorted.
export const reads = [
  ["/abbots/lookout", "/api/abbots/lookout /api/abbots/order /api/desk"],
];

const PANEL = 'document.querySelector("#app .abbot .scroll")';

export async function check({ hooked, evaluate, until, sleep, change }) {
  await hooked("the abbot page keeps its sections and its view through a refresh", "/abbots/lookout", `${PANEL}?.querySelector(".ah")`, {}, async () => {
    await sleep(1500);
    await evaluate(`globalThis.heads = [...${PANEL}.querySelectorAll(".ah")]; true`);
    await evaluate("reads.length = 0");
    change();
    await until('reads.includes("/api/abbots/lookout")', "the abbot to read again");
    await sleep(1000);
    const found = await evaluate(`({ same: [...${PANEL}.querySelectorAll(".ah")].every((head, at) => head === heads[at]), count: ${PANEL}.querySelectorAll(".ah").length })`);
    return found.same && found.count === 3 ? true : found;
  });
}
