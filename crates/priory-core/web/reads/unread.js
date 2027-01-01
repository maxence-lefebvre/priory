// Whether any report waits unread, for the dot on the Reports place: one word, so no page reads
// the whole list for it.
export const unreadReports = () => ({ queryKey: ["unread"], meta: { kept: true, read: (api, signal) => api("/api/reports/unread", signal).then((body) => body.unread) } });
