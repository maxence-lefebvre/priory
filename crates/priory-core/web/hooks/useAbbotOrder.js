// The abbots in the order the person saved, and the save of a new order, which draws at once.
import { useCallback, useMemo } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { sortAbbots } from "../abbots.js";
import { abbotOrder } from "../reads/abbots.js";
import { post } from "../session.js";
import { usePageReads } from "./useData.js";

/** Says `text` in the open sheet's live region, as the page's own is inert behind it, or else in the page's. */
export function say(text) {
  const region = document.querySelector("dialog[open] .announce") ?? document.getElementById("announce");
  if (region) region.textContent = text;
}

/**
 * `abbots` sorted by the saved order, read once there are `abbots`. While the order is first read
 * it is none, so nothing jumps. Once a read failed, its next reads keep the abbots drawn in their own
 * order: the rail that shows them does not leave and come back with each read.
 */
export function useOrderedAbbots(abbots) {
  const enabled = usePageReads() && Boolean(abbots?.length);
  const read = useQuery({ ...abbotOrder, enabled });
  const waiting = enabled && read.isPending && read.fetchStatus === "fetching" && read.errorUpdateCount === 0;
  return useMemo(() => (abbots && !waiting ? sortAbbots(abbots, read.data?.order) : undefined), [abbots, waiting, read.data]);
}

/** Saves `ids` as the order and says `line`. A refused save puts the last order back and says why. */
export function useSaveOrder() {
  const cache = useQueryClient();
  return useCallback(async (ids, line) => {
    const before = cache.getQueryData(abbotOrder.queryKey);
    cache.setQueryData(abbotOrder.queryKey, { order: ids });
    say(line);
    const reply = await post("/api/abbots/order", { order: ids }).catch((error) => ({ status: 0, body: { error: error.message } }));
    if (reply.status === 200) return;
    cache.setQueryData(abbotOrder.queryKey, before);
    say(`The order was not saved: ${reply.body?.error ?? `the server answered ${reply.status}`}.`);
  }, [cache]);
}
