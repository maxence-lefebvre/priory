// What the page reads once the revision moves, sorted. Settings reads each group's listing, and
// the journals panel the journals and the desk, and what each abbot owns only once.
export const reads = [
  ["/menu", "/api/desk /api/journals /api/queue /api/reports/unread /api/request /api/tasks"],
  ["/menu/journals", "/api/desk /api/journals /api/reports/unread"],
];
