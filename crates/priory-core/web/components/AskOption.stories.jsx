import { ARM_MS } from "../asks.js";
import { AskOption } from "./AskOption.jsx";
import { Countdown } from "./Countdown.jsx";

const armed = (at) => <><span><small>Tap again to send</small>Confirm: use staging-b<small>{`This press lapses in ${ARM_MS / 1000} s`}</small></span><Countdown at={at} /></>;

export default {
  title: "Turn/Option",
  component: AskOption,
  render: () => (
    <div className="opts" style={{ display: "grid", gap: 8, padding: 16, maxWidth: 420 }}>
      <AskOption option="skip the integration tests" index={0} />
      <AskOption option="use staging-b" index={1} recommended />
      <AskOption option="wait for staging-a" index={2} hint={3} />
      <AskOption option="deploy staging --service mailer" index={3} runs />
    </div>
  ),
};

/** At rest: plain, recommended, with its key on a wide screen, and one that runs a command. */
export const Rest = {};

/** Armed by the first tap: the second tap sends, and the ring empties over ARM_MS. */
export const Armed = { render: () => <div className="opts" style={{ display: "grid", gap: 8, padding: 16, maxWidth: 420 }}><AskOption option="use staging-b" index={0} recommended armed label={armed(Date.now())} /><AskOption option="wait for staging-a" index={1} /></div> };

/** Sending on the pressed option while the others take no press. */
export const Sending = { render: () => <div className="opts" style={{ display: "grid", gap: 8, padding: 16, maxWidth: 420 }}><AskOption option="use staging-b" index={0} recommended sending off /><AskOption option="wait for staging-a" index={1} off /></div> };

/** Not allowed here: the ask moved on, so the option takes no press and says why. */
export const Off = { render: () => <div className="opts" style={{ display: "grid", gap: 8, padding: 16, maxWidth: 420 }}><AskOption option="deploy" index={0} off note="The ask moved to revision 3" /></div> };

/** A long option wraps inside its button. */
export const Long = { render: () => <div className="opts" style={{ display: "grid", gap: 8, padding: 16, maxWidth: 360 }}><AskOption option="Keep the page size at 20 and add a cursor on the order id, then backfill every shop's index before the morning report" index={0} recommended /></div> };

/** The options of an ask that attaches a plan: the marked one says it approves the plan, and that the task will not ask again. */
export const ApprovesPlan = { render: () => <div className="opts" style={{ display: "grid", gap: 8, padding: 16, maxWidth: 360 }}><AskOption option="Approve with all three recommendations" index={0} recommended approves /><AskOption option="Approve, but take the D4 alternative" index={1} /><AskOption option="Do not build it" index={2} /></div> };
