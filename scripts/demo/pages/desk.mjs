// What the page reads once the revision moves, sorted. A wide Desk opens its first ask, of task 3, and
// reads History's first page for its row of what was answered while the person was away.
// The Desk is a list of the person's turns beside a reader: its table, its rows and its capsule are
// gone, and so are their checks.
export const reads = [
  ["/", "/api/asks /api/desk /api/history /api/queue /api/reports/unread /api/tasks /api/tasks/3"],
];

const POS = 'document.querySelector(".deck .rbar .pos")?.textContent';
const CARD = 'document.querySelector(".deck .card")';
const OPTION = 'document.querySelector(\'.deck .card-opts [data-answer="0"]\')';
const STRIP = 'document.querySelector(".deck .sent")';
const key = (name, code) => ({ type: "keyDown", key: name, code });
// The demo's server holds an answer only with a daemon beside it, so the page holds ask 4's answers
// itself: a POST with hold_ms is held until its DELETE, and each read of the asks shows the hold.
const HOLD = `(() => {
  const read = fetch;
  let pending = null;
  globalThis.held = [];
  const own = async (options) => (await (await read("/api/asks", { headers: options.headers })).json()).asks.find((ask) => ask.id === 4);
  const reply = (body) => new Response(JSON.stringify(body));
  globalThis.fetch = async (path, options) => {
    const url = String(path);
    if (url === "/api/asks/4/answer" && options?.method === "POST") {
      const body = JSON.parse(options.body);
      held.push(["POST", body.option, body.hold_ms, body.call]);
      pending = { call: body.call, answer: body.option, by: "serve", due: new Date(Date.now() + body.hold_ms).toISOString(), left_ms: body.hold_ms };
      return reply({ ok: "held", ask: { ...(await own(options)), pending } });
    }
    if (url.startsWith("/api/asks/4/answer/") && options?.method === "DELETE") {
      held.push(["DELETE", url.split("/").at(-1)]);
      pending = null;
      return reply({ ok: "withdrawn", ask: await own(options) });
    }
    const answer = await read(path, options);
    if (url.split("?")[0] !== "/api/asks" || !pending) return answer;
    const body = await answer.json();
    return reply({ ...body, asks: body.asks.map((ask) => (ask.id === 4 ? { ...ask, pending } : ask)) });
  };
  return true;
})()`;

export async function check({ hooked, evaluate, until, sleep, change, screen, page }) {
  const press = async (name, code) => {
    await page("Input.dispatchKeyEvent", key(name, code));
    await page("Input.dispatchKeyEvent", { ...key(name, code), type: "keyUp" });
  };
  // A held answer sends after 5 s, so its check waits only for the read to land.
  const refresh = async (settle = 1000) => {
    await evaluate("reads.length = 0; globalThis.landedBefore = landed");
    change();
    await until('reads.includes("/api/asks") && landed > landedBefore', "the asks to read again");
    await sleep(settle);
  };
  await screen(1440, 900);
  await hooked("the Desk's reader opens at its first turn, J and K step through the turns, and a refresh keeps the turn drawn", "/", POS, {}, async () => {
    await sleep(1500);
    const first = await evaluate(POS);
    const title = await evaluate('document.getElementById("card-q").textContent');
    await evaluate("document.activeElement?.blur()");
    await press("j", "KeyJ");
    await until(`${POS} !== ${JSON.stringify(first)}`, "J to show the next turn");
    const second = await evaluate(POS);
    const moved = await evaluate(`document.getElementById("card-q").textContent !== ${JSON.stringify(title)} && location.search.startsWith("?card=")`);
    await evaluate(`globalThis.cardSeen = ${CARD}; true`);
    await refresh();
    const kept = await evaluate(`${CARD} === cardSeen && ${POS} === ${JSON.stringify(second)}`);
    await press("k", "KeyK");
    await until(`${POS} === ${JSON.stringify(first)}`, "K to show the first turn again");
    return /^1 of \d/.test(first) && /^2 of /.test(second) && moved && kept ? true : { first, second, moved, kept };
  });
  await hooked("a one-tap answer in the Desk's reader shows Undo, a refresh keeps its strip, and Undo withdraws that answer", "/?card=ask%3A4", OPTION, {}, async () => {
    await sleep(1500);
    await evaluate(HOLD);
    await evaluate(`${OPTION}.click()`);
    await until(STRIP, "the held answer's strip");
    const strip = await evaluate(`${STRIP}.innerText`);
    await evaluate(`globalThis.stripSeen = ${STRIP}; true`);
    await refresh(200);
    const kept = await evaluate(`${STRIP} === stripSeen`);
    await evaluate(`${STRIP}.querySelector("button").click()`);
    await until(`!${STRIP} && ${OPTION}`, "Undo to bring the options back");
    const [sent, withdrawn] = await evaluate("held");
    const ok = /Answered order id/.test(strip) && /Undo/.test(strip) && kept && sent?.[0] === "POST" && sent[1] === "order id" && sent[2] === 5000 && withdrawn?.[0] === "DELETE" && withdrawn[1] === sent[3];
    return ok ? true : { strip, kept, sent, withdrawn };
  });
  // Ask 4 is the seed's one quick ask that waits on the person: its pull request asks let an
  // irreversible step run, ask 40 runs a command, and autopilot holds asks 3, 90 and 91.
  const RUN = 'document.querySelector(".qrun .qask")';
  const ROWS = '[...document.querySelectorAll(".qrun .qask")].map((row) => row.dataset.id).join(",")';
  await hooked("Quick run lists only the asks one press answers, and a refresh keeps the run drawn", "/?view=run", RUN, {}, async () => {
    await sleep(1500);
    const rows = await evaluate(ROWS);
    await evaluate(`globalThis.runSeen = ${RUN}; true`);
    await refresh();
    const kept = await evaluate(`${RUN} === runSeen && ${ROWS} === ${JSON.stringify(rows)}`);
    const ok = rows === "4" && kept;
    return ok ? true : { rows, kept };
  });
}
