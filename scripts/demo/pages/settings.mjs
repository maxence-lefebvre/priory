// What the page reads once the revision moves, sorted. Appearance's theme previews draw the quiet
// Desk, whose "Since you looked" reads History.
export const reads = [
  ["/menu/appearance", "/api/abbots/order /api/asks /api/desk /api/history /api/queue /api/tasks"],
  ["/menu/notifications", "/api/abbots/order /api/desk"],
];

// Every theme's two previews draw the Desk, opened with no copy kept on this device, and keep its
// elements once the revision moves.
const DRAWN = `[...document.querySelectorAll(".theme .preview > div")].filter((part) => part.querySelector(".deck")).length`;
export async function check({ hooked, evaluate, until, sleep, change }) {
  await hooked("each theme previews the Desk, light and dark, cold and through a refresh", "/menu/appearance", 'document.querySelector(".themes")', { cold: true }, async () => {
    await until(`${DRAWN} === 12`, "the theme previews");
    await evaluate('globalThis.panels = [...document.querySelectorAll(".theme .preview .deck")]; reads.length = 0');
    change();
    await until('reads.includes("/api/asks")', "the previews to read again");
    await sleep(1000);
    const kept = await evaluate(`${DRAWN} === 12 && [...document.querySelectorAll(".theme .preview .deck")].every((panel, at) => panel === panels[at])`);
    return kept || "a preview drawn again";
  });
}
