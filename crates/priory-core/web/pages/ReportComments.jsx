// Comment mode on a report (DESIGN.md, Reports, Comment mode): the toolbar's Comment button, the
// band, each row's draft, the drafts list, the bar that sends them together, and the leave sheet.
import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { HOLD_MS, commentWords, draftWords, holdWords } from "../reportdrafts.js";
import { Countdown } from "../components/Countdown.jsx";
import { Icon } from "../components/Icon.jsx";
import { SendKbd } from "../components/SendKey.jsx";
import { useStore } from "../hooks/useData.js";
import { cancelBox, closeSheet, commenting, discard, enter, keepAll, leave, removeDraft, saveDraft, send, showList, type, undo, write } from "./commenting.js";

// An id no other control's parts can spell, so focus finds the same button after a refresh.
export const focusId = (...parts) => encodeURIComponent(JSON.stringify(parts));
const partOf = (row) => document.getElementById(focusId("part", row));

const motion = () => (matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth");

// What the keys need of the report on screen: whether it takes comments, and what a send carries.
let reader = null;

/** Registers the reader on screen with the keys, while it shows a report. */
export function useReaderKeys(now) {
  const latest = useRef(now);
  useLayoutEffect(() => {
    latest.current = now;
  });
  useEffect(() => {
    const mine = { get: () => latest.current };
    reader = mine;
    return () => {
      if (reader === mine) reader = null;
    };
  }, []);
  const { mode } = useStore(commenting);
  // Ctrl Enter outside a box sends every draft, as the bar's Send does.
  useEffect(() => {
    if (!mode) return undefined;
    const sendAll = (event) => {
      if (event.key !== "Enter" || !(event.ctrlKey || event.metaKey) || event.target.closest?.("input, textarea, dialog")) return;
      event.preventDefault();
      if (!latest.current.closed && !latest.current.offline) send(latest.current.report);
    };
    document.addEventListener("keydown", sendAll);
    return () => document.removeEventListener("keydown", sendAll);
  }, [mode]);
}

/** C turns comment mode on and off, J and K move between rows in it, Esc leaves it, and Z undoes a held send. */
export function commentKey(event) {
  const now = reader?.get();
  if (!now) return false;
  const state = commenting.get();
  if ((event.key === "z" || event.key === "Z") && state.hold) return undo();
  if (now.closed) return false;
  if (event.key === "c" || event.key === "C") {
    if (state.hold || state.sending) return true;
    if (state.mode) leave();
    else enter();
    return true;
  }
  if (!state.mode) return false;
  if (event.key === "Escape") {
    leave();
    return true;
  }
  if (event.key !== "j" && event.key !== "k") return false;
  const parts = [...document.querySelectorAll(".report .rpart")];
  const at = parts.indexOf(document.activeElement);
  const next = parts[event.key === "j" ? Math.min(parts.length - 1, at + 1) : Math.max(0, at - 1)];
  next?.focus({ preventScroll: true });
  next?.scrollIntoView({ block: "nearest", behavior: motion() });
  return true;
}

/** The toolbar's Comment button, "Commenting" with the count while the mode is on, or "Comments closed". */
export const CommentButton = memo(function CommentButton({ closed }) {
  const { mode, drafts, hold, sending } = useStore(commenting);
  if (closed) return <span className="rclosed"><Icon name="lock" size="s15" />Comments closed</span>;
  const busy = Boolean(hold || sending);
  return (
    <button type="button" className={mode ? "btn rcmt on" : "btn secondary rcmt"} aria-pressed={mode ? "true" : "false"} aria-keyshortcuts="C" aria-disabled={busy ? "true" : "false"} onClick={() => {
      if (busy) return;
      if (mode) leave();
      else enter();
    }}>
      <Icon name="message-text" size="s15" />{mode ? "Commenting" : "Comment"}
      {drafts.length ? <span className="rcount" aria-label={draftWords(drafts.length)}>{drafts.length}</span> : null}<kbd aria-hidden="true">C</kbd>
    </button>
  );
});

/** The band under the toolbar while the mode is on: who gets the drafts, and Done. */
export const Band = memo(function Band({ to, offline }) {
  const { mode } = useStore(commenting);
  if (!mode) return null;
  return (
    <div className="rband" role="region" aria-label="Comment mode"><Icon name="message-text" size="s20" />
      <p><b>Comment mode.</b>{` Tap a row to write a draft. Your drafts go to ${to} together, and wake it once.`}<small>{`Picks wait until you leave.${offline ? " You are offline: drafts stay on this device." : ""}`}</small></p>
      <button type="button" className="btn secondary" onClick={leave}>Done</button></div>
  );
});

/** After a send: the receiver reads the comments, then has replied, with Next reply to walk them. */
export const LiveBar = memo(function LiveBar({ threads }) {
  const { live } = useStore(commenting);
  const [step, setStep] = useState(0);
  if (!live) return null;
  if (live.runner) return <div className="rlive" role="status"><Icon name="check" size="s15" /><p>{`Sent to ${live.runner}. Your ${commentWords(live.count)} show here once ${live.runner} applies them.`}</p></div>;
  const replied = live.threads.filter((id) => threads.get(id)?.replies.some((reply) => reply.author === "agent"));
  if (!live.threads.length || replied.length < live.threads.length) {
    return <div className="rlive" role="status"><span className="rdot" aria-hidden="true" /><p><b>{`${live.to} is reading your ${commentWords(live.count)}.`}</b> Its replies show in each thread. Picks stay open meanwhile.</p></div>;
  }
  const next = () => {
    const id = replied[step % replied.length];
    setStep(step + 1);
    const thread = document.querySelector(`.report [data-thread="${id}"]`);
    thread?.closest("details")?.setAttribute("open", "");
    thread?.scrollIntoView({ block: "center", behavior: motion() });
    thread?.querySelector("button")?.focus({ preventScroll: true });
  };
  return <div className="rlive" role="status"><Icon name="check" size="s15" /><p><b>{`${live.to} replied to your ${commentWords(live.count)}`}</b>, in their threads.</p><button type="button" className="btn secondary" onClick={next}>Next reply</button></div>;
});

/** A thread the last send started, while the receiver has not replied in it. */
export const Waiting = memo(function Waiting({ thread }) {
  const { live } = useStore(commenting);
  if (!live?.threads.includes(thread.id) || thread.replies.some((reply) => reply.author === "agent")) return null;
  return <p className="rwait"><span className="rdot" aria-hidden="true" />{`${live.to} is working on it`}</p>;
});

/** The notes above the sections: comments closed, a refused send, drafts whose row is gone, drafts kept from an earlier visit. */
export const Notes = memo(function Notes({ closed, rows }) {
  const { drafts, restored, mode, hold, sending, refused } = useStore(commenting);
  const gone = drafts.map((draft, at) => ({ draft, number: at + 1 })).filter(({ draft }) => !rows.has(draft.row));
  return (
    <>
      {closed ? <div className="rnote"><Icon name="lock" size="s15" /><p><b>Comments are closed.</b>{` This report's task is ${closed}, so no agent reads new comments or replies. The report stays readable.`}</p></div> : null}
      {refused ? <div className="rnote warn" role="alert"><Icon name="triangle-alert" size="s15" /><p>{refused.words}</p></div> : null}
      {gone.length ? (
        <div className="rnote warn"><Icon name="triangle-alert" size="s15" /><div><p><b>This report was written again.</b>{gone.length === 1
            ? " The row of 1 draft is gone. It stays a draft, and if you send it, it goes as a comment on the report with its quote."
            : ` The rows of ${gone.length} drafts are gone. They stay drafts, and if you send them, they go as comments on the report with their quotes.`}</p>
          <div className="rgone">{gone.map(({ draft, number }) => <Card key={draft.row} draft={draft} number={number} gone closed={Boolean(closed)} />)}</div></div></div>
      ) : null}
      {drafts.length && !mode && !hold && !sending && !closed ? (
        <div className="rnote"><Icon name="message-text" size="s15" /><p>{restored ? `${draftWords(drafts.length)} from your last visit ${drafts.length === 1 ? "is" : "are"} kept on this device. Nothing was sent.` : `${draftWords(drafts.length)} kept on this device. Nothing was sent.`}
          <span className="racts"><button type="button" className="btn secondary" onClick={enter}>Open comment mode</button></span></p></div>
      ) : null}
    </>
  );
});

/** The overlay that makes a row a button in the mode, and the pin of its draft. */
export const Part = memo(function Part({ row, number }) {
  const { mode, open } = useStore(commenting);
  const pin = number ? <span className="rpin" aria-hidden="true">{number}</span> : null;
  if (!mode || !row.commentable) return pin;
  const label = `Comment on row: ${row.quote}${number ? `. Has draft ${number}` : ""}`;
  return <>{pin}<button type="button" className="rpart" id={focusId("part", row.id)} aria-label={label} aria-expanded={open?.row.id === row.id ? "true" : "false"} onClick={() => write(row)} /></>;
});

const Card = memo(function Card({ draft, number, gone = false, closed = false }) {
  const { hold, sending, refused } = useStore(commenting);
  const busy = Boolean(hold || sending);
  return (
    <div className="rdraft">
      <p className="rwho"><b>{busy ? "Sending" : `Draft ${number}`}</b>{` on ${draft.quote}${gone ? " (no longer in the report)" : ""}`}</p>
      <p className="rsay typed">{draft.text}</p>
      {refused?.row === draft.row && refused.reason ? <p className="warnline">{refused.reason}</p> : null}
      {busy || closed ? null : <p className="racts">{gone ? null : <button type="button" className="ghost" onClick={() => {
        enter();
        write({ id: draft.row, quote: draft.quote });
      }}><Icon name="pencil" size="s15" />Edit</button>}<button type="button" className="ghost" onClick={() => removeDraft(draft.row)}>Delete</button></p>}
    </div>
  );
});

/** A row's draft: its box while open in the mode, else its card. */
export const RowDraft = memo(function RowDraft({ row, to, closed }) {
  const { open, drafts } = useStore(commenting);
  const at = drafts.findIndex((draft) => draft.row === row.id);
  if (open?.row.id === row.id) return <Box row={row} text={open.text} to={to} />;
  return at < 0 ? null : <Card draft={drafts[at]} number={at + 1} closed={closed} />;
});

const Box = memo(function Box({ row, text, to }) {
  const save = () => {
    saveDraft();
    requestAnimationFrame(() => partOf(row.id)?.focus({ preventScroll: true }));
  };
  const keys = (event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      return save();
    }
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey) && !event.repeat) {
      event.preventDefault();
      save();
    }
  };
  return (
    <div className="rbox" role="group" aria-label="Draft on row">
      <p className="rquote">{row.quote}</p>
      <label className="sr" htmlFor="report-draft">{`Your comment on ${row.quote}`}</label>
      {/* Opening the box puts the caret in it; a refresh keeps the element, so the caret stays. */}
      {/* oxlint-disable-next-line jsx-a11y/no-autofocus */}
      <textarea id="report-draft" rows="3" autoFocus placeholder={`What should ${to} know or do about this?`} value={text} onKeyDown={keys} onChange={(event) => type(event.target.value)} />
      <p className="racts"><span className="rhint">Stays a draft until you send them all.</span><button type="button" className="ghost" onClick={cancelBox}>Cancel</button><button type="button" className="btn primary" aria-keyshortcuts="Control+Enter Meta+Enter" onClick={save}>Save draft<SendKbd /></button></p>
    </div>
  );
});

