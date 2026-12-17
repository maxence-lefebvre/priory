// The live runs only, for Tasks' Running now: a page's own read, so a failure stays on its view.
export const liveRuns = () => ({ queryKey: ["live-runs"], meta: { read: (api, signal) => api("/api/runs?live=1", signal) } });
