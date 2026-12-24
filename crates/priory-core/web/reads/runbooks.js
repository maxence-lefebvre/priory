// Every going batch's runbook and every open standalone runbook: its steps, their pull requests, review states and checks.
// With the ids of the messages the page's writes published, the read also says which of them this machine folded.
let waiting = () => [];

/** Has each read of the runbooks ask after the message ids `ids()` names. */
export const askFolded = (ids) => {
  waiting = ids;
};

// The server answers after at most this many ids at once: the oldest, which fold first.
const ASKED = 64;

/** The path of a runbooks read that asks after `ids`. */
export const runbooksPath = (ids = waiting()) => (ids.length ? `/api/runbooks?folded=${ids.slice(0, ASKED).join(",")}` : "/api/runbooks");

/** Reads the runbooks with `api`; a read refused for the ids it asks after is made once more without them. */
export async function readRunbooks(api, signal) {
  const path = runbooksPath();
  try {
    return await api(path, signal);
  } catch (error) {
    if (error?.status !== 400 || path === "/api/runbooks") throw error;
    return api("/api/runbooks", signal);
  }
}

export const runbooks = () => ({ queryKey: ["runbooks"], meta: { read: readRunbooks } });
