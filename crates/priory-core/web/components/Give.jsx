// Give on a silent machine's task (DESIGN.md, Task detail): each machine that answers, and the CLI's
// warning that the task may run twice.
import { memo, useEffect } from "react";
import { ARM_MS } from "../asks.js";
import { refresh } from "../data.js";
import { post, refuse } from "../session.js";
import { store } from "../store.js";
import { remoteActs, remoteId, taskLabel } from "../tasks.js";
import { byMachine, workRows } from "../work.js";
import { useQueue, useStore, useTasks } from "../hooks/useData.js";

const giving = store({ armed: null, busy: null, notes: new Map() });
const gave = (part) => giving.set({ ...giving.get(), ...part });
// An armed give disarms after ARM_MS, as Cancel does, and when its task leaves the page.
let disarm = null;

/** Gives another runner's task to `to`, as `priory give` without `--force`; the first tap arms it. */
async function give(task, to) {
  const id = remoteId(task);
  const { armed, busy } = giving.get();
  if (busy) return;
  clearTimeout(disarm);
  if (armed !== `${id} ${to}`) {
    disarm = setTimeout(() => gave({ armed: null }), ARM_MS);
    return gave({ armed: `${id} ${to}` });
  }
  gave({ armed: null, busy: id });
  const reply = await post(`/api/tasks/${id}/give`, { to, call: crypto.randomUUID() }).catch(() => ({ status: 0, body: { error: "the connection dropped" } }));
  if (reply.status === 401) {
    gave({ busy: null });
    return refuse();
  }
  const next = new Map(giving.get().notes).set(id, reply.status === 200 ? reply.body.ok : `Not given: ${reply.body?.error || `the server answered ${reply.status}`}.`);
  gave({ armed: null, busy: null, notes: next });
  refresh();
}

/**
 * The machines a give may go to: this one, unless it is view-only, since it runs nothing and the
 * server refuses a give to it, and each other machine that answers. Null while `task`'s own machine
 * answers, as a give is only for a task whose machine went silent.
 */
function giveTo(tasks, queue, task) {
  // Only a task its runner still holds: an ended one has nothing to give.
  if (!remoteActs(task).length) return null;
  const machines = byMachine(workRows(tasks), queue?.unheard);
  if (!machines.find((machine) => machine.name === task.runner)?.silent) return null;
  const self = queue?.view_only ? null : queue?.runner;
  const answer = machines.filter((machine) => machine.name && !machine.silent && !(queue?.view_only && machine.name === queue.runner)).map((machine) => machine.name);
  return [...new Set([self, ...answer].filter(Boolean))].filter((name) => name !== task.runner);
}

/** Another runner's task, once its machine went silent: a Give to each machine that answers. */
export const Give = memo(function Give({ task }) {
  const tasks = useTasks().data?.tasks;
  const queue = useQueue().data;
  const { armed, busy, notes } = useStore(giving);
  const id = remoteId(task);
  useEffect(() => () => { if (giving.get().armed?.startsWith(`${id} `)) gave({ armed: null }); }, [id]);
  const to = tasks ? giveTo(tasks, queue, task) : null;
  if (!to?.length) return null;
  return (
    <div className="give">
      {to.map((name) => {
        const on = armed === `${id} ${name}`;
        return <button key={name} type="button" className={`btn secondary${on ? " armed" : ""}`} aria-busy={busy === id ? "true" : undefined} onClick={() => give(task, name)}>{on ? `Tap again to give to ${name}` : `Give to ${name}`}</button>;
      })}
      <p className="note">{notes.get(id) ?? `${task.runner} may still run ${taskLabel(task.key)}. A give starts it over from its request, and it runs on both until ${task.runner} reads the claim.`}</p>
    </div>
  );
});
