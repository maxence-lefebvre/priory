// What a story's hands do in Chromium, run beside the browser through vitest: a touch at a point,
// as a phone's tap lands where the finger is, a mouse that drags, and keys held down. A story
// calls them through hands.js.
const sessions = new WeakMap();
const cdp = async (page) => {
  if (!sessions.has(page)) sessions.set(page, page.context().newCDPSession(page));
  return sessions.get(page);
};

// The story's point in the page: the story runs in an iframe that may be scaled.
const inPage = async (context, x, y, width) => {
  const frame = await context.frame();
  const box = await (await frame.frameElement()).boundingBox();
  const scale = box.width / width;
  return { x: box.x + x * scale, y: box.y + y * scale };
};

export const commands = {
  // A touch screen: coarse pointer media and touch events, as on a phone.
  async touch(context, on) {
    const session = await cdp(context.page);
    await session.send("Emulation.setTouchEmulationEnabled", { enabled: on, maxTouchPoints: on ? 5 : 1 });
  },
  // A finger down and up at a point of the story, whatever is there by then.
  async tap(context, x, y, width) {
    const session = await cdp(context.page);
    const at = await inPage(context, x, y, width);
    await session.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
    await session.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  },
  // The same tap `ms` from now, sent while the page may be busy, so it lands then and waits its turn.
  async tapLater(context, x, y, width, ms) {
    const session = await cdp(context.page);
    const at = await inPage(context, x, y, width);
    // Both are sent before the busy page answers the first, so the finger lifts on time too.
    setTimeout(() => Promise.all([
      session.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] }),
      session.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }),
    ]), ms);
  },
  // A mouse button pressed at a point of the story, moved in steps, and let go.
  async mouseDown(context, x, y, width) {
    const at = await inPage(context, x, y, width);
    await context.page.mouse.move(at.x, at.y);
    await context.page.mouse.down();
  },
  async mouseMove(context, x, y, width) {
    const at = await inPage(context, x, y, width);
    await context.page.mouse.move(at.x, at.y, { steps: 12 });
  },
  async mouseUp(context) {
    await context.page.mouse.up();
  },
  // A key pressed and kept down: a second press of a held key repeats, as a held key does.
  async keyDown(context, key) {
    await context.page.keyboard.down(key);
  },
  async keyUp(context, key) {
    await context.page.keyboard.up(key);
  },
  // A key pressed once, as a person's key does: the browser scrolls for PageDown, Space and End.
  // The story's frame takes the key, also after a touch, which does not focus the frame.
  async press(context, key) {
    await (await (await context.frame()).frameElement()).focus();
    await context.page.keyboard.press(key);
  },
  // A turn of the mouse wheel over a point of the story, which the browser scrolls smoothly.
  async wheel(context, x, y, width, deltaY) {
    const at = await inPage(context, x, y, width);
    await context.page.mouse.move(at.x, at.y);
    await context.page.mouse.wheel(0, deltaY);
  },
  // A click at a point of the story.
  async click(context, x, y, width) {
    const at = await inPage(context, x, y, width);
    await context.page.mouse.click(at.x, at.y);
  },
  // A finger that lands at a point of the story, swipes `distance` px up in `ms` and lifts: the page
  // scrolls with it and flings on after it lifts. Resolves when the finger lifts.
  async fling(context, x, y, width, distance, ms) {
    const session = await cdp(context.page);
    const at = await inPage(context, x, y, width);
    const steps = Math.max(2, Math.round(ms / 16));
    await session.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
    for (let step = 1; step <= steps; step += 1) {
      await session.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: at.x, y: at.y - (distance * step) / steps }] });
      await new Promise((resolve) => setTimeout(resolve, ms / steps));
    }
    await session.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  },
  // A finger that lands at a point of the story, swipes `distance` px sideways, left when negative, and lifts.
  async swipe(context, x, y, width, distance) {
    const session = await cdp(context.page);
    const at = await inPage(context, x, y, width);
    await session.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
    for (let step = 1; step <= 6; step += 1) await session.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: at.x + (distance * step) / 6, y: at.y }] });
    await session.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  },
};
