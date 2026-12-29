// Applies the stored theme and mode before first paint, so a theme never flashes.
const root = document.documentElement;
root.dataset.theme = localStorage.getItem("priory.theme") || "cobalt";
root.dataset.mode = localStorage.getItem("priory.mode") || "system";
// Cobalt's fonts start with the page, so they land before its first text; app.css names the same URLs.
if (root.dataset.theme === "cobalt") {
  for (const href of ["/fonts/geist-400-700.woff2?v=8ce80943", "/fonts/geist-mono-400-600.woff2?v=b31e3dc1"]) {
    const link = document.createElement("link");
    Object.assign(link, { rel: "preload", as: "font", type: "font/woff2", href, crossOrigin: "anonymous" });
    document.head.append(link);
  }
}
// The reads every page makes, and the Desk's, start with the page, while the bundle still parses.
// session.js takes each answer once.
{
  const token = localStorage.getItem("priory.token");
  const paths = ["/api/views", "/api/links", "/api/desk", ...(location.pathname === "/" ? ["/api/asks", "/api/queue", "/api/tasks"] : [])];
  const read = (path) => fetch(path, { headers: { Authorization: `Bearer ${token}` }, cache: "no-store" }).catch(() => null);
  if (token) globalThis.prioryEarly = { token, at: Date.now(), reads: new Map(paths.map((path) => [path, read(path)])) };
}
