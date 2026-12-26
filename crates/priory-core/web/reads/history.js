// What was done for the person from `since` on, newest first, a page per `next`. With no `since`, the
// server counts from its line for Since I looked; each later page asks from the first page's `since`.
export const history = (since) => ({
  queryKey: ["history", since],
  initialPageParam: null,
  getNextPageParam: (page) => (page.next ? { before: page.next, since: page.since } : undefined),
  meta: {
    read: (api, signal, param) => {
      const query = new URLSearchParams();
      const from = param?.since ?? since;
      if (from) query.set("since", from);
      if (param?.before) query.set("before", param.before);
      return api(`/api/history${query.size ? `?${query}` : ""}`, signal);
    },
  },
});
