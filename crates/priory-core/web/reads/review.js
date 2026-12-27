// The review page's reads: the diff's files at two commits, one file's hunks from a line on, and the
// pull request's description. Commits never change, so a refresh reads no diff again.
const path = (task, read, query) => `/api/tasks/${task}/${read}?${new URLSearchParams(query)}`;

export const files = (task, base, head) => ({
  queryKey: ["review-files", task, base, head],
  meta: { once: true, read: (api, signal) => api(path(task, "files", { base, head }), signal) },
});

/** A read of a file's lines that is not `ready`, such as `busy`, fails, so the page offers a retry. */
const ready = (page) => {
  if (page?.state && page.state !== "ready") throw new Error(page.reason ?? `the server answered ${page.state}`);
  return page;
};

export const hunks = (task, file, base, head) => ({
  queryKey: ["review-diff", task, file, base, head],
  meta: { once: true, read: async (api, signal, from) => ready(await api(path(task, "diff", { path: file, base, head, from: from ?? 0 }), signal)) },
  initialPageParam: 0,
  getNextPageParam: (last) => last.next ?? undefined,
});

export const description = (task) => ({
  queryKey: ["review-description", task],
  meta: { read: (api, signal) => api(`/api/tasks/${task}/description`, signal) },
});
