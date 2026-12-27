// The review page's reads: the diff's files at two commits, one file's hunks from a line on, the
// pull request's description and the person's comments. Commits never change, so a refresh reads no diff again.
import { session } from "../session.js";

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

/** The person's drafts on the task's pull request, the review in its undo and the reviews sent. */
export const comments = (task) => ({
  queryKey: ["review-comments", task],
  meta: { read: (api, signal) => api(`/api/tasks/${task}/review`, signal) },
});

// An image request carries no token, so a screenshot is read as an object URL. Evidence never changes.
export const shot = (id) => ({
  queryKey: ["review-shot", id],
  staleTime: Infinity,
  meta: { once: true },
  queryFn: async ({ signal }) => {
    const response = await fetch(`/api/evidence/${id}`, { headers: { Authorization: `Bearer ${session.get().token}` }, signal });
    if (!response.ok) throw new Error(`the server answered ${response.status}`);
    return URL.createObjectURL(await response.blob());
  },
});
