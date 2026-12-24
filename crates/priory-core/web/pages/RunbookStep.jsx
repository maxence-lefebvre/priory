// The step panel of the Runbooks page (DESIGN.md, Runbooks page): a step's detail with Done, or the
// step form, in the 340 px panel at the right of a wide screen and in a sheet on a phone. Titles and
// commands come from people and pull requests, so each is a text child.
import { memo, useEffect, useRef, useState } from "react";
import { Drain } from "../components/TaskActs.jsx";
import { Icon } from "../components/Icon.jsx";
import { Segmented } from "../components/Segmented.jsx";
import { Time } from "../components/Text.jsx";
import { useStore } from "../hooks/useData.js";
import { armedFor, doneStep, edits, pickStep } from "../runbookedits.js";
import { closeForm, formError, forms, nextAt, openForm, OTHER, saveForm, typeForm } from "../runbookform.js";
import { prName, prWords, shownStatus, statusLook } from "../runbooks.js";
import { clock, date, today } from "../times.js";

// An id no other control's parts can spell, so the focus finds the same button after a redraw.
export const rowId = (...parts) => encodeURIComponent(JSON.stringify(["runbook", ...parts]));

// Once a write redraws the rows, the focus goes back to `id`, or to `then` when `id` left with its row.
export function refocus(id, then) {
  requestAnimationFrame(() => {
    const at = document.activeElement;
    if (at && at !== document.body) return;
    (document.getElementById(id) ?? (then && document.getElementById(then)))?.focus({ preventScroll: true });
  });
}

// A held Enter repeats its press: only the first one acts.
export const once = (event) => {
  if (event.repeat && event.key === "Enter") event.preventDefault();
};

const when = (iso) => <Time iso={iso} text={today(iso) ? clock(iso) : date(iso)} />;

/** The panel of runbook `at`, whose steps are `order` as drawn: the open form, else the picked step's detail, else nothing. */
export const StepSide = memo(function StepSide({ at, title, order, compact }) {
  const { side, busy } = useStore(edits);
  const { form } = useStore(forms);
  const editing = form?.runbook === at ? form : null;
  const step = side?.runbook === at ? order.find((each) => each.id === side.step) : null;
  const back = editing?.step ?? step?.id;
  const close = () => {
    if (editing) closeForm();
    else pickStep(at, null);
    if (back) refocus(rowId(at, back, editing && step ? "panel-edit" : "open"), rowId(at, back, "open"));
  };
  const body = editing
    ? <StepForm key={`${editing.step ?? "new"}`} at={at} title={title} form={editing} order={order} busy={busy} close={close} />
    : step ? <StepDetail at={at} step={step} order={order} busy={busy} close={close} /> : null;
  if (compact) return <Sheet open={Boolean(body)} close={close}>{body}</Sheet>;
  return body ? <Panel close={close}>{body}</Panel> : null;
});

/** The wide screen's panel, which Escape closes from any control in it. */
const Panel = memo(function Panel({ close, children }) {
  const panel = useRef(null);
  const closing = useRef(close);
  closing.current = close;
  useEffect(() => {
    const element = panel.current;
    const onKeyDown = (event) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      event.preventDefault();
      closing.current();
    };
    element.addEventListener("keydown", onKeyDown);
    return () => element.removeEventListener("keydown", onKeyDown);
  }, []);
  return <aside ref={panel} className="rbside" aria-labelledby="rbside-title">{children}</aside>;
});

/** The phone's sheet: a modal dialog that keeps what it held while it goes back down. */
const Sheet = memo(function Sheet({ open, close, children }) {
  const dialog = useRef(null);
  const held = useRef(null);
  if (children) held.current = children;
  const closing = useRef(close);
  closing.current = close;
  useEffect(() => {
    const element = dialog.current;
    const outside = (event) => { if (event.target === element) element.close(); };
    const closed = () => closing.current();
    element.addEventListener("click", outside);
    element.addEventListener("close", closed);
    return () => {
      element.removeEventListener("click", outside);
      element.removeEventListener("close", closed);
    };
  }, []);
  useEffect(() => {
    const element = dialog.current;
    if (open && !element.open) element.showModal();
    if (!open && element.open) element.close();
  }, [open]);
  return <dialog ref={dialog} className="sheet rbsheet" aria-labelledby="rbside-title">{children ?? held.current}</dialog>;
});

