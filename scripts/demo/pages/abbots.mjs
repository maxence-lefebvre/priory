// What the page reads once the revision moves, sorted. A wide screen keeps the directory, with For
// you and each abbot's last words, beside Talk and a summary of its plan, last wakes and reports.
export const reads = [
  ["/abbots/lookout", "/api/abbots /api/abbots/lookout /api/abbots/order /api/asks /api/desk /api/journals/abbot-bonjour?kind=said /api/journals/abbot-lookout?kind=heard /api/journals/abbot-lookout?kind=said /api/journals/abbot-scribe?kind=said /api/reports/unread /api/reports?abbot=lookout"],
];

// The view beside the directory: Plan, the one that holds the most sections.
const VIEW = 'document.querySelector("#app .abbot .aview")';
const ROWS = '[...document.querySelectorAll("#app .adir .arowlink")]';

export async function check({ hooked, evaluate, until, sleep, change }) {
  await hooked("the abbot page keeps its sections and its view through a refresh", "/abbots/lookout#plan", `${VIEW}?.querySelector(".ah")`, {}, async () => {
    await sleep(1500);
    await evaluate(`globalThis.heads = [...${VIEW}.querySelectorAll(":is(.ah, .aptitle, .rung)")]; true`);
    await evaluate("reads.length = 0");
    change();
    await until('reads.includes("/api/abbots/lookout")', "the abbot to read again");
    await sleep(1000);
    const found = await evaluate(`({ same: [...${VIEW}.querySelectorAll(":is(.ah, .aptitle, .rung)")].every((head, at) => head === heads[at]), count: ${VIEW}.querySelectorAll(":is(.ah, .aptitle, .rung)").length })`);
    // The project's title, its 4 rungs, Given out with no step and Closed this week.
    return found.same && found.count === 7 ? true : found;
  });
  await hooked("the directory's rows keep their elements and places through a refresh", "/abbots/lookout", `${ROWS}.length`, {}, async () => {
    await sleep(1500);
    await evaluate(`globalThis.rows = ${ROWS}; globalThis.tops = rows.map((row) => row.getBoundingClientRect().top); true`);
    await evaluate("reads.length = 0");
    change();
    await until('reads.includes("/api/abbots")', "the directory to read again");
    await sleep(1000);
    const found = await evaluate(`({ same: ${ROWS}.every((row, at) => row === rows[at]), moved: ${ROWS}.map((row, at) => Math.abs(row.getBoundingClientRect().top - tops[at])).filter((gap) => gap > 0.5) })`);
    return found.same && !found.moved.length ? true : found;
  });
  const BOX = 'document.getElementById("abbot-say")';
  // A wide screen keeps the conversation and its box beside the directory.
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
