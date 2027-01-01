// What the page reads once the revision moves, sorted.
export const reads = [
  ["/work/runbooks", "/api/desk /api/reports/unread /api/runbooks"],
];

const STEPS = 'document.querySelector("#app .rbsteps")';

const PAGE = "/work/runbooks/review-the-order-history";
const BACKFILL = "Backfill the order totals";
// The row title button of the step titled `title`.
const TITLED = (title) => `[...document.querySelectorAll("#app .rbsteps button.tt")].find((button) => button.innerText === ${JSON.stringify(title)})`;
// The runbook's steps as the daemon has folded them.
const FOLDED = 'fetch("/api/runbooks", { headers: { Authorization: `Bearer ${localStorage.getItem("priory.token")}` } }).then((reply) => reply.json()).then(({ runbooks }) => runbooks.find((each) => each.runbook?.key === "runbook:review-the-order-history").steps)';
// Keeps the page's POSTs in `sent`, and lets them through.
const RECORD = 'globalThis.sent = []; { const through = fetch; globalThis.fetch = (path, options) => { if (options?.method === "POST") sent.push([String(path), JSON.parse(options.body)]); return through(path, options); }; } true';

// The writes of the step form, Done and the phone's sheet, made with the browser's own input events
// against the demo's daemon, which folds each write as a person's would be.
async function edits({ hooked, evaluate, until, sleep, page, screen }) {
  const center = (element) => evaluate(`(() => { const target = ${element}; target.scrollIntoView({ block: "nearest" }); const box = target.getBoundingClientRect(); return { x: box.x + box.width / 2, y: box.y + box.height / 2 }; })()`);
  const tapAt = async ({ x, y }) => {
    for (const type of ["mousePressed", "mouseReleased"]) await page("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
  };
  const tap = async (element) => tapAt(await center(element));
  const escape = async () => {
    for (const type of ["keyDown", "keyUp"]) await page("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  };
  const type = (field, text) => evaluate(`(() => { const field = document.querySelector(${JSON.stringify(field)}); field.focus(); document.execCommand("insertText", false, ${JSON.stringify(text)}); return true; })()`);
  const folded = async (test, what) => {
    for (let i = 0; i < 60; i++) {
      const steps = await evaluate(FOLDED);
      if (test(steps)) return steps;
      await sleep(250);
    }
    throw new Error(`timed out waiting for the daemon to fold ${what}`);
  };

  await hooked("a step added with its box ticked makes the next step wait on it once the add folds", PAGE, TITLED(BACKFILL), {}, async () => {
    await evaluate(RECORD);
    await tap('document.querySelector("#rb-add")');
    await until('document.querySelector("#rbform-title")', "the step form");
    await tap('[...document.querySelectorAll("#app .rbform .seg button")].find((button) => button.innerText === "Command")');
    await type("#rbform-title", "Check the totals");
    await type("#rbform-command", "bin/rails orders:check_totals");
    await evaluate(`(() => { const place = document.querySelector("#rbform-place"); place.value = [...place.options].find((option) => option.text.startsWith("After step 1,")).value; place.dispatchEvent(new Event("change", { bubbles: true })); return true; })()`);
    const label = await evaluate('document.querySelector("#rbform-waits").parentElement.innerText');
    await tap('document.querySelector("#rbform-waits")');
    await tap('document.querySelector("#app .rbform .foot .btn.primary")');
    const gated = (steps) => steps.find((step) => step.title === BACKFILL)?.gates.some((gate) => steps.find((step) => step.id === gate.after)?.title === "Check the totals");
    const steps = await folded((steps) => gated(steps) || steps.some((step) => step.title === "Check the totals"), "the add");
    await sleep(3000);
    const after = await evaluate(FOLDED);
    const note = await evaluate('document.querySelector("#app p.note")?.innerText ?? null');
    const gates = (await evaluate("sent")).filter(([path]) => path.endsWith("/gates"));
    const made = steps.find((step) => step.title === "Check the totals")?.id;
    const ok = label === `Step 3, ${BACKFILL}, waits on this step` && gated(after) && gates.length === 1 && gates[0][1].after === made && !/Not sent/.test(note ?? "");
    return ok ? true : { label, gates, note, gated: gated(after) };
  });

  await hooked("Copy says Copied only for the step and command it copied", PAGE, TITLED(BACKFILL), {}, async () => {
    await page("Browser.grantPermissions", { permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"], origin: await evaluate("location.origin") }).catch(() => {});
    await tap(TITLED(BACKFILL));
    await until('document.querySelector(".rbside .rbcmd")', "the step panel");
    await tap('[...document.querySelectorAll(".rbside .btn")].find((button) => button.innerText.startsWith("Cop"))');
    await until('[...document.querySelectorAll(".rbside .btn")].some((button) => button.innerText === "Copied")', "Copied");
    await tap(TITLED("Check the totals"));
    await until('document.querySelector("#rbside-title").innerText.endsWith("Check the totals")', "the other step's panel");
    const button = await evaluate('[...document.querySelectorAll(".rbside .btn")].find((button) => button.innerText.startsWith("Cop"))?.innerText');
    return button === "Copy" ? true : { button };
  });

  await hooked("a double tap that sends Done does not also press the Undo done that takes its place", PAGE, TITLED(BACKFILL), {}, async () => {
    await evaluate(RECORD);
    await tap(TITLED(BACKFILL));
    await until('document.querySelector(".rbside .foot .btn.primary")', "Done");
    const done = await center('document.querySelector(".rbside .foot .btn")');
    await tapAt(done);
    await sleep(500);
    // The pair: the first sends, and the second comes as Undo done takes Done's place.
    await tapAt(done);
    await sleep(200);
    await tapAt(done);
    // The daemon folds each write within a second or two: what it holds then is what the taps did.
    await sleep(8000);
    const steps = await evaluate(FOLDED);
    const dones = (await evaluate("sent")).filter(([path]) => path.endsWith("/done")).map(([, body]) => body);
    return JSON.stringify(dones) === "[{}]" && steps.find((step) => step.title === BACKFILL).status === "done" ? true : { dones, status: steps.find((step) => step.title === BACKFILL).status };
  });

  await screen(390, 844);
  const SHEET = 'document.querySelector("dialog.rbsheet")';
  await hooked("on a phone, Escape and a tap outside close the sheet's form with the page's state, and the sheet opens again", PAGE, TITLED(BACKFILL), {}, async () => {
    await tap(TITLED(BACKFILL));
    await until(`${SHEET}.open && document.querySelector("#rbside-title")`, "the sheet");
    // The sheet slides up: a tap lands where its buttons rest.
    await sleep(800);
    await tap('[...document.querySelectorAll("dialog.rbsheet .btn")].find((button) => button.innerText === "Edit")');
    await until('document.querySelector("#rbform-title")', "the step form");
    await escape();
    await sleep(300);
    const back = await evaluate(`({ open: ${SHEET}.open, title: document.querySelector("#rbside-title")?.innerText })`);
    await escape();
    await sleep(500);
    const shut = await evaluate(`${SHEET}.open`);
    await tap('document.querySelector("#rb-add")');
    await sleep(500);
    const added = await evaluate(`({ open: ${SHEET}.open, title: document.querySelector("#rbside-title")?.innerText })`);
    await type("#rbform-title", "Half typed");
    await tapAt({ x: 195, y: 40 });
    await sleep(300);
    const kept = await evaluate(`({ open: ${SHEET}.open, text: document.querySelector("#rbform-title")?.value })`);
    await tap('document.querySelector("dialog.rbsheet .foot .btn.secondary")');
    await sleep(500);
    const ok = back.open && back.title.endsWith(BACKFILL) && !shut && added.open && added.title.endsWith("Add a step") && kept.open && kept.text === "Half typed";
    return ok ? true : { back, shut, added, kept };
  });
  await screen(1440, 900);
}

export async function check({ hooked, evaluate, until, sleep, change, page, screen }) {
  await hooked("the Runbooks page keeps its step rows and filter through a refresh", "/work/runbooks/2", `${STEPS}?.querySelector("li")`, {}, async () => {
    await sleep(1500);
    await evaluate(`globalThis.rows = [...${STEPS}.querySelectorAll("li")]; true`);
    await evaluate("reads.length = 0");
    change();
    await until('reads.includes("/api/runbooks")', "the runbooks to read again");
    await sleep(1000);
    const found = await evaluate(`({ same: [...${STEPS}.querySelectorAll("li")].every((row, at) => row === rows[at]), count: ${STEPS}.querySelectorAll("li").length })`);
    return found.same && found.count === 2 ? true : found;
  });
  await hooked("the New runbook form keeps what is typed and its focus through a refresh", "/work/runbooks/2", 'document.querySelector("#rb-new")', {}, async () => {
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
  for (const [what, open, field] of [
    ["the step form", 'document.querySelector("#rb-add").click(); true', "#rbform-title"],
    ["the note field", "true", "#rbnote-review-the-order-history"],
  ]) {
    await hooked(`${what} keeps what is typed and its focus through a refresh`, "/work/runbooks/review-the-order-history", 'document.querySelector("#rb-add")', {}, async () => {
      await evaluate(open);
      await until(`document.querySelector("${field}")`, what);
      await evaluate(`globalThis.field = document.querySelector("${field}"); field.focus(); document.execCommand("insertText", false, "Check the totals"); true`);
      await evaluate("reads.length = 0");
      change();
      await until('reads.includes("/api/runbooks")', "the runbooks to read again");
      await sleep(1000);
      const found = await evaluate(`({ same: document.querySelector("${field}") === field, focused: document.activeElement === field, text: field.value })`);
      // The form stays on the device, and a typed one keeps the panel: Cancel gives it back.
      await evaluate('document.querySelector("#app .rbside form .foot .btn.secondary")?.click(); true');
      return found.same && found.focused && found.text === "Check the totals" ? true : found;
    });
  }
  await hooked("the step panel keeps its step and the focus on its Done through a refresh", "/work/runbooks/review-the-order-history", `${STEPS}?.querySelector("button.tt")`, {}, async () => {
    await evaluate(`[...${STEPS}.querySelectorAll("button.tt")][1].click(); true`);
    await until('document.querySelector(".rbside .foot .btn.primary")', "the step panel");
    await evaluate('globalThis.done = document.querySelector(".rbside .foot .btn.primary"); done.focus(); true');
    await evaluate("reads.length = 0");
    change();
    await until('reads.includes("/api/runbooks")', "the runbooks to read again");
    await sleep(1000);
    const found = await evaluate('({ same: document.querySelector(".rbside .foot .btn.primary") === done, focused: document.activeElement === done, title: document.querySelector("#rbside-title").innerText })');
    return found.same && found.focused && found.title.endsWith("Backfill the order totals") ? true : found;
  });
  await edits({ hooked, evaluate, until, sleep, page, screen });
  await hooked("runbooks that cannot be read say why", "/work/runbooks", 'document.querySelector("#app .pagestate")', { cold: true, fails: ["/api/runbooks"] }, async () => {
    await until('document.querySelector("#app .pagestate").innerText.includes("Could not load the runbooks")', "the runbooks' error");
    return true;
  });
}
