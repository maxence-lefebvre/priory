// An abbot's Talk (DESIGN.md, Abbot panel): its conversation with the person as the task's thread
// draws it, one rail, oldest first, and the dock under the thumb that answers the open asks the
// head shows, over the message box.
import { memo, useEffect, useLayoutEffect, useRef } from "react";
import { useQuery } from "@tanstack/react-query";
import { Face } from "../components/Face.jsx";
import { Icon } from "../components/Icon.jsx";
import { Mark } from "../components/Mark.jsx";
import { Markdown } from "../components/Md.jsx";
import { Linked } from "../components/Text.jsx";
import { Entry } from "../components/Thread.jsx";
import { SEND_KEY, SendKbd, sendKey } from "../components/SendKey.jsx";
import { useAsks, usePageReads, useStore } from "../hooks/useData.js";
import { useMinute, useShort } from "../hooks/useScreen.js";
import { useJournalEntries } from "../hooks/useJournals.js";
import { conversation, entersSend, reportCards, withCards } from "../abbots.js";
import { abbotReports } from "../reads/abbots.js";
import { askHeading, cardOptions, heldOf } from "../asks.js";
import { chat, draftTo, retry, sendTo } from "../chat.js";
import { CardOptions } from "./Asks.jsx";
import { DockFor, useDocked } from "./TaskPage.jsx";

/**
 * The exchange from its journal's `said` and `heard` entries, its open items and this page's sends,
 * with a card for each report one of its wakes wrote, from the reports list its page reads.
 */
export function useThread(id, panel, wanted) {
  const said = useJournalEntries(`abbot-${id}`, "said", wanted);
  const heard = useJournalEntries(`abbot-${id}`, "heard", wanted);
  const wrote = (panel?.wakes ?? []).some((wake) => wake.report != null);
  const reports = useQuery({ ...abbotReports(id), enabled: usePageReads() && Boolean(wanted) && wrote }).data;
  const now = useMinute() * 60000;
  const sent = useStore(chat).sent.get(id);
  const entries = (read) => read.data?.pages[0]?.entries ?? [];
  const talk = panel ? conversation(panel, entries(said), entries(heard), sent) : [];
  const messages = panel && reports ? withCards(talk, reportCards(panel, reports, now)) : talk;
  // A read the page does not run yet stays pending without loading: only a running one holds the draw.
  return { messages, loading: (said.isLoading || heard.isLoading) && !messages.length };
}

/** Announces a new failed send to the abbot named `away`, while its conversation is out of view. */
export function useNotSent(failures, away) {
  const seen = useRef(failures);
  useEffect(() => {
    if (failures > seen.current && away) document.getElementById("announce").textContent = `Your message to ${away} was not sent. Talk keeps it for Retry.`;
    seen.current = failures;
  }, [failures, away]);
}

// The asks listing's row for a desk item that is an open ask, which carries its options as a list.
const askOf = (asks, item) => (item.kind === "ask" ? asks.find((ask) => String(ask.id) === String(item.id)) : undefined);

/** The open asks of `messages` that the dock answers, as the asks listing's rows. */
function useOpen(messages) {
  const asks = useAsks().data?.asks ?? [];
  return messages.flatMap((message) => (message.open ? [askOf(asks, message.item)].filter(Boolean) : []));
}

/** The thread, then the dock with the message box unless `dock` is false, as beside a report, whose dock is its own. */
export const Conversation = memo(function Conversation({ panel, thread, target, dockTo, folded, headed = false, dock = true }) {
  const { messages, loading } = thread;
  const scroll = useRef(null);
  const atEnd = useRef(true);
  const newest = messages.at(-1)?.id;
  // The newest message stays in view, unless the person scrolled up to read older ones, also as the
  // dock above the message box or a long message grows.
  useLayoutEffect(() => {
    const box = scroll.current;
    const pin = () => {
      if (atEnd.current) box.scrollTop = box.scrollHeight;
    };
    pin();
    const follow = new ResizeObserver(pin);
    for (const each of [box, box.firstElementChild]) if (each) follow.observe(each);
    return () => follow.disconnect();
  }, [newest, messages.length]);
  const onScroll = (event) => {
    const box = event.currentTarget;
    atEnd.current = box.scrollHeight - box.scrollTop - box.clientHeight < 48;
  };
  const open = useOpen(messages);
  // The head holds its open asks, above the views, so the thread says each of them once there.
  const said = messages.filter((message) => !message.open);
  return (
    <>
      <div className="scroll atalk-scroll" ref={scroll} onScroll={onScroll}>
        {loading ? null : said.length ? (
          <ol className="th" aria-label={`Conversation with ${panel.name}`}>
            {said.map((message) => message.card ? <ReportCard key={message.id} panel={panel} message={message} />
              : message.mine ? <Mine key={message.id} abbot={panel.id} message={message} />
                : <Said key={message.id} panel={panel} message={message} />)}
          </ol>
        ) : <p className="empty">{`${panel.name} has said nothing yet. Write below to start.`}</p>}
      </div>
      {dock ? <AbbotDock panel={panel} open={open} target={target} dockTo={dockTo} folded={folded} headed={headed} /> : null}
    </>
  );
});

/** The dock under a report whose talk sits beside it: one message box for both, and the open asks. */
export const TalkDock = memo(function TalkDock({ panel, thread, target, dockTo }) {
  return <AbbotDock panel={panel} open={useOpen(thread.messages)} target={target} dockTo={dockTo} folded={false} />;
});

const TaskLink = ({ task }) => (task ? <>{", "}<a href={`/tasks/${task}`}>{`task ${task}`}</a></> : null);

