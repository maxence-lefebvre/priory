// An abbot's Plan (DESIGN.md, Abbot panel): each project's plan as a ladder, a rung per issue that
// names its state in words, with the tasks given out for it under it. The tasks no step holds and
// what closed this week end the view. An abbot with no project says so.
import { memo, useRef, useState } from "react";
import { Icon, StateWord, Tile } from "../components/Icon.jsx";
import { Rung, Segments } from "../components/Ladder.jsx";
import { Line1 } from "../components/Lists.jsx";
import { Time } from "../components/Text.jsx";
import { amount, planRungs, projectView, unplaced } from "../abbots.js";
import { ladderWords } from "../ladder.js";
import { taskHref, taskLabel } from "../tasks.js";
import { ELSEWHERE, rowHref } from "./AbbotWatching.jsx";

const ENDED = ["done", "failed", "dropped"];

export const Plan = memo(function Plan({ panel }) {
  const projects = panel.projects ?? [];
  const loose = unplaced(panel.workers, projects);
  const stopped = panel.needs.filter((item) => item.kind !== "ask").length;
  return (
    <>
      {projects.length ? <Projects projects={projects} panel={panel} /> : <p className="empty aplan-none">{`${panel.name} has no project, so it keeps no plan. A [projects] table in its file gives it one.`}</p>}
      {stopped ? <p className="note"><a href="/">{`${stopped} of its tasks ${stopped === 1 ? "has" : "have"} stopped. The Desk holds ${stopped === 1 ? "it" : "them"}, with ${stopped === 1 ? "its" : "their"} acts.`}</a></p> : null}
      <h2 className="ah">{projects.length ? "Given out, no step" : "Given out"}{loose.some((worker) => !ENDED.includes(worker.state)) ? <span className="t-dim">{`${loose.filter((worker) => !ENDED.includes(worker.state)).length} running`}</span> : null}</h2>
      {panel.workers === null ? <p className="empty">{ELSEWHERE}</p>
        : loose.length ? <div className="rows">{loose.map((worker) => <TaskRow key={worker.id} task={worker} href={rowHref(worker, panel.from)} cost={amount(worker.cost, panel.spend?.rate)} />)}</div>
          : <p className="empty">{projects.length ? "Every task it gave out in the last 24 hours sits under its step." : "No task in the last 24 hours. A wake gives one out with priory add."}</p>}
      <Closed panel={panel} />
    </>
  );
});

// A tab per project when it has two or more, and the picked one's plan.
const Projects = memo(function Projects({ projects, panel }) {
  const [picked, setPicked] = useState(0);
  const tabs = useRef([]);
  const at = Math.min(picked, projects.length - 1);
  const project = projects[at];
  if (projects.length === 1) return <Project project={project} panel={panel} />;
  const move = (event) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    const to = event.key === "Home" ? 0 : event.key === "End" ? projects.length - 1 : step ? (at + step + projects.length) % projects.length : null;
    if (to === null) return;
    event.preventDefault();
    setPicked(to);
    tabs.current[to]?.focus();
  };
  return (
    <section className="aprojects" aria-label="Projects">
      <div className="ptabs" role="tablist" aria-label="Projects">
        {projects.map((each, index) => (
          <button key={each.key} ref={(node) => { tabs.current[index] = node; }} type="button" role="tab" id={`ptab-${each.key}`} aria-controls={`ppanel-${each.key}`} aria-selected={index === at} tabIndex={index === at ? 0 : -1} onKeyDown={move} onClick={() => setPicked(index)}>
            {each.name}{each.progress ? <span className="num">{`${each.progress.done}/${each.progress.planned}`}</span> : null}
          </button>
        ))}
      </div>
      <div role="tabpanel" id={`ppanel-${project.key}`} aria-labelledby={`ptab-${project.key}`}><Project key={project.key} project={project} panel={panel} /></div>
    </section>
  );
});

const Project = memo(function Project({ project, panel }) {
  const view = projectView(project);
  const rungs = planRungs(project.issues ?? []);
  const words = rungs.length ? ladderWords(rungs).words : null;
  return (
    <div className="aplan">
      <h2 className="aptitle">{project.name}</h2>
      {project.goal ? <p className="pgoal">{project.goal}</p> : null}
      {words ? <p className="aprog"><Segments rungs={rungs} /><span>{words}</span></p> : null}
      {view.line ? <p className="t-dim apline">{view.line}</p> : null}
      {rungs.length ? (
        <ol className="ladder" aria-label={`Plan of ${project.name}`}>
          {rungs.map((rung, index) => (
            <Rung key={rung.id} rung={rung} number={index + 1}>
              {rung.tasks.map((task) => <Given key={task.id} task={task} />)}
              {rung.more ? <p className="t-dim amore">{`${rung.more} older ${rung.more === 1 ? "task" : "tasks"} for this step`}</p> : null}
            </Rung>
          ))}
        </ol>
      ) : null}
      {project.issues_left_out ? <p className="t-dim">{`${project.issues_left_out} more ${project.issues_left_out === 1 ? "entry" : "entries"} of the plan are past the first 300 or are no issue.`}</p> : null}
      {project.plan_text ? <p className="pplan">{project.plan_text}</p> : null}
      {view.empty ? <p className="empty">{view.empty}</p> : null}
      <p className="alatest"><a href={`/abbots/${encodeURIComponent(panel.id)}?journal=${encodeURIComponent(project.journal)}#journal`}>Open its journal<Icon name="chevron-right" size="s15" /></a></p>
    </div>
  );
});

// A task given out for a step: its state in a tile and a word, its key and its title, opening its page.
const Given = memo(function Given({ task }) {
  const href = task.runner ? taskHref(null, task.key, task.runner) : `/tasks/${encodeURIComponent(task.id)}`;
  return (
    <a className="given" href={href}>
      <StateWord state={task.state} /><span className="mono">{taskLabel(task.key)}</span><span className="gtitle">{task.title || ""}</span><Icon name="chevron-right" size="s15" />
    </a>
  );
});

const TaskRow = ({ task, href, cost }) => (
  <a className="row" href={href}>
    <Tile state={task.state} />
    <Line1 age={cost ? <span className="age num">{cost}</span> : null}><span className="mono">{taskLabel(task.key)}</span><span>{task.workflow ? `${task.workflow}, ${task.state}` : task.state}</span></Line1>
    <span className="l2 r">{task.tldr || task.title || ""}</span>
    <span className="chev"><Icon name="chevron-right" size="s15" /></span>
  </a>
);

const Closed = memo(function Closed({ panel }) {
  const more = panel.closed_count - panel.closed.length;
  return (
    <>
      <h2 className="ah">Closed this week{more > 0 ? <span className="t-dim">{`${more} more`}</span> : null}</h2>
      {panel.closed.length ? <div className="rows">{panel.closed.map((task) => (
        <a key={task.id} className="row" href={`/tasks/${task.id}`}>
          <Tile state={task.state} />
          <Line1 age={<span className="age"><Time iso={task.since} /></span>}><span className="mono">{taskLabel(task.key)}</span><span>{task.state}</span></Line1>
          <span className="l2 r">{task.tldr || task.title || ""}</span>
          <span className="chev"><Icon name="chevron-right" size="s15" /></span></a>
      ))}</div> : <p className="empty">Nothing closed in the last 7 days.</p>}
    </>
  );
});
