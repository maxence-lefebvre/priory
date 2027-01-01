// Compare (DESIGN.md, Reports, Compare): two reports of one series, their numbers side by side with
// their change, then New, Gone and Still here. Its address names both reports.
import { memo, useLayoutEffect, useMemo, useRef } from "react";
import { useQuery } from "@tanstack/react-query";
import { compareHref, compareOf, seriesDays } from "../changes.js";
import { dayText } from "../shelf.js";
import { Icon, Tile } from "../components/Icon.jsx";
import { Markdown } from "../components/Md.jsx";
import { PageState } from "../components/PageState.jsx";
import { Panel } from "../components/PhonePage.jsx";
import { Linked } from "../components/Text.jsx";
import { usePageReads, useReports } from "../hooks/useData.js";
import { useMinute } from "../hooks/useScreen.js";
import { reportCompare } from "../reads/compare.js";

const reportHref = (task) => `/reports/${encodeURIComponent(task)}`;

/** The toolbar: the report's date, then Compare pressed, which goes back to the report. */
const Bar = memo(function Bar({ report }) {
  return (
    <div className="rbar"><span className="sp" />
      <a className="btn rcmp on" href={reportHref(report)} data-action="compare" aria-keyshortcuts="Shift+C" aria-current="page"><Icon name="compare" size="s15" /><span>Compare</span></a></div>
  );
});

/** The series' other reports, oldest first; the one compared against is pressed. */
const Against = memo(function Against({ report, against, series, today }) {
  const { data: reports } = useReports();
  const days = seriesDays(reports, series, today, 8).filter((day) => day.task !== String(report));
  if (!days.length) return null;
  return (
    <div className="rcagainst"><span id="compare-against">Against</span>
      <ol className="sdays" aria-labelledby="compare-against">{days.map((day) => {
        const on = day.task === String(against);
        return <li key={day.task}><a href={compareHref(report, day.task)} aria-current={on ? "true" : undefined}><span>{day.weekday}</span> <b className="num">{day.date}</b><span className="visually-hidden">{` ${day.rest}`}</span></a></li>;
      })}</ol></div>
  );
});

const Numbers = memo(function Numbers({ section, columns }) {
  return (
    <section className="sect rcnum" aria-labelledby={`compare-${section.id}`}>
      <h2 className="sh" id={`compare-${section.id}`}>{section.title}</h2>
      <div className="rtablewrap"><table className="rtable">
        <thead><tr><th scope="col"><span className="sr">Number</span></th><th scope="col" className="n">{columns[0]}</th><th scope="col" className="n">{columns[1]}</th><th scope="col" className="n">Change</th></tr></thead>
        <tbody>{section.rows.map((row) => (
          <tr key={row.label}><th scope="row">{row.label}</th>
            <td className="n">{row.then ?? <span className="none">none</span>}</td>
            <td className="n">{row.now ?? <span className="none">none</span>}</td>
            <td className="n">{row.change}</td></tr>
        ))}</tbody></table></div>
    </section>
  );
});

const Group = memo(function Group({ group }) {
  if (!group.rows.length) return null;
  const tag = group.id === "new" ? "New" : group.id === "gone" ? "Gone" : null;
  return (
    <section className="sect rcgroup" aria-labelledby={`compare-${group.id}`}>
      <h2 className="sh" id={`compare-${group.id}`}>{group.title}<span className="meta num">{group.rows.length}</span></h2>
      <ol className="rrows">{group.rows.map((row) => (
        <li key={`${row.section}:${row.index}`} className={group.id === "gone" ? "rrow rcgone" : "rrow"}>
          <div className="rmain"><div className="rl1">{row.state ? <Tile state={row.state} size="sm" /> : null}{row.key ? <span className="mono"><Linked text={row.key} /></span> : null}<div className="rtext"><Markdown text={row.text ?? ""} inline /></div>{tag ? <span className={group.id === "gone" ? "tag rnew rcgone" : "tag rnew"}>{tag}</span> : null}</div>
            <p className="rl2"><span>{row.section_title}</span></p></div></li>
      ))}</ol>
    </section>
  );
});

/** Why Compare shows no rows: one report is gone, or the two are of two series. */
function refusedWords(error, against) {
  if (error?.status === 404) return `No machine here holds the report of task ${against} any more, or the report compared with it.`;
  if (error?.status === 422) return "These two reports are not of one series, so they are not compared.";
  return null;
}

/** Compare of report `report` against report `against`, in the reader. */
export const Compare = memo(function Compare({ report, against }) {
  const reads = usePageReads();
  const today = dayText(new Date(useMinute() * 60000));
  const { data, error } = useQuery({ ...reportCompare(report, against), enabled: reads });
  const view = useMemo(() => (data ? compareOf(data, today) : null), [data, today]);
  const title = useRef(null);
  const drawn = view != null;
  useLayoutEffect(() => {
    if (drawn) title.current?.focus({ preventScroll: true });
  }, [report, against, drawn]);
  const refused = refusedWords(error, against);
  if (refused) {
    return (
      <Panel label="Compare" kind="report compare"><Bar report={report} />
        <div className="scroll"><p className="empty">{refused} <a href={reportHref(report)}>Back to the report</a></p></div></Panel>
    );
  }
  if (!view) return <Panel label="Compare" kind="report compare"><Bar report={report} /><PageState what="the two reports" error={error} /></Panel>;
  return (
    <Panel label="Compare" kind="report compare"><Bar report={report} />
      <div className="scroll">
        <header className="rhead rchead">
          {view.series ? <p className="ctx"><span className="chip"><Icon name="compare" size="s15" />{view.series}</span><span>two of the same series</span></p> : null}
          <h1 className="greet" tabIndex={-1} ref={title}>{view.title}</h1>
          <Against report={report} against={against} series={data.series} today={today} />
        </header>
        <div className="rcbody">
          {view.numbers.map((section) => <Numbers key={section.id} section={section} columns={view.columns} />)}
          {view.cut ? <p className="empty">{`The report of ${view.cut.words} is ${view.cut.kb} KB, more than the log carries, so its rows are only on runner ${view.cut.runner}.`}</p> : null}
          {view.groups.map((group) => <Group key={group.id} group={group} />)}
          {view.same ? <p className="empty">Both hold the same rows.</p> : null}
          <p className="rcmpnote">{`Compared by each row's key, or its id when it has no key.${view.uncounted ? ` ${view.uncounted} ${view.uncounted === 1 ? "row has" : "rows have"} neither, so ${view.uncounted === 1 ? "it is" : "they are"} not compared.` : ""}`} <a href={reportHref(report)}>Back to the report</a></p>
        </div>
      </div>
    </Panel>
  );
});
