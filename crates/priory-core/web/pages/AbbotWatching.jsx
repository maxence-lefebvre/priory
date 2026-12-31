// An abbot's Watching (DESIGN.md, Abbot panel): when it wakes next and what fires it, each trigger
// it owns with its rule and latest reading, the log of its last wakes, its caps and its journal.
// Nothing here wakes it: the server has no such write, and a message in Talk does.
import { memo } from "react";
import { Face } from "../components/Face.jsx";
import { Icon } from "../components/Icon.jsx";
import { Time } from "../components/Text.jsx";
import { useJournalEntries, useJournals } from "../hooks/useJournals.js";
import { useMinute } from "../hooks/useScreen.js";
import { OUTCOMES, amount, automationLine, latestReading, meter, nextLabel, nextWake, sourceIcon, triageSaid, untilWords, wakeBars } from "../abbots.js";
import { abbotJournal, ownerOf, summary } from "../journals.js";
import { replace } from "../router.js";
import { taskHref, taskLabel } from "../tasks.js";
import { clock, today } from "../times.js";
import { JournalReader, entryIn } from "./Journals.jsx";

// A view-only daemon shows the newest status a runner posted, and this line until one posts.
export const ELSEWHERE = "Spend, workers and wakes show on the machine that runs this abbot.";

// A row of another runner's post opens that runner's task, as the Tasks list does.
export const rowHref = (row, from) => (from ? taskHref(null, row.key, from.runner) : `/tasks/${row.id}`);

export const Watching = memo(function Watching({ panel, journal, hash, query }) {
  if (journal) return <AbbotJournal panel={panel} journal={query.get("journal")} hash={hash} />;
  return (
    <>
      <WakesNext panel={panel} />
      <h2 className="ah">Watching<span className="t-dim num">{panel.automations.length || ""}</span></h2>
      {panel.automations.length ? <div className="watches">{panel.automations.map((automation) => <Watch key={automation.trigger} panel={panel} automation={automation} />)}</div>
        : <p className="empty">It owns no trigger yet. A message in Talk still wakes it.</p>}
      <h2 className="ah">Wake log<span className="t-dim">{panel.wakes?.length ? `last ${panel.wakes.length}` : ""}</span></h2>
      {panel.wakes === null ? <p className="empty">{ELSEWHERE}</p> : <><WakeBars panel={panel} log /><WakeLog panel={panel} wakes={panel.wakes ?? []} /></>}
      {panel.spend ? <><h2 className="ah">Caps</h2><Caps spend={panel.spend} /></> : null}
      <Latest panel={panel} />
    </>
  );
});

/**
 * Its last wakes as bars, oldest first, with both ends named and a count in words. Under the wake
 * log's own head with `log`; beside the view, under "Last N wakes". Nothing on a view-only machine.
 */
export const WakeBars = memo(function WakeBars({ panel, log = false }) {
  const shown = wakeBars(panel.wakes);
  if (panel.wakes === null) return null;
  const head = log ? null : <h2 className="ah">{panel.wakes?.length > 1 ? `Last ${panel.wakes.length} wakes` : "Last wake"}</h2>;
  if (!shown) return log ? null : <>{head}<p className="alatest">It has not woken yet.</p></>;
  return (
    <>
      {head}
      <figure className="wakebars">
        <span className="wplot"><span className="wbar-row" role="img" aria-label={`${shown.bars.length === 1 ? "1 wake" : `${shown.bars.length} wakes`}, oldest first, from ${shown.first}${shown.last ? ` to ${shown.last}` : ""}. ${shown.words}`}>
          {shown.bars.map((bar) => <i key={bar.id} className={bar.verdict ?? "none"} style={{ height: bar.share ? `${Math.round(30 + bar.share * 70)}%` : undefined }} />)}
        </span>
        <span className="wends num" aria-hidden="true"><span>{shown.first}</span>{shown.last ? <span>{shown.last}</span> : null}</span></span>
        <figcaption>{shown.words}</figcaption>
      </figure>
    </>
  );
});

/** When it wakes next, large, how long until then, and the trigger and rule that fire it. */
const WakesNext = memo(function WakesNext({ panel }) {
  const now = useMinute() * 60000;
  const wake = nextWake(panel);
  const awake = panel.state === "awake" ? "Awake now. " : "";
  if (!wake) return <><h2 className="ah" tabIndex={-1}>Wakes next</h2><p className="anext-why">{`${awake}No wake is set. A message in Talk or a trigger's event wakes it.`}</p></>;
  const until = untilWords(wake.at, now);
  const why = wake.trigger ? <><span className="mono">{wake.trigger}</span>{wake.when ? `: ${wake.when}` : ""}</> : `${wake.project}'s daily wake`;
  return (
    <>
      <h2 className="ah" tabIndex={-1}>Wakes next</h2>
      <p className="anext"><b className="num">{nextLabel(wake.at)}</b>{until || awake ? <span>{`${awake}${until ?? ""}`}</span> : null}</p>
      <p className="anext-why">{why}</p>
    </>
  );
});

