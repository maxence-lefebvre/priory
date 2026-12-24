// One property of Save step as a whole: through adds, edits with a move and a gate, folds read at
// any point, 504s and reloads, each part of each save ends on the server or named on the page.
import { test } from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";

// A reload is a fresh page: each module it imports loads again, under the same `gen` as its parent.
registerHooks({
  resolve(specifier, context, next) {
    const resolved = next(specifier, context);
    const gen = context.parentURL?.match(/[?&]gen=(\d+)/)?.[1];
    return gen && specifier.startsWith(".") && resolved.url.startsWith("file:") && !resolved.url.includes("?") ? { ...resolved, url: `${resolved.url}?gen=${gen}` } : resolved;
  },
});

const stored = new Map();
globalThis.localStorage = { getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => stored.set(key, value), removeItem: (key) => stored.delete(key) };
globalThis.location = { pathname: "/runbooks/five" };
globalThis.document = { body: {}, activeElement: null, addEventListener() {} };
globalThis.window = { addEventListener() {} };

let gens = 0;
async function openPage(shown) {
  gens += 1;
  const edits = await import(`./runbookedits.js?gen=${gens}`);
  const form = await import(`./runbookform.js?gen=${gens}`);
  // Every note the page shows under the runbook. A warning shows only while its write waits, so it
  // names nothing by itself: one that ends as a note names the kind of write it was for.
  const watch = () => {
    const { note, pending } = edits.edits.get();
    for (const write of pending) if (write.unconfirmed && write.warning) (shown.kinds[write.warning] ??= new Set()).add(write.kind);
    // Each note the page sets counts once, so two writes that say the same words count twice.
    if (note?.runbook === "five" && !shown.has(note)) shown.set(note, { text: note.text, kinds: shown.kinds[note.text] ?? new Set() });
  };
  edits.edits.subscribe(watch);
  watch();
  return { ...edits, ...form };
}

// The daemon as the page meets it: it checks a write against what it has folded, and folds its log
// only when the run says so. `fault` picks the answer to each write: a 200, a 504 for a write it
// logged, or a 504 for one it lost.
function serve(random) {
  const state = { epoch: 0, hang: false, order: ["a", "b", "c", "d"], rows: { a: "A", b: "B", c: "C", d: "D" }, gates: {}, log: [], folded: {}, done: [], count: 0, save: null, page: null, midway: 0 };
  const has = (id) => id in state.rows;
  const gatesOf = (id) => (state.gates[id] ??= new Set());
  state.list = () => state.order.map((id, at) => ({ id, position: at + 1, kind: "operational", operation: "command", title: state.rows[id], status: "to do", command: null, environment: null, pull_request: null, entries: [], pull_requests: [], gates: [...gatesOf(id)].map((after) => ({ after, after_position: state.order.indexOf(after) + 1, moment: "start", met: false })) }));
  state.fold = () => {
    for (const write of state.log.splice(0)) {
      const { kind, step, body } = write;
      let ok = true;
      if (kind === "add") {
        state.rows[write.made] = body.title;
        const to = body.top ? 0 : body.after && has(body.after) ? state.order.indexOf(body.after) + 1 : state.order.length;
        state.order.splice(to, 0, write.made);
      } else if (kind === "edit") {
        ok = has(step);
        if (ok) state.rows[step] = body.title;
      } else if (kind === "move") {
        const other = body.before ?? body.after;
        ok = has(step) && (body.top || has(other));
        if (ok) {
          state.order.splice(state.order.indexOf(step), 1);
          state.order.splice(body.top ? 0 : state.order.indexOf(other) + (body.after ? 1 : 0), 0, step);
        }
      } else if (kind === "gate") {
        ok = has(body.step) && has(body.after);
        if (ok && body.remove) gatesOf(body.step).delete(body.after);
        else if (ok) gatesOf(body.step).add(body.after);
      }
      state.folded[write.message] = ok ? "noted" : "refused";
      if (ok) state.done.push(write);
    }
    state.page?.seen({ runbooks: [], folded: state.folded });
  };
  globalThis.fetch = async (path, options) => {
    if (!options.body) return new Response(JSON.stringify({ revision: 1, runbooks: [], folded: state.folded }), { status: 200 });
    const body = JSON.parse(options.body);
    // A page that closed gets no answer, and sends nothing more.
    const epoch = state.epoch;
    const closed = () => new Promise(() => {});
    const [noun, id, verb] = path.split("/").slice(4);
    const kind = noun === "gates" ? "gate" : id ? verb : "add";
    // A read of the folds can come in while a write is in flight.
    if (random() < state.midway) state.fold();
    if (state.hang) return closed();
    if (epoch !== state.epoch) return closed();
    if (kind === "gate" && !body.after) return new Response(JSON.stringify({ error: "after must name a step" }), { status: 400 });
    if (kind === "gate" && !(has(body.step) && has(body.after))) return new Response(JSON.stringify({ error: `runbook:five has no step ${has(body.step) ? body.after : body.step} here` }), { status: 404 });
    if (kind !== "add" && kind !== "gate" && !has(id)) return new Response(JSON.stringify({ error: `runbook:five has no step ${id} here` }), { status: 404 });
    state.count += 1;
    const message = `00000000-0000-4000-8000-${String(state.count).padStart(12, "0")}`;
    const made = kind === "add" ? `s${state.count}` : null;
    const roll = random();
    const write = { kind, step: id, body, message, made, save: state.save };
    if (roll >= 0.08) state.log.push(write);
    if (roll < 0.16) return new Response(JSON.stringify({ error: "timed out", message }), { status: 504 });
    return new Response(JSON.stringify({ ok: "sent", message, ...(made ? { id: made } : {}) }), { status: 200 });
  };
  return state;
}

