import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { journalDocument, journalDocuments, journalEntries, journals } from "../reads/journals.js";
import { usePageReads } from "./useData.js";

export const useJournals = () => useQuery({ ...journals(), enabled: usePageReads() });
export const useJournalEntries = (trigger, kind, wanted = true) => useInfiniteQuery({ ...journalEntries(trigger, kind), enabled: usePageReads() && wanted });
export const useJournalDocuments = (trigger) => useQuery({ ...journalDocuments(trigger), enabled: usePageReads() });
export const useJournalDocument = (trigger, name) => useQuery({ ...journalDocument(trigger, name), enabled: usePageReads() });