const show = (row) => {
  closeSheet();
  requestAnimationFrame(() => {
    const target = partOf(row) ?? document.getElementById(focusId("row", row));
    target?.scrollIntoView({ block: "center", behavior: motion() });
    partOf(row)?.focus({ preventScroll: true });
  });
};

const List = memo(function List({ rows }) {
  const { drafts } = useStore(commenting);
  return (
    <ol className="rdlist">{drafts.map((draft, at) => {
      const gone = !rows.has(draft.row);
      return (
        <li key={draft.row} className={gone ? "gone" : undefined}><p className="rq"><span className="rn">{at + 1}</span><span>{`${draft.quote}${gone ? " (gone)" : ""}`}</span></p><p className="rsay typed">{draft.text}</p>
          <p className="racts">{gone ? null : <button type="button" className="ghost" onClick={() => show(draft.row)}>Show</button>}<button type="button" className="ghost" onClick={() => removeDraft(draft.row)}>Delete</button></p></li>
      );
    })}</ol>
  );
});

/** The drafts beside the report on a wide screen, with the mode's keys. */
export const Side = memo(function Side({ rows }) {
  const { mode, drafts } = useStore(commenting);
  if (!mode) return null;
  return (
    <aside className="rside" aria-label="Your drafts"><h2 className="rsh">{`Your drafts${drafts.length ? `, ${drafts.length}` : ""}`}</h2>
      {drafts.length ? <List rows={rows} /> : <p className="rempty">None yet. Tap a row to write one.</p>}
      <p className="rkeys"><span><kbd>C</kbd> comment mode on or off</span><span><kbd>J</kbd> <kbd>K</kbd> next and previous row</span><span><kbd>Enter</kbd> write on it</span><span><kbd>Ctrl Enter</kbd> save a draft, or send all</span><span><kbd>Esc</kbd> close the draft, then leave</span></p></aside>
  );
});

