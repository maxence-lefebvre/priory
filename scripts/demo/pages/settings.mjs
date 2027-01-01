// What the page reads once the revision moves, sorted: Settings draws every group at once. The
// theme cards draw the quiet Desk, whose "Since you looked" reads History, once they are open.
export const reads = [
  ["/menu?group=appearance", "/api/desk /api/journals /api/queue /api/reports/unread /api/request /api/tasks"],
  ["/menu?group=notifications", "/api/desk /api/journals /api/queue /api/reports/unread /api/request /api/tasks"],
];

// Every theme's two previews draw the Desk once Choose a theme opens them, with no copy kept on
// this device, and keep their elements once the revision moves.
const DRAWN = `[...document.querySelectorAll(".theme .preview > div")].filter((part) => part.querySelector(".deck")).length`;
export async function check({ hooked, evaluate, until, sleep, change }) {
  await hooked("each theme previews the Desk, light and dark, cold and through a refresh", "/menu?group=appearance", 'document.querySelector("#app [aria-controls=theme-cards]")', { cold: true }, async () => {
    await evaluate('document.querySelector("#app [aria-controls=theme-cards]").click()');
    await until(`${DRAWN} === 14`, "the theme previews");
    await evaluate('globalThis.panels = [...document.querySelectorAll(".theme .preview .deck")]; reads.length = 0');
    change();
    await until('reads.includes("/api/asks")', "the previews to read again");
    await sleep(1000);
    const kept = await evaluate(`${DRAWN} === 14 && [...document.querySelectorAll(".theme .preview .deck")].every((panel, at) => panel === panels[at])`);
    return kept || "a preview drawn again";
  });
}
