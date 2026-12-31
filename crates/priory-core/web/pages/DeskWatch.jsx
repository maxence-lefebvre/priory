// The Desk's pages that are no single turn (docs/design/desk-alerts.md, slices 18 to 20): a group of
// asks at one human step, a cause and what it holds, what the lead can take, and what was answered
// for the person while away. Each keeps the rows it first drew: one that comes later waits behind a
// line that says so, and one that leaves stays drawn with what became of it.
import { openUsage } from "../components/UsageMeters.jsx";
import { memo, useCallback, useMemo, useState } from "react";
import { cache } from "../data.js";
import { agentOf, cardHref, cardKey, pipsOf, plural } from "../desk.js";
import { faceIndex, faces } from "../faces.js";
import { agentsOf } from "../floor.js";
import { awayOf, handedWords, leadOf } from "../folds.js";
import { post, refuse, session, writeRefusal } from "../session.js";
import { taskLabel } from "../tasks.js";
import { age, clock } from "../times.js";
import { Icon } from "../components/Icon.jsx";
import { Pips } from "../components/Pips.jsx";
import { Time } from "../components/Text.jsx";
import { PixelFace } from "../components/Face.jsx";
import { useStore, useTask } from "../hooks/useData.js";
import { useFlows } from "../hooks/useFlows.js";
import { useHistory } from "../hooks/useHistory.js";
import { useKeptScroll } from "../hooks/useKeptScroll.js";
import { useShownGuard } from "./Asks.jsx";
import { turnTitle } from "./DeskActs.jsx";
import { AnsweredBy, FoldLines, LeadFace } from "./DeskFolds.jsx";
import { Bar, Byline } from "./DeskReader.jsx";
import { handMany, useTitleFocus } from "./deck.js";

/** Each agent's face as the Work floor gives it: the factory's agents share out the 12 faces first. */
export function useFaceOf() {
  const flows = useFlows().data;
  return useMemo(() => faces(agentsOf(flows).values()), [flows]);
}

/** The keys a page drew first, in that order, then those that came since: nothing moves under the person. */
function useFirstKeys(keys) {
  const [first] = useState(keys);
  const known = new Set(first);
  return { first, fresh: keys.filter((key) => !known.has(key)) };
}

/** A line over what came in since the page drew: it waits below, so no row moves. */
const Since = ({ count, what }) => (count ? <p className="pri sincenew" role="status"><Icon name="arrow-down" size="s15" /><span>{`${plural(count, what)} came in since you opened this page.`}</span></p> : null);

/**
 * The shell every page here shares with the reader: its bar, a context line with its chip, its title
 * at `--type-question`, the body, and the dock, which takes no tap for SHOWN_MS after the page shows.
 */
const Page = ({ pageKey, label, chip, context, title, place, list, phone, children, dock }) => {
  useTitleFocus();
  const scroll = useKeptScroll(`card ${pageKey}`);
  const takes = useShownGuard(pageKey);
  const guard = (event) => {
    if (takes(event)) return;
    event.preventDefault();
    event.stopPropagation();
  };
  return (
    <article className="card wpage" aria-labelledby="card-q">
      <Bar item={{ kind: "page", id: pageKey }} label={label} at={place.at} count={place.count} previous={place.previous} next={place.next} list={list} phone={phone} />
      <div className="scroll" ref={scroll}><div className="reading"><div className="rtext">
        <p className="ctx"><span className={`kchip t-${chip.tone}`}><Icon name={chip.icon} size="s15" />{chip.name}</span>{context}</p>
        <h2 className="q" id="card-q" tabIndex={-1}>{title}</h2>
        {children}
      </div></div></div>
      <div className="tdock" onClickCapture={guard} onMouseDownCapture={guard}><div className="drow">{dock}</div></div>
    </article>
  );
};

/** The list button that opens every turn on a phone, as the reader's dock starts. */
const ListButton = ({ onList }) => (onList ? <button type="button" className="ghost listbtn" data-action="list-open" aria-haspopup="dialog" onClick={onList}><Icon name="tasks" size="s20" /><span>All</span></button> : null);