/** The bar under the report: the held send with Undo, the send in flight, or the drafts and Send in the mode. */
export const Dock = memo(function Dock({ report, offline }) {
  const { mode, drafts, hold, sending, open } = useStore(commenting);
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!hold) return undefined;
    const timer = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(timer);
  }, [hold]);
  if (hold) {
    const left = Math.min(HOLD_MS / 1000, Math.max(1, Math.ceil((hold.until - now) / 1000)));
    return <div className="rdock held" role="status"><Countdown at={hold.until - HOLD_MS} ms={HOLD_MS} /><p>{holdWords(hold.count, hold.to, left)}</p><button type="button" className="btn" aria-keyshortcuts="Z" onClick={undo}>Undo<kbd>Z</kbd></button></div>;
  }
  if (sending) return <div className="rdock held" role="status"><p>{`Sending ${commentWords(sending)}…`}</p></div>;
  if (!mode) return null;
  const count = drafts.length;
  const off = offline || !count;
  let lead = <><b>No draft yet</b><small>Tap a row to start one.</small></>;
  if (count) lead = <><b>{draftWords(count)}</b>{` for ${report.to}`}<small>{offline ? "Offline. Reconnect to send." : `Sent together, ${report.to} wakes once.`}</small></>;
  else if (open) lead = <><b>Writing your first draft</b><small>Save it to keep it.</small></>;
  return (
    <div className="rdock"><p>{lead}</p>
      {count ? <button type="button" className="btn secondary rlistbtn" onClick={showList}>Drafts</button> : null}
      <button type="button" className="btn primary" aria-disabled={off ? "true" : "false"} aria-keyshortcuts="Control+Enter Meta+Enter" onClick={() => {
        if (!off) send(report);
      }}><Icon name="send" size="s15" />{`Send${count ? ` ${count}` : ""}`}</button></div>
  );
});

