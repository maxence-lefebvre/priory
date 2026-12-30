// The Desk's reader (DESIGN.md, Desk): one turn at a time under a bar with its place, its text at
// most 680 px wide with its facts beside it, and its answer in the dock at its foot.
import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { answeredBy, dismissable, heldOf, runnerOf, seenAgo, snoozeShortcut } from "../asks.js";
import { ACTS, acts, actsOf, pressTask } from "../acts.js";
import { TURN_KINDS, agentOf, batchParts, cardHref, cardKey, commentWords, noteView, pipsOf, seeable, seenBy, stoppedView, taskRepo, turnKind } from "../desk.js";
import { faceIndex, faces } from "../faces.js";
import { agentsOf } from "../floor.js";
import { role } from "../icons.js";
import { session } from "../session.js";
import { reviewHref, reviewable } from "../review.js";
import { taskLabel } from "../tasks.js";
import { age, ago } from "../times.js";
import { PixelFace } from "../components/Face.jsx";
import { Pips } from "../components/Pips.jsx";
import { Icon } from "../components/Icon.jsx";
import { Markdown } from "../components/Md.jsx";
import { MenuItem, MenuLink, PopMenu } from "../components/PopMenu.jsx";
import { TaskActs } from "../components/TaskActs.jsx";
import { Linked, Time } from "../components/Text.jsx";
import { useStore, useTask } from "../hooks/useData.js";
import { useFlows } from "../hooks/useFlows.js";
import { useKeptScroll } from "../hooks/useKeptScroll.js";
import { useMinute } from "../hooks/useScreen.js";
import { AskDock, AskNotice, AskPanel, HeldAnswer, answers, dismiss, snooze, useShownGuard, useWordsFocus, writeAnswer } from "./Asks.jsx";
import { deck, handOver, later, moveOn, putOff, putsOff, see, stepped, takeBack, tried, useTitleFocus } from "./deck.js";
import { TodoText, itemActs, itemTile, stoppedKind, turnTitle } from "./DeskActs.jsx";
import { KindIcon } from "./DeskLists.jsx";
import { FoldLines } from "./DeskFolds.jsx";
import { UnroutedRows } from "./Inbox.jsx";
import { SEND_KEY, SendKbd, sendKey } from "../components/SendKey.jsx";

// The time a draw compares snoozes with; useMinute draws the reader again each minute.
const now = () => Date.now();

/** The reader's bar: the turn's key and its task, else `label`, its place in the list, and a step back or on. */
export const Bar = memo(function Bar({ item, ask = null, label = null, at, count, previous, next, list, phone }) {
  const own = ask ? (ask.task != null && !runnerOf(ask) ? ask.task : null) : item.task ?? null;
  const href = (to) => `${cardHref(cardKey(to))}${list && list !== "all" ? `&list=${list}` : ""}`;
  const link = (to, label, name) => (to ? <a className="iconbtn" href={href(to)} aria-label={label} title={label} onClick={() => stepped(`.rbar a[aria-label="${label}"]`)}><Icon name={name} size="s20" /></a> : <span className="iconbtn" role="link" aria-disabled="true" aria-label={label}><Icon name={name} size="s20" /></span>);
  const key = item.key ? taskLabel(item.key) : null;
  const opens = own != null ? `/tasks/${own}${ask ? `#ask-${ask.id}` : ""}` : item.kind === "batch" ? `/batches/${item.id}` : ask ? `/asks/${encodeURIComponent(ask.id)}` : null;
  return (
    <div className="rbar">
      {phone ? <h1 className="sr">Your turn</h1> : null}
      {opens ? <a className="rkey" data-action="open-task" aria-keyshortcuts="T" href={opens}>{key ? <span className="mono">{key}</span> : null}<Icon name="chevron-right" size="s15" /><span>{own != null ? "Task" : item.kind === "batch" ? "Batch" : "Ask"}</span></a> : key || label ? <span className="rkey mono">{key ?? label}</span> : <span className="rkey" />}
      <span className="pos num">{at >= 0 ? `${at + 1} of ${count}` : null}</span>
      {link(previous, "Previous turn (K)", "chevron-up")}{link(next, "Next turn (J)", "chevron-down")}
    </div>
  );
});

// Why the turn ranks where it does, in the server's words: the first one says it is first.
const whyLine = (why, at, count) => (at === 0 && count > 1 ? `First of ${count}, because ${why}` : `${why[0].toUpperCase()}${why.slice(1)}`);