// One member of a group: the agent's words under its face and name, its pips, and the way to its own ask.
const Member = memo(function Member({ itemKey, ask, item, faceOf, plan }) {
  const task = useTask(ask?.task ?? null, { enabled: ask?.task != null }).data;
  const agent = agentOf(task, ask?.run ?? null, ask?.step ?? null);
  const open = ask?.state === "open" && item;
  const left = !open ? (ask?.state === "answered" ? `Answered: ${ask.answer}.` : item?.routed_to || ask?.routed_to ? `With ${ask?.routed_to ?? item.routed_to}.` : "It left the Desk.") : null;
  return (
    <div className={`member${left ? " gone" : ""}`}>
      {agent && !left ? <Byline agent={agent} face={faceOf.get(agent) ?? faceIndex(agent)} machine={task?.runner ?? null} /> : null}
      <h3><a href={cardHref(itemKey)}>{ask?.question ?? item?.what ?? itemKey}</a></h3>
      {left ? <p className="pri">{left}</p> : <>
        {ask?.recommendation && ask.rationale && agent ? <p className="says">{"I recommend "}<b>{ask.recommendation}</b>{`. ${ask.rationale}`}</p> : null}
        <p className="pri"><Pips confidence={ask?.confidence} word />{ask?.recommendation && !(ask.rationale && agent) ? <span>{`Recommends ${ask.recommendation}`}</span> : null}{task?.key ? <span className="mono">{taskLabel(task.key)}</span> : null}</p>
        <p><a className="btn secondary" href={cardHref(itemKey)}>{plan ? "Read the plan" : "Open it"}</a></p></>}
    </div>
  );
});

/**
 * A group of asks at one human step (slice 18): each member under its agent, each opening its own
 * ask. Nothing answers here: a plan is read before it can be approved, so its approve option waits in
 * its own reader, after the plan.
 */
export const GroupPage = memo(function GroupPage({ group, data, deckList, place, list, phone, onList, faceOf }) {
  const byId = new Map(data.listing.asks.map((ask) => [String(ask.id), ask]));
  const onDesk = new Map(deckList.map((item) => [cardKey(item), item]));
  const { first, fresh } = useFirstKeys(group.members);
  const plan = group.members.some((member) => byId.get(member.slice(4))?.approves_plan || byId.get(member.slice(4))?.plan_file);
  const open = [...first, ...fresh].filter((member) => onDesk.has(member));
  // Hand all hands only the members this page first drew: one that came in since is read before it goes.
  const lead = leadOf(first.filter((member) => onDesk.has(member)).map((member) => onDesk.get(member)));
  const member = (key) => <Member key={key} itemKey={key} ask={byId.get(key.slice(4)) ?? null} item={onDesk.get(key) ?? null} faceOf={faceOf} plan={plan} />;
  return (
    <Page pageKey={cardKey(group)} label={group.step} place={place} list={list} phone={phone} title={`${plural(group.members.length, plan ? "plan" : "ask")} wait at ${group.step}`}
      chip={{ tone: plan ? "agent" : "warn", icon: "layers", name: plan ? "Plans" : "Asks" }}
      context={<><span>Oldest waits</span><Time iso={group.since} /><span>{`${open.length} left`}</span></>}
      dock={<><ListButton onList={onList} />{open.length ? <a className="btn primary" href={cardHref(open[0])} data-action="group-first">{plan ? (phone ? "First plan" : "Read the first plan") : (phone ? "First ask" : "Open the first")}</a> : <span className="calm">No ask of this group is left here.</span>}
        <span className="drowgap" />{lead.takes.length && lead.lead ? <HandButton asks={lead.takes} lead={lead.lead} from={cardKey(group)} data={data} label={<>{`Hand ${lead.takes.length === 1 ? "it" : `all ${lead.takes.length}`}`}<span className={phone ? "visually-hidden" : undefined}>{` to ${lead.lead}`}</span></>} faceOf={faceOf} outline /> : null}</>}>
      <p className="pri">{plan ? "Each plan is its own ask. Open one to read its plan, then approve it there." : "Each ask is its own. Open one to read it and answer it there."}</p>
      <div className="members">{first.map(member)}<Since count={fresh.length} what={plan ? "plan" : "ask"} />{fresh.map(member)}</div>
    </Page>
  );
});

