// Every going batch's runbook: its stacks, their pull requests, review states and checks.
export const runbooks = () => ({ queryKey: ["runbooks"], meta: { read: (api, signal) => api("/api/runbooks", signal) } });