// What kind of turn it is, on a chip tinted in its colour, then how long it waits, why it ranks there, whether its runner is away, and its revision.
const Context = ({ item, ask, kind, at, count }) => {
  const away = ask?.state === "open" ? seenAgo(ask, now(), age) : null;
  const { name, icon, role: tone, waits } = TURN_KINDS[kind];
  return <p className="ctx"><span className={`kchip t-${tone}`}><Icon name={icon} size="s15" />{name}</span><span>{waits}</span>{item.since ? <Time iso={item.since} /> : null}{item.why ? <span className="why">{whyLine(item.why, at, count)}</span> : null}{away ? <span className="t-warn">{`on ${runnerOf(ask)}, ${away}`}</span> : null}{ask?.revision > 1 ? <span>{`revision ${ask.revision}`}</span> : null}</p>;
};

/**
 * How sure the agent is, under its sentence (docs/design/approve-by-confidence.md, slice 5): its
 * pips and their word, who stated it, or that it stated none, and why autopilot left the ask to
 * the person. It is Priory's line, in muted text; the rationale stays in the agent's sentence.
 */
const ConfidenceLine = ({ ask, item, agent }) => {
  const confidence = ask.confidence ?? item.confidence ?? null;
  const left = item.autopilot_left ?? null;
  if (!ask.recommendation && !confidence && !left) return null;
  return (
    <div className="confline">
      <p className="pri conf-says">{confidence ? <><Pips confidence={confidence} word /><span>{`stated by ${agent ?? "the agent"}${pipsOf(confidence) < 2 ? ", so no option is filled in for you" : ""}`}</span></> : <span>{`${agent ?? "The agent"} stated no confidence, so no option is filled in for you.`}</span>}</p>
      {left ? <p className="pri"><Icon name="bot" size="s15" /><span>{`Autopilot left this to you: ${left}.`}</span></p> : null}
    </div>
  );
};

/** Who saw the turn and when: it stays until it ends, and repeats no more. */
const SeenLine = ({ item }) => (item.acknowledged_by ? <p className="pri seenline"><Icon name="eye" size="s15" /><span>{`Seen by ${seenBy(item.acknowledged_by)} `}<Time iso={item.acknowledged_at} text={ago(item.acknowledged_at)} />. It stays here until it ends, and repeats no more.</span></p> : null);

/** The agent whose words follow, by its face, its name and its machine: agent text never reads as Priory's own. */
export const Byline = ({ agent, face, machine }) => <p className="by"><PixelFace index={face} /><b>{agent}</b><span>{machine ? `Agent on ${machine}` : "Agent"}</span></p>;

// A stopped task: why it stopped, when, the last lines it left or its last result, and what its act does.
const StoppedBody = memo(function StoppedBody({ item, tasks, repo, title, by }) {
  const reason = tasks.find((each) => each.id === item.task)?.reason ?? item.what;
  const view = stoppedView(useTask(item.task).data, item.kind);
  return (
    <>
      {by}{reason === title ? null : <p className="says"><Linked text={reason} repo={repo} /></p>}
      <p className="dline t2">{`${item.kind === "blocked" ? "Blocked" : "Failed"} `}<Time iso={item.since} text={ago(item.since)} />{item.step ? ` at ${item.step}.` : "."}</p>
      {view.tail ? <figure className="tailfig"><figcaption>{`The last lines of ${view.tailOf}`}</figcaption><pre className="tail">{view.tail}</pre></figure> : null}
      {view.result ? <figure className="tailfig"><figcaption>Its last result</figcaption><div className="note-body"><Markdown text={view.result} repo={repo} /></div></figure> : null}
      <p className="fact"><Icon name="rotate-ccw" size="s15" /><span>{view.act}</span></p>
    </>
  );
});

