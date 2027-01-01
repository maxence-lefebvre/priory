// What the page reads once the revision moves, sorted.
export const reads = [
  ["/reports", "/api/desk /api/reports /api/reports/due /api/reports/unread"],
  ["/reports/21", "/api/desk /api/reports /api/reports/21 /api/reports/unread /api/tasks"],
];

const refused = { error: "refused by the check" };
const READY = 'document.querySelector("#app .rbar")';
const EDITION = 'document.querySelector("#app .edition h1")';
// The button of `scope` whose text is `text`, clicked.
const CLICK = (text, scope = "#app") => `[...document.querySelectorAll("${scope} button")].find((each) => each.textContent === ${JSON.stringify(text)}).click()`;
const ROW = (key) => `[...document.querySelectorAll("#app .rrow")].find((row) => row.querySelector(".rl1 .mono")?.textContent === "${key}")`;

export async function check({ hooked, page, evaluate, until, sleep, change, screen }) {
  await screen(1440, 900);
  // A report open 2 s sends its read and loses its dot at once. Once the reads land in the state,
  // as the daemon the demo lacks would write them, the place's dot clears too, with no reload.
  const marks = '({ rows: [...document.querySelectorAll("#app .srow")].filter((row) => row.querySelector(".udot")).map((row) => row.getAttribute("href")), place: Boolean(document.querySelector(\'.places a[href="/reports"] .pdot\')) })';
  await hooked("a report open 2 s in the reader clears its dot on the shelf, and the place's once none is left", "/reports", EDITION, {}, async () => {
    await until('document.querySelector("#app .srow .udot")', "the shelf");
    const before = await evaluate(marks);
    await evaluate(`{ const link = Object.assign(document.createElement("a"), { href: "/reports/20" }); document.body.append(link); link.click(); link.remove(); }`);
    await until('marked.includes("20")', "the read of report 20");
    const read = await evaluate(marks);
    change(`INSERT OR IGNORE INTO report_reads SELECT 'me', '', task, NULL, '2027-01-01T00:00:00Z' FROM reports;
      INSERT OR IGNORE INTO report_reads SELECT 'me', runner, task, key, '2027-01-01T00:00:00Z' FROM remote_reports;`);
    await until(`!document.querySelector('.places a[href="/reports"] .pdot')`, "the place's dot to clear");
    const after = await evaluate(marks);
    const held = before.place && before.rows.includes("/reports/20") && !read.rows.includes("/reports/20") && read.place;
    return held && !after.rows.length && (await evaluate("marked.join()")) === "20" ? true : { before, read, after };
  });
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
  // The demo's report tasks are done, so comments are closed until a check reopens one.
  const taking = async (state) => {
    change(`UPDATE tasks SET state = '${state}' WHERE id = 21;`);
    await until(state === "done" ? 'document.querySelector("#app .rclosed")' : 'document.querySelector("#app .rcmt")', `the report's task ${state}`);
  };
  await hooked("a report whose task is done says comments are closed before anyone types", "/reports/21", READY, {}, async () => {
    await sleep(1500);
    const found = await evaluate('({ button: document.querySelector("#app .rclosed")?.innerText, note: [...document.querySelectorAll("#app .rnote")].some((note) => note.innerText.startsWith("Comments are closed.")) })');
    return found.button === "Comments closed" && found.note ? true : found;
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
    await taking("running");
    await evaluate('document.querySelector("#app .rcmt").click()');
    await until(`${ROW("ENG-250")}.querySelector(".rpart")`, "comment mode");
    await evaluate(`${ROW("ENG-250")}.querySelector(".rpart").click()`);
    await until('document.activeElement?.id === "report-draft"', "the draft box's focus");
    await page("Input.insertText", { text: "a draft" });
    await evaluate('globalThis.field = document.getElementById("report-draft"); true');
    await refresh();
    const draft = await evaluate('document.getElementById("report-draft") === field && document.activeElement === field && field.value === "a draft"');
    await evaluate(CLICK("Cancel"));
    await evaluate(CLICK("Done"));
    await taking("done");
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
  await hooked("a page reloaded while its comments post sends them again first, with the same call id", "/reports/21", READY, { hang: "/api/reports/comments" }, async () => {
    await sleep(1500);
    await taking("running");
    await evaluate('document.querySelector("#app .rcmt").click()');
    await until('document.querySelector("#app .rhl .rpart")', "comment mode");
    await evaluate('document.querySelector("#app .rhl .rpart").click()');
    await until('document.activeElement?.id === "report-draft"', "the draft box");
    await page("Input.insertText", { text: "stored once" });
    await evaluate('document.querySelector("#app .rbox .btn.primary").click()');
    await until('document.querySelector("#app .rdock")?.innerText.startsWith("1 draft")', "the saved draft");
    await evaluate(CLICK("Send 1"));
    await until("posts.length === 1", "the comments");
    const first = await evaluate("posts[0][1]");
    // The page reloads with the post unanswered; the daemon takes the next one.
    await evaluate(`sessionStorage.setItem("hook", ${JSON.stringify(JSON.stringify({ accept: true }))})`);
    await page("Page.reload");
    await until(`${READY} && document.querySelector("#app .rcmt")`, "the reloaded report");
    await evaluate('document.querySelector("#app .rcmt").click()');
    await until('[...document.querySelectorAll("#app .rdock button")].some((each) => each.textContent === "Send 1")', "the kept draft");
    await evaluate('[...document.querySelectorAll("#app .rdock button")].find((each) => each.textContent === "Send 1").click()');
    await sleep(6000);
    await until('!localStorage.getItem("priory.report.unsure.21") && !localStorage.getItem("priory.report.drafts.21")', "the send's outcome");
    const again = await evaluate("posts.map(([path, body]) => [path, body])");
    await taking("done");
    return JSON.stringify(again) === JSON.stringify([["/api/reports/comments", first]]) ? true : { first, again };
  });
  await hooked("comments sent together, a reply, a resolve and a reopen each send their verb", "/reports/21", READY, { reply: refused }, async () => {
    await sleep(1500);
    await taking("running");
    await evaluate('document.querySelector("#app .rcmt").click()');
    await until(`${ROW("ENG-250")}.querySelector(".rpart")`, "comment mode");
    await evaluate(`${ROW("ENG-250")}.querySelector(".rpart").click()`);
    await until('document.activeElement?.id === "report-draft"', "the draft box");
    await page("Input.insertText", { text: "hello" });
    await evaluate('document.querySelector("#app .rbox .btn.primary").click()');
    await until('document.querySelector("#app .rdock")?.innerText.startsWith("1 draft")', "the saved draft");
    await evaluate(CLICK("Send 1"));
    // The send waits out its 5 s Undo, then goes once; the refusal keeps the draft.
    await until("posts.length === 1", "the comments");
    await sleep(800);
    const kept = await evaluate('[...document.querySelectorAll("#app .rdraft .rsay")].map((draft) => draft.innerText).join()');
    const alert = await evaluate('document.querySelector("#app [role=alert]")?.innerText');
    await evaluate(CLICK("Done"));
    await evaluate('[...document.querySelectorAll("dialog .btn")].find((each) => each.textContent.startsWith("Keep as drafts")).click()');
    await evaluate(`${ROW("ENG-250")}.querySelector("details.rthreads").open = true`);
    await evaluate('document.getElementById("reply-1").click()');
    await until('document.activeElement?.id === "report-reply"', "the reply field");
    await page("Input.insertText", { text: "re" });
    await evaluate('document.querySelector("#app .rcompose [type=submit]").click()');
    await until("posts.length === 2", "the reply");
    await sleep(800);
    await evaluate(CLICK("Cancel"));
    await evaluate('document.getElementById("resolve-1").click()');
    await until("posts.length === 3", "the resolve");
    await sleep(800);
    await evaluate('document.getElementById("reopen-3").click()');
    await until("posts.length === 4", "the reopen");
    await sleep(800);
    const found = await evaluate(`({ posts: posts.map(([path, { call, ...body }]) => [path, body, typeof call]), notes: [...document.querySelectorAll("#app .rrow .warnline")].map((note) => note.innerText) })`);
    const wanted = [["/api/reports/comments", { report: "21", revision: 2, comments: [{ row: "eng-250", text: "hello" }] }, "string"], ["/api/reports/reply", { comment: 1, text: "re", report: "21" }, "undefined"], ["/api/reports/resolve", { comment: 1, report: "21" }, "undefined"], ["/api/reports/reopen", { comment: 3, report: "21" }, "undefined"]];
    const stale = alert?.includes("The report changed while you wrote.");
    await taking("done");
    return JSON.stringify(found.posts) === JSON.stringify(wanted) && kept === "hello" && stale && found.notes.length >= 1 ? true : { kept, alert, ...found };
  });
}
