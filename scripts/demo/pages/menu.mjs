// What the page reads once the revision moves, sorted. The menu lists the journals no abbot owns,
// and reads what each abbot owns only once.
export const reads = [
  ["/menu", "/api/abbots/order /api/desk /api/journals"],
  ["/menu/journals", "/api/abbots/order /api/desk /api/journals"],
];
