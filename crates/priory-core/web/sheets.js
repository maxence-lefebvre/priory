// What closes a sheet besides its own controls: the person's own Back or Forward. The app's own
// moves, such as the Desk opening its first ask or an answer moving to the next one, keep it open.

/** Closes `dialog` on each popstate of `target` while it is open. Returns what stops it. */
export function closeOnBack(dialog, target = globalThis) {
  const back = () => { if (dialog.open) dialog.close(); };
  target.addEventListener("popstate", back);
  return () => target.removeEventListener("popstate", back);
}