// What a turn that is not an ask rests on, under its title, each thing once.
const ItemBody = memo(function ItemBody({ item, tasks, title, by }) {
  const repo = taskRepo(tasks, item.task);
  if (item.kind === "report") return <><div className="note-body"><Markdown text={noteView(item).text} repo={repo} /></div>{item.folded?.length ? <>
    <h3 className="ph">{item.folded.length === 1 ? "1 timed-out wait folds under it" : `${item.folded.length} timed-out waits fold under it`}</h3><FoldLines items={item.folded} tasks={tasks} />
    <p className="pri">When the source polls again, each wait under it comes back as new and notifies once. Until then none of them ranks or notifies.</p></> : null}</>;
  if (item.kind === "unrouted") return <UnroutedRows />;
  if (item.kind === "comment") {
    const words = commentWords(item.what);
    return <>{words.line ? <p className="dline">{words.line}{words.url ? <>{" "}<a href={words.url}>Open the comment</a></> : null}</p> : null}<UnroutedRows task={item.task} /></>;
  }
  if (stoppedKind(item)) return <StoppedBody item={item} tasks={tasks} repo={repo} title={title} by={by} />;
  if (item.kind === "memories") return <><p className="dline">{(item.candidates || []).map((candidate) => candidate.name).join(", ")}</p><p className="dline">Accept or drop each before other tasks get it.</p></>;
  const { line, next } = item.kind === "batch" ? batchParts(item.what) : { line: item.what, next: null };
  const why = item.turn?.why && ![item.what, title].includes(item.turn.why) ? item.turn.why : null;
  return <>{line === title ? null : <p className={`dline t-${role(itemTile(item))}`}><Linked text={line} repo={repo} /></p>}{next ? <p className="dline"><Linked text={next} repo={repo} /></p> : null}{why ? <p className="dline">{why}</p> : null}</>;
});

// The written answer: its draft stays with the ask, in the reader or on the ask's page.
// Only a box the person `opened` takes the focus: one opened for kept words leaves a phone its bottom bar.
const WriteForm = memo(function WriteForm({ ask, opened, onSent }) {
  const { drafts, pending } = useStore(answers);
  const field = useRef(null);
  const takes = useRef(opened);
  useWordsFocus(ask.id);
  // The field and Send stay in view at the dock's end, also as the keyboard opens and shrinks it.
  useEffect(() => {
    const input = field.current;
    const form = input?.form;
    const box = form?.closest(".tdock");
    if (!box) return undefined;
    const keep = () => {
      const below = form.getBoundingClientRect().bottom - box.getBoundingClientRect().bottom;
      if (below > 0) box.scrollTop += below;
    };
    if (takes.current) input.focus({ preventScroll: true });
    keep();
    const watch = new ResizeObserver(keep);
    watch.observe(box);
    return () => watch.disconnect();
  }, []);
  const draft = drafts.get(ask.id) || "";
  const submit = (event) => {
    event.preventDefault();
    const text = draft.trim();
    if (!text || answers.get().pending) return;
    tried.set(String(ask.id), ask);
    writeAnswer(ask, text).then((stored) => {
      if (!stored) return;
      // Held words stay tried: a refusal at their deadline shows on the turn the person moved to.
      if (!heldOf(stored.ask ?? {})) tried.delete(String(ask.id));
      onSent();
    });
  };
  return (
    <form className="writeform" onSubmit={submit}><label className="sr" htmlFor="deck-draft">Your answer</label>
      <textarea id="deck-draft" ref={field} data-draft={ask.id} rows="3" value={draft} onKeyDown={sendKey} onChange={(event) => answers.set({ ...answers.get(), drafts: new Map(answers.get().drafts).set(ask.id, event.target.value) })} />
      <button type="submit" className="btn primary" {...SEND_KEY} aria-disabled={pending ? "true" : undefined} aria-busy={pending?.id === ask.id ? "true" : undefined}>{pending?.id === ask.id ? "Sending…" : <>Send<SendKbd /></>}</button></form>
  );
});

const MORE = { className: "ghost iconbtn", "aria-label": "More" };

