import { keepPreviousData, useInfiniteQuery } from "@tanstack/react-query";
import { history } from "../reads/history.js";
import { usePageReads } from "./useData.js";

/** The feed from `since`; another range keeps the last one on screen while it is read. */
export const useHistory = (since) => useInfiniteQuery({ ...history(since), enabled: usePageReads(), placeholderData: keepPreviousData });
