import { useInfiniteQuery, useQuery, useQueryClient } from "@tanstack/react-query";
import { useMemo } from "react";
import { guide } from "../reads/guide.js";
import { comments, description, files, hunks, moves, pull, shot } from "../reads/review.js";
import { usage } from "../reads/usage.js";
import { api, post } from "../session.js";
import { moved } from "../steps.js";
import { apiOf, isPull } from "../review.js";
import { usePageReads } from "./useData.js";

/** The diff's files at `at`, the commits on screen, or none before they are known. */
export const useReviewFiles = (task, at) => useQuery({ ...files(task, at?.base, at?.head), enabled: usePageReads() && Boolean(at) });

/** One file's hunks, read once `wanted`, one page at a time. */
export const useHunks = (task, file, at, wanted) => useInfiniteQuery({ ...hunks(task, file, at?.base, at?.head), enabled: usePageReads() && Boolean(at) && wanted });

/** A pull request no task holds, read again every 2 s while its first fetch runs, and never otherwise. */
export const usePull = (id, wanted) => useQuery({
  ...pull(id),
  enabled: usePageReads() && wanted,
  // A page opened again reads it again: a new head, title or access shows.
  refetchOnMount: "always",
  refetchInterval: (query) => (query.state.data?.diff?.state === "busy" ? 2000 : false),
});

export const useDescription = (task, wanted) => useQuery({ ...description(task), enabled: usePageReads() && wanted, ...(isPull(task) ? { refetchOnMount: "always" } : {}) });

const WORKING = ["queued", "running"];

/** The review guide, read again every 2 s while it waits or runs, and never otherwise. */
export const useGuide = (task, wanted) => useQuery({
  ...guide(task),
  enabled: usePageReads() && wanted,
  // Read as the page opens, even when a read is kept: the start on open trusts only a fresh one.
  refetchOnMount: "always",
  refetchInterval: (query) => (WORKING.includes(query.state.data?.state) ? 2000 : false),
});

/** Where the daemon's account stands against its usage windows, read once `wanted`. */
export const useUsage = (wanted) => useQuery({ ...usage(), enabled: usePageReads() && wanted });

const SAME = (name, range) => ({ path: name, ...range, changed: false, fresh: [] });

/**
 * Where lines of the guide's commit `from` sit at commit `to`, for the files `names` names: `at(name,
 * range)` answers `{ path, start, end, changed, fresh }`, undefined while its read runs, or null when
 * it cannot be placed. `state` is `same`, `reading`, `failed` or `ready`.
 */
export function useMoves(task, from, to, names) {
  const moving = Boolean(from && to && from !== to);
  const read = useQuery({ ...moves(task, from, to, names), enabled: usePageReads() && moving });
  if (!moving) return { state: "same", at: SAME };
  if (read.isError) return { state: "failed", at: () => null };
  if (!read.data) return { state: "reading", at: () => undefined };
  const at = (name, range) => {
    const file = read.data.files.find((one) => (one.old_path ?? one.path) === name);
    if (!file) return SAME(name, range);
    if (!range) return SAME(file.path, range);
    const placed = moved(file.hunks, range, { cut: file.next != null });
    return placed && { path: file.path, ...placed };
  };
  return { state: "ready", at };
}

/** The first page of hunks of each file `paths` names, on the diff on screen, `at`: what the guide's steps show of them. */
export const useStepHunks = (task, at, paths, wanted) => useQuery({ ...moves(task, at?.base, at?.head, paths), enabled: usePageReads() && wanted && Boolean(at?.head) && paths.length > 0 });

/** The person's drafts, held review and sent reviews on the task's pull request. */
export const useComments = (task, wanted) => useQuery({
  ...comments(task),
  enabled: usePageReads() && wanted,
  retry: false,
  // No task's events tell a pull request no task holds that its review reached GitHub: while one is
  // held or posts, the page reads it again.
  refetchInterval: (query) => (isPull(task) && posting(query.state.data) ? 2000 : false),
});

// While GitHub may have it, the post reads GitHub for it, so the page reads on until it knows.
const posting = (read) => Boolean(read?.held) || ["due", "posting", "unsure"].includes(read?.sent?.[0]?.github?.state);

/** A screenshot as an object URL. */
export const useShot = (id) => useQuery({ ...shot(id), enabled: id != null });

/** Why a review write did not apply, in a person's words. */
function refusal(status, body) {
  if (status === 0 || status === 504) return "The connection dropped before Priory confirmed this. It may be stored: try again, and it is stored once.";
  if (status === 503) return "No priory daemon runs beside this server. Start priory daemon, then try again.";
  const why = body?.error || `the server answered ${status}`;
  return `${why[0].toUpperCase()}${why.slice(1)}${why.endsWith(".") ? "" : "."}`;
}

// Each write keeps its call id until it applies, so trying the same write again stores it once.
const calls = new Map();
const callOf = (key) => {
  if (!calls.has(key)) calls.set(key, crypto.randomUUID());
  return calls.get(key);
};

/**
 * The review's writes on task `task`. Each resolves to null once applied, else to why not, and reads
 * the comments again either way, since a write that timed out may have applied.
 */
export function useReviewWrites(task) {
  const cache = useQueryClient();
  return useMemo(() => {
    const base = `${apiOf(task)}/review`;
    const run = async (key, path, body, method) => {
      const sent = await post(path, body, method).catch(() => ({ status: 0, body: {} }));
      if (sent.status === 200 && key) calls.delete(key);
      await cache.invalidateQueries({ queryKey: comments(task).queryKey });
      return sent.status === 200 ? null : { status: sent.status, words: refusal(sent.status, sent.body) };
    };
    // A save whose reply dropped keeps its call id, and the server replays its "kept" to that id.
    // Once a delete applies, the draft that save stored may be the one deleted: a save sent again
    // takes a new call id, so it stores a draft.
    const forgetSaves = () => {
      const prefix = JSON.stringify(["draft", task]).slice(0, -1);
      for (const key of calls.keys()) if (key.startsWith(`${prefix},`)) calls.delete(key);
    };
    return {
      /** Resolves to why the save did not apply, or null; `onKept` hears the id of the draft it stored. */
      saveDraft: async (draft, onKept) => {
        const key = JSON.stringify(["draft", task, draft]);
        const call = callOf(key);
        const sent = await post(`${base}/drafts`, { ...draft, call }).catch(() => ({ status: 0, body: {} }));
        if (sent.status === 200) {
          calls.delete(key);
          const id = Number(/^draft (\d+)/.exec(sent.body?.ok ?? "")?.[1]);
          if (id) onKept?.(id);
        }
        await cache.invalidateQueries({ queryKey: comments(task).queryKey });
        return sent.status === 200 ? null : { status: sent.status, words: refusal(sent.status, sent.body) };
      },
      deleteDraft: async (id) => {
        const key = JSON.stringify(["undraft", task, id]);
        const failed = await run(key, `${base}/drafts/${id}/delete`, { call: callOf(key) });
        if (!failed) forgetSaves();
        return failed;
      },
      send: (body) => run(null, base, body),
      undo: (call) => run(null, `${base}/${call}`, undefined, "DELETE"),
      retry: (call) => run(null, `${base}/${call}/retry`, {}),
      /** Why an approval of a pull request no task holds may merge it at once, read fresh from GitHub, or null. */
      merges: () => api(`${base}/merges`).then((read) => read.merges ?? null),
    };
  }, [cache, task]);
}
