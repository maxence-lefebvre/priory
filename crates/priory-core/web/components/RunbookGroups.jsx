// A count's groups under its answer (DESIGN.md, Runbook groups): the banner for the first stuck
// group, then one ladder rung per group, or a table once the panel is 1024 px wide.
import { memo } from "react";
import { groupsView } from "../count.js";
import { Icon } from "./Icon.jsx";
import { Rung } from "./Ladder.jsx";
import { useMinute, useSize } from "../hooks/useScreen.js";

const rowId = (key) => `cgroup-${key}`;

/** Moves to group `key`'s row and focuses it, until the group's panel exists. */
function openGroup(key) {
  const row = document.getElementById(rowId(key));
  row?.scrollIntoView?.({ block: "center" });
  row?.focus({ preventScroll: true });
}

const Line = memo(function Line({ parts }) {
  return parts.map((part, index) => (part.href ? <a key={index} className="mono" href={part.href} target="_blank" rel="noreferrer">{part.text}</a> : <span key={index}>{part.text}</span>));
});

const Bar = memo(function Bar({ parts }) {
  return <span className="cgbar" aria-hidden="true">{parts.map(({ part, n }) => <span key={part} className={`c-${part}`} style={{ flexGrow: n }} />)}</span>;
});

const Banner = memo(function Banner({ banner }) {
  return (
    <div className="cstuck" role="status">
      <Icon name="octagon-alert" size="s15" />
      <p><b>{banner.head}</b> <Line parts={banner.line} />{banner.more ? <> {banner.more}.</> : null}</p>
      <button type="button" className="btn cgopen" onClick={() => openGroup(banner.key)}>Open group</button>
    </div>
  );
});

const Rungs = memo(function Rungs({ rows }) {
  return (
    <ol className="ladder cgrungs" aria-label="Groups">
      {rows.map((row) => (
        <Rung key={row.key} rung={{ state: row.state, title: row.title, word: row.word }} number={row.number} className="cgrung" tools={<span className="cgnum num">{row.numbers}{row.aside ? <small>{row.aside}</small> : null}</span>}>
          <div id={rowId(row.key)} tabIndex={-1} aria-label={row.title} className="cgbody">
            {row.state === "unknown" ? null : <Bar parts={row.parts} />}
            <p className="cgline"><Line parts={row.line} /></p>
            {row.who ? <p className="cgwho">{row.who}</p> : null}
          </div>
        </Rung>
      ))}
    </ol>
  );
});

const Table = memo(function Table({ rows }) {
  return (
    <table className="cgtable">
      <thead><tr><th scope="col">Group</th><th scope="col" className="n">Merged</th><th scope="col" className="n">In a PR</th><th scope="col" className="n">Left</th><th scope="col">Now</th></tr></thead>
      <tbody>
        {rows.map((row) => (
          <tr key={row.key} id={rowId(row.key)} tabIndex={-1} aria-labelledby={`${rowId(row.key)}-title`} data-state={row.state}>
            <td className="cgcell"><div data-state={row.state}>
              <span className="rnode" aria-hidden="true">{row.state === "next" || row.state === "unknown" ? row.number : <Icon name={{ stopped: "octagon-alert", yours: "hand", running: "play", done: "check" }[row.state]} size="s15" />}</span>
              <span className="rtitle" id={`${rowId(row.key)}-title`}>{row.title}</span>
              {row.word ? <span className="rword">{row.word}</span> : null}
              {row.state === "unknown" ? null : <Bar parts={row.parts} />}
            </div></td>
            <td className="n num">{row.merged}</td>
            <td className="n num">{row.in_pull_request}</td>
            <td className="n num">{row.left}{row.aside ? <small>+{row.aside.replace(" set aside", " aside")}</small> : null}</td>
            <td><p className="cgline"><Line parts={row.line} /></p>{row.who ? <p className="cgwho">{row.who}</p> : null}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
});

export const RunbookGroups = memo(function RunbookGroups({ count }) {
  useMinute();
  const wide = useSize() === "wide";
  const view = groupsView(count);
  if (!view) return null;
  return (
    <div className={`rbgroups${view.failed ? " failed" : ""}`}>
      {view.banner ? <Banner banner={view.banner} /> : null}
      <section aria-labelledby="cg-head">
        <h3 id="cg-head">Groups <span>{view.head}</span></h3>
        {wide ? <Table rows={view.rows} /> : <Rungs rows={view.rows} />}
      </section>
    </div>
  );
});
