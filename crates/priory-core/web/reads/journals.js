// The journals: each trigger's, a trigger's entries a page at a time, its documents, and one document's body.
export const journals = () => ({ queryKey: ["journals"], meta: { read: (api, signal) => api("/api/journals", signal) } });

/** A trigger's entries of `kind`, or every kind for null, newest first, a page per `next`. */
export const journalEntries = (trigger, kind) => ({
  queryKey: ["journal", trigger, kind],
  initialPageParam: null,
  getNextPageParam: (page) => page.next ?? undefined,
  meta: {
    read: (api, signal, before) => {
      const query = new URLSearchParams();
      if (before != null) query.set("before", before);
      if (kind) query.set("kind", kind);
      const rest = query.size ? `?${query}` : "";
      return api(`/api/journals/${encodeURIComponent(trigger)}${rest}`, signal);
    },
  },
});

export const journalDocuments = (trigger) => ({
  queryKey: ["journal-documents", trigger],
  meta: { read: (api, signal) => api(`/api/journals/${encodeURIComponent(trigger)}/documents`, signal) },
});

/** One document with its body, read when the person opens it. */
export const journalDocument = (trigger, name) => ({
  queryKey: ["journal-document", trigger, name],
  meta: { read: (api, signal) => api(`/api/journals/${encodeURIComponent(trigger)}/documents/${encodeURIComponent(name)}`, signal) },
});
