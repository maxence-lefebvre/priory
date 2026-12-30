// The Desk list's folds (docs/design/desk-alerts.md, slices 18 to 20): asks at one human step as
// one group row, a cause and what it holds as one row, the lead's and the away rows above the bands,
// and the asks with the lead after Later. Each row says how many it holds and unfolds by its chevron or X.
import { memo } from "react";
import { cardHref, cardKey, plural, turnKind } from "../desk.js";
import { answeredFor, awayOf, causeLine, leadOf } from "../folds.js";
import { faceIndex } from "../faces.js";
import { taskLabel } from "../tasks.js";
import { age } from "../times.js";
import { Icon } from "../components/Icon.jsx";
import { PixelFace } from "../components/Face.jsx";
import { Time } from "../components/Text.jsx";
import { useStore } from "../hooks/useData.js";
import { useHistory } from "../hooks/useHistory.js";
import { turnTitle } from "./DeskActs.jsx";
import { toggleFold, unfolded } from "./deck.js";

/** The card keys of the Desk's pages that are no turn: what the lead can take, and what happened while away. */
const LEAD_KEY = "lead:all";
export const AWAY_KEY = "away:since";

/** The chevron that folds or unfolds row `rowKey`, 44 px wide beside it. */
export const Fold = ({ rowKey, label }) => {
  const open = useStore(unfolded).has(rowKey);
  return <button type="button" className="tog" aria-expanded={open ? "true" : "false"} aria-label={`${open ? "Fold" : "Unfold"} ${label}`} aria-keyshortcuts="X" onClick={() => toggleFold(rowKey)}><Icon name={open ? "chevron-up" : "chevron-down"} size="s15" /></button>;
};

/** What a cause or a failing source holds, one line each under its row: the key and the title. */
export const FoldLines = ({ items, tasks }) => (
  <div className="flines">{items.map((item) => <a key={cardKey(item)} className="fline" href={item.task != null ? `/tasks/${item.task}` : cardHref(cardKey(item))}>{item.key ? <span className="mono">{taskLabel(item.key)}</span> : null}<span>{turnTitle(item, null, tasks)}</span></a>)}</div>
);

const href = (key, list) => `${cardHref(key)}${list === "all" ? "" : `&list=${list}`}`;

/** The asks at one human step as one row (slice 18): its count and title, what each asks, and its chevron. */
export const GroupRow = memo(function GroupRow({ group, asks, current, list }) {
  const key = cardKey(group);
  const first = asks.get(group.members[0].slice(4)) ?? null;
  const tone = first && turnKind({ kind: "ask", priority: "warning" }, first) === "plan" ? "agent" : "warn";
  const words = group.members.map((member) => asks.get(member.slice(4))?.question ?? group.questions[group.members.indexOf(member)] ?? member).join(", ");
  return (
    <div className="rw">
      <a className="turnrow grouprow" href={href(key, list)} aria-current={current ? "true" : "false"} title={group.title}>
        <span className={`kindico t-${tone}`}><Icon name="layers" size="s15" label="Group" /></span>
        <span className="ti">{`${plural(group.members.length, tone === "agent" ? "plan" : "ask")} wait at ${group.step}`}</span><span className="age"><Time iso={group.since} /></span>
        <span className="turn"><span>{words}</span></span></a>
      <Fold rowKey={key} label={`the ${group.members.length} asks`} />
    </div>
  );
});

/** A cause as one row (slice 19): what holds work, how many wait under it or came back, and its chevron. */
export const CauseRow = memo(function CauseRow({ cause, tasks, current, list }) {
  const key = cardKey(cause);
  const open = useStore(unfolded).has(key);
  return (
    <>
      <div className="rw">
        <a className="turnrow causerow" href={href(key, list)} aria-current={current ? "true" : "false"} title={cause.title}>
          <span className="kindico t-muted"><Icon name={cause.icon} size="s15" label={cause.cleared ? "Cleared" : "Limit"} /></span>
          <span className="ti">{cause.title}</span><span className="age">{cause.since ? <Time iso={cause.since} /> : null}</span>
          <span className="turn"><span>{causeLine(cause)}</span></span></a>
        {cause.folded.length ? <Fold rowKey={key} label={`what waits under ${cause.title}`} /> : null}
      </div>
      {open && cause.folded.length ? <FoldLines items={cause.folded} tasks={tasks} /> : null}
    </>
  );
});

