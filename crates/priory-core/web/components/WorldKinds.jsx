// Waiting on the world by kind (DESIGN.md, Work): a fold per kind of wait, its hint while shut,
// the date first in a dated row, and a strip per pull request over the tasks that wait on it.
import { memo, useState } from "react";
import { pullUrl } from "../stack.js";
import { dayLabel, worldSections } from "../world.js";
import { Icon } from "./Icon.jsx";
import { Time } from "./Text.jsx";

const PULL = /^([^#@]+)#(\d+)$/;

// A pull request's strip: its name, linked to GitHub, and how many wait on it.
function Pull({ name, count }) {
  const [, repo, number] = PULL.exec(name) ?? [];
  return (
    <div className="wpull">
      {repo ? <a className="mono" href={pullUrl(repo, number)} target="_blank" rel="noreferrer">{name}</a> : <span className="mono">{name}</span>}
      <span>{count > 1 ? `${count} wait on it` : "1"}</span>
    </div>
  );
}

// One kind: shut, its head says the hint; open, it draws its rows. A search or a filter opens every
// kind, and the picked row's kind stays open. Pull requests start open, as the person asked.
const Kind = memo(function Kind({ section, open, onToggle, draw }) {
  const dated = section.kind === "date";
  return (
    <details className="wkind" open={open} onToggle={(event) => event.currentTarget.open !== open && onToggle(section.kind, event.currentTarget.open)}>
      <summary><Icon name="chevron-down" size="s15" /><span className="wkt">{section.title}</span><span className="wkc">{section.count}</span>{open || !section.hint ? null : <span className="wkh">{section.hint}</span>}</summary>
      {open ? section.groups.map((group) => (
        <div key={group.name ?? ""}>
          {group.name ? <Pull name={group.name} count={group.rows.length} /> : null}
          {draw(dated ? group.rows.map((row) => (row.wait.until ? { ...row, place: <Time iso={row.wait.until} text={dayLabel(row.wait.until)} /> } : row)) : group.rows)}
        </div>
      )) : null}
    </details>
  );
});

/** The world group's rows by kind. `filtered` is true while a search or a facet narrows the list. */
export const WorldKinds = memo(function WorldKinds({ rows, filtered, draw }) {
  const [chosen, setChosen] = useState({});
  const choose = (kind, open) => setChosen((was) => ({ ...was, [kind]: open }));
  return worldSections(rows).map((section) => {
    const current = section.groups.some((group) => group.rows.some((row) => row.current));
    const open = current || (chosen[section.kind] ?? (filtered || section.kind === "pull"));
    return <Kind key={section.kind} section={section} open={open} onToggle={choose} draw={draw} />;
  });
});