const flush = async () => {
  for (let i = 0; i < 12; i++) await new Promise((resolve) => setImmediate(resolve));
};

// How many writes of each part a note the page showed names: the kinds its warning was for, or
// each time its words name one, since one note can say what several writes did.
const PARTS = {
  primary: /did not add|did not save|did not confirm|Not sent: (?!another)|stopped waiting/g,
  move: /move (and its gate )?(was|were) not sent|did not make this move/g,
  gate: /gate (was|were) not sent|did not change this gate|has no step|stopped waiting/g,
};
function names(said) {
  const named = Object.fromEntries(Object.entries(PARTS).map(([part, words]) => [part, said.text.match(words)?.length ?? 0]));
  for (const kind of said.kinds) {
    const part = kind === "move" || kind === "gate" ? kind : "primary";
    named[part] = Math.max(named[part], 1);
  }
  return named;
}

test("each part of each save ends on the server or named on the page, through folds, 504s and reloads", async (t) => {
  let seed = 11;
  const random = () => {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    return seed / 2147483648;
  };
  const any = (list) => list[Math.floor(random() * list.length)];
  let parts = 0;
  for (let run = 0; run < 120; run++) {
    t.mock.timers.reset();
    t.mock.timers.enable({ apis: ["setTimeout"] });
    stored.clear();
    const server = serve(random);
    server.midway = random() < 0.5 ? 0.3 : 0;
    const shown = Object.assign(new Map(), { kinds: {} });
    let page = (server.page = await openPage(shown));
    const saves = [];
    for (let op = 0; op < 24; op++) {
      const roll = random();
      if (roll < 0.45) {
        // A save: an add, or an edit of a folded step, at a random place, with its box flipped or not.
        const steps = page.drawnSteps("five", server.list());
        const folded = steps.filter((step) => step.id in server.rows);
        page.closeForm("five");
        const editing = random() < 0.5 && folded.length ? any(folded) : null;
        page.openForm("five", steps, editing, editing ? any(["top", ...folded.map((step) => step.id)]) : any(["end", "top", ...folded.map((step) => step.id)]));
        const title = `T${run}-${op}`;
        page.typeForm("five", { kind: "command", title });
        if (editing) page.typeForm("five", { place: any(["top", ...folded.filter((step) => step.id !== editing.id).map((step) => step.id)]) });
        const box = page.boxOf(page.formOf("five"), steps);
        const waits = random() < 0.5 ? !box.waits : box.waits;
        page.typeForm("five", { ...box, waits });
        const form = page.formOf("five");
        const had = Boolean(editing && steps.find((step) => step.id === box.gated)?.gates.some((gate) => gate.after === editing.id));
        const save = { n: saves.length, title, step: editing?.id ?? null, move: Boolean(editing) && page.moveBody(steps, editing.id, form.place) !== null, gate: box.gated && waits !== had ? box.gated : null, remove: !waits };
        server.save = save.n;
        await page.saveForm("five", steps);
        server.save = null;
        // A save refused because a write was in flight keeps its form and says why: no save was made.
        if (page.formOf("five")?.error) page.closeForm("five");
        else saves.push(save);
      } else if (roll < 0.62) server.fold();
      else if (roll < 0.7) {
        // The page closes while a note is in flight, after a read of the folds came in meanwhile.
        page.typeNote("five", `N${op}`);
        server.hang = true;
        page.sendNote("five");
        await flush();
        server.fold();
        await flush();
        server.hang = false;
        server.epoch += 1;
        t.mock.timers.reset();
        t.mock.timers.enable({ apis: ["setTimeout"] });
        page = server.page = await openPage(shown);
      }
      else if (roll < 0.85) t.mock.timers.tick(10000);
      else {
        // A reload: the old page and its timers go, and a fresh one reads what the device kept.
        await flush();
        t.mock.timers.reset();
        t.mock.timers.enable({ apis: ["setTimeout"] });
        page = server.page = await openPage(shown);
      }
      await flush();
    }
    // The end: the server folds all it logged, and every wait runs out.
    for (let round = 0; round < 4; round++) {
      server.fold();
      await flush();
      t.mock.timers.tick(10000);
      await flush();
    }
    // A gate is the save's whose pair it is, the step it holds and the one it waits on: each gate
    // the server took counts for one save only.
    const madeBy = new Map(server.done.filter((write) => write.kind === "add").map((write) => [write.save, write.made]));
    const gates = server.done.filter((write) => write.kind === "gate");
    const missing = { primary: 0, move: 0, gate: 0 };
    for (const save of saves) {
      const own = server.done.filter((write) => write.save === save.n);
      const primary = own.find((write) => (write.kind === "add" || write.kind === "edit") && write.body.title === save.title);
      if (!primary) missing.primary += 1;
      if (save.move && !own.some((write) => write.kind === "move")) missing.move += 1;
      const after = save.step ?? madeBy.get(save.n);
      const gate = save.gate ? gates.findIndex((write) => write.body.step === save.gate && write.body.after === after && Boolean(write.body.remove) === save.remove) : -1;
      if (save.gate && gate < 0) missing.gate += 1;
      if (gate >= 0) gates.splice(gate, 1);
      parts += 1 + save.move + Boolean(save.gate);
    }
    const named = { primary: 0, move: 0, gate: 0 };
    for (const said of shown.values()) for (const [part, count] of Object.entries(names(said))) named[part] += count;
    for (const part of Object.keys(missing)) assert.ok(missing[part] <= named[part], `run ${run}: ${missing[part]} ${part} parts missing, ${named[part]} named: ${JSON.stringify([...shown.values()])}`);
  }
  assert.ok(parts > 1000, `${parts} parts`);
});
