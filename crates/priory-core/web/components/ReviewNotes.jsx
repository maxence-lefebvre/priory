// A person's comments on the review page (DESIGN.md, Review): a draft as it shows between the lines
// or on a screenshot, and the box that writes one. The box keeps itself and the lines it is about in
// sight, also above a phone's keyboard.
import { memo, useEffect, useRef } from "react";
import { fitDelta } from "../reviewdrafts.js";

// The bytes a comment and a quote may hold, as the server's caps say.
const MOST = 4096;
const bytes = (text) => new TextEncoder().encode(text).length;

/** A draft: "Your draft" with where it is, its text, and Edit and Delete. */
export const DraftCard = memo(function DraftCard({ where, said, body, busy, error, onEdit, onDelete, children }) {
  return (
    <div className="draft">
      <p className="drafthead"><b>Your draft</b>{where ? <span className="mono">{where}</span> : null}</p>
      {said ? <p className="draftsaid">{said}</p> : null}
      {children}
      <p className="draftbody">{body}</p>
      {error ? <p className="note fail" role="status">{error}</p> : null}
      <p className="draftacts">
        {onEdit ? <button type="button" className="ghost" disabled={busy} onClick={onEdit}>Edit</button> : null}
        {onDelete ? <button type="button" className="ghost" disabled={busy} onClick={onDelete}>{busy ? "Deleting" : "Delete"}</button> : null}
      </p>
    </div>
  );
});

/**
 * The visible part of the page, in the coordinates `getBoundingClientRect` gives: the visual viewport,
 * inside `scroller`, under the sticky head of the file `element` sits in.
 */
function room(scroller, element) {
  const view = globalThis.visualViewport;
  const box = scroller.getBoundingClientRect();
  const head = element.closest(".dfile")?.querySelector(".dfhead")?.offsetHeight ?? 0;
  const top = Math.max(box.top, view ? view.offsetTop : 0) + head;
  const bottom = Math.min(box.bottom, view ? view.offsetTop + view.height : innerHeight);
  return { viewTop: top, viewBottom: bottom };
}

/**
 * The box that writes a comment: `title` names what it is about, `hint` how to change that, and
 * `foot` where it goes. `above` is the height, in pixels, of the lines over the box that must stay
 * in sight with it. Ctrl or Cmd and Enter saves, Esc cancels.
 */
export const Composer = memo(function Composer({ title, hint, foot, label, text, onText, onSave, onCancel, saving, error, above = 0, quote = "", blocked = null, claim = null }) {
  const box = useRef(null);
  const field = useRef(null);
  const aboveRef = useRef(above);
  aboveRef.current = above;
  const claimRef = useRef(claim);
  claimRef.current = claim;
  useEffect(() => {
    const element = box.current;
    const fit = () => {
      const scroller = element?.closest(".rvfiles, .rvplace, .rvsidescroll, .rvpanelscroll, .rvshotscroll");
      if (!scroller || !element.isConnected) return;
      const rect = element.getBoundingClientRect();
      const delta = fitDelta({ top: rect.top, bottom: rect.bottom, above: aboveRef.current, ...room(scroller, element) });
      if (Math.abs(delta) > 1) scroller.scrollTop += delta;
    };
    // The box draws between the lines once the library places its host, a frame or more later.
    let frame = 0;
    let tries = 0;
    const settle = () => {
      if (!element?.isConnected && tries++ < 30) {
        frame = requestAnimationFrame(settle);
        return;
      }
      // The box takes the focus when the person opened it; one drawn again, after a push or a
      // send, leaves the focus where the person put it. With no `claim`, it always takes it.
      if (!claimRef.current || claimRef.current()) field.current?.focus({ preventScroll: true });
      fit();
    };
    frame = requestAnimationFrame(settle);
    const view = globalThis.visualViewport;
    view?.addEventListener("resize", fit);
    element?.addEventListener("focusin", fit);
    return () => {
      cancelAnimationFrame(frame);
      view?.removeEventListener("resize", fit);
      element?.removeEventListener("focusin", fit);
    };
  }, []);
  const tooLong = bytes(text) > MOST;
  const quoteLong = bytes(quote) > MOST;
  const why = blocked ?? (quoteLong ? "These lines hold more than 4 KB of text, more than a comment can quote. Pick fewer lines." : tooLong ? `A comment holds at most 4 KB: this one is ${bytes(text).toLocaleString("en")} bytes.` : null);
  const save = () => {
    if (!saving && text.trim() && !why) onSave();
  };
  return (
    <div ref={box} className="composer" role="group" aria-label={title}>
      <p className="composerhead"><b>{title}</b>{hint ? <span>{hint}</span> : null}</p>
      <textarea ref={field} className="field" rows={3} value={text} aria-label={label ?? title}
        onChange={(event) => onText(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
            event.preventDefault();
            save();
          } else if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            onCancel();
          }
        }} />
      {why ? <p className="note warn" role="status">{why}</p> : null}
      {error ? <p className="note fail" role="status">{error}</p> : null}
      {foot ? <p className="composerfoot">{foot}</p> : null}
      <p className="composeracts">
        <button type="button" className="ghost" onClick={onCancel}>Cancel</button>
        <button type="button" className="btn primary" disabled={saving || !text.trim() || Boolean(why)} onClick={save}>{saving ? "Saving" : error ? "Save again" : "Save draft"}<kbd aria-hidden="true">Ctrl Enter</kbd></button>
      </p>
    </div>
  );
});

/** The person's drafts in one list, each opening where it is: its lines, or its screenshot. */
export const DraftList = memo(function DraftList({ drafts, writing, onOpen, whereOf }) {
  if (!drafts.length && !writing) return null;
  const count = drafts.length === 1 ? "1" : String(drafts.length);
  return (
    <section className="draftlist" aria-label="Your drafts">
      <p className="rvcount"><b>Your drafts</b>{` ${count}${writing ? ", and 1 being written" : ""}`}</p>
      <ul>
        {drafts.map((draft) => (
          <li key={draft.id}>
            <button type="button" className="draftrow" onClick={() => onOpen(draft)}>
              <span className="mono">{whereOf(draft)}</span>
              <span>{draft.body}</span>
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
});
