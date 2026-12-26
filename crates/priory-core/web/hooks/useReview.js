import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { description, files, hunks } from "../reads/review.js";
import { usePageReads } from "./useData.js";

/** The diff's files at `at`, the commits on screen, or none before they are known. */
export const useReviewFiles = (task, at) => useQuery({ ...files(task, at?.base, at?.head), enabled: usePageReads() && Boolean(at) });

/** One file's hunks, read once `wanted`, one page at a time. */
export const useHunks = (task, file, at, wanted) => useInfiniteQuery({ ...hunks(task, file, at?.base, at?.head), enabled: usePageReads() && Boolean(at) && wanted });

export const useDescription = (task, wanted) => useQuery({ ...description(task), enabled: usePageReads() && wanted });