/** A cause (slice 19): what holds work, what waits under it and what clears it, or once it cleared, what came back. */
export const CausePage = memo(function CausePage({ cause, data, place, list, phone, onList }) {
  const back = cause.cleared?.items ?? [];
  const byId = new Map(data.listing.asks.map((ask) => [String(ask.id), ask]));
  const onDesk = new Map((data.desk.items ?? []).map((item) => [cardKey(item), item]));
  const titleOf = (item) => (item.kind === "ask" ? byId.get(String(item.id))?.question : null) ?? (onDesk.has(cardKey(item)) ? turnTitle(onDesk.get(cardKey(item)), null, data.tasks) : null) ?? `${item.kind} ${item.id}`;
  return (
    <Page pageKey={cardKey(cause)} label="Cause" place={place} list={list} phone={phone} title={cause.title}
      chip={{ tone: "muted", icon: cause.icon, name: cause.cleared ? "Cleared" : "Limit" }}
      context={<>{cause.since ? <><span>Since</span><Time iso={cause.since} /></> : null}<span>Nothing to decide</span></>}
      dock={<><ListButton onList={onList} /><span className="calm">{cause.cleared ? "It cleared. What came back is on the Desk." : "Nothing to decide. It clears by itself."}</span><span className="drowgap" /><a className="ghost" href="/work?group=room">Open the queue</a></>}>
      <p className="pri">{cause.line}</p>
      {cause.usage ? <p><button type="button" className="btn secondary" aria-haspopup="dialog" aria-keyshortcuts="U" onClick={(event) => openUsage(event.currentTarget)}>Open plan usage</button></p> : null}
      {cause.cleared ? <>
        <h3 className="ph">{back.length === 1 ? "1 came back" : `${back.length} came back`}</h3>
        <div className="lines">{back.map((item) => <a key={cardKey(item)} className="line" href={cardHref(cardKey(item))}><span>{titleOf(item)}</span><Icon name="chevron-right" size="s15" /></a>)}</div>
        <p className="pri">{`It cleared at ${clock(cause.cleared.at)}. Each came back as new and notifies once.`}</p>
      </> : <>
        <h3 className="ph">{cause.folded.length === 1 ? "1 task waits under it" : `${cause.folded.length} tasks wait under it`}</h3>
        <FoldLines items={cause.folded} tasks={data.tasks} />
        <p className="pri">{`${cause.clears} Each task then starts in its place, and none is lost. While it holds, none of them ranks or notifies.`}</p>
      </>}
    </Page>
  );
});

/**
 * Hands `asks` to `lead` with one press, held 5 s with an Undo. A refusal halfway names each ask that
 * went and each that did not, and why. `onDone` hears the reply's words.
 */
const HandButton = memo(function HandButton({ asks, lead, from, data, label, faceOf, outline = false, onDone }) {
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState(null);
  const failed = Boolean(useStore(session).failed);
  const byId = new Map(data.listing.asks.map((ask) => [String(ask.id), ask]));
  const off = busy || failed || !asks.length;
  const press = async () => {
    if (off) return;
    setBusy(true);
    const done = await handMany(asks.map((item) => ({ item, ask: byId.get(String(item.id)) })), from, lead);
    setBusy(false);
    if (!done) return;
    const words = done.error ?? handedWords(done.reply, (id) => byId.get(String(id))?.question ?? `ask ${id}`, lead);
    setSaid(words);
    onDone?.(words);
    document.getElementById("hand-said")?.focus();
  };
  return (
    <>
      <button type="button" className={`btn ${outline ? "secondary" : "primary"}`} data-action="handover" aria-keyshortcuts="H" aria-disabled={off ? "true" : "false"} aria-busy={busy ? "true" : undefined} title={failed ? "Reconnect to hand over" : undefined} onClick={press}>
        {outline ? <LeadFace lead={lead} faceOf={faceOf} /> : null}{busy ? "Handing over…" : asks.length ? label : "Tick an ask to hand over"}{outline ? <kbd>H</kbd> : null}</button>
      {failed ? <p className="note acts-note" role="status">Reconnect to hand over.</p> : null}
      {said && !onDone ? <p className="note acts-note" id="hand-said" tabIndex={-1} role="status">{said}</p> : null}
    </>
  );
});

/**
 * What the lead can take (slice 20): a tick per ask it would take now, unticked at low confidence,
 * and the asks that stay with the person, each with the daemon's reason. One press hands the ticked ones.
 */
