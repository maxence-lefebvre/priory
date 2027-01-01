import { useQuery } from "@tanstack/react-query";
import { unreadReports } from "../reads/unread.js";
import { useReads } from "./useData.js";

/** Whether any report waits unread, for the dot on the Reports place; false until it is read. */
export const useUnreadReports = () => Boolean(useQuery({ ...unreadReports(), enabled: useReads() }).data);
