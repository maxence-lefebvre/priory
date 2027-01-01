// Two reports of one series side by side, for Reports' Compare. It reads those two reports only.
export const reportCompare = (report, against) => ({
  queryKey: ["report-compare", String(report), String(against)],
  meta: { read: (api, signal) => api(`/api/reports/compare?report=${encodeURIComponent(report)}&against=${encodeURIComponent(against)}`, signal) },
});
