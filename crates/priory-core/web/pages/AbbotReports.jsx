// An abbot's own reports (DESIGN.md, Abbot panel): its Reports view, the newest few beside another
// view, and one report in the reader Reports uses, kept on the abbot's page.
import { memo } from "react";
import { useQuery } from "@tanstack/react-query";
import { Icon } from "../components/Icon.jsx";
import { PageState } from "../components/PageState.jsx";
import { BackTop } from "../components/PhonePage.jsx";
import { usePageReads } from "../hooks/useData.js";
import { useMinute } from "../hooks/useScreen.js";
import { reportHref, reportRows } from "../abbots.js";
import { abbotReports } from "../reads/abbots.js";
import { Reader } from "./Reports.jsx";

const BESIDE = 3;

function useRows(id) {
  const read = useQuery({ ...abbotReports(id), enabled: usePageReads() });
  const now = useMinute() * 60000;
  return { read, rows: read.data ? reportRows(read.data, now) : null };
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

/** Beside another view: the newest few, the open one marked, then a link to all of them. */
export const LatestReports = memo(function LatestReports({ panel, open = null }) {
  const { rows } = useRows(panel.id);
  if (!rows) return null;
  return (
    <>
      <h2 className="ah">Reports</h2>
      {rows.length ? <ul className="alatestreports">{rows.slice(0, BESIDE).map((row) => (
        <li key={row.task}><a href={reportHref(panel.id, row.task)} aria-current={String(row.task) === String(open) ? "page" : undefined}>{row.headline}</a>
          <span>{[row.when, row.picks].filter(Boolean).join(". ")}</span></li>
      ))}</ul> : <p className="alatest">{none(panel)}</p>}
      {rows.length ? <p className="alatest"><a href={reportHref(panel.id)}>{rows.length > BESIDE ? `All ${rows.length} of its reports` : "All its reports"}<Icon name="chevron-right" size="s15" /></a></p> : null}
    </>
  );
});

/** One report on the abbot's page: Back goes to its Reports view, and the browser's Back to where the person was. */
export const OpenReport = memo(function OpenReport({ panel, task }) {
  return <><BackTop href={reportHref(panel.id)} label={panel.name} /><Reader id={task} /></>;
});
