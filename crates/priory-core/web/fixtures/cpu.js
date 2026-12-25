import process from "node:process";

/**
 * The best of `runs` runs of `work`, in ms of this thread's CPU time. A paused runner, a wait for a
 * free core and the time other threads spend add nothing to it, and the best run drops a GC pause.
 */
export async function cpu(work, runs = 1) {
  let best = Infinity;
  for (let run = 0; run < runs; run += 1) {
    const start = process.threadCpuUsage();
    await work();
    const { user, system } = process.threadCpuUsage(start);
    best = Math.min(best, (user + system) / 1000);
  }
  return best;
}
