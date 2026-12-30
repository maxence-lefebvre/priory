// The Claude plan's windows of the daemon's account, the one its runs use, against the factory's
// usage caps. A refresh reads them again at most once a minute: a reading moves no revision.
export const usage = () => ({
  queryKey: ["usage"],
  meta: { every: 60_000, read: (api, signal) => api("/api/usage", signal) },
});
