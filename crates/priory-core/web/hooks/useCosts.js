import { useQuery } from "@tanstack/react-query";
import { attention } from "../reads/attention.js";
import { costs } from "../reads/costs.js";
import { usePageReads } from "./useData.js";

/**
 * The spend split by `by`, on `machine` or on every machine. The last split stays while another is
 * read, but never another machine's, which would read as this one's.
 */
export const useCosts = (by, machine = null) => useQuery({
  ...costs(by, machine),
  enabled: usePageReads(),
  placeholderData: (previous, query) => ((query?.queryKey[2] ?? null) === machine ? previous : undefined),
});
export const useAttention = () => useQuery({ ...attention(), enabled: usePageReads() });