// The dock's acts after the answer, on its one row: Write an answer and Later, then the rest behind
// More. On a phone all of them are behind More. R opens the diff, whose link stays out of sight.
const DockMore = memo(function DockMore({ item, ask, order, title, writing, setWriting, phone, revision }) {
  const { failed } = useStore(session);
  const notice = useStore(deck).notices.get(cardKey(item));
  const snoozable = ask ? Boolean(snoozeShortcut(ask, now())) : putsOff(item);
  const key = cardKey(item);
  const own = ask ? (ask.task != null && !runnerOf(ask) ? ask.task : null) : item.task ?? null;
  const task = useTask(own, { enabled: own != null }).data;
  const open = ask && ask.state === "open";
  const write = open && !heldOf(ask) && !writing ? () => setWriting(true) : null;
  const putsLater = snoozable ? () => later(item, ask, order, title) : null;
  // Seen is a button in a stopped task's dock and sits in More for an ask, where A still presses it.
  const seen = seeable(item) && open !== false ? () => see(item, order, title) : null;
  const seenButton = seen && item.priority === "alarm";
  // Hand to the lead, H, for an ask of this runner whose lead takes it now; a handed ask can be taken back until the lead answers.
  const mine = open && !runnerOf(ask);
  const hands = mine && item.lead && !item.lead_refusal && !ask.routed_to && !item.pending_handover ? () => handOver(item, ask, order, title) : null;
  const backs = mine && ask.routed_to ? () => takeBack(item, ask) : null;
  const run = (act) => () => { if (!failed) act(); };
  const ghost = (label, act, extra = {}) => <button type="button" className="ghost" aria-disabled={failed ? "true" : "false"} onClick={run(act)} {...extra}>{label}</button>;
  const cancels = stoppedKind(item) && actsOf(item.kind).includes("cancel");
  const review = reviewable(task) ? reviewHref(task.id) : null;
  const items = [
    phone && write ? <MenuItem key="write" onClick={run(write)}>Write an answer</MenuItem> : null,
    phone && putsLater ? <MenuItem key="later" onClick={run(putsLater)}>Later, back in 1 h</MenuItem> : null,
    phone && hands ? <MenuItem key="hand" onClick={run(hands)}>{`Hand to ${item.lead}`}</MenuItem> : null,
    phone && backs ? <MenuItem key="back" onClick={run(backs)}>{`Take back from ${ask.routed_to}`}</MenuItem> : null,
    seen && !seenButton ? <MenuItem key="seen" onClick={run(seen)}>Seen, stop repeating</MenuItem> : null,
    review ? <MenuLink key="review" href={review}>Review the diff</MenuLink> : null,
    item.kind === "memories" ? <MenuLink key="memories" href="/menu/memories">Review the memories</MenuLink> : null,
    open && snoozable ? <MenuItem key="snooze" onClick={() => snooze(ask, { tomorrow: 9 }).then((done) => done && putOff(key, order, `Snoozed: ${title} is back tomorrow at 09:00.`))}>Snooze until tomorrow 09:00</MenuItem> : null,
    open && dismissable(ask) && !runnerOf(ask) ? <MenuItem key="dismiss" onClick={() => dismiss(ask).then((done) => done && moveOn(key, order))}>Dismiss</MenuItem> : null,
    cancels ? <MenuItem key="cancel" onClick={run(() => pressTask(item.task, "cancel", { revision }))}>{ACTS.cancel}</MenuItem> : null,
    open ? <MenuLink key="ask" href={`/asks/${encodeURIComponent(ask.id)}`}>{`Open ask ${ask.id}: its history and a note`}</MenuLink> : null,
  ].filter(Boolean);
  return (
    <>
      <span className="cmore">
        {!phone && write ? ghost("Write an answer", write) : null}
        {seenButton ? ghost(<><Icon name="eye" size="s15" />Seen{phone ? null : <kbd>A</kbd>}</>, seen, { "data-action": "seen", title: "Seen: it stays, stops repeating, and sorts under what no one saw (A)", "aria-keyshortcuts": "A" }) : null}
        {!phone && putsLater ? ghost("Later", putsLater, { "data-action": "later", "aria-label": "Later, back in 1 h", "aria-keyshortcuts": "L" }) : null}
        {!phone && hands ? ghost(<>{`Hand to ${item.lead}`}<kbd>H</kbd></>, hands, { "data-action": "handover", title: `Hand to ${item.lead}: it answers in your place, and yours still wins until it does (H)`, "aria-keyshortcuts": "H" }) : null}
        {!phone && backs ? ghost(`Take back from ${ask.routed_to}`, backs, { "data-action": "take-back" }) : null}
        {phone && hands ? <button type="button" hidden data-action="handover" aria-keyshortcuts="H" onClick={run(hands)}>Hand over</button> : null}
        {review ? <a hidden data-action="review" aria-keyshortcuts="R" href={review}>Review the diff</a> : null}
        {items.length ? <PopMenu trigger={MORE} label={<Icon name="more" size="s20" />} side="top" align="end">{items}</PopMenu> : null}
        {seen && !seenButton ? <button type="button" hidden data-action="seen" aria-keyshortcuts="A" onClick={run(seen)}>Seen</button> : null}
      </span>
      {notice ? <p className="note acts-note" role="status">{notice}</p> : null}
    </>
  );
});

