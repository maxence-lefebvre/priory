// Marks the report the reader shows as read for the person, when `marker` says it counts as read.
import { useEffect } from "react";
import { cache, refresh } from "../data.js";
import { marker } from "../marking.js";
import { keyOf } from "../queries.js";
import { post } from "../session.js";
import { shown } from "../shown.js";
import { timers } from "../times.js";
import { useStore } from "./useData.js";

// What the person does in the reader, never what the page does to it, such as a scroll to the top.
const ACTS = ["pointerdown", "keydown", "wheel", "touchstart"];

// The shelf's dot, the Unread count and the place's dot clear at once; the write's new revision
// then reads every open page again, which clears them there. A refused write reads this page
// again, which puts the dots back.
function read(task) {
  const at = new Date().toISOString();
  const same = (report) => String(report.task) === task;
  cache.setQueryData(keyOf("reports"), (reports) => reports?.map((report) => (same(report) && !report.read_at ? { ...report, read_at: at } : report)));
  const reports = cache.getQueryData(keyOf("reports"));
  if (reports && cache.getQueryData(["unread"]) !== undefined) cache.setQueryData(["unread"], reports.some((report) => !report.read_at));
  cache.setQueryData(["report", task], (held) => (held?.report && !held.report.read_at ? { ...held, report: { ...held.report, read_at: at } } : held));
  post("/api/reports/read", { report: task }).then(({ status }) => status === 200, () => false).then((taken) => taken || refresh());
}

const marks = marker({ timers, send: read });

/**
 * Marks the report of task `id` read once `report`, the read the reader draws, is that report.
 * `auto` is true when the reader opened it with no word from the person.
 */
export function useReadMark(id, report, auto) {
  const on = useStore(shown);
  useEffect(() => marks.shown(on), [on]);
  // A read kept from the report before stays on screen until the new one lands: that one is not shown yet.
  const drawn = report != null && String(report.task) === id;
  const done = Boolean(report?.read_at);
  useEffect(() => {
    if (drawn) marks.open(id, { auto, read: done });
    else marks.close();
  }, [id, drawn, auto, done]);
  useEffect(() => () => marks.close(), []);
  useEffect(() => {
    if (!auto) return undefined;
    const act = (event) => {
      if (event.target?.closest?.(".rread")) marks.act();
    };
    for (const type of ACTS) document.addEventListener(type, act, { capture: true, passive: true });
    return () => {
      for (const type of ACTS) document.removeEventListener(type, act, { capture: true });
    };
  }, [auto]);
}
