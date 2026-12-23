// The rail's drag starts on a press held 150 ms and then moved (DESIGN.md, Abbot panel). A release
// before that move starts no drag, so the browser's click opens the abbot.
import { ActivationConstraint } from "@dnd-kit/abstract";
import { pressPhase } from "./abbots.js";

export const HOLD = 150;

/**
 * A dnd-kit activation constraint for one press: it arms after `HOLD` ms, gives up on a move before
 * that, so a quick swipe scrolls, and lifts the row on the first move after it.
 */
export class HoldThenMove extends ActivationConstraint {
  #phase = null;
  #from = null;
  #timer = null;
  #window = null;
  // Once armed, a touch's moves drag the row instead of scrolling: a browser reads touch-action as
  // the touch starts, before the hold.
  #touch = (event) => {
    if (event.cancelable && (this.#phase === "armed" || this.#phase === "lifted")) event.preventDefault();
  };

  onEvent(event) {
    if (event.type === "pointerdown") {
      this.#phase = "pressed";
      this.#from = { x: event.clientX, y: event.clientY };
      this.#timer = setTimeout(() => {
        this.#phase = pressPhase(this.#phase, "hold");
      }, HOLD);
      this.#window = event.view;
      this.#window?.addEventListener("touchmove", this.#touch, { passive: false });
    } else if (event.type === "pointermove" && this.#phase) {
      const phase = pressPhase(this.#phase, "move", Math.hypot(event.clientX - this.#from.x, event.clientY - this.#from.y));
      if (phase) this.#phase = phase;
      if (phase === "lifted") this.activate(event);
      else if (!phase) this.abort();
    }
  }

  // The sensor aborts its controller, and so this constraint, when the press ends, lifted or not.
  abort() {
    clearTimeout(this.#timer);
    this.#window?.removeEventListener("touchmove", this.#touch);
    this.#timer = this.#window = this.#phase = null;
  }
}