const Head = memo(function Head({ caption, title, close }) {
  return (
    <div className="shead">
      <h2 id="rbside-title" tabIndex={-1}><small>{caption}</small>{title}</h2>
      <button type="button" className="iconbtn" aria-label="Close" onClick={close}><Icon name="x" size="s20" /></button>
    </div>
  );
});

const KIND = { pull_request: "pull request", stack: "stack" };

/** One step's detail: its status, command, gates and who wrote it, with Done at its foot. */
const StepDetail = memo(function StepDetail({ at, step, order, busy, close }) {
  useStore(edits);
  const [copied, setCopied] = useState(false);
  const status = shownStatus(step);
  const [role, icon] = statusLook(status);
  const operational = step.kind === "operational";
  const waiting = order.filter((other) => other.gates?.some((gate) => gate.after === step.id));
  const titleOf = (id) => order.find((other) => other.id === id)?.title;
  const armed = armedFor("done", at, step.id);
  const off = busy ? "true" : "false";
  const copy = () => navigator.clipboard?.writeText(step.command).then(() => setCopied(true), () => setCopied(false));
  const edit = () => openForm(at, order, step);
  const done = () => {
    doneStep(at, step.id);
    refocus(rowId(at, step.id, "done"));
  };
  const undo = () => {
    doneStep(at, step.id, true);
    refocus(rowId(at, step.id, "done"));
  };
  // A step picked from its row takes the focus to the panel's heading, so Tab goes on from there.
  useEffect(() => {
    const heading = document.getElementById("rbside-title");
    if (!heading?.closest("aside, dialog")?.contains(document.activeElement)) heading?.focus({ preventScroll: true });
  }, [step.id]);
  return <>
    <Head caption={`Step ${step.position} of ${order.length}`} title={step.title} close={close} />
    <div className="in">
      <div className="rbrow"><span className={`rbpill t-${role}`}><Icon name={icon} size="s15" /><span className="st">{status}</span></span>{step.environment ? <span className="tag">{step.environment}</span> : null}</div>
      {step.pull_requests.length ? <p className="rbprs">{step.pull_requests.map((pull) => <span key={pull.pull_request}><a className="mono" href={pull.url} target="_blank" rel="noreferrer">{prName(pull)}</a> {prWords(pull)}</span>)}</p> : null}
      {status === "not seen yet" ? <p className="meta">The intake has not read this pull request yet.</p> : null}
      {step.command ? <pre className="rbcmd">{step.command}</pre> : null}
      {step.command || operational ? <div className="rbrow">
        {step.command ? <button type="button" className="btn secondary" onClick={copy}><Icon name="copy" size="s15" />{copied ? "Copied" : "Copy"}</button> : null}
        {operational ? <button type="button" className="btn secondary" id={rowId(at, step.id, "panel-edit")} aria-disabled={off} onClick={() => { if (!busy) edit(); }}><Icon name="pencil" size="s15" />Edit</button> : null}
      </div> : null}
      {step.gates.map((gate) => <p key={gate.after} className={`gateinfo${gate.met ? " met" : ""}`}><Icon name="lock" size="s15" />{`Waits on step ${gate.after_position}, ${titleOf(gate.after) ?? gate.after}${gate.met ? ", which is done." : "."}`}</p>)}
      {waiting.map((other) => <p key={other.id} className="gateinfo"><Icon name="lock" size="s15" />{`Step ${other.position}, ${other.title}, waits on this step.`}</p>)}
      <dl className="kv">
        <dt>Kind</dt><dd>{KIND[step.operation ?? step.kind] ?? step.operation}</dd>
        {step.by ? <><dt>Written by</dt><dd>{step.by}{step.written ? <>, {when(step.written)}</> : null}</dd></> : null}
        {step.done_by ? <><dt>Done by</dt><dd>{step.done_by}{step.done_at ? <>, {when(step.done_at)}</> : null}</dd></> : null}
      </dl>
    </div>
    {operational && !["merged", "closed"].includes(step.status) ? <div className="foot">
      {step.status === "done"
        ? <button type="button" className="btn secondary" id={rowId(at, step.id, "done")} aria-disabled={off} onKeyDown={once} onClick={() => { if (!busy) undo(); }}><Icon name="rotate-ccw" size="s15" />Undo done</button>
        : armed
          ? <button type="button" className="btn primary act armed" id={rowId(at, step.id, "done")} onKeyDown={once} onClick={done}><span><small>Tap again to mark it done</small>Done</span><Drain at={armed.at} /></button>
          : <button type="button" className="btn primary" id={rowId(at, step.id, "done")} aria-disabled={off} onKeyDown={once} onClick={() => { if (!busy) done(); }}><Icon name="check" size="s15" />Done</button>}
    </div> : null}
  </>;
});

