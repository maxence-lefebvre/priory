// The review page's reads: the diff's files at two commits, one file's hunks from a line on, the
// pull request's description and the person's comments. Commits never change, so a refresh reads no diff again.
import { apiOf, isPull } from "../review.js";
import { session } from "../session.js";

// `task` is a task's id, or a pull request's `owner/name/number` (review.js).
const path = (task, read, query) => `${apiOf(task)}/${read}?${new URLSearchParams(query)}`;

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

/** The description: a task's is read again at each change of the state, and that of a pull request no task holds only as the page opens. */
export const description = (task) => ({
  queryKey: ["review-description", task],
  meta: { once: isPull(task), read: (api, signal) => api(`${apiOf(task)}/description`, signal) },
});

/**
 * A pull request no task holds, `owner/name/number`: its title, state, author and diff. Read once
 * as the page opens, and again only while its first fetch runs: an open page never polls GitHub.
 */
export const pull = (id) => ({
  queryKey: ["review-pull", id],
  meta: { once: true, read: (api, signal) => api(`/api/pulls/${id}`, signal) },
});

/**
 * The files `names` names that changed between two commits, each with its first page of hunks: a
 * line map needs no more. A file that is not listed did not change.
 */
export const moves = (task, base, head, names) => ({
  queryKey: ["review-moves", task, base, head, ...names],
  meta: {
    once: true,
    read: async (api, signal) => {
      const listed = ready(await api(path(task, "files", { base, head }), signal));
      const touched = listed.files.filter((file) => names.includes(file.path) || names.includes(file.old_path));
      const pages = await Promise.all(touched.map((file) => api(path(task, "diff", { path: file.path, base, head, from: 0 }), signal).then(ready)));
      return { files: touched.map((file, at) => ({ ...file, hunks: pages[at].hunks ?? [], next: pages[at].next ?? null })) };
    },
  },
});

/**
 * The person's drafts on the pull request, the review in its undo and the reviews sent. A pull
 * request no task holds also says which ends GitHub takes from this login, and why not.
 */
export const comments = (task) => ({
  queryKey: ["review-comments", task],
  meta: { read: (api, signal) => api(`${apiOf(task)}/review`, signal) },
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