export const LeadPage = memo(function LeadPage({ deckList, data, place, list, phone, onList, faceOf }) {
  const { takes, stays, lead } = leadOf(deckList);
  const onDesk = new Map(deckList.map((item) => [cardKey(item), item]));
  const routed = new Map((data.desk.items ?? []).filter((item) => item.kind === "ask" && item.routed_to).map((item) => [cardKey(item), item]));
  const { first, fresh } = useFirstKeys(takes.map(cardKey));
  // The ticks the page drew first: an ask stated at medium or high. One that came in since starts unticked, whatever its confidence.
  const [ticks, setTicks] = useState(() => new Set(takes.filter((item) => pipsOf(item.confidence) >= 2).map(cardKey)));
  const [said, setSaid] = useState(null);
  const byId = new Map(data.listing.asks.map((ask) => [String(ask.id), ask]));
  const name = lead ?? "the lead";
  const ticked = takes.filter((item) => ticks.has(cardKey(item)));
  const tick = (key) => {
    const next = new Set(ticks);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    setTicks(next);
  };
  const row = (key) => {
    const item = onDesk.get(key);
    const ask = byId.get(key.slice(4));
    const title = ask?.question ?? item?.what ?? key;
    const takenNow = item && takes.includes(item);
    if (!takenNow) return <li key={key} className="gone"><div><b>{title}</b><p className="pri">{routed.has(key) ? `With ${routed.get(key).routed_to}.` : item?.pending_handover ? "Handed over. It applies in a moment." : "It left the Desk."}</p></div></li>;
    const confidence = ask?.confidence ?? item.confidence;
    return (
      <li key={key}><label><input type="checkbox" checked={ticks.has(key)} onChange={() => tick(key)} /><div><b>{title}</b>
        <p className="pri"><Pips confidence={confidence} />{ask?.recommendation ? <span>{`Recommends ${ask.recommendation}${confidence ? `, ${confidence} confidence` : ", no confidence stated"}`}</span> : null}</p></div></label></li>
    );
  };
  return (
    <Page pageKey="lead:all" label="Hand over" place={place} list={list} phone={phone} title={`What ${name} can take`}
      chip={{ tone: "muted", icon: "hand", name: "Hand over" }}
      context={<span>{`${plural(takes.length, "of your decisions has", "of your decisions have")} a lead`}</span>}
      dock={<><ListButton onList={onList} /><HandButton asks={ticked} lead={name} from="lead:all" data={data} label={`Hand ${ticked.length} to ${name}`} faceOf={faceOf} onDone={setSaid} /></>}>
      {lead ? <p className="by"><PixelFace index={faceOf.get(lead) ?? faceIndex(lead)} /><b>{lead}</b><span>Lead</span></p> : null}
      <p className="pri">{`${lead ?? "The lead"} answers in your place and gives back what it cannot decide. Until it answers, your answer still wins, and you can take each one back.`}</p>
      {said ? <p className="note" id="hand-said" tabIndex={-1} role="status">{said}</p> : null}
      <ul className="lines picks">{first.map(row)}</ul>
      <Since count={fresh.length} what="ask" />
      {fresh.length ? <ul className="lines picks">{fresh.map(row)}</ul> : null}
      {fresh.length ? <p className="pri">An ask that came in since you opened this page starts unticked: read it before it goes.</p> : null}
      {takes.some((item) => pipsOf(item.confidence) < 2) ? <p className="pri">An ask stated with no confidence starts unticked: the agent did not say how sure it is.</p> : null}
      {stays.length ? <><h3 className="ph">{`${stays.length} stay with you`}</h3>
        <div className="lines">{stays.map(({ item, why }) => <a key={cardKey(item)} className="line" href={cardHref(cardKey(item))}><div><b>{byId.get(String(item.id))?.question ?? item.what}</b><p className="pri">{`Only you answer: ${why}.`}</p></div><Icon name="chevron-right" size="s15" /></a>)}</div></> : null}
    </Page>
  );
});

// Overturn of one auto answer: a field for what its task hears, and Overturn, so it takes two acts.
const Overturn = memo(function Overturn({ item }) {
  const [state, setState] = useState({ open: false, text: "", busy: false, notice: null, done: null });
  // The field takes the focus once, as it opens; a refresh of History draws it again without taking it back.
  const focusOnce = useCallback((node) => node?.focus({ preventScroll: true }), []);
  const failed = Boolean(useStore(session).failed);
  if (state.done) return <p className="pri" role="status">{state.done}</p>;
  if (!state.open) return <button type="button" className="btn secondary" aria-disabled={failed ? "true" : "false"} onClick={() => { if (!failed) setState({ ...state, open: true }); }}>Overturn</button>;
  const send = async (event) => {
    event.preventDefault();
    const text = state.text.trim();
    if (!text || state.busy || failed) return;
    setState({ ...state, busy: true, notice: null });
    const { status, body } = await post(`/api/asks/${encodeURIComponent(item.ask)}/overturn`, { text }).catch(() => ({ status: 0, body: {} }));
    if (status === 401) return refuse();
    setState({ ...state, busy: false, notice: status === 200 ? null : writeRefusal(status, body, () => `Not overturned: ${body.error || `the server answered ${status}`}.`), done: status === 200 ? "Overturned. Its task hears your words." : null });
    if (status === 200) cache.invalidateQueries({ queryKey: ["history"] });
  };
  return (
    <form className="overturn" onSubmit={send}><label htmlFor={`over-${item.ask}`}>What should its task hear?</label>
      <textarea id={`over-${item.ask}`} ref={focusOnce} rows="2" value={state.text} onChange={(event) => setState({ ...state, text: event.target.value })} />
      <span><button type="submit" className="btn primary" aria-disabled={state.busy || failed || !state.text.trim() ? "true" : "false"} aria-busy={state.busy ? "true" : undefined}>{state.busy ? "Overturning…" : "Overturn"}</button><button type="button" className="ghost" onClick={() => setState({ ...state, open: false })}>Keep the answer</button></span>
      {state.notice ? <p className="note acts-note" role="status">{state.notice}</p> : null}
    </form>
  );
});

