// An ask's picture or video as an object URL, since an image or video request carries no token.
import { session } from "../session.js";

// A refresh never reads it again: the server serves the bytes stored when the ask was asked, which never change.
export const picture = (url) => ({
  queryKey: ["picture", url],
  staleTime: Infinity,
  meta: { once: true },
  queryFn: async ({ signal }) => {
    const response = await fetch(url, { headers: { Authorization: `Bearer ${session.get().token}` }, signal });
    if (!response.ok) throw new Error(`${url} answered ${response.status}`);
    return URL.createObjectURL(await response.blob());
  },
});
