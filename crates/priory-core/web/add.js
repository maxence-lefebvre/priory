// The Add sheet's view model (DESIGN.md, Add): the body of `POST /api/request` and what its reply means.

/** The trimmed text and each chip that holds a value, or null with no text. */
export function addBody({ text, ...chips }) {
  const trimmed = text.trim();
  if (!trimmed) return null;
  return { text: trimmed, ...Object.fromEntries(Object.entries(chips).filter(([, value]) => value)) };
}

/** The draft with the factory's current defaults for each chip the person has not picked. */
export function withDefaults(draft, defaults) {
  return { workflow: defaults?.workflow, band: defaults?.band, ...draft };
}

/** Why the sheet starts on another workflow than the done task's, which is not requestable. */
export function swapLine(workflow, fallback) {
  return `Workflow ${workflow} is not requestable${fallback ? `, so this starts the default, ${fallback}` : ". Pick one"}.`;
}

/** The added task's line while no task holds its key: why no runner claims it yet, when the reply said. */
export function unclaimedLine(reason) {
  return reason ? `Published for a runner to claim, but ${reason}.` : "No task took this key yet. It shows on the Desk once one does.";
}

/** What a reply means for the draft. Status 0 is a send that got no reply: it may have arrived. */
export function addOutcome(status, body) {
  if (status === 200) return { state: "added", key: body.key, id: body.id, ...(body.reason ? { reason: body.reason } : {}) };
  if (status === 401) return { state: "signed-out" };
  if (status === 0 || status === 504) return { state: "unsure" };
  if (status === 503) return { state: "refused", error: "no priory daemon runs beside this server. Start priory daemon, then add again" };
  return { state: "refused", error: body.error || `the server answered ${status}` };
}
