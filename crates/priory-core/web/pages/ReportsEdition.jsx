// The day's edition of Reports (DESIGN.md, Reports, "This morning"): one sentence that counts, what
// is due and late, then "Wants your pick" and "To read" as cards. Wide it fills the reader; on a
// phone it opens the shelf's scroll.
import { memo } from "react";
import { useQuery } from "@tanstack/react-query";
import { Icon } from "../components/Icon.jsx";
import { Panel } from "../components/PhonePage.jsx";
import { ReportCard, Writer, useFaces } from "../components/ReportCard.jsx";
import { Time } from "../components/Text.jsx";
import { usePageReads } from "../hooks/useData.js";
import { reportsDue } from "../reads/due.js";

const MINUTE = 60000;

/** What each schedule owes today, read each minute while the edition shows: a slot passes with no write. */
export function useReportsDue(on) {
  const reads = usePageReads();
  return useQuery({ ...reportsDue, enabled: reads && on, refetchInterval: MINUTE });
}

const cardHref = (task) => `/reports/${encodeURIComponent(task)}`;

const Cards = memo(function Cards({ id, group, faces }) {
  if (!group?.cards.length) return null;
  return (
    <section className="egroup" aria-labelledby={id}>
      <h2 className="eg" id={id}>{group.title}<span className="num">{group.cards.length}</span></h2>
      <ul className="ecards">{group.cards.map((card) => <ReportCard key={card.task} card={card} href={cardHref(card.task)} faces={faces} />)}</ul>
    </section>
  );
});

/** The edition's words, due list and cards, in the reader or at the top of the phone's shelf. */
export const EditionBody = memo(function EditionBody({ edition, faces }) {
  return (
    <div className="edition">
      <p className="ed-date">{edition.date}</p>
      <h1 id="edition-title">{edition.title}</h1>
      <p className="ed-say">{edition.sentences.join(" ")}</p>
      {edition.due.length ? (
        <ul className="due" aria-label={edition.kind === "empty" ? "Due today" : "Late today"}>{edition.due.map((item) => (
          <li key={item.series} className={item.state === "late" ? "late" : undefined}><Writer writer={item.writer} faces={faces} /><span><b>{item.name}</b><span>{item.words}</span></span></li>
        ))}</ul>
      ) : null}
      {edition.kind === "day" ? <><Cards id="edition-want" group={edition.want} faces={faces} /><Cards id="edition-read" group={edition.read} faces={faces} /></>
        : <Cards id="edition-earlier" group={edition.earlier} faces={faces} />}
    </div>
  );
});

/** The edition's row on top of the wide shelf, current while the edition fills the reader. */
export const EditionRow = memo(function EditionRow({ edition, current }) {
  const { row } = edition;
  return (
    <a className="srow srow-edition" href="/reports" aria-current={current ? "page" : undefined} data-rank="-1">
      <span className="stile" aria-hidden="true"><Icon name="reports" size="s15" /></span>
      <span className="sl1"><b>{row.title}</b><Time iso={row.at} text={row.time} /></span>
      <span className="sl2">{row.line}</span>
    </a>
  );
});

/** The edition in the reader's place, or the page of a factory that never wrote a report. */
export const Edition = memo(function Edition({ edition }) {
  const faces = useFaces();
  if (edition.kind === "none") {
    return (
      <Panel label="No report yet" kind="report edition-pane"><div className="scroll"><div className="edition">
        <h1 id="edition-title">No report yet</h1>
        <p className="ed-say">Reports are what abbots and scheduled jobs write: a morning briefing, a weekly review, a sweep&apos;s findings. The first one lands here.</p>
      </div></div></Panel>
    );
  }
  return <Panel label={edition.title} kind="report edition-pane"><div className="scroll"><EditionBody edition={edition} faces={faces} /></div></Panel>;
});
