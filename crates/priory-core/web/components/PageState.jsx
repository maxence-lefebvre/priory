// What a page draws in its own region until its first read lands: its shape after 300 ms, or why it could not read.
import { memo, useEffect, useRef, useState } from "react";
import { refresh } from "../data.js";
import { session } from "../session.js";
import { useStore } from "../hooks/useData.js";
import { Icon } from "./Icon.jsx";

/** The first error of reads that hold nothing yet. */
export const readError = (results) => results.find((result) => result.status === "error" && result.data === undefined)?.error ?? null;

const why = (error) => {
  if (!error) return "The connection to the daemon is lost.";
  if (error instanceof TypeError) return "The connection to this server dropped.";
  if (error.status === 503) return "The daemon on this runner did not answer.";
  return error.status ? `The server answered ${error.status}.` : `${error.message[0].toUpperCase()}${error.message.slice(1)}.`;
};

const detail = (error) => (error?.path ? `Details: GET ${error.path}, ${error.status ?? "no answer"}.` : null);

// True once the page has waited 300 ms, so a fast read draws no skeleton.
function useLate() {
  const [late, setLate] = useState(false);
  useEffect(() => {
    const timer = setTimeout(() => setLate(true), 300);
    return () => clearTimeout(timer);
  }, []);
  return late;
}

const bars = (count) => Array.from({ length: count }, (_, at) => <i key={at} />);

// Each shape draws the page it stands for: rows of a list, Costs's tiles and chart, or a detail's head and text.
const SHAPES = {
  rows: () => [0, 1, 2, 3, 4, 5].map((row) => <div key={row} className="sk-row">{bars(2)}</div>),
  costs: () => <>
    <div className="sk-tiles"><i /><i /><i /></div>
    <i className="sk-chart" />
    <div className="sk-lines">{bars(4)}</div>
  </>,
  detail: () => <><i className="sk-head" /><div className="sk-lines">{bars(5)}</div></>,
};

export const PageState = memo(function PageState({ what, error, shape = "rows", onRetry = refresh, desk = false }) {
  const { failed } = useStore(session);
  const late = useLate();
  const shown = Boolean(error || failed);
  // A Retry empties the read until it answers, so a second failure draws a new button: focus goes back to it.
  const retried = useRef(false);
  const button = useRef(null);
  useEffect(() => {
    if (!shown || !retried.current) return;
    retried.current = false;
    button.current?.focus();
  }, [shown]);
  if (shown) {
    const more = detail(error);
    return (
      <div className="pagestate" role="alert">
        <Icon name="unplug" size="s20" />
        <h2>{`Could not load ${what}`}</h2>
        <p>{`${why(error)} Check that `}<code>priory serve</code> or the daemon runs, then retry.</p>
        <div className="acts"><button type="button" className="btn primary" ref={button} onClick={() => { retried.current = true; onRetry(); }}>Retry</button>{desk ? null : <a className="btn secondary" href="/">Open the Desk</a>}</div>
        {more ? <p className="more">{more}</p> : null}
      </div>
    );
  }
  if (!late) return null;
  return <div className="skeleton" role="status">{SHAPES[shape]()}<p>{`Loading ${what}…`}</p></div>;
});
