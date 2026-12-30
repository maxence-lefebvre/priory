// Settings (DESIGN.md, Settings): one page of rows under an index, at /menu. A phone lists the
// groups and opens one at a time. Flows, Journals and Memory candidates keep their full pages under it.
import { memo, useEffect } from "react";
import { useQuery } from "@tanstack/react-query";
import { Face } from "../components/Face.jsx";
import { Icon } from "../components/Icon.jsx";
import { BackTop, PageTop } from "../components/PhonePage.jsx";
import { GroupFailed, SecondPress, SetRow } from "../components/SetRow.jsx";
import { TitleBar } from "../components/TitleBar.jsx";
import { autopilotView, memoryTag, plural } from "../desk.js";
import { floorOf } from "../floor.js";
import { searchOf } from "../frame.js";
import { useDesk, usePageReads, useQueue, useStore, useTasks } from "../hooks/useData.js";
import { useFlows } from "../hooks/useFlows.js";
import { useJournals, useOwners } from "../hooks/useJournals.js";
import { journalHref, ownerOf, summary } from "../journals.js";
import { visible } from "../md.js";
import { request } from "../reads/request.js";
import { refresh } from "../data.js";
import { session, signOut } from "../session.js";
import { taskViews } from "../tasks.js";
import { ago, clock } from "../times.js";
import { AppearanceRows, modeWords, themeName } from "./Appearance.jsx";
import { pilot, turnOff } from "./Desk.jsx";
import { Flows } from "./Flows.jsx";
import { Journals } from "./Journals.jsx";
import { Memories } from "./Memories.jsx";
import { NotFound } from "./NotFound.jsx";
import { NotificationRows, PUSH_SHORT, checkPush, push } from "./Notifications.jsx";
import { usePlace } from "./place.js";

/** The groups, in the index's order: each one's key in `?group=`, its name and its icon. */
const GROUPS = [
  ["appearance", "Appearance", "settings"],
  ["factory", "Factory", "server"],
  ["notifications", "Notifications", "bell"],
  ["workflows", "Workflows", "workflow"],
  ["journals", "Journals", "journal"],
  ["memories", "Memories", "brain"],
  ["signout", "Sign out", "log-out"],
];
const groupHref = (key) => `/menu?group=${key}`;
const PANELS = { workflows: Flows, journals: Journals, memories: Memories };

/** The group an address opens: `?group=`, or a group's old path such as `/menu/appearance`. */
function groupOf(href, menu) {
  const named = menu ? (Object.hasOwn(PANELS, menu) ? null : menu) : new URLSearchParams(searchOf(href)).get("group");
  return GROUPS.some(([key]) => key === named) ? named : null;
}

const More = ({ href, children }) => <a className="setmore" href={href}>{children}<Icon name="chevron-right" size="s15" /></a>;

// The words of a machine's state, as its band on the floor says them.
function machineState(band) {
  if (band.never) return "Away, never seen alive";
  if (band.silent) return band.seen ? `Away since ${clock(band.seen)}` : "Away";
  return band.here ? "The machine this page is served from" : "Heard from in the last 10 minutes";
}

function machineCounts(band) {
  const parts = [band.running ? `${band.running} running` : null, band.stopped.length ? `${band.stopped.length} stopped` : null].filter(Boolean);
  return parts.length ? parts.join(", ") : "Nothing runs";
}

const Machines = memo(function Machines() {
  const tasks = useTasks();
  const queue = useQueue();
  if (!tasks.data) return tasks.error ? <GroupFailed what="the machines" error={tasks.error} onRetry={refresh} /> : null;
  const rows = taskViews(tasks.data.tasks ?? []).active.map((task) => ({ task }));
  const bands = floorOf(rows, [], queue.data?.unheard, queue.data?.runner ?? "").filter((band) => band.name !== null);
  return bands.map((band) => (
    <SetRow key={band.name} className={band.silent ? "setmachine away" : "setmachine"} title={<><i className="sig" aria-hidden="true" />{band.name || "This machine"}</>} line={machineState(band)}>
      <span className="setval">{machineCounts(band)}</span>
    </SetRow>
  ));
});

const Autopilot = memo(function Autopilot() {
  const desk = useDesk();
  const off = useStore(pilot);
  const failed = Boolean(useStore(session).failed);
  if (!desk.data) return null;
  const autopilot = desk.data.autopilot;
  const view = autopilotView(autopilot, off, failed && desk.dataUpdatedAt ? new Date(desk.dataUpdatedAt).toISOString() : null, { clock, ago });
  if (!view) return <SetRow title="Autopilot · Off" line="It answers eligible asks with their recommendation for a while, on every machine of this factory. Start it with priory autopilot on." />;
  return (
    <>
      <SetRow className="setapart" title="Autopilot · On" said={<span className={view.error ? "setline t-danger" : "setline"}>{`${view.words} It runs for every machine of this factory.`}</span>}>
        <SecondPress id="set-autopilot-off" label={view.label} again="turn autopilot off" disabled={view.busy} onPress={() => turnOff(autopilot?.window ?? off.window)} />
      </SetRow>
      {off.notice ? <p className="note setnote" role="status">{off.notice}</p> : null}
    </>
  );
});

