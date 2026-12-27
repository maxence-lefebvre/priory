// The Desk's reader (DESIGN.md, Desk): one turn at a time under a bar with its place, its text at
// most 680 px wide with its facts beside it, and its answer in the dock at its foot.
import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { answeredBy, dismissable, heldOf, runnerOf, seenAgo, snoozeShortcut } from "../asks.js";
import { agentOf, batchParts, cardHref, cardKey, commentWords, noteView, stoppedView, taskRepo } from "../desk.js";
import { role } from "../icons.js";
import { session } from "../session.js";
import { reviewHref, reviewable } from "../review.js";
import { taskLabel } from "../tasks.js";
import { age, ago } from "../times.js";
import { Face } from "../components/Face.jsx";
import { Icon, Tile } from "../components/Icon.jsx";
import { Markdown } from "../components/Md.jsx";
import { MenuItem, MenuLink, PopMenu } from "../components/PopMenu.jsx";
import { Linked, Time } from "../components/Text.jsx";
import { useStore, useTask } from "../hooks/useData.js";
import { useKeptScroll } from "../hooks/useKeptScroll.js";
import { useMinute } from "../hooks/useScreen.js";
import { AskDock, AskNotice, AskPanel, HeldAnswer, answers, dismiss, snooze, useShownGuard, writeAnswer } from "./Asks.jsx";
import { deck, later, moveOn, putOff, putsOff, tried, useTitleFocus } from "./deck.js";
import { TodoText, itemActs, itemTile, stoppedKind, turnTitle } from "./DeskActs.jsx";
import { UnroutedRows } from "./Inbox.jsx";

// The time a draw compares snoozes with; useMinute draws the reader again each minute.
const now = () => Date.now();

// The reader's bar: the turn's key and its task, its place in the list, and a step back or on.
const Bar = memo(function Bar({ item, ask, at, count, previous, next, list, phone }) {
  const own = ask ? (ask.task != null && !runnerOf(ask) ? ask.task : null) : item.task ?? null;
  const href = (to) => `${cardHref(cardKey(to))}${list && list !== "all" ? `&list=${list}` : ""}`;
  const link = (to, label, name) => (to ? <a className="iconbtn" href={href(to)} aria-label={label} title={label}><Icon name={name} size="s20" /></a> : <span className="iconbtn" role="link" aria-disabled="true" aria-label={label}><Icon name={name} size="s20" /></span>);
  const key = item.key ? taskLabel(item.key) : null;
  const opens = own != null ? `/tasks/${own}${ask ? `#ask-${ask.id}` : ""}` : item.kind === "batch" ? `/batches/${item.id}` : ask ? `/asks/${encodeURIComponent(ask.id)}` : null;
  return (
    <div className="rbar">
      {phone ? <h1 className="sr">Your turn</h1> : null}
      {opens ? <a className="rkey" data-action="open-task" aria-keyshortcuts="T" href={opens}>{key ? <span className="mono">{key}</span> : null}<Icon name="chevron-right" size="s15" /><span>{own != null ? "Task" : item.kind === "batch" ? "Batch" : "Ask"}</span></a> : key ? <span className="rkey mono">{key}</span> : <span className="rkey" />}
      <span className="pos num">{at >= 0 ? `${at + 1} of ${count}` : null}</span>
      {link(previous, "Previous turn (K)", "chevron-up")}{link(next, "Next turn (J)", "chevron-down")}
    </div>
  );
});

// What the turn is and how long it waits, in Priory's words: its state, step, runner, whether that runner is away, lane and age.
const Context = ({ item, ask }) => {
  const away = ask?.state === "open" ? seenAgo(ask, now(), age) : null;
  return <p className="ctx"><Tile state={itemTile(item)} size="sm" />{item.step ? <span>{item.step}</span> : null}{runnerOf(ask) ? <span className={away ? "t-warn" : undefined}>{`on ${runnerOf(ask)}${away ? `, ${away}` : ""}`}</span> : null}{item.lane ? <span>{item.lane}</span> : null}{item.since ? <span>waits <Time iso={item.since} /></span> : null}{ask?.revision > 1 ? <span>{`revision ${ask.revision}`}</span> : null}</p>;
};

