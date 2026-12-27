import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { abbotList, abbotOwners } from "../reads/abbots.js";
import { journalDocument, journalDocuments, journalEntries, journals } from "../reads/journals.js";
import { usePageReads, useViews } from "./useData.js";

export const useJournals = () => useQuery({ ...journals(), enabled: usePageReads() });
export const useJournalEntries = (trigger, kind, wanted = true) => useInfiniteQuery({ ...journalEntries(trigger, kind), enabled: usePageReads() && wanted });
export const useJournalDocuments = (trigger) => useQuery({ ...journalDocuments(trigger), enabled: usePageReads() });
export const useJournalDocument = (trigger, name) => useQuery({ ...journalDocument(trigger, name), enabled: usePageReads() });

// What the abbots own, from their panels: each one's journal, its triggers and its projects' journals, by its id.
function ownersOf(abbots) {
  const triggers = new Map();
  for (const panel of abbots) for (const name of [panel.journal, ...panel.automations.map((each) => each.trigger), ...(panel.projects ?? []).map((project) => project.journal)]) triggers.set(name, panel.id);
  return { ids: abbots.map((panel) => panel.id), triggers };
}

/** Every abbot's panel, read only while `wanted`. */
export const useAbbotList = (wanted = true) => useQuery({ ...abbotList, enabled: usePageReads() && wanted });

/**
 * What the abbots own, for `ownerOf` in journals.js, read only while `wanted`: undefined until
 * read, null once a read failed, also while it is read again, so a wait on it never comes back.
 */
export function useOwners(wanted = true) {
  const abbots = useViews().data?.abbots;
  const read = useQuery({
    ...abbotOwners((abbots ?? []).map((each) => each.id)),
    enabled: usePageReads() && wanted && Boolean(abbots),
    select: ownersOf,
  });
  return read.data ?? (read.errorUpdatedAt ? null : undefined);
}
