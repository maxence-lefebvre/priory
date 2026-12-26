// A story's server, from its `parameters.server`: routes keyed "METHOD /path" or "/path", each a
// reply or a list of them, the nth call taking the nth and the last repeating. A reply is a body,
// a Blob, served as its bytes, `fail(status)`, `late(reply)`, which waits for `release()`, or a
// function of the request. An address with no route never answers, as a story's reads did before.
// `sent` keeps every request.

/** A reply that waits until the story calls `release()`. */
export const late = (reply) => ({ late: reply });

/** A reply with `status` and `body`; status 0 drops the connection. */
export const fail = (status, body = {}) => ({ status, body, dropped: status === 0 });

const routeOf = (routes, method, path) => {
  const bare = path.split("?")[0];
  return [`${method} ${path}`, `${method} ${bare}`, path, bare].find((key) => key in routes);
};

const respond = (reply) => {
  if (reply?.dropped) throw new TypeError("Failed to fetch");
  if (reply instanceof Blob) return new Response(reply, { headers: { "Content-Type": reply.type } });
  const { status = 200, body = reply } = reply?.status ? reply : {};
  return new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });
};

export function serve(routes, real = globalThis.fetch) {
  const calls = new Map();
  const held = [];
  const server = {
    sent: [],
    cache: null,
    /** Answers every late reply that waits. */
    release() {
      for (const go of held.splice(0)) go();
    },
    /** Reads every query again, as an event from the server does. */
    refresh() {
      server.cache.invalidateQueries();
    },
    fetch(input, init = {}) {
      const url = new URL(typeof input === "string" ? input : input.url, location.href);
      const path = url.pathname + url.search;
      if (!path.startsWith("/api/")) return real(input, init);
      const method = (init.method ?? "GET").toUpperCase();
      const request = { method, path, body: init.body == null ? undefined : JSON.parse(init.body) };
      server.sent.push(request);
      const key = routeOf(routes, method, path);
      if (key == null) return new Promise(() => {});
      const count = (calls.get(key) ?? 0) + 1;
      calls.set(key, count);
      const replies = [routes[key]].flat();
      const made = (reply) => (typeof reply === "function" ? reply(request) : reply);
      const reply = made(replies[Math.min(count, replies.length) - 1]);
      if (reply?.late === undefined) return Promise.resolve(reply).then(respond);
      return new Promise((go) => held.push(go)).then(() => made(reply.late)).then(respond);
    },
  };
  return server;
}