/** The agent whose words follow, by its face and name: agent text never reads as Priory's own. */
const Byline = ({ agent, step }) => (agent ? <p className="by"><Face name={agent} size="sm" /><b>{agent}</b><span>{step ? `Agent at ${step}` : "Agent"}</span></p> : null);

// A stopped task: why it stopped, when, the last lines it left or its last result, and what its act does.
const StoppedBody = memo(function StoppedBody({ item, tasks, repo, title, agent }) {
  const reason = tasks.find((each) => each.id === item.task)?.reason ?? item.what;
  const view = stoppedView(useTask(item.task).data, item.kind);
  return (
    <>
      {reason === title ? null : <p className="dline t-danger"><Linked text={reason} repo={repo} /></p>}
      <p className="dline t2">{`${item.kind === "blocked" ? "Blocked" : "Failed"} `}<Time iso={item.since} text={ago(item.since)} />{item.step ? ` at ${item.step}.` : "."}</p>
      {view.tail ? <figure className="tailfig"><figcaption>{`The last lines of ${view.tailOf}`}</figcaption><pre className="tail">{view.tail}</pre></figure> : null}
      {view.result ? <figure className="tailfig"><figcaption>Its last result</figcaption><Byline agent={agent} step={item.step} /><div className="note-body"><Markdown text={view.result} repo={repo} /></div></figure> : null}
      <p className="fact"><Icon name="rotate-ccw" size="s15" /><span>{view.act}</span></p>
    </>
  );
});

// What a turn that is not an ask rests on, under its title, each thing once.
const ItemBody = memo(function ItemBody({ item, tasks, title, agent }) {
  const repo = taskRepo(tasks, item.task);
  if (item.kind === "report") return <div className="note-body"><Markdown text={noteView(item).text} repo={repo} /></div>;
  if (item.kind === "unrouted") return <UnroutedRows />;
  if (item.kind === "comment") {
    const words = commentWords(item.what);
    return <>{words.line ? <p className="dline">{words.line}{words.url ? <>{" "}<a href={words.url}>Open the comment</a></> : null}</p> : null}<UnroutedRows task={item.task} /></>;
  }
  if (stoppedKind(item)) return <StoppedBody item={item} tasks={tasks} repo={repo} title={title} agent={agent} />;
  if (item.kind === "memories") return <><p className="dline">{(item.candidates || []).map((candidate) => candidate.name).join(", ")}</p><p className="dline">Accept or drop each before other tasks get it.</p></>;
  const { line, next } = item.kind === "batch" ? batchParts(item.what) : { line: item.what, next: null };
  const why = item.turn?.why && ![item.what, title].includes(item.turn.why) ? item.turn.why : null;
  return <>{line === title ? null : <p className={`dline t-${role(itemTile(item))}`}><Linked text={line} repo={repo} /></p>}{next ? <p className="dline"><Linked text={next} repo={repo} /></p> : null}{why ? <p className="dline">{why}</p> : null}</>;
});

// The written answer: its draft stays with the ask, in the reader or on the ask's page.
const WriteForm = memo(function WriteForm({ ask, onSent }) {
  const { drafts, pending } = useStore(answers);
  const field = useRef(null);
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
    input.focus({ preventScroll: true });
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
      tried.delete(String(ask.id));
      onSent();
    });
  };
  return (
    <form className="writeform" onSubmit={submit}><label className="sr" htmlFor="deck-draft">Your answer</label>
      <textarea id="deck-draft" ref={field} rows="3" value={draft} onChange={(event) => answers.set({ ...answers.get(), drafts: new Map(answers.get().drafts).set(ask.id, event.target.value) })} />
      <button type="submit" className="btn primary" aria-disabled={pending ? "true" : undefined} aria-busy={pending?.id === ask.id ? "true" : undefined}>{pending?.id === ask.id ? "Sending…" : "Send"}</button></form>
  );
});

const MORE = { className: "ghost iconbtn", "aria-label": "More" };