/** A stopped task's acts in the dock: Resume, or Revive, as a button; Cancel task waits behind More until it is armed there. */
const StoppedActs = memo(function StoppedActs({ item, revision }) {
  const { armed } = useStore(acts);
  const cancelling = armed?.task === item.task && armed.act === "cancel";
  return <TaskActs task={item.task} state={item.kind} only={actsOf(item.kind).filter((act) => act !== "cancel" || cancelling)} revision={revision} prefix="card-" />;
});

// An ask that left the list: what became of it, and the turn after it.
const GoneWords = ({ item, ask, tasks }) => {
  if (ask?.state === "answered") return <><b>{`Answered: ${ask.answer}.`}</b>{` ${answeredBy(ask.answered_by) ? `By ${answeredBy(ask.answered_by)}` : "Answered"} ${ask.answered_at ? ago(ask.answered_at) : ""}.`}</>;
  if (ask?.state === "withdrawn") return <b>{`Withdrawn${ask.withdrawn_why ? `: ${ask.withdrawn_why}` : ""}.`}</b>;
  return <>{`This turn left the Desk${item ? `: ${turnTitle(item, ask, tasks)}` : ""}.`}</>;
};

// The headings of the turn's text, so the rail lists them and a press scrolls to each.
function useOutline(text, key) {
  const [heads, setHeads] = useState([]);
  useLayoutEffect(() => {
    const node = text.current;
    if (!node) return undefined;
    const read = () => {
      const found = [...node.querySelectorAll(":scope :is(h2, h3, h4):not(#card-q)")].filter((head) => head.textContent.trim());
      found.forEach((head, at) => { head.id ||= `outline-${at}`; });
      setHeads((before) => {
        const next = found.map((head) => ({ id: head.id, text: head.textContent.trim() }));
        return JSON.stringify(before) === JSON.stringify(next) ? before : next;
      });
    };
    read();
    const watch = new MutationObserver(read);
    watch.observe(node, { childList: true, subtree: true });
    return () => watch.disconnect();
  }, [text, key]);
  return heads;
}

// The rail beside the text, from 870 px of reader: its outline, the facts, and the links the agent attached.
const Rail = memo(function Rail({ item, ask, heads, task }) {
  const go = (id) => document.getElementById(id)?.scrollIntoView({ block: "start" });
  const facts = [item.key ? taskLabel(item.key) : null, item.step ? `at ${item.step}` : null, runnerOf(ask) ? `on ${runnerOf(ask)}` : null, (task?.lane ?? item.lane) ? `lane ${task?.lane ?? item.lane}` : null, task?.workflow ? `workflow ${task.workflow}` : null].filter(Boolean);
  const links = ask?.links ?? [];
  return (
    <aside className="rail" aria-label="On this turn">
      {heads.length ? <><h3>On this turn</h3><ul>{heads.map((head) => <li key={head.id}><button type="button" onClick={() => go(head.id)}>{head.text}</button></li>)}</ul></> : null}
      {facts.length ? <><h3>Facts</h3><ul>{facts.map((fact) => <li key={fact}>{fact}</li>)}</ul></> : null}
      {links.length ? <><h3>Attachments</h3><ul>{links.map((link) => <li key={link.url}><a href={link.url} rel="noreferrer" target="_blank">{link.title || link.url}</a></li>)}</ul></> : null}
    </aside>
  );
});

/**
 * One turn in the reader: its bar, its context and title, the agent's words under its name, the
 * facts beside them, and its answer or acts in the dock. `gone` keeps a turn that left drawn.
 */
