// What the page reads once the revision moves, sorted.
export const reads = [
  ["/reports", "/api/desk /api/reports /api/reports/21 /api/tasks"],
  ["/reports/21", "/api/desk /api/reports /api/reports/21 /api/tasks"],
];

const refused = { error: "refused by the check" };
const READY = 'document.querySelector("#app .rbar")';
// The button of `scope` whose text is `text`, clicked.
const CLICK = (text, scope = "#app") => `[...document.querySelectorAll("${scope} button")].find((each) => each.textContent === ${JSON.stringify(text)}).click()`;
const ROW = (key) => `[...document.querySelectorAll("#app .rrow")].find((row) => row.querySelector(".rl1 .mono")?.textContent === "${key}")`;

export async function check({ hooked, page, evaluate, until, sleep, change, screen }) {
  await screen(1440, 900);
  await hooked("offline, Reports reads what main read and offers no pick", "/reports/21", READY, {}, async () => {
    await sleep(1500);
    await evaluate('hook.fails = ["/api/desk", "/api/asks", "/api/views", "/api/reports", "/api/reports/21", "/api/tasks"]; reads.length = 0');
    change();
    await until('document.querySelector(".conn")?.innerText === "reconnecting"', "the session to fail");
    await sleep(6000);
    const found = await evaluate('({ reads: [...new Set(reads)].sort().join(" "), note: [...document.querySelectorAll("#app .note")].some((note) => note.innerText === "Reconnect to pick."), alerts: document.querySelectorAll("#app [role=alert]").length })');
    await evaluate("hook.fails = []");
    await until('!document.querySelector(".conn")', "the session to reconnect");
    return found.reads === "/api/desk /api/reports /api/reports/21 /api/tasks" && found.note && !found.alerts ? true : found;
  });
  const refresh = async () => {
    await evaluate("reads.length = 0");
    change();
    await until("reads.length", "a read after the move");
    await sleep(1500);
  };
  await hooked("Reports keeps the search field and a comment draft, their focus and text, through a refresh", "/reports/21", READY, {}, async () => {
    await sleep(1500);
    await evaluate('document.querySelector("[aria-label=\\"Search this report\\"]").click()');
    await until('document.activeElement?.id === "report-query"', "the search field's focus");
    await page("Input.insertText", { text: "cache" });
    await until('document.querySelector(".rsearch [role=status]")?.textContent === "1 found"', "one row found");
    await evaluate('globalThis.field = document.getElementById("report-query"); true');
    await refresh();
    const search = await evaluate('document.getElementById("report-query") === field && document.activeElement === field && field.value === "cache" && document.querySelectorAll("#app .rrow").length === 1');
    await evaluate('document.querySelector("[aria-label=\\"Search this report\\"]").click()');
    await evaluate(CLICK("Comment", ".rrow .racts"));
    await until('document.activeElement?.id === "report-draft"', "the comment field's focus");
    await page("Input.insertText", { text: "a draft" });
    await evaluate('globalThis.field = document.getElementById("report-draft"); true');
    await refresh();
    const draft = await evaluate('document.getElementById("report-draft") === field && document.activeElement === field && field.value === "a draft"');
    await evaluate(CLICK("Cancel"));
    return search && draft ? true : { search, draft };
  });
  await hooked("a pick waits out its Undo and Undo sends nothing; a refused pick says why under its row", "/reports/21", READY, { reply: refused }, async () => {
    await sleep(1500);
    await evaluate(`${ROW("ENG-250")}.querySelector(".rpick button:nth-child(2)").click()`);
    const waiting = await evaluate(`${ROW("ENG-250")}.querySelector(".rpending")?.innerText`);
    await evaluate(`${ROW("ENG-250")}.querySelector(".rpending button").click()`);
    await sleep(4500);
    const undone = await evaluate(`posts.length === 0 && !${ROW("ENG-250")}.querySelector(".rpending")`);
    await evaluate(`${ROW("ENG-250")}.querySelector(".rpick button:nth-child(3)").click()`);
    await sleep(5500);
    const found = await evaluate(`({ posts, note: ${ROW("ENG-250")}.querySelector(".warnline")?.innerText })`);
    const sent = JSON.stringify(found.posts) === JSON.stringify([["/api/reports/pick", { pick: "demo_agree_eng-250", option: "Drop", revision: 2, report: "21" }]]);
    return waiting?.includes('Picking "Later"') && undone && sent && found.note === "Drop: Not sent: refused by the check." ? true : { waiting, undone, ...found };
  });
  await hooked("Change reopens an agreed pick and Keep closes it; Next pick reaches the open one; J opens the shelf's older report, and [ its earlier week", "/reports/21", READY, {}, async () => {
    await sleep(1500);
    await evaluate(CLICK("Change"));
    const reopened = await evaluate(`${ROW("ENG-252")}.querySelectorAll(".rpick button").length === 3`);
    await evaluate(CLICK("Keep Later"));
    const kept = await evaluate(`!${ROW("ENG-252")}.querySelector(".rpick")`);
    await evaluate(CLICK("Next pick"));
    await sleep(800);
    const reached = await evaluate(`${ROW("ENG-250")}.querySelector(".rpick").contains(document.activeElement)`);
    const newest = await evaluate('document.querySelector("#app .rdate").textContent');
    await evaluate('reads.length = 0; document.activeElement.blur()');
    const key = async (name, code) => {
      await page("Input.dispatchKeyEvent", { type: "keyDown", key: name, code, text: name });
      await page("Input.dispatchKeyEvent", { type: "keyUp", key: name, code });
    };
    await key("j", "KeyJ");
    await until(`location.pathname === "/reports/20" && document.querySelector("#app .rdate")?.textContent !== "${newest}"`, "the older report");
    const older = await evaluate("reads.includes('/api/reports/20') && document.querySelector('#app .srow[aria-current=page]')?.getAttribute('href') === '/reports/20'");
    await key("[", "BracketLeft");
    await until('location.pathname === "/reports/20" && new URLSearchParams(location.search).has("week")', "the earlier week");
    const earlier = await evaluate('document.querySelectorAll("#app .wstrip li").length === 7 && Boolean(document.querySelector("#app .wstrip [data-step=later]"))');
    return reopened && kept && reached && older && earlier ? true : { reopened, kept, reached, older, earlier };
  });
  await hooked("a comment, a reply, a resolve and a reopen each send their verb", "/reports/21", READY, { reply: refused }, async () => {
    await sleep(1500);
    // The row's thread folds behind its disclosure, with the row's Comment button after it.
    await evaluate(`${ROW("ENG-250")}.querySelector("details.rthreads").open = true`);
    await evaluate(`[...${ROW("ENG-250")}.querySelectorAll("button")].find((each) => each.textContent === "Comment").click()`);
    await until('document.activeElement?.id === "report-draft"', "the comment field");
    await page("Input.insertText", { text: "hello" });
    await evaluate(CLICK("Comment", ".rcompose"));
    await until("posts.length === 1", "the comment");
    await sleep(800);
    const kept = await evaluate('document.getElementById("report-draft")?.value');
    await evaluate(CLICK("Cancel"));
    await evaluate('document.getElementById("reply-1").click()');
    await until('document.activeElement?.id === "report-draft"', "the reply field");
    await page("Input.insertText", { text: "re" });
    await evaluate(CLICK("Reply", ".rcompose"));
    await until("posts.length === 2", "the reply");
    await sleep(800);
    await evaluate(CLICK("Cancel"));
    await evaluate('document.getElementById("resolve-1").click()');
    await until("posts.length === 3", "the resolve");
    await sleep(800);
    await evaluate('document.getElementById("reopen-3").click()');
    await until("posts.length === 4", "the reopen");
    await sleep(800);
    const found = await evaluate(`({ posts, notes: [...document.querySelectorAll("#app .rrow .warnline")].map((note) => note.innerText) })`);
    const wanted = [["/api/reports/comment", { row: "eng-250", text: "hello", revision: 2, report: "21" }], ["/api/reports/reply", { comment: 1, text: "re", report: "21" }], ["/api/reports/resolve", { comment: 1, report: "21" }], ["/api/reports/reopen", { comment: 3, report: "21" }]];
    return JSON.stringify(found.posts) === JSON.stringify(wanted) && kept === "hello" && found.notes.length === 2 ? true : { kept, ...found };
  });
}
