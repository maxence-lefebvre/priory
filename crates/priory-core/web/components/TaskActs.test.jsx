import { test } from "node:test";
import assert from "node:assert/strict";
import { renderToStaticMarkup } from "react-dom/server";

// The session reads the device's storage as it loads.
Object.assign(globalThis, { localStorage: { getItem: () => null, setItem() {}, removeItem() {} } });
const { acts } = await import("../acts.js");
const { TaskActs } = await import("./TaskActs.jsx");

const draw = () => renderToStaticMarkup(<TaskActs task={7} only={["resume", "cancel"]} revision={3} />);

test("only the act in flight is busy, so its ring shows on the button the person pressed", (t) => {
  t.after(() => acts.set({ armed: null, busy: null, notices: new Map(), drafts: new Map() }));
  acts.set({ armed: null, busy: 7, doing: "cancel", notices: new Map(), drafts: new Map() });
  const html = draw();
  assert.match(html, /id="act-7-cancel" class="btn secondary act " aria-disabled="true" aria-busy="true">Cancel task</);
  assert.match(html, /id="act-7-resume" class="btn secondary act " aria-disabled="true">Resume</);

  acts.set({ armed: null, busy: 8, doing: "cancel", notices: new Map(), drafts: new Map() });
  assert.doesNotMatch(draw(), /aria-busy/, "another task's act leaves these buttons idle");
});
