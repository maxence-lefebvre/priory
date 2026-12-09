import { useQuery } from "@tanstack/react-query";
import { runbooks } from "../reads/runbooks.js";
import { usePageReads } from "./useData.js";

export const useRunbooks = () => useQuery({ ...runbooks(), enabled: usePageReads() });