// What the abbot said, under its face and name.
const Said = memo(function Said({ panel, message }) {
  const face = <Face name={panel.name} path={panel.avatar} size="s" />;
  return <Entry id={`m-${message.id}`} kind="said" mark={face} who={<><b>{panel.name}</b><TaskLink task={message.task} /></>} time={message.at}><div className="bub"><Markdown text={message.text} /></div></Entry>;
});

// A report one of its wakes wrote: what woke it and when, the headline, one line, its open picks, and one way in.
const ReportCard = memo(function ReportCard({ panel, message }) {
  const { card } = message;
  const title = `report-${card.task}-title`;
  return (
    <li className="acard" id={`m-${message.id}`}>
      <article aria-labelledby={title}>
        <p className="acard-by"><Face name={panel.name} path={panel.avatar} size="s" /><b>{card.woke ? <span className="mono">{card.woke}</span> : "Your message"}</b><span>{card.when}{card.runner ? `, on ${card.runner}` : ""}</span></p>
        <h2 id={title}>{card.headline}</h2>
        {card.line ? <p className="acard-line">{card.line}</p> : null}
        <p className="acard-foot">{card.picks ? <span className="picks">{card.picks}</span> : null}<a href={`/abbots/${encodeURIComponent(panel.id)}?report=${encodeURIComponent(card.task)}`} aria-describedby={title}>Open report</a></p>
      </article>
    </li>
  );
});

const MARKS = { sending: "Sending", sent: "Sent, waiting for the factory to read it" };

// The person's own message: confirmed once its journal holds it, else marked, with a retry on a failure.
// It shows as typed, since GFM would read `__init__.py` or `a *b* c` as emphasis.
const Mine = memo(function Mine({ abbot, message }) {
  const failed = message.state === "failed";
  const who = failed ? <span className="t-danger" role="alert">{`Not sent: ${message.error}. Your text is kept.`}</span>
    : message.state ? <span className="pending"><Icon name="clock" size="s15" />{MARKS[message.state]}</span>
      : <>You<TaskLink task={message.task} /></>;
  return (
    <Entry id={`m-${message.id}`} kind={`me${failed ? " failed" : ""}`} mark={<Mark kind="you" label="You" />} who={who} time={message.state ? null : message.at}>
      <p className="said"><span className="ans typed"><Linked text={message.text} /></span></p>
      {failed ? <button type="button" className="btn secondary" onClick={() => retry(abbot, message.key)}>Retry</button> : null}
    </Entry>
  );
});

// The open turn, docked as on a task's page: the open ask's options, held 5 s with Undo for a normal
// answer, then the message box. It names the ask as the task's dock does. `folded` shows the options
// as one line that names the ask.
export const AbbotDock = memo(function AbbotDock({ panel, open, target, dockTo, folded, headed = false }) {
  const { ask, named } = useDocked(open, target);
  // The head names the ask it answers and the others; a short screen leaves them to the dock.
  const short = useShort();
  const dock = useRef(null);
  const fold = folded && ask && cardOptions(ask) && !heldOf(ask);
  return (
    <div className="tdock" tabIndex={-1} ref={dock}>
      {ask && !headed && (named || short) && !fold ? <DockFor ask={ask} open={open} to={dockTo} /> : null}
      {!ask ? null : fold ? <Fold ask={ask} dock={dock} /> : cardOptions(ask) ? <CardOptions ask={ask} named={named} label={`Options for ${askHeading(ask)}`} />
        : <a className="btn primary" href={`/asks/${encodeURIComponent(ask.id)}`}>{`Answer: ${askHeading(ask)}`}</a>}
      <Composer panel={panel} />
    </div>
  );
});

// The folded options. A press keeps the focus in the box, so nothing moves under the finger; the tap
// then closes the keyboard and focuses the first option, which the options' own guard holds off a
// moment, so the tap that opens them answers nothing.
const Fold = ({ ask, dock }) => (
  <button type="button" className="afold" aria-expanded="false" onPointerDown={(event) => event.preventDefault()}
    onClick={() => {
      document.activeElement?.blur();
      globalThis.requestAnimationFrame?.(() => dock.current?.querySelector("[data-answer]")?.focus({ preventScroll: true }));
    }}><span>Answer <b>{askHeading(ask)}</b></span><Icon name="chevron-down" size="s15" /></button>
);

// A touch screen reports a coarse pointer; a desktop that reports neither still sends on Enter.
const fine = () => typeof matchMedia !== "function" || !matchMedia("(pointer: coarse)").matches;

// The message box at the foot. Enter sends with a mouse and keyboard; on a touch screen it adds a
// line and Send sends. The draft is kept per abbot while the page changes.
const Composer = memo(function Composer({ panel }) {
  const text = useStore(chat).drafts.get(panel.id) ?? "";
  // The box keeps the focus after a press of Send, so the next message needs no click: the button goes disabled.
  const send = (event) => {
    event.preventDefault();
    sendTo(panel.id);
    event.currentTarget.querySelector("textarea")?.focus();
  };
  const onKeyDown = (event) => {
    if (sendKey(event) || !entersSend(event, fine())) return;
    event.preventDefault();
    sendTo(panel.id);
  };
  return (
    <form className="writeform say" onSubmit={send}>
      <label className="sr" htmlFor="abbot-say">{`Message ${panel.name}`}</label>
      <textarea id="abbot-say" name="text" rows="2" placeholder={`Message ${panel.name}`} enterKeyHint="enter" value={text}
        onChange={(event) => draftTo(panel.id, event.target.value)} onKeyDown={onKeyDown} />
      <button type="submit" className="btn primary" {...SEND_KEY} aria-disabled={text.trim() ? undefined : "true"}>Send<SendKbd /></button>
    </form>
  );
});
