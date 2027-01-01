// The shortcuts sheet (DESIGN.md, Accessibility): every key the view answers, and the setting that
// turns single-key shortcuts off on this device (WCAG 2.1.4).
import { memo, useEffect } from "react";
import { createPortal } from "react-dom";
import { useStore } from "../hooks/useData.js";
import { GO } from "../shortcuts.js";
import { store } from "../store.js";
import { Icon } from "./Icon.jsx";

const sheet = () => document.getElementById("shortcuts");
export const openKeys = () => sheet().open || sheet().showModal();

const SETTING = "priory.keys";
// Whether single-key shortcuts are on: they are unless the person turned them off on this device.
const keys = store(localStorage.getItem(SETTING) !== "off");
export const keysOn = keys.get;
/** Turns single-key shortcuts on or off, and keeps the choice on this device. */
export function setKeys(on) {
  if (on) localStorage.removeItem(SETTING);
  else localStorage.setItem(SETTING, "off");
  keys.set(on);
}

/** The setting's checkbox. The sheet and Settings both draw it, so either can turn the keys back on. */
export function KeysBox({ className }) {
  const on = useStore(keys);
  return <label className={className}><input type="checkbox" checked={on} onChange={(event) => setKeys(event.target.checked)} /><span>Single-key shortcuts on this device</span></label>;
}

const Keys = ({ keys }) => <span>{keys.map((key) => <kbd key={key}>{key}</kbd>)}</span>;
const Row = ({ name, keys }) => <><dt>{name}</dt><dd><Keys keys={keys} /></dd></>;

/** The sheet's groups of keys and its setting, under its head. */
export const KeysMap = () => <>
  <div className="keymap">
    <section><h3>Anywhere</h3><dl><Row name="Search or run" keys={["Ctrl", "K"]} /><Row name="Plan usage" keys={["u"]} /><Row name="Send what you wrote" keys={["Ctrl", "Enter"]} /></dl></section>
    <section><h3>Go to</h3><dl>{Object.entries(GO).map(([letter, [, name]]) => <Row key={letter} name={name} keys={["g", letter]} />)}<Row name="Next ask" keys={["g", "n"]} /></dl></section>
    <section><h3>This list</h3><dl><Row name="Next, previous" keys={["j", "k"]} /><Row name="Open" keys={["Enter"]} /><Row name="Close" keys={["Esc"]} /><Row name="Filter the list, or search" keys={["/"]} /><Row name="Add a task" keys={["n"]} /><Row name="This sheet" keys={["?"]} /></dl></section>
    <section className="span"><h3>A runbook</h3><dl><Row name="Next, previous step" keys={["j", "k"]} /><Row name="Next, previous runbook" keys={["]", "["]} /><Row name="Open the step" keys={["Enter"]} /><Row name="Add a step after it" keys={["a"]} /><Row name="Edit it" keys={["e"]} /><Row name="Move it down, up" keys={["Shift", "J", "K"]} /><Row name="Its menu" keys={["m"]} /><Row name="Done, then again to send" keys={["x"]} /><Row name="Close, then again to send" keys={["Shift", "D"]} /><Row name="Filter the steps" keys={["/"]} /></dl></section>
    <section><h3>The Desk</h3><dl><Row name="Next, previous turn" keys={["j", "k"]} /><dt>Answer the turn</dt><dd><span><kbd>1</kbd>to<kbd>9</kbd></span></dd><Row name="Undo your last Seen, hand-over or answer, 5 s" keys={["z"]} /><Row name="Seen: it stays, stops repeating, sorts lower" keys={["a"]} /><Row name="Later, back in 1 h" keys={["l"]} /><Row name="Quiet for an hour, or end it" keys={["q"]} /><Row name="Hand the ask to its lead" keys={["h"]} /><Row name="Unfold a group or a cause, or fold it" keys={["x"]} /><Row name="What was answered while you were away" keys={["w"]} /><Row name="Open its task" keys={["t"]} /><Row name="Review its diff" keys={["r"]} /><dt>Read on, back</dt><dd><span><kbd>Page Down</kbd><kbd>Page Up</kbd></span></dd></dl></section>
    <section><h3>Reports</h3><dl><Row name="Next, previous report" keys={["j", "k"]} /><Row name="Earlier, later week" keys={["[", "]"]} /><Row name="Search this report" keys={["/"]} /><Row name="Ask the abbot that wrote it" keys={["a"]} /><Row name="Comment mode on or off" keys={["c"]} /><Row name="Compare with the report before" keys={["Shift", "C"]} /></dl></section>
    <section><h3>Quick run</h3><dl><Row name="Next, previous ask" keys={["j", "k"]} /><dt>Answer the ask in focus</dt><dd><span><kbd>1</kbd>to<kbd>9</kbd></span></dd><Row name="Take back the last answer, then the one before" keys={["z"]} /></dl></section>
    <section className="span"><h3>A review</h3><dl><Row name="Next, previous file" keys={["]", "["]} /><Row name="Next, previous line" keys={["↓", "↑"]} /><Row name="Pick more lines" keys={["Shift", "↓", "↑"]} /><Row name="Comment on the picked lines" keys={["c"]} /><Row name="Mark the file viewed" keys={["v"]} /><Row name="Next, previous step of the guide" keys={["j", "k"]} /><Row name="Back to the step" keys={["0"]} /><Row name="Files, and the tree" keys={["f"]} /><Row name="Filter the files" keys={["/"]} /><Row name="Description" keys={["d"]} /><Row name="Screenshots" keys={["p"]} /><Row name="The end of the review" keys={["a"]} /><Row name="Undo the last send, 5 s" keys={["z"]} /><Row name="Open its task" keys={["t"]} /><Row name="Close the panel, then the review" keys={["Esc"]} /></dl></section>
    <section><h3>A task</h3><dl><Row name="Say to the agent" keys={["s"]} /><Row name="Undo your last answer, 5 s" keys={["z"]} /></dl></section>
    <section><h3>Work</h3><dl><Row name="Move a queued task up, down" keys={["Alt", "↑", "↓"]} /><Row name="By machine, and back" keys={["m"]} /><Row name="Say to the picked task" keys={["s"]} /></dl></section>
    <section><h3>History</h3><dl><Row name="Since I looked, today, this week" keys={["1", "2", "3"]} /></dl></section>
    <section className="span"><h3>An open ask</h3><dl><dt>Answer, or arm an option that cannot be undone</dt><dd><span><kbd>1</kbd>to<kbd>9</kbd></span></dd><Row name="Undo your last answer, 5 s" keys={["z"]} /><Row name="Later, back in 1 h" keys={["l"]} /><Row name="Open its task" keys={["t"]} /></dl></section>
  </div>
  <KeysBox className="keyset" />
</>;

export const KeysSheet = memo(function KeysSheet() {
  // A tap on the scrim, outside the sheet's box, closes it.
  useEffect(() => {
    const dialog = sheet();
    const outside = (event) => { if (event.target === dialog) dialog.close(); };
    dialog.addEventListener("click", outside);
    return () => {
      dialog.removeEventListener("click", outside);
      if (dialog.open) dialog.close();
    };
  }, []);
  return createPortal(<>
    <div className="shead"><h2 id="shortcuts-title">Keyboard shortcuts</h2><button type="button" className="iconbtn" data-action="keys-close" aria-label="Close" onClick={() => sheet().close()}><Icon name="x" size="s20" /></button></div>
    <KeysMap />
  </>, sheet());
});

