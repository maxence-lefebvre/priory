// An abbot's projects (DESIGN.md, Abbot panel): a tab per project, and the picked one's goal,
// progress, workers, next wake and its plan's next issues.
import { memo, useRef, useState } from "react";
import { projectView } from "../abbots.js";
import { abbotJournal } from "../journals.js";
import { Line1 } from "../components/Lists.jsx";

export const Projects = memo(function Projects({ projects, abbot }) {
  const [picked, setPicked] = useState(0);
  const tabs = useRef([]);
  if (!projects?.length) return null;
  const at = Math.min(picked, projects.length - 1);
  const move = (event) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    const to = event.key === "Home" ? 0 : event.key === "End" ? projects.length - 1 : step ? (at + step + projects.length) % projects.length : null;
    if (to === null) return;
    event.preventDefault();
    setPicked(to);
    tabs.current[to]?.focus();
  };
  const project = projects[at];
  return (
    <section className="aprojects" aria-label="Projects">
      <div className="ptabs" role="tablist" aria-label="Projects">
        {projects.map((each, index) => (
          <button key={each.key} ref={(node) => { tabs.current[index] = node; }} type="button" role="tab" id={`ptab-${each.key}`} aria-controls={`ppanel-${each.key}`} aria-selected={index === at} tabIndex={index === at ? 0 : -1} onKeyDown={move} onClick={() => setPicked(index)}>
            {each.name}{projectView(each).count ? <span className="num">{projectView(each).count}</span> : null}
          </button>
        ))}
      </div>
      <Project key={project.key} project={project} abbot={abbot} />
    </section>
  );
});

const Project = memo(function Project({ project, abbot }) {
  const view = projectView(project);
  return (
    <div className="ppanel" role="tabpanel" id={`ppanel-${project.key}`} aria-labelledby={`ptab-${project.key}`}>
      <p className="pgoal">{project.goal}</p>
      <div className="ameter pmeter">
        {view.progress ? <div className="gauge">
          <span className="gl"><span>Progress</span><span className="num"><b>{view.progress.done}</b> <span className="t-dim">{`of ${view.progress.planned} issues done`}</span></span></span>
          <div className="bar" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={view.progress.percent} aria-label={view.progress.name}><span style={{ width: `${view.progress.percent}%` }} /></div>
        </div> : null}
        {view.line ? <p className="t-dim">{view.line}</p> : null}
      </div>
      <h2 className="ah">Next in the plan<a href={abbotJournal(abbot, project.journal)}>Open the journal</a></h2>
      {project.next.length ? <div className="rows">{project.next.map((issue, index) => (
        <div key={issue.id ?? index} className="row pnext">
          <Line1><span className="mono">{issue.id ?? ""}</span><span>{issue.title ?? ""}</span></Line1>
          {issue.waits ? <span className="l2">{issue.waits}</span> : null}
        </div>
      ))}</div> : null}
      {project.plan_text ? <p className="pplan">{project.plan_text}</p> : null}
      {view.empty ? <p className="empty">{view.empty}</p> : null}
    </div>
  );
});
