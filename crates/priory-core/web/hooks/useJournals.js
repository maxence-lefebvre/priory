import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { journalDocuments, journalEntries, journals } from "../reads/journals.js";
import { usePageReads } from "./useData.js";

export const useJournals = () => useQuery({ ...journals(), enabled: usePageReads() });
export const useJournalEntries = (trigger, kind) => useInfiniteQuery({ ...journalEntries(trigger, kind), enabled: usePageReads() });
export const useJournalDocuments = (trigger, on) => useQuery({ ...journalDocuments(trigger), enabled: usePageReads() && on });
