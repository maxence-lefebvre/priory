// What the page reads once the revision moves, sorted.
export const reads = [
  ["/abbots/lookout", "/api/abbots/lookout /api/abbots/order /api/asks /api/desk"],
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
    return found.same && found.count === 5 ? true : found;
  });
  const BOX = 'document.getElementById("abbot-say")';
  const pick = (view) => evaluate(`[...document.querySelectorAll("#app .abbot [role=radio]")].find((radio) => radio.textContent === "${view}").click() ?? true`);
  await hooked("the abbot's message box keeps its element, focus, text and caret through a refresh", "/abbots/lookout", `${PANEL}?.querySelector(".ah")`, {}, async () => {
    await pick("Conversation");
    await until(BOX, "the message box");
    await evaluate(`globalThis.box = ${BOX}; box.focus(); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set.call(box, "hello there"); box.dispatchEvent(new Event("input", { bubbles: true })); box.setSelectionRange(2, 4); true`);
    await evaluate("reads.length = 0");
    change();
    await until('reads.includes("/api/journals/abbot-lookout?kind=said")', "the conversation to read again");
    await sleep(1000);
    const found = await evaluate(`({ same: ${BOX} === box, focused: document.activeElement === box, value: box.value, from: box.selectionStart, to: box.selectionEnd })`);
    await pick("Control room");
    return found.same && found.focused && found.value === "hello there" && found.from === 2 && found.to === 4 ? true : found;
  });
  const BOX = 'document.getElementById("abbot-say")';
  const pick = (view) => evaluate(`[...document.querySelectorAll("#app .abbot [role=radio]")].find((radio) => radio.textContent === "${view}").click() ?? true`);
  await hooked("the abbot's message box keeps its element, focus, text and caret through a refresh", "/abbots/lookout", `${PANEL}?.querySelector(".ah")`, {}, async () => {
    await pick("Conversation");
    await until(BOX, "the message box");
    await evaluate(`globalThis.box = ${BOX}; box.focus(); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set.call(box, "hello there"); box.dispatchEvent(new Event("input", { bubbles: true })); box.setSelectionRange(2, 4); true`);
    await evaluate("reads.length = 0");
    change();
    await until('reads.includes("/api/journals/abbot-lookout?kind=said")', "the conversation to read again");
    await sleep(1000);
    const found = await evaluate(`({ same: ${BOX} === box, focused: document.activeElement === box, value: box.value, from: box.selectionStart, to: box.selectionEnd })`);
    await pick("Control room");
    return found.same && found.focused && found.value === "hello there" && found.from === 2 && found.to === 4 ? true : found;
  });
}