/** A row above the bands that opens a page of its own: an icon, a title and a sentence. */
const BriefRow = ({ to, icon, title, line, current }) => (
  <div className="rw"><a className="turnrow brief" href={cardHref(to)} aria-current={current ? "true" : "false"}>{icon}<span className="ti">{title}</span><span className="age"><Icon name="chevron-right" size="s15" /></span><span className="turn"><span>{line}</span></span></a></div>
);

/** The lead's face, as the Work floor draws an agent. */
export const LeadFace = ({ lead, faceOf }) => <span className="kindico lface"><PixelFace index={faceOf?.get(lead) ?? faceIndex(lead)} /></span>;

/**
 * The rows above the bands: what was answered for the person while away, from History since their
 * line, and what the lead can take of their decisions when it can take two or more.
 */
export const BriefRows = memo(function BriefRows({ deck, current, faceOf }) {
  const away = awayOf(useHistory(null).data?.pages?.[0]);
  const { takes, lead } = leadOf(deck);
  const decisions = deck.filter((item) => item.kind === "ask").length;
  const words = away ? [away.answered.length ? `${away.answered.length} answered for you` : null, away.merged.length ? `${away.merged.length} merged` : null, away.failed.length ? `${away.failed.length} failed` : null].filter(Boolean) : [];
  return (
    <>
      {away ? <BriefRow to={AWAY_KEY} current={current === AWAY_KEY} icon={<span className="kindico t-muted"><Icon name="history" size="s15" label="While you were away" /></span>}
        title={away.answered.length ? `${plural(away.answered.length, "ask")} answered for you while away` : "While you were away"} line={`Away ${age(away.since)}${words.length ? `: ${words.join(", ")}` : ""}`} /> : null}
      {takes.length > 1 ? <BriefRow to={LEAD_KEY} current={current === LEAD_KEY} icon={<LeadFace lead={lead ?? takes[0].lead} faceOf={faceOf} />}
        title={`${lead ?? "The leads"} can take ${takes.length}`} line={`Of ${plural(decisions, "decision")}, ${decisions - takes.length} stay with you`} /> : null}
    </>
  );
});

/** The asks handed to a lead, after Later (slice 20): each opens its ask, which can still be answered or taken back. */
export const WithLead = memo(function WithLead({ desk, asks, current, BandHead }) {
  const routed = (desk.items ?? []).filter((item) => item.kind === "ask" && item.routed_to && !item.runner);
  if (!routed.length) return null;
  const leads = [...new Set(routed.map((item) => item.routed_to))];
  return (
    <section className="bandsec" aria-label="With the lead"><BandHead name={leads.length === 1 ? `With ${leads[0]}` : "With the leads"} count={routed.length} hint="Handed over. You can still answer first." />
      <div className="turns">{routed.map((item) => {
        const ask = asks.get(String(item.id));
        const title = turnTitle(item, ask ?? null, []);
        return <a key={cardKey(item)} className="turnrow" href={cardHref(cardKey(item))} aria-current={cardKey(item) === current ? "true" : "false"} title={title}><span className="kindico t-muted"><Icon name="corner-down-right" size="s15" label="With the lead" /></span><span className="ti">{title}</span><span className="age"><Time iso={item.since} /></span><span className="turn"><span>{`${item.routed_to} is answering`}</span></span></a>;
      })}</div></section>
  );
});

/** Who answered for the person, as the away page names them: Autopilot's bot, an auto level's gauge, or the lead's face. */
export const AnsweredBy = ({ item, faceOf }) => {
  const name = answeredFor(item);
  const icon = item.kind === "lead" ? <PixelFace index={faceOf?.get(name) ?? faceIndex(name)} /> : <Icon name={item.kind === "autopilot" ? "bot" : "scale"} size="s15" />;
  return <b className="who">{icon}{name}</b>;
};