const KINDS = [["pull_request", "Pull request"], ["command", "Command"], ["other", "Other…"]];
const isOther = (kind) => OTHER.some(([name]) => name === kind);

/** The form that adds a step or edits one: its kind, fields, place, and the gate of the step after it. */
const StepForm = memo(function StepForm({ at, title, form, order, busy, close }) {
  const step = form.step ? order.find((each) => each.id === form.step) : null;
  const rest = order.filter((each) => each.id !== form.step);
  const next = nextAt(order, form.step, form.place);
  const pull = form.kind === "pull_request";
  const shape = useRef(null);
  useEffect(() => {
    shape.current?.querySelector("input:not([type=checkbox]), textarea")?.focus({ preventScroll: true });
  }, []);
  const pick = (kind) => typeForm({ kind: kind === "other" ? (isOther(form.kind) ? form.kind : OTHER[0][0]) : kind });
  const field = (name) => ({ id: `rbform-${name}`, value: form[name], autoComplete: "off", onChange: (event) => typeForm({ [name]: event.target.value }) });
  const submit = (event) => {
    event.preventDefault();
    if (busy) return;
    const error = formError(form);
    saveForm(order);
    if (!error) refocus(rowId(at, form.step ?? "", "open"), form.step ? null : "rb-add");
  };
  return (
    <form ref={shape} className="rbform" aria-labelledby="rbside-title" onSubmit={submit}>
      <Head caption={step ? `Step ${step.position} of ${order.length}` : title} title={step ? `Edit step ${step.position}` : "Add a step"} close={close} />
      <div className="in">
        <Segmented options={KINDS} value={isOther(form.kind) ? "other" : form.kind} onPick={pick} label="Kind" />
        {isOther(form.kind) ? <label>Kind of step<select {...field("kind")}>{OTHER.map(([name, text]) => <option key={name} value={name}>{text}</option>)}</select></label> : null}
        {pull ? <label>Pull request <small>owner/name#12, or its link</small><input {...field("pull_request")} className="mono" spellCheck="false" autoCapitalize="off" aria-describedby="rbform-error" /></label> : null}
        <label>Title {pull ? <small>Optional: the pull request's title shows without one</small> : null}<input {...field("title")} maxLength={200} aria-describedby="rbform-error" /></label>
        {pull ? null : <>
          <label>Command <small>Optional: the row shows it to copy</small><textarea {...field("command")} className="mono" rows={3} spellCheck="false" autoCapitalize="off" /></label>
          <label>Where it runs <small>Optional</small><input {...field("environment")} maxLength={32} spellCheck="false" autoCapitalize="off" /></label>
        </>}
        <label>Place<select {...field("place")}>
          {step ? null : <option value="end">At the end</option>}
          <option value="top">At the top</option>
          {rest.map((other) => <option key={other.id} value={other.id}>{`After step ${other.position}, ${other.title}`}</option>)}
        </select></label>
        {next ? <label className="check"><input type="checkbox" id="rbform-waits" checked={form.waits} onChange={(event) => typeForm({ waits: event.target.checked })} />{`Step ${rest.indexOf(next) + 2} waits on this step`}</label> : null}
        <div id="rbform-error" aria-live="polite">{form.error ? <p className="field-error"><Icon name="circle-x" size="s15" />{form.error}</p> : null}</div>
      </div>
      <div className="foot">
        <button type="button" className="btn secondary" onClick={close}>Cancel</button>
        <button type="submit" className="btn primary" aria-disabled={busy ? "true" : "false"}>Save step</button>
      </div>
    </form>
  );
});
