// What each schedule that writes reports owes today: its last slot and what became of it, and its
// next slot, for the day's edition of Reports.
export const reportsDue = { queryKey: ["reports-due"], meta: { read: (api, signal) => api("/api/reports/due", signal) } };
