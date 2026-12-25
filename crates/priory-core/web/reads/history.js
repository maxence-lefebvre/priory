// What was done for the person from `since` on, newest first, a page per `next`; null: the server's since.
export const history = (since) => ({
  queryKey: ["history", since],
  initialPageParam: null,
  getNextPageParam: (page) => page.next ?? undefined,
  meta: {
    read: (api, signal, before) => {
      const query = new URLSearchParams();
      if (since) query.set("since", since);
      if (before != null) query.set("before", before);
      return api(`/api/history${query.size ? `?${query}` : ""}`, signal);
    },
  },
});
