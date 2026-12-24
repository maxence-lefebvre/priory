// What the page reads once the revision moves, sorted.
export const reads = [
  ["/runbooks", "/api/abbots/order /api/desk /api/runbooks"],
];

const STEPS = 'document.querySelector("#app .rbsteps")';

export async function check({ hooked, evaluate, until, sleep, change }) {
  await hooked("the Runbooks page keeps its step rows and filter through a refresh", "/runbooks/2", `${STEPS}?.querySelector("li")`, {}, async () => {
    await sleep(1500);
    await evaluate(`globalThis.rows = [...${STEPS}.querySelectorAll("li")]; true`);
    await evaluate("reads.length = 0");
    change();
    await until('reads.includes("/api/runbooks")', "the runbooks to read again");
    await sleep(1000);
    const found = await evaluate(`({ same: [...${STEPS}.querySelectorAll("li")].every((row, at) => row === rows[at]), count: ${STEPS}.querySelectorAll("li").length })`);
    return found.same && found.count === 2 ? true : found;
  });
  await hooked("the New runbook form keeps what is typed and its focus through a refresh", "/runbooks/2", 'document.querySelector("#rb-new")', {}, async () => {
    await evaluate('document.querySelector("#rb-new").click(); true');
    await until('document.querySelector("#rbnew-name")', "the New runbook form");
    await evaluate('globalThis.field = document.querySelector("#rbnew-name"); field.focus(); document.execCommand("insertText", false, "Invoice review"); true');
    await evaluate("reads.length = 0");
    change();
    await until('reads.includes("/api/runbooks")', "the runbooks to read again");
    await sleep(1000);
    const found = await evaluate('({ same: document.querySelector("#rbnew-name") === field, focused: document.activeElement === field, text: field.value })');
    return found.same && found.focused && found.text === "Invoice review" ? true : found;
  });
  await hooked("runbooks that cannot be read say why", "/runbooks", 'document.querySelector("#app .pagestate")', { cold: true, fails: ["/api/runbooks"] }, async () => {
    await until('document.querySelector("#app .pagestate").innerText.includes("Could not load the runbooks")', "the runbooks' error");
    return true;
  });
}