export const Reader = memo(function Reader({ item, ask, data, order, place, next, gone, phone, list, onList }) {
  useMinute();
  const { desk, tasks } = data;
  const key = cardKey(item);
  const [opened, setWriting] = useState(false);
  // Words given back to the ask, by an Undo, a failed send or a refusal, keep its box open.
  const kept = useStore(answers).writing;
  const writing = opened || (ask != null && kept.has(ask.id));
  // A new turn takes no tap and no key for SHOWN_MS: a double tap's second tap, or a key pressed
  // for the turn before, presses nothing in its dock. The dock takes the early tap itself.
  const takes = useShownGuard(key);
  useTitleFocus();
  const scroll = useKeptScroll(`card ${key}`);
  const text = useRef(null);
  const heads = useOutline(text, key);
  const own = item.task ?? ask?.task ?? null;
  const task = useTask(own, { enabled: own != null && !runnerOf(ask) }).data;
  const agent = agentOf(task, ask?.run ?? null, item.step ?? ask?.step ?? null);
  // Words whose agent is unknown, such as an outside asker's, keep their heading.
  // The face the Work floor gives this agent: the factory's agents share out the 12 faces first.
  const flows = useFlows().data;
  const faceOf = useMemo(() => faces(agentsOf(flows).values()), [flows]);
  const by = agent ? <Byline agent={agent} face={faceOf.get(agent) ?? faceIndex(agent)} machine={runnerOf(ask) ?? task?.runner ?? data.queue?.runner ?? null} /> : null;
  const kind = turnKind(item, ask);
  const guard = (event) => {
    if (takes(event)) return;
    event.preventDefault();
    event.stopPropagation();
  };
  const moved = () => moveOn(key, order);
  const answered = (answeredAsk) => {
    tried.delete(String(answeredAsk.id));
    moved();
  };
  // Words being written stay to copy once the ask is answered elsewhere.
  const draft = useStore(answers).drafts.get(ask?.id)?.trim();
  const repo = ask?.repo || taskRepo(tasks, item.task);
  const title = turnTitle(item, ask, tasks);
  // A plan with a chart or a wide table takes the reader's full width; any other text stops at 680 px.
  const wide = Boolean(ask?.approves_plan || ask?.plan_file);
  // One row: the list on a phone, the answer or the act, then the other acts.
  const lead = onList ? <button type="button" className="ghost listbtn" data-action="list-open" aria-haspopup="dialog" onClick={onList}><Icon name="tasks" size="s20" /><span>All</span></button> : null;
  const tail = <DockMore item={item} ask={ask} order={order} title={title} writing={writing} setWriting={setWriting} phone={phone} revision={desk.revision} />;
  const dock = gone ? <><p className="gone"><span><GoneWords item={item} ask={ask} tasks={tasks} /></span>{next ? <a className="btn primary" href={cardHref(cardKey(next))}>Next turn</a> : null}</p>
    {draft ? <div className="keptdraft"><label htmlFor="deck-kept">Your words were not sent. Copy them from here:</label><textarea id="deck-kept" readOnly rows="3" value={draft} /></div> : null}</>
    : ask ? <><AskDock ask={ask} fit lead={lead} tail={tail} onSend={(sent) => tried.set(String(sent.id), sent)} onAnswered={answered} />
      {writing ? <WriteForm ask={ask} opened={opened} onSent={moved} /> : null}</>
      : <div className="drow">{lead}{stoppedKind(item) ? <StoppedActs item={item} revision={desk.revision} /> : itemActs(item, desk.revision, "card-", moved)}<span className="drowgap" />{tail}</div>;
  return (
    <article className="card" aria-labelledby="card-q">
      <Bar item={item} ask={ask} at={place.at} count={place.count} previous={place.previous} next={place.next} list={list} phone={phone} />
      <div className="scroll" data-sections ref={scroll}>
        <div className={`reading${wide ? " wide" : ""}`}>
          <div className="rtext" ref={text}>
            <Context item={item} ask={ask} kind={kind} at={place.at} count={place.count} />
            {/* A long title is cut in its row and whole here. */}
            <h2 className="q" id="card-q" tabIndex={-1}>{item.kind === "todo" ? <TodoText item={item} /> : <Linked text={title} repo={repo} />}</h2>
            {ask ? <AskPanel ask={ask} by={by} sure={gone ? null : <ConfidenceLine ask={ask} item={item} agent={agent} />} /> : <ItemBody item={item} tasks={tasks} title={title} by={by} />}
            <SeenLine item={item} />
            {next && !gone ? <p className="then"><span>Then</span><KindIcon kind={turnKind(next, next.kind === "ask" ? data.listing?.asks?.find((each) => String(each.id) === String(next.id)) : null)} /><span>{turnTitle(next, null, tasks)}</span></p> : null}
          </div>
          <Rail item={item} ask={ask} heads={heads} task={task} />
        </div>
      </div>
      <div className="tdock" onClickCapture={guard} onMouseDownCapture={guard}>{dock}{ask && !gone ? (ask.options?.length ? <AskNotice id={ask.id} /> : <HeldAnswer ask={ask} />) : null}</div>
    </article>
  );
});
