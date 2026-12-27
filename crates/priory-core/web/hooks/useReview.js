import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { guide } from "../reads/guide.js";
import { description, files, hunks, moves } from "../reads/review.js";
import { moved } from "../steps.js";
import { usePageReads } from "./useData.js";

/** The diff's files at `at`, the commits on screen, or none before they are known. */
export const useReviewFiles = (task, at) => useQuery({ ...files(task, at?.base, at?.head), enabled: usePageReads() && Boolean(at) });

/** One file's hunks, read once `wanted`, one page at a time. */
export const useHunks = (task, file, at, wanted) => useInfiniteQuery({ ...hunks(task, file, at?.base, at?.head), enabled: usePageReads() && Boolean(at) && wanted });

export const useDescription = (task, wanted) => useQuery({ ...description(task), enabled: usePageReads() && wanted });

const WORKING = ["queued", "running"];

/** The review guide, read again every 2 s while it waits or runs, and never otherwise. */
export const useGuide = (task, wanted) => useQuery({
  ...guide(task),
  enabled: usePageReads() && wanted,
  // Read as the page opens, even when a read is kept: the start on open trusts only a fresh one.
  refetchOnMount: "always",
  refetchInterval: (query) => (WORKING.includes(query.state.data?.state) ? 2000 : false),
});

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
