// One option of an ask, in DESIGN.md's answer states: idle, armed, and sending on the pressed option
// while the others take no press. The web view's answer sheet and the GitHub extension's panel draw it.

import { APPROVES_NOTE } from "../asks.js";
import { Icon } from "./Icon.jsx";

export const Busy = () => <span className="busy" aria-hidden="true" />;

/** `label` replaces the option's words, as an armed option does; `hint` is its key; `approves` marks an option that approves the attached plan; a star marks the recommended one, `box` keeps an armed option at the size it had, `filled` the recommended one that sends in a tap, and `twice` one that takes two. */
/** A held key presses once: Enter held on an option answers it and does not go on to press Undo. */
export const keyOnce = (event) => {
  if (event.repeat) event.preventDefault();
};

export function AskOption({ option, index, recommended, filled, twice, approves, runs, sending, armed, off, box, note, label, hint, describedBy, onPress }) {
  const notes = sending ? "Sending…" : note ?? [recommended && "Recommended", approves && APPROVES_NOTE, runs && "Runs a command"].filter(Boolean).join(". ");
  const star = recommended && !sending && !label ? <span className="star"><Icon name="star" size="s15" /></span> : null;
  // Where the words leave out "Recommended", a screen reader still hears it, after the option's name.
  const said = recommended && !sending && !label && !notes.includes("Recommended") ? <span className="sr"> Recommended</span> : null;
  return (
    <button type="button" className={`opt ${recommended ? "rec-opt" : ""} ${sending ? "chosen" : ""} ${armed ? "armed" : ""}${filled ? " filled" : ""}${twice ? " twice" : ""}`} data-option={index} data-answer={index} aria-disabled={off ? "true" : undefined} aria-busy={sending ? "true" : undefined} aria-describedby={describedBy} style={box} onKeyDown={keyOnce} onClick={onPress}>
      {sending ? <Busy /> : null}{star}{label ?? <span>{option}{said}{notes ? <small>{notes}</small> : null}</span>}{hint ? <kbd>{hint}</kbd> : null}
    </button>
  );
}
