// The count on a standalone runbook's header (DESIGN.md, Runbook count): the answer, the bar and its
// key, when it was counted, and a failed newest run in words over the old numbers.
import { memo } from "react";
import { countView } from "../count.js";
import { Icon } from "./Icon.jsx";
import { Time } from "./Text.jsx";
import { useMinute } from "../hooks/useScreen.js";

export const RunbookCount = memo(function RunbookCount({ count }) {
  useMinute();
  const view = countView(count);
  if (!view) return null;
  const { answer, parts, counted, failed } = view;
  return (
    <section className={`rbtally${failed ? " failed" : ""}`} aria-label="Count">
      {failed ? <div className="cfail" role="status"><Icon name="triangle-alert" size="s15" /><p><b>{failed.head}</b> {failed.why}</p></div> : null}
      {answer ? <>
        <p className="canswer num">{answer.merged} <span>{answer.rest}</span></p>
        <div className="cbar" aria-hidden="true">{parts.filter(({ n }) => n > 0).map(({ part, n }) => <span key={part} className={`c-${part}`} style={{ flexGrow: n }} />)}</div>
        <ul className="ckey num">{parts.map(({ part, words }) => <li key={part}><i className={`c-${part}`} aria-hidden="true" />{words}</li>)}</ul>
      </> : null}
      {counted ? <p className="cwhen"><Icon name="clock" size="s15" /><span>{counted}<span className="mono">{view.commit}</span>, <Time iso={count.started} text={view.ago} />.</span></p> : null}
    </section>
  );
});
