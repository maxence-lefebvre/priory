// One abbot's panel, and its avatar as an object URL, since an image request carries no token.
import { session } from "../session.js";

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
