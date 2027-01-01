// The abbots' panels, one abbot's panel, and its avatar as an object URL, since an image request carries no token.
import { session } from "../session.js";

/** Every abbot's panel, as `/api/abbots/{id}` gives each one. */
export const abbotList = { queryKey: ["abbots"], meta: { read: (api, signal) => api("/api/abbots", signal) } };

/** Every abbot's panel, for what the abbots `ids` own. Read once: it changes only with the factory, which a refresh does not move. */
export const abbotOwners = (ids) => ({ queryKey: ["abbot-owns", ...[...ids].sort()], meta: { once: true, read: (api, signal) => api("/api/abbots", signal).then((body) => body.abbots) } });

export const abbot = (id) => ({ queryKey: ["abbot", id], meta: { read: (api, signal) => api(`/api/abbots/${encodeURIComponent(id)}`, signal) } });

// A refresh never reads it again: each read makes a new object URL, and the face changes only with the factory.
export const avatar = (path) => ({
  queryKey: ["avatar", path],
  staleTime: Infinity,
  meta: { once: true },
  queryFn: async ({ signal }) => {
    const response = await fetch(path, { headers: { Authorization: `Bearer ${session.get().token}` }, signal });
    if (!response.ok) throw new Error(`${path} answered ${response.status}`);
    return URL.createObjectURL(await response.blob());
  },
});

/** The order the person keeps the abbots in, `{ order: [ids] }`, the same on every device. */
export const abbotOrder = { queryKey: ["abbot-order"], meta: { read: (api, signal) => api("/api/abbots/order", signal) } };

/** The reports abbot `id` wrote, newest first, as `/api/reports?abbot=` lists them. */
export const abbotReports = (id) => ({ queryKey: ["abbot-reports", id], meta: { read: (api, signal) => api(`/api/reports?abbot=${encodeURIComponent(id)}`, signal).then((body) => body.reports) } });
