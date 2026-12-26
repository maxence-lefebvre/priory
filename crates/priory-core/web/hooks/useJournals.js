import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { journalDocument, journalDocuments, journalEntries, journals } from "../reads/journals.js";
import { usePageReads } from "./useData.js";

export const useJournals = () => useQuery({ ...journals(), enabled: usePageReads() });
export const useJournalEntries = (trigger, kind, wanted = true) => useInfiniteQuery({ ...journalEntries(trigger, kind), enabled: usePageReads() && wanted });
export const useJournalDocuments = (trigger) => useQuery({ ...journalDocuments(trigger), enabled: usePageReads() });
export const useJournalDocument = (trigger, name) => useQuery({ ...journalDocument(trigger, name), enabled: usePageReads() });

// What the abbots own, from each one's panel: its journal, its triggers and its projects' journals.
const ownersOf = (panels) => ({ ids: panels.map((panel) => panel.id), triggers: new Set(panels.flatMap((panel) => [panel.journal, ...panel.automations.map((each) => each.trigger), ...(panel.projects ?? []).map((project) => project.journal)])) });

/**
 * What the abbots own, for `owned` in journals.js, read only while `wanted`: null until `abbots` and
 * each one's panel are read. Read once: it changes only with the factory, which a refresh does not move.
 */
export function useOwners(abbots, wanted = true) {
  const ids = abbots?.map((each) => each.id).sort() ?? [];
  const read = useQuery({
    queryKey: ["abbot-owns", ...ids],
    meta: { once: true, read: (api, signal) => Promise.all(ids.map((id) => api(`/api/abbots/${encodeURIComponent(id)}`, signal))) },
    enabled: usePageReads() && wanted && Boolean(abbots),
    select: ownersOf,
  });
  return abbots ? read.data ?? null : null;
}