const FactoryRows = memo(function FactoryRows() {
  const { factory } = usePlace();
  const repos = useQuery({ ...request(), enabled: usePageReads() }).data?.repos;
  const named = repos?.length ? ` Its repositories: ${repos.join(", ")}.` : "";
  return (
    <>
      <SetRow title={factory ?? "This factory"} line={`Tasks, asks and history come from this factory, on each machine below.${named}`} />
      <Machines />
      <Autopilot />
    </>
  );
});

// "3 tasks use it now", from the active tasks that name the workflow.
const usedWords = (count) => (count ? `${plural(count, "task")} ${count === 1 ? "uses" : "use"} it now.` : "No task uses it now.");
const flowId = (name) => `flow-${name.replace(/[^\w-]/g, "_")}`;

const WorkflowRows = memo(function WorkflowRows() {
  const flows = useFlows();
  const tasks = useTasks().data;
  if (!flows.data) return flows.error ? <GroupFailed what="the workflows" error={flows.error} onRetry={() => flows.refetch()} /> : null;
  const active = tasks ? taskViews(tasks.tasks ?? []).active : null;
  const { workflows } = flows.data;
  if (!workflows.length) return <SetRow title="No workflow yet" line="This factory has no workflows. Add one under workflows/, and each shows here with its steps." />;
  return (
    <>
      {workflows.map((workflow) => (
        <SetRow key={workflow.name} className="setflow setwide" title={<a href={`/menu/workflows#${flowId(workflow.name)}`}>{workflow.name}</a>} line={active ? usedWords(active.filter((task) => task.workflow === workflow.name).length) : null}>
          <span className="setchain" aria-label={`Steps: ${workflow.steps.map((step) => step.id).join(", then ")}`}>{workflow.steps.map((step, at) => <span key={step.id}>{at ? <Icon name="arrow-right" size="s13" /> : null}<span className="mono">{step.id}</span></span>)}</span>
        </SetRow>
      ))}
      <More href="/menu/workflows">Open the workflows, drawn step by step</More>
    </>
  );
});

const JournalRows = memo(function JournalRows() {
  const journals = useJournals();
  const owners = useOwners();
  const abbots = usePlace().factoryAbbots ?? [];
  if (!journals.data) return journals.error ? <GroupFailed what="the journals" error={journals.error} onRetry={() => journals.refetch()} /> : null;
  const list = journals.data.journals;
  if (!list.length) return <SetRow title="No journal yet" line="A trigger with a [journal] table keeps one, and its runs write to it." />;
  return (
    <>
      {list.map((journal) => {
        const owner = owners ? ownerOf(journal.trigger, owners) : null;
        const abbot = owner ? abbots.find((each) => each.id === owner) : null;
        const said = journal.summary ? summary(journal.summary) : null;
        return (
          <a key={journal.trigger} className="setrow setjournal" href={journalHref(journal.trigger, "entries", owners)}>
            <span className="setbody">
              {abbot ? <span className="by"><Face name={abbot.name} path={abbot.avatar} /><b>{abbot.name}</b><span className="mono">{journal.trigger}</span></span> : <b className="mono">{journal.trigger}</b>}
              {said ? <span className="setline">{said}</span> : <span className="setline t-dim">No entry yet.</span>}
            </span>
            <Icon name="chevron-right" size="s15" />
          </a>
        );
      })}
      <More href="/menu/journals">Open every journal</More>
    </>
  );
});

const MemoryRows = memo(function MemoryRows() {
  const desk = useDesk();
  if (!desk.data) return desk.error ? <GroupFailed what="the memory candidates" error={desk.error} onRetry={refresh} /> : null;
  const candidates = desk.data.items.find((item) => item.kind === "memories")?.candidates ?? [];
  if (!candidates.length) return <SetRow title="No memory candidate waits" line="Agents write them with the remember and forget tools. Each one shows here and on your Desk." />;
  return (
    <>
      {candidates.map((candidate) => (
        <SetRow key={candidate.id} className="setmemory setwide" title={<a className="mono" href="/menu/memories">{visible(candidate.name ?? "")}</a>} line={visible(candidate.description ?? "")}>
          <span className={memoryTag(candidate).warn ? "tag t-warn" : "tag"}>{memoryTag(candidate).label}</span>
        </SetRow>
      ))}
      <More href="/menu/memories">{`Review ${candidates.length === 1 ? "it" : `all ${candidates.length}`}`}</More>
    </>
  );
});