// The dock's second row: the list on a phone, write an answer, Later, Review the diff, and More.
const DockMore = memo(function DockMore({ item, ask, order, title, writing, setWriting, onList }) {
  const { failed } = useStore(session);
  const notice = useStore(deck).notices.get(cardKey(item));
  const snoozable = ask ? Boolean(snoozeShortcut(ask, now())) : putsOff(item);
  const key = cardKey(item);
  const own = ask ? (ask.task != null && !runnerOf(ask) ? ask.task : null) : item.task ?? null;
  const task = useTask(own, { enabled: own != null }).data;
  const ghost = (label, run, extra = {}) => <button type="button" className="ghost" aria-disabled={failed ? "true" : "false"} onClick={() => { if (!failed) run(); }} {...extra}>{label}</button>;
  return (
    <>
      <div className="cmore">
        {onList ? <button type="button" className="ghost listbtn" data-action="list-open" aria-haspopup="dialog" onClick={onList}><Icon name="desk" size="s20" /><span>All</span></button> : null}
        {ask && ask.state === "open" && !heldOf(ask) && !writing ? ghost("Write an answer", () => setWriting(true)) : null}
        {snoozable ? ghost("Later", () => later(item, ask, order, title), { "data-action": "later", "aria-label": "Later, back in 1 h", "aria-keyshortcuts": "L" }) : null}
        {reviewable(task) ? <a className="ghost" data-action="review" aria-keyshortcuts="R" href={reviewHref(task.id)}>Review the diff</a> : null}
        {item.kind === "memories" ? <a className="ghost" href="/menu/memories">Review</a> : null}
        {ask && ask.state === "open" ? <PopMenu trigger={MORE} label={<Icon name="more" size="s20" />} side="top" align="end">
          {snoozable ? <MenuItem onClick={() => snooze(ask, { tomorrow: 9 }).then((done) => done && putOff(key, order, `Snoozed: ${title} is back tomorrow at 09:00.`))}>Snooze until tomorrow 09:00</MenuItem> : null}
          {dismissable(ask) && !runnerOf(ask) ? <MenuItem onClick={() => dismiss(ask).then((done) => done && moveOn(key, order))}>Dismiss</MenuItem> : null}
          <MenuLink href={`/asks/${encodeURIComponent(ask.id)}`}>{`Open ask ${ask.id}: its history and a note`}</MenuLink></PopMenu> : null}
      </div>
      {notice ? <p className="note acts-note" role="status">{notice}</p> : null}
    </>
  );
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
  const [writing, setWriting] = useState(false);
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
  const dock = gone ? <><p className="gone"><span><GoneWords item={item} ask={ask} tasks={tasks} /></span>{next ? <a className="btn primary" href={cardHref(cardKey(next))}>Next turn</a> : null}</p>
    {draft ? <div className="keptdraft"><label htmlFor="deck-kept">Your words were not sent. Copy them from here:</label><textarea id="deck-kept" readOnly rows="3" value={draft} /></div> : null}</>
    : ask ? <><AskDock ask={ask} fit onSend={(sent) => tried.set(String(sent.id), sent)} onAnswered={answered} />
      {writing ? <WriteForm ask={ask} onSent={moved} /> : null}</>
      : itemActs(item, desk.revision, "card-", moved);
  return (
    <article className="card" aria-labelledby="card-q">
      <Bar item={item} ask={ask} at={place.at} count={place.count} previous={place.previous} next={place.next} list={list} phone={phone} />
      <div className="scroll" data-sections ref={scroll}>
        <div className={`reading${wide ? " wide" : ""}`}>
          <div className="rtext" ref={text}>
            <Context item={item} ask={ask} />
            {/* A long title is cut in its row and whole here. */}
            <h2 className="q" id="card-q" tabIndex={-1}>{item.kind === "todo" ? <TodoText item={item} /> : <Linked text={title} repo={repo} />}</h2>
            {ask ? <><Byline agent={agent} step={ask.step} /><AskPanel ask={ask} /></> : <ItemBody item={item} tasks={tasks} title={title} agent={agent} />}
            {next && !gone ? <p className="then"><span>Then</span><Tile state={itemTile(next)} size="sm" /><span>{turnTitle(next, null, tasks)}</span></p> : null}
          </div>
          <Rail item={item} ask={ask} heads={heads} task={task} />
        </div>
      </div>
      <div className="tdock" onClickCapture={guard} onMouseDownCapture={guard}>{dock}{ask && !gone ? (ask.options?.length ? <AskNotice id={ask.id} /> : <HeldAnswer ask={ask} />) : null}{gone ? null : <DockMore item={item} ask={ask} order={order} title={title} writing={writing} setWriting={setWriting} onList={onList} />}</div>
    </article>
  );
});
