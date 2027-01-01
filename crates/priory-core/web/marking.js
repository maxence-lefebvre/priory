// When the report the reader shows counts as read (DESIGN.md, Reports): once it stayed DWELL_MS on
// a shown tab, so a report that flashes by under a held `j` stays unread. A report the reader
// opened by itself also waits for the person to act in it, so nothing nobody looked at is read.
export const DWELL_MS = 2000;

/**
 * The reader's marker. `open` names the report shown, `act` says the person touched or typed in it,
 * `shown` whether the tab is on screen. `send` gets a report's task once it counts as read.
 */
export function marker({ timers, send }) {
  let open = null;
  let shown = true;
  let timer = null;
  const stop = () => {
    if (timer != null) timers.clear(timer);
    timer = null;
  };
  const arm = () => {
    if (timer != null || !open || open.sent || !shown || !open.acted) return;
    const at = open;
    timer = timers.set(() => {
      timer = null;
      if (open !== at) return;
      at.sent = true;
      send(at.task);
    }, DWELL_MS);
  };
  return {
    /** The reader shows `task`; `auto` when the person did not choose it, `read` when it is read already. */
    open(task, { auto = false, read = false } = {}) {
      if (open?.task !== task) {
        stop();
        open = { task, acted: !auto, sent: read };
      }
      if (read) {
        open.sent = true;
        stop();
      }
      if (!auto) open.acted = true;
      arm();
    },
    act() {
      if (!open || open.acted) return;
      open.acted = true;
      arm();
    },
    shown(on) {
      shown = on;
      if (on) arm();
      else stop();
    },
    close() {
      stop();
      open = null;
    },
  };
}
