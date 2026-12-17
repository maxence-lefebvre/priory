import { useQuery } from "@tanstack/react-query";
import { liveRuns } from "../reads/live.js";
import { usePageReads } from "./useData.js";

export const useLiveRuns = () => useQuery({ ...liveRuns(), enabled: usePageReads() });
