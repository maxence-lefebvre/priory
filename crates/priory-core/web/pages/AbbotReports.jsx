// An abbot's own reports (DESIGN.md, Abbot panel): its Reports view, the newest few beside another
// view, and one report in the reader Reports uses, kept on the abbot's page.
import { memo, useLayoutEffect } from "react";
import { useQuery } from "@tanstack/react-query";
import { Icon } from "../components/Icon.jsx";
import { PageState } from "../components/PageState.jsx";
import { BackTop } from "../components/PhonePage.jsx";
import { usePageReads } from "../hooks/useData.js";
import { useMinute } from "../hooks/useScreen.js";
import { reportHref, reportRows } from "../abbots.js";
import { abbotReports } from "../reads/abbots.js";
import { AskLink, Reader } from "./Reports.jsx";

const BESIDE = 3;

function useRows(id) {
  const read = useQuery({ ...abbotReports(id), enabled: usePageReads() });
  const now = useMinute() * 60000;
  return { read, rows: read.data ? reportRows(read.data, now) : null };
}

/** The chip of abbot `id`'s report of task `task`, which a message from the box beside it carries; null for none. */
export function useAbout(id, task) {
  const read = useQuery({ ...abbotReports(id), enabled: usePageReads() && task != null });
  const now = useMinute() * 60000;
  if (task == null || !read.data) return null;
  return reportRows(read.data, now).find((row) => String(row.task) === String(task))?.about ?? null;
}

const none = (panel) => `${panel.name} has written no report yet.`;

/** The Reports view: every report the abbot wrote, newest first. */
export const OwnReports = memo(function OwnReports({ panel }) {
  const { read, rows } = useRows(panel.id);
  return (
    <>
      <h2 className="ah" tabIndex={-1}>Reports{rows?.length ? <span className="t-dim num">{rows.length}</span> : null}</h2>
      {!rows ? <PageState what="its reports" error={read.error} onRetry={() => read.refetch()} />
        : !rows.length ? <p className="abrief t-dim">{none(panel)}</p>
          : <ol className="areports">{rows.map((row) => (
            <li key={row.task}><a className="areport" href={reportHref(panel.id, row.task)}>
              <span className="when">{row.when}{row.runner ? `, on ${row.runner}` : ""}</span>
              <b>{row.headline}</b>
              {row.line ? <span className="line">{row.line}</span> : null}
              {row.picks ? <span className="picks">{row.picks}</span> : null}
            </a></li>
          ))}</ol>}
    </>
  );
});

/** Beside another view: the newest few, then a link to all of them. */
export const LatestReports = memo(function LatestReports({ panel }) {
  const { rows } = useRows(panel.id);
  if (!rows) return null;
  return (
    <>
      <h2 className="ah">Reports</h2>
      {rows.length ? <ul className="alatestreports">{rows.slice(0, BESIDE).map((row) => (
        <li key={row.task}><a href={reportHref(panel.id, row.task)}>{row.headline}</a>
          <span>{[row.when, row.picks].filter(Boolean).join(". ")}</span></li>
      ))}</ul> : <p className="alatest">{none(panel)}</p>}
      {rows.length ? <p className="alatest"><a href={reportHref(panel.id)}>{rows.length > BESIDE ? `All ${rows.length} of its reports` : "All its reports"}<Icon name="chevron-right" size="s15" /></a></p> : null}
    </>
  );
});

// Where the person left each report on this page, so the way back from the talk lands there.
const places = new Map();
const FRAMES = 30;

/** Keeps where the person scrolls report `task` to, and scrolls back there once it is drawn again. */
function usePlaceKept(task) {
  useLayoutEffect(() => {
    const root = document.querySelector(".abbot.v-report");
    if (!root) return undefined;
    const keep = (event) => {
      const box = event.target;
      if (box === root || box.matches?.("[data-sections]")) places.set(task, { top: box.scrollTop, sections: box !== root });
    };
    const kept = places.get(task);
    let frames = FRAMES;
    let frame = null;
    const restore = () => {
      const box = kept.sections ? root.querySelector("[data-sections]") : root;
      if (box && box.scrollHeight - box.clientHeight >= kept.top) box.scrollTop = kept.top;
      else if (--frames > 0) frame = requestAnimationFrame(restore);
    };
    if (kept?.top) restore();
    root.addEventListener("scroll", keep, true);
    return () => {
      cancelAnimationFrame(frame);
      root.removeEventListener("scroll", keep, true);
    };
  }, [task]);
}

/**
 * One report on the abbot's page: Back goes to its Reports view, and the browser's Back to where
 * the person was. `ask` is the toolbar's way to the talk, null when the talk sits beside it.
 */
export const OpenReport = memo(function OpenReport({ panel, task, ask }) {
  usePlaceKept(task);
  return (
    <><BackTop href={reportHref(panel.id)} label={panel.name}>{ask ? <AskLink ask={ask} /> : null}</BackTop>
      <Reader id={task} ask={null} /></>
  );
});

/** Above the talk a phone reached from a report: which report the person reads, and the way back to it. */
export const ReadingStrip = memo(function ReadingStrip({ panel, task, href }) {
  const row = useRows(panel.id).rows?.find((each) => String(each.task) === String(task));
  return (
    <div className="areading" role="note">
      <Icon name="file-text" size="s20" />
      <p>{row ? <>You are reading <b>{row.headline}</b>, {row.when}</> : "You are reading one of its reports"}</p>
      <a className="btn secondary" href={href}>Back to the report</a>
    </div>
  );
});
