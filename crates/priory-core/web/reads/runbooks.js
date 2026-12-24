// Every going batch's runbook and every open standalone runbook: its steps, their pull requests, review states and checks.
export const runbooks = () => ({ queryKey: ["runbooks"], meta: { read: (api, signal) => api("/api/runbooks", signal) } });