const SignOutRow = memo(function SignOutRow() {
  return (
    <SetRow className="setapart" title="Sign out of this device" line="This browser forgets its token. Every other device stays signed in.">
      <SecondPress id="sign-out" label="Sign out" again="sign out" onPress={() => signOut(null)} />
    </SetRow>
  );
});

const ROWS = { appearance: AppearanceRows, factory: FactoryRows, notifications: NotificationRows, workflows: WorkflowRows, journals: JournalRows, memories: MemoryRows, signout: SignOutRow };
const Rows = ({ group }) => {
  const Group = ROWS[group];
  return <Group />;
};

const Section = memo(function Section({ group, name }) {
  return <section id={`set-${group}`} className="setgroup" aria-labelledby={`set-${group}-h`}><h2 id={`set-${group}-h`}>{name}</h2><Rows group={group} /></section>;
});

/** A wide screen: the index beside every group, scrolled to the one the address names. */
const Wide = memo(function Wide({ group }) {
  useEffect(() => {
    if (group) document.getElementById(`set-${group}`)?.scrollIntoView({ block: "start" });
  }, [group]);
  return (
    <div className="list page setpage">
      <TitleBar title="Settings" />
      <div className="scroll">
        <div className="setpane">
          <nav className="setindex" aria-label="Groups of settings">{GROUPS.map(([key, name]) => <a key={key} href={groupHref(key)} aria-current={key === group ? "location" : undefined}>{name}</a>)}</nav>
          <div className="setgroups">{GROUPS.map(([key, name]) => <Section key={key} group={key} name={name} />)}</div>
        </div>
      </div>
    </div>
  );
});

// What a phone's index says under each group's name, from what is read already.
function useLines() {
  const desk = useDesk().data;
  const journals = useJournals().data?.journals;
  const flows = useFlows().data?.workflows;
  const { status } = useStore(push);
  // The index says this device's state in words, so it reads it as the group does.
  useEffect(checkPush, [status]);
  const { factory } = usePlace();
  const root = document.documentElement.dataset;
  const candidates = desk?.items.find((item) => item.kind === "memories")?.candidates;
  return {
    appearance: `${themeName(root.theme)}, ${modeWords(root.mode)}`,
    factory: factory ? `${factory}, its machines and autopilot` : "Its machines and autopilot",
    notifications: PUSH_SHORT[status] ?? "Reading this device…",
    workflows: flows ? plural(flows.length, "workflow") : "Each one's steps",
    journals: journals ? plural(journals.length, "journal") : "What each trigger keeps",
    memories: candidates ? (candidates.length ? `${plural(candidates.length, "candidate")} waiting` : "No candidate waits") : "Candidates agents wrote",
  };
}

/** A phone's index: a row per group, then Sign out apart from them. */
const PhoneIndex = memo(function PhoneIndex() {
  const lines = useLines();
  return (
    <div className="flat">
      <PageTop title="Settings" />
      <div className="scroll setpage">
        <ul className="links setphone">{GROUPS.filter(([key]) => key !== "signout").map(([key, name, icon]) => (
          <li key={key}><a href={groupHref(key)}><Icon name={icon} size="s20" /><span className="mrow"><span className="mname">{name}</span><span className="mmeta">{lines[key]}</span></span><span className="chev"><Icon name="chevron-right" size="s15" /></span></a></li>
        ))}</ul>
        <div className="setgroup setphonegroup"><SignOutRow /></div>
      </div>
    </div>
  );
});

/** A phone's group: its rows alone, under a back link to the index. */
const PhoneGroup = memo(function PhoneGroup({ group }) {
  const name = GROUPS.find(([key]) => key === group)[1];
  return (
    <div className="flat">
      <BackTop href="/menu" label="Settings" />
      <div className="scroll setpage"><section className="setgroup setphonegroup" aria-labelledby="set-group-h"><h1 id="set-group-h">{name}</h1><Rows group={group} /></section></div>
    </div>
  );
});

/** `/menu`, a group of it, or a full page under it: Flows, Journals or Memory candidates. */
export const Settings = memo(function Settings() {
  const { size, at, href } = usePlace();
  const group = groupOf(href, at.menu);
  if (at.menu && !group) {
    const Panel = Object.hasOwn(PANELS, at.menu) ? PANELS[at.menu] : NotFound;
    return <Panel />;
  }
  if (size !== "compact") return <Wide group={group} />;
  return group ? <PhoneGroup group={group} /> : <PhoneIndex />;
});