const Watch = memo(function Watch({ panel, automation }) {
  const reading = latestReading(automation, panel.wakes);
  const name = automation.journal ? <a href={abbotJournal(panel.id, automation.trigger)}>{automation.trigger}</a> : automation.trigger;
  return (
    <div className="watch">
      <Icon name={automation.source === "schedule" ? "clock" : "inbox"} size="s15" label={automation.source} />
      <div><b className="mono">{name}</b><span className="t-dim">{[automation.source, automationLine(automation)].filter(Boolean).join(". ")}</span></div>
      {reading ? <span className="latest">{reading}</span> : null}
    </div>
  );
});

/** Its last wakes: the time, what woke it, what it made of it in its own words, and the cost. */
const WakeLog = memo(function WakeLog({ panel, wakes }) {
  const triage = useJournalEntries(panel.journal, "triage", !panel.from && wakes.length > 0);
  const said = triageSaid(triage.data?.pages[0]?.entries);
  const rate = panel.spend?.rate;
  if (!wakes.length) return <p className="empty">It has not woken yet. A trigger or a message wakes it.</p>;
  return (
    <ol className="wakelog">{wakes.map((wake) => {
      const words = said.get(wake.id);
      const cause = wake.source === "message" ? "Your message" : wake.what || taskLabel(wake.key);
      const from = wake.source === "message" ? null : wake.source ? `${wake.source}, ${wake.trigger}` : wake.trigger;
      return (
        <li key={wake.id}>
          <a href={rowHref(wake, panel.from)}>
            <span className="wtime num">{today(wake.at) ? clock(wake.at) : new Date(wake.at).toLocaleDateString("en", { month: "short", day: "numeric" })}</span>
            <span className="wbody">
              <span className="wcause"><Icon name={sourceIcon(wake.source)} size="s15" /><b>{cause}</b>{from ? <span className="t-dim">{from}</span> : null}</span>
              {words ? <span className="by"><Face name={panel.name} path={panel.avatar} size="s" /><b>{panel.name}</b><span className="wsaid">{words}</span></span>
                : wake.verdict ? <span className="t-dim">{OUTCOMES[wake.verdict] ?? wake.verdict}</span> : null}
            </span>
            <span className="wcost num">{amount(wake.cost, rate)}</span>
          </a>
        </li>
      );
    })}</ol>
  );
});

/** Today's spend against its `day` cap and the last hour's against `burn`, or the spend alone. */
const Caps = memo(function Caps({ spend }) {
  const shown = meter(spend);
  return (
    <div className="ameter" aria-label="Spend">
      {shown.line ? <p className="num">{shown.line}</p> : null}
      {shown.bars.map((bar) => (
        <div key={bar.label} className={`gauge ${bar.level}`}>
          <span className="gl"><span>{bar.label}</span><span className="num"><b>{bar.spent}</b> <span className="t-dim">{`of ${bar.cap}`}</span></span></span>
          <div className="bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={bar.percent} aria-label={bar.name}><span style={{ width: `${bar.percent}%` }} /></div>
          {bar.note ? <span className="gn">{bar.note}</span> : null}
        </div>
      ))}
      {shown.unpriced ? <p className="t-dim">{shown.unpriced}</p> : null}
    </div>
  );
});

/** Its journal's newest entry, and the way into the journal it counts, which opens under Watching. */
const Latest = memo(function Latest({ panel }) {
  const read = useJournalEntries(panel.journal, null);
  const entry = read.data?.pages[0]?.entries[0];
  const count = useJournals().data?.journals.find((each) => each.trigger === panel.journal)?.entries;
  return (
    <>
      <h2 className="ah">Journal</h2>
      {entry ? <p className="ajnewest"><Time iso={entry.written} /><a href={abbotJournal(panel.id, panel.journal, `entry-${entry.id}`)}>{summary(entry.body)}</a></p> : read.data ? <p className="empty">Its journal holds no entry yet. Each wake writes one.</p> : null}
      <p className="alatest"><a href={abbotJournal(panel.id, panel.journal)}>{count ? `Open the journal, ${count} ${count === 1 ? "entry" : "entries"}` : "Open the journal"}<Icon name="chevron-right" size="s15" /></a></p>
    </>
  );
});

// The journals it owns, a menu when it has more than one, and the one the address names.
const AbbotJournal = memo(function AbbotJournal({ panel, journal, hash }) {
  const owners = { ids: [panel.id], triggers: new Map([panel.journal, ...panel.automations.map((each) => each.trigger), ...(panel.projects ?? []).map((project) => project.journal)].map((name) => [name, panel.id])) };
  const listed = useJournals().data?.journals ?? [];
  const shown = journal && ownerOf(journal, owners) ? journal : panel.journal;
  const choices = [...new Set([panel.journal, ...listed.map((each) => each.trigger).filter((name) => ownerOf(name, owners)), shown])];
  const menu = choices.length > 1 ? (
    <label className="chip"><span>Journal</span><select value={shown} onChange={(event) => replace(abbotJournal(panel.id, event.target.value))}>
      {choices.map((name) => <option key={name} value={name}>{name}</option>)}
    </select><Icon name="chevron-down" size="s13" /></label>
  ) : null;
  return (
    <>
      <p className="aback"><a href={`/abbots/${encodeURIComponent(panel.id)}#watching`}><Icon name="chevron-left" size="s15" />Watching</a></p>
      <h2 className="ah" tabIndex={-1}>Journal</h2>
      <JournalReader key={shown} trigger={shown} documents={hash === "#documents"} target={entryIn(hash)} journals={menu} />
    </>
  );
});
