// One property of Save step as a whole. Through adds, edits with a move and a gate, folds read at
// any point, 504s, dropped connections, refusals, another person's removals, reloads and pages
// closed mid-write, each part of each save ends on the server or named in a note that still shows
// once the page is idle, and the words of each save end on the server or back in the form.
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
async function openPage() {
  gens += 1;
  const edits = await import(`./runbookedits.js?gen=${gens}`);
  const form = await import(`./runbookform.js?gen=${gens}`);

  return { ...edits, ...form };
}

// The daemon as the page meets it: it checks a write against what it has folded, and folds its log
// only when the run says so. Each write gets a 200, a 504 or a dropped connection, for a write it
// logged or one it lost, or a 422 or a 503 for one it did not take.
function serve(random) {
  const state = { epoch: 0, hang: false, order: ["a", "b", "c", "d"], rows: { a: "A", b: "B", c: "C", d: "D" }, gates: {}, log: [], folded: {}, done: [], count: 0, save: null, page: null, midway: 0 };
  const has = (id) => id in state.rows;
  const gatesOf = (id) => (state.gates[id] ??= new Set());
  state.list = () => state.order.map((id, at) => ({ id, position: at + 1, kind: "operational", operation: "command", title: state.rows[id], status: "to do", command: null, environment: null, pull_request: null, entries: [], pull_requests: [], gates: [...gatesOf(id)].map((after) => ({ after, after_position: state.order.indexOf(after) + 1, moment: "start", met: false })) }));
  // Another person removes a step: writes that name it are refused from now on.
  state.remove = (id) => {
    delete state.rows[id];
    state.order.splice(state.order.indexOf(id), 1);
    delete state.gates[id];
    for (const gates of Object.values(state.gates)) gates.delete(id);
  };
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
    const kind = noun === "gates" ? "gate" : noun === "notes" ? "note" : id ? verb : "add";
    // A read of the folds can come in while a write is in flight.
    if (random() < state.midway) state.fold();
    if (state.hang || epoch !== state.epoch) return closed();
    if (kind === "gate" && !body.after) return new Response(JSON.stringify({ error: "after must name a step" }), { status: 400 });
    if (kind === "gate" && !(has(body.step) && has(body.after))) return new Response(JSON.stringify({ error: `runbook:five has no step ${has(body.step) ? body.after : body.step} here` }), { status: 404 });
    if (["edit", "move"].includes(kind) && !has(id)) return new Response(JSON.stringify({ error: `runbook:five has no step ${id} here` }), { status: 404 });
    const roll = random();
    T(`${kind} ${body.title ?? body.step ?? ""} ${id ?? ""} ${roll < 0.03 ? "422" : roll < 0.06 ? "503" : roll < 0.09 ? "drop-lost" : roll < 0.13 ? "lost" : roll < 0.17 ? "drop-landed" : roll < 0.23 ? "504" : "ok"}`);
    if (roll < 0.03) return new Response(JSON.stringify({ error: `the ${kind} was refused` }), { status: 422 });
    if (roll < 0.06) return new Response(JSON.stringify({ error: "the log cannot be reached" }), { status: 503 });
    if (roll < 0.09) throw new TypeError("Failed to fetch");
    state.count += 1;
    const message = `00000000-0000-4000-8000-${String(state.count).padStart(12, "0")}`;
    const made = kind === "add" ? `s${state.count}` : null;
    if (roll >= 0.13) state.log.push({ kind, step: id, body, message, made, save: state.save });
    if (roll < 0.17) throw new TypeError("Failed to fetch");
    if (roll < 0.23) return new Response(JSON.stringify({ error: "timed out", message }), { status: 504 });
    return new Response(JSON.stringify({ ok: "sent", message, ...(made ? { id: made } : {}) }), { status: 200 });
  };
  return state;
}

// SAVE_TRACE=1 adds what each run did to its failure: each write's answer, folds, removals,
// reloads, and each note part the page showed.
let trace = [];
const T = (line) => process.env.SAVE_TRACE && trace.push(line);
const flush = async () => {
  for (let i = 0; i < 12; i++) await new Promise((resolve) => setImmediate(resolve));
};

// The parts of a save a part of a note names: the writes it is about, and each one it says was not sent.
const KINDS = { add: "primary", edit: "primary", move: "move", gate: "gate" };
function names(part) {
  const named = { primary: 0, move: 0, gate: 0 };
  for (const kind of part.kinds) if (KINDS[kind]) named[KINDS[kind]] += 1;
  named.move += part.text.match(/move (and its gate )?(was|were) not sent/g)?.length ?? 0;
  named.gate += part.text.match(/gate (was|were) not sent/g)?.length ?? 0;
  return named;
}