/** The leave sheet, and the drafts sheet of a phone. */
export const Sheets = memo(function Sheets({ report, rows, offline }) {
  const { sheet, drafts, armed } = useStore(commenting);
  const dialog = useRef(null);
  useEffect(() => {
    const element = dialog.current;
    if (!element) return undefined;
    const cancel = (event) => {
      event.preventDefault();
      closeSheet();
    };
    const outside = (event) => {
      if (event.target === element) closeSheet();
    };
    element.addEventListener("cancel", cancel);
    element.addEventListener("click", outside);
    if (!element.open) element.showModal();
    return () => {
      element.removeEventListener("cancel", cancel);
      element.removeEventListener("click", outside);
      if (element.open) element.close();
    };
  }, [sheet]);
  if (!sheet) return null;
  const count = drafts.length;
  if (sheet === "list") {
    return (
      <dialog ref={dialog} className="sheet rsheet" aria-labelledby="rsheet-title"><div className="shead"><h2 id="rsheet-title">{`Your drafts, ${count}`}</h2><button type="button" className="iconbtn" aria-label="Close" onClick={closeSheet}><Icon name="x" size="s20" /></button></div>
        {count ? <List rows={rows} /> : <p className="rempty">None yet. Tap a row to write one.</p>}</dialog>
    );
  }
  const gone = drafts.filter((draft) => !rows.has(draft.row)).length;
  return (
    <dialog ref={dialog} className="sheet rsheet" aria-labelledby="rsheet-title" aria-describedby="rsheet-sub">
      <h2 id="rsheet-title">{`You have ${draftWords(count)}`}</h2>
      <p className="rsub" id="rsheet-sub">{`Sending wakes ${report.to} once, and it reads them together.${gone ? ` ${gone === 1 ? "1 draft goes" : `${gone} drafts go`} as a comment on the report, since its row is gone.` : ""}`}</p>
      {count <= 3 ? <ol className="rleft">{drafts.map((draft, at) => <li key={draft.row}><span className="rn">{at + 1}</span><span><span className="rq">{draft.quote}</span>{draft.text}</span></li>)}</ol> : null}
      <div className="rstack">
        <button type="button" className="btn primary" aria-disabled={offline ? "true" : "false"} onClick={() => {
          if (!offline) send(report);
        }}><Icon name="send" /><span>{`Send ${commentWords(count)}`}<small>{offline ? "Reconnect to send. Your drafts stay on this device." : `Starts ${report.to} now. 5 s to undo.`}</small></span></button>
        <button type="button" className="btn secondary" onClick={keepAll}><Icon name="message-text" /><span>Keep as drafts<small>They stay on this device. Nothing is sent.</small></span></button>
        <button type="button" className={armed ? "btn danger" : "btn secondary"} onClick={discard}><Icon name="trash-2" /><span>{armed ? `Tap again to discard ${draftWords(count)}` : `Discard ${draftWords(count)}`}<small>{armed ? "This cannot be undone." : "Deletes them from this device."}</small></span></button>
        <button type="button" className="ghost" onClick={closeSheet}>Back to commenting</button>
      </div>
    </dialog>
  );
});

/** What a screen reader hears of the mode. */
export const Said = memo(function Said() {
  const { said } = useStore(commenting);
  return <p className="visually-hidden" role="status">{said}</p>;
});
