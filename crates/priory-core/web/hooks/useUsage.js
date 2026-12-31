import { useQuery } from "@tanstack/react-query";
import { usage } from "../reads/usage.js";
import { usePageReads } from "./useData.js";

/** Where the daemon's account stands against its usage windows, read while `wanted`. */
export const useUsage = (wanted = true) => useQuery({ ...usage(), enabled: usePageReads() && wanted });