/**
 * While you were away: what was answered for the person since their line, by whom, with Overturn
 * where the server still takes one, then what failed and what merged. The line is the person's own,
 * kept by the server, so every device counts from it and lists the same.
 */
export const AwayPage = memo(function AwayPage({ data, deckList, place, list, phone, onList, faceOf }) {
  const read = useHistory(null);
  const away = awayOf(read.data?.pages?.[0]);
  const onDesk = new Set(deckList.map(cardKey));
  const next = deckList[0] ?? null;
  if (!away) return <Page pageKey="away:since" label="Since you looked" place={place} list={list} phone={phone} title="While you were away" chip={{ tone: "muted", icon: "history", name: "Away" }} dock={<ListButton onList={onList} />}><p className="pri">{read.data ? "Nothing was answered for you since you last looked." : "Loading what happened since you looked…"}</p></Page>;
  const counts = [away.answered.length ? `${plural(away.answered.length, "ask was", "asks were")} answered for you` : null, away.merged.length ? `${plural(away.merged.length, "pull request")} merged` : null, away.failed.length ? `${plural(away.failed.length, "task")} failed` : null].filter(Boolean);
  return (
    <Page pageKey="away:since" label={`Since ${clock(away.since)}`} place={place} list={list} phone={phone} title="While you were away"
      chip={{ tone: "muted", icon: "history", name: "Away" }}
      context={<span>{`Since your last look at ${clock(away.since)}, ${age(away.since)} ago`}</span>}
      dock={<><ListButton onList={onList} />{next ? <a className="btn primary" href={cardHref(cardKey(next))}>{`Start with ${turnTitle(next, null, data.tasks)}`}</a> : <span className="calm">Nothing waits on you.</span>}<span className="drowgap" /><a className="ghost" href="/history">Open History</a></>}>
      <p className="pri">{`${counts.join(", ")}${away.more ? ", and more in History" : ""}.`}</p>
      <p className="pri">Your last look is kept by the server for you, so every device lists the same. It moves once you come back after an hour away.</p>
      {away.answered.length ? <><h3 className="ph">Answered for you</h3><ul className="lines">{away.answered.map((item) => (
        <li key={`${item.kind}-${item.ask}-${item.at}`}><div><span className="wl"><AnsweredBy item={item} faceOf={faceOf} /><span>answered <b>{item.answer}</b></span></span>
          <p className="pri">{`${item.line}${item.why ? ` Why: ${item.why}.` : ""}`}{item.overturn_refusal ? ` ${item.overturn_refusal[0].toUpperCase()}${item.overturn_refusal.slice(1)}.` : ""}</p></div>
          {item.overturn_refusal ? null : <Overturn item={item} />}</li>))}</ul></> : null}
      {away.failed.length ? <><h3 className="ph">Failed</h3><ul className="lines">{away.failed.map((item) => {
        const key = `failed:${item.task}`;
        return <li key={`${item.task}-${item.at}`}><div><span>{`${item.key ? `${taskLabel(item.key)} ` : ""}${item.line}`}</span>{onDesk.has(key) ? <p className="pri">On your desk now, under Stopped.</p> : null}</div><a className="btn secondary" href={onDesk.has(key) ? cardHref(key) : `/tasks/${item.task}`}>Open</a></li>;
      })}</ul></> : null}
      {away.merged.length ? <><h3 className="ph">Merged</h3><ul className="lines">{away.merged.map((item) => <li key={`${item.pull_request}-${item.at}`}><span>{item.line}</span></li>)}</ul></> : null}
    </Page>
  );
});

/** Whether a card key names one of these pages, and which. */
export const watchKind = (key) => (key === "lead:all" ? "lead" : key === "away:since" ? "away" : key.startsWith("group:") ? "group" : key.startsWith("cause:") ? "cause" : null);