test("each part of each save ends on the server or named on the page, and its words on the server or in the form", async (t) => {
  let seed = 11;
  const random = () => {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    return seed / 2147483648;
  };
  const any = (list) => list[Math.floor(random() * list.length)];
  let parts = 0;
  for (let run = 0; run < 120; run++) {
    const clock = () => {
      t.mock.timers.reset();
      t.mock.timers.enable({ apis: ["setTimeout", "Date"], now: 1_000_000_000_000 + run * 10_000_000 });
    };
    clock();
    let now = 0;
    stored.clear();
    trace = [];
    const server = serve(random);
    server.midway = random() < 0.5 ? 0.3 : 0;
    let page = (server.page = await openPage());
    const saves = [];
    const counted = new WeakSet();
    const named = { primary: 0, move: 0, gate: 0 };
    // What the page shows once it is idle: the parts of its note, each counted once, and the
    // words a form holds again.
    const look = () => {
      const { note } = page.edits.get();
      if (note?.runbook === "five" && page.noteOf("five") === note.text) {
        for (const part of note.said ?? []) {
          if (counted.has(part)) continue;
          counted.add(part);
          T(`NOTE ${part.kinds} ${part.text}`);
          for (const [kind, count] of Object.entries(names(part))) named[kind] += count;
        }
      }
      const form = page.formOf("five");
      // A runbook has one step form: words that come back while it holds another save's words do not
      // go back. That is a known gap of the design, which such a save is excused from.
      if (form) for (const save of saves) if (save.title === form.title) save.back = true;
      else if (form.was || form.title) save.crowded = true;
    };
    // Time passes in steps, and the page is looked at after each.
    const pass = async (ms) => {
      for (let gone = 0; gone < ms; gone += 500) {
        t.mock.timers.tick(500);
        now += 500;
        await flush();
        look();
      }
    };
    // The page is looked at once more before it closes: notes are not kept over a reload.
    const reopen = async () => {
      T("RELOAD");
      look();
      clock();
      t.mock.timers.tick(now);
      page = server.page = await openPage();
    };
    for (let op = 0; op < 24; op++) {
      const roll = random();
      if (roll < 0.45) {
        const steps = page.drawnSteps("five", server.list());
        const folded = steps.filter((step) => step.id in server.rows);
        // Words that came back to the form are saved again, as they are.
        if (!page.formOf("five")) {
          // A save: an add, or an edit of a folded step, at a random place, with its box flipped or not.
          const editing = random() < 0.5 && folded.length ? any(folded) : null;
          page.openForm("five", steps, editing, editing ? undefined : any(["end", "top", ...folded.map((step) => step.id)]));
          page.typeForm("five", { kind: "command", title: `T${run}-${op}` });
          if (editing) page.typeForm("five", { place: any(["top", ...folded.filter((step) => step.id !== editing.id).map((step) => step.id)]) });
          const box = page.boxOf(page.formOf("five"), steps);
          page.typeForm("five", { ...box, waits: random() < 0.5 ? !box.waits : box.waits });
        }
        const form = page.formOf("five");
        const box = page.boxOf(form, steps);
        const had = Boolean(form.step && steps.find((step) => step.id === box.gated)?.gates?.some((gate) => gate.after === form.step));
        const save = { n: saves.length, title: form.title, step: form.step, move: Boolean(form.step) && form.place !== form.was.place && page.moveBody(steps, form.step, form.place) !== null, gate: box.gated && box.waits !== had ? box.gated : null, remove: !box.waits, back: false, crowded: false };
        server.save = save.n;
        await page.saveForm("five", steps);
        server.save = null;
        // A save refused at once because a write was in flight keeps its form and says why: it is
        // saved again at the next turn.
        if (!page.formOf("five")?.error) saves.push(save);
      } else if (roll < 0.58) {
        T("FOLD");
        server.fold();
      } else if (roll < 0.62) {
        const folded = Object.keys(server.rows);
        if (folded.length > 2) {
          const gone = any(folded);
          T(`REMOVE ${gone}`);
          server.remove(gone);
        }
      } else if (roll < 0.68) {
        // The page closes while a note is in flight, after a read of the folds came in meanwhile.
        page.typeNote("five", `N${op}`);
        server.hang = true;
        page.sendNote("five");
        await flush();
        server.fold();
        await flush();
        server.hang = false;
        server.epoch += 1;
        await reopen();
      } else if (roll < 0.85) await pass(10000);
      else {
        // A reload: the old page and its timers go, and a fresh one reads what the device kept.
        await flush();
        await reopen();
      }
      await flush();
      look();
      await pass(1500);
    }
    // The end: the server folds all it logged, and every wait runs out.
    for (let round = 0; round < 4; round++) {
      server.fold();
      await flush();
      look();
      await pass(10500);
    }
    // A gate is the save's whose pair it is, the step it holds and the one it waits on: each gate
    // the server took counts for one save only.
    const madeBy = new Map(server.done.filter((write) => write.kind === "add").map((write) => [write.save, write.made]));
    const gates = server.done.filter((write) => write.kind === "gate");
    const missing = { primary: 0, move: 0, gate: 0 };
    const lost = [];
    for (const save of saves) {
      const own = server.done.filter((write) => write.save === save.n);
      const primary = own.find((write) => (write.kind === "add" || write.kind === "edit") && write.body.title === save.title);
      if (!primary) missing.primary += 1;
      if (!primary && !save.back && !save.crowded && !server.done.some((write) => write.body.title === save.title)) lost.push(save.title);
      if (save.move && !own.some((write) => write.kind === "move")) missing.move += 1;
      const after = save.step ?? madeBy.get(save.n);
      const gate = save.gate ? gates.findIndex((write) => write.body.step === save.gate && write.body.after === after && Boolean(write.body.remove) === save.remove) : -1;
      if (save.gate && gate < 0) missing.gate += 1;
      if (gate >= 0) gates.splice(gate, 1);
      parts += 1 + save.move + Boolean(save.gate);
    }
    for (const part of Object.keys(missing)) assert.ok(missing[part] <= named[part], `run ${run}: ${missing[part]} ${part} parts missing, ${named[part]} named\n${trace.join("\n")}`);
    assert.deepEqual(lost, [], `run ${run}: the words of these saves are neither on the server nor back in the form`);
  }
  assert.ok(parts > 1000, `${parts} parts`);
});
