// The week's spend, split by workflow or another part, on every machine or on one runner's.
export const costs = (by, machine = null) => ({
  queryKey: machine ? ["costs", by, machine] : ["costs", by],
  meta: { kept: true, read: (api, signal) => api(`/api/costs?by=${by}${machine ? `&machine=${encodeURIComponent(machine)}` : ""}`, signal) },
});
