// The review page keeps what a person reads through a refresh: the open panel, its width and tab, the
// line on screen and the guide's strip, on a wide screen and as a sheet on a phone.
// What the page reads once the revision moves, sorted.
export const reads = [["/review/1", "/api/desk /api/reports/unread /api/tasks/1 /api/tasks/1/description /api/tasks/1/guide /api/tasks/1/review"]];

const PANEL = 'document.querySelector("#app .rvpanel")';
const FILE = 'document.querySelector("#app .dfile")';
const SCROLLER = 'document.querySelector("#app .rvdiffbody, #app .rvplace")';
const LOOK = `({ panel: ${PANEL} === globalThis.panelSeen, width: Math.round(${PANEL}?.getBoundingClientRect().width ?? 0), label: ${PANEL}?.getAttribute("aria-label"),
  file: Math.round(${FILE}.getBoundingClientRect().top), strip: Math.round(document.querySelector("#app .rvstrip")?.getBoundingClientRect().height ?? 0), scroll: ${SCROLLER}.scrollTop })`;

async function keeps({ evaluate, until, sleep, change }) {
  await sleep(2000);
  await evaluate(`${SCROLLER}.scrollTop = 120; globalThis.panelSeen = ${PANEL}; true`);
  await sleep(300);
  const before = await evaluate(LOOK);
  await evaluate("reads.length = 0");
  change();
  await until('reads.includes("/api/tasks/1")', "the task to read again");
  await sleep(1500);
  const after = await evaluate(LOOK);
  const same = Object.keys(before).every((key) => key === "panel" || before[key] === after[key]) && after.panel;
  return same ? true : { before, after };
}

export async function check({ hooked, evaluate, until, sleep, change, screen }) {
  await screen(1440, 900);
  await hooked("the review page keeps its panel, width, tab, line and strip through a refresh", "/review/1?place=files", `${PANEL} && ${FILE}`,
    { slow: {} }, () => keeps({ evaluate, until, sleep, change }));
  await screen(390, 844);
  await hooked("a phone's review sheet stays over the code through a refresh", "/review/1?place=description", `${PANEL} && ${FILE}`,
    { slow: {} }, () => keeps({ evaluate, until, sleep, change }));
  await screen(1440, 900);
}
