// What the page reads once the revision moves, sorted. Work shows the journal's latest entry and its
// count beside the conversation.
export const reads = [
  ["/abbots/lookout", "/api/abbots/lookout /api/abbots/order /api/asks /api/desk /api/journals /api/journals/abbot-lookout /api/journals/abbot-lookout?kind=heard /api/journals/abbot-lookout?kind=said"],
];

// The part beside the conversation, Work by default on a wide screen.
const PANEL = 'document.querySelector("#app .abbot .apart")';

export async function check({ hooked, evaluate, until, sleep, change }) {
  await hooked("the abbot page keeps its sections and its view through a refresh", "/abbots/lookout", `${PANEL}?.querySelector(".ah")`, {}, async () => {
    await sleep(1500);
    await evaluate(`globalThis.heads = [...${PANEL}.querySelectorAll(".ah")]; true`);
    await evaluate("reads.length = 0");
    change();
    await until('reads.includes("/api/abbots/lookout")', "the abbot to read again");
    await sleep(1000);
    const found = await evaluate(`({ same: [...${PANEL}.querySelectorAll(".ah")].every((head, at) => head === heads[at]), count: ${PANEL}.querySelectorAll(".ah").length })`);
    // The project's Next in the plan, Workers, Wakes, Caps, Journal, latest and Closed this week.
    return found.same && found.count === 6 ? true : found;
  });
  const BOX = 'document.getElementById("abbot-say")';
  // A wide screen keeps the conversation and its box beside the part.
  await hooked("the abbot's message box keeps its element, focus, text and caret through a refresh", "/abbots/lookout", BOX, {}, async () => {
    await evaluate(`globalThis.box = ${BOX}; box.focus(); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set.call(box, "hello there"); box.dispatchEvent(new Event("input", { bubbles: true })); box.setSelectionRange(2, 4); true`);
    await evaluate("reads.length = 0");
    change();
    await until('reads.includes("/api/journals/abbot-lookout?kind=said")', "the conversation to read again");
    await sleep(1000);
    const found = await evaluate(`({ same: ${BOX} === box, focused: document.activeElement === box, value: box.value, from: box.selectionStart, to: box.selectionEnd })`);
    return found.same && found.focused && found.value === "hello there" && found.from === 2 && found.to === 4 ? true : found;
  });
}
