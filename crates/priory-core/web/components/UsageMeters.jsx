// The plan usage meters (DESIGN.md, Plan usage): two small meters in the top bar from 1024 px, one row
// of the Desk's list under it, and the detail they open, a popover beside them or a sheet on a phone.
import { memo, useEffect } from "react";
import { useStore } from "../hooks/useData.js";
import { useMinute } from "../hooks/useScreen.js";
import { useUsage } from "../hooks/useUsage.js";
import { session } from "../session.js";
import { timers } from "../times.js";
import { meterLabel, metersOf, readingAge, rowLine, sentencesOf, usedWords } from "../usage.js";
import { Icon } from "./Icon.jsx";
import { Meter } from "./Meter.jsx";

const sheet = () => document.getElementById("usage");
/** The detail takes no tap this long after it opens, so a double tap never lands on it. */
const SETTLE_MS = 600;
const WIDTH = 340;

const shown = (element) => element.getClientRects().length > 0;

// Beside `from` from 600 px, under it or above it where it fits; on a phone the sheet rises from the bottom.
function place(dialog, from) {
  const rect = from && innerWidth >= 600 ? from.getBoundingClientRect() : null;
  dialog.classList.toggle("pinned", Boolean(rect));
  if (!rect) return Object.assign(dialog.style, { left: "", top: "", bottom: "" });
  const below = innerHeight - rect.bottom > 420 || rect.top < innerHeight / 2;
  Object.assign(dialog.style, {
    left: `${Math.max(8, Math.min(rect.right - WIDTH, innerWidth - WIDTH - 8))}px`,
    top: below ? `${rect.bottom + 6}px` : "auto",
    bottom: below ? "auto" : `${innerHeight - rect.top + 6}px`,
  });
}

/**
 * Opens the detail beside `from`, or beside the meters on screen, the top bar's or the Desk's row.
 * False when there is nothing to show or another sheet holds the screen.
 */
export function openUsage(from = null) {
  const dialog = sheet();
  const anchor = from ?? [...document.querySelectorAll("[data-usage]")].find(shown) ?? null;
  if (!dialog || !anchor || dialog.open || document.querySelector("dialog[open]")) return false;
  place(dialog, anchor);
  dialog.dataset.settling = "";
  timers.set(() => delete dialog.dataset.settling, SETTLE_MS);
  dialog.showModal();
  dialog.querySelector("h2")?.focus();
  return true;
}

/** The meters of the daemon's account, or null before the first read and when it says nothing. */
const useMeters = (wanted = true) => metersOf(useUsage(wanted).data);

/** One window in the top bar: its name, its percent and the 58 px meter. */
const Window = ({ name, window }) => (
  <span className={`uw s-${window.tone}`}><span>{window.short}</span><b className="num">{usedWords(window)}</b>
    <Meter share={window.used == null ? null : window.used / 100} cap={window.cap} pace={window.pace} state={window.state} size="gauge" label={meterLabel(name, window)} text={usedWords(window)} hidden /></span>
);

/** The top bar's meters, from 1024 px: a word only when a window is not under. A press or U opens the detail. */
export const UsageButton = memo(function UsageButton({ wanted = true }) {
  const meters = useMeters(wanted);
  useMinute();
  if (!meters) return null;
  return (
    <button type="button" className="usage" data-usage aria-haspopup="dialog" aria-keyshortcuts="U" title="Plan usage" onClick={(event) => openUsage(event.currentTarget)}>
      {meters.api ? <span className="uw"><span>Billed by use</span></span> : meters.windows.map((window) => <Window key={window.id} name={meters.name} window={window} />)}
      {meters.word && !meters.api ? <em className={`s-${meters.worst.tone}`}>{meters.word}</em> : null}
      <span className="visually-hidden">, plan usage: open the detail</span>
    </button>
  );
});

/** The meters as one row of the Desk's list, under 1024 px, where the top bar has no room for them. */
export const UsageRow = memo(function UsageRow() {
  const meters = useMeters();
  if (!meters) return null;
  // The window whose word the top bar says, else the 7-day one.
  const window = meters.api ? null : meters.worst.word ? meters.worst : meters.windows.find((one) => one.id === "seven_day") ?? meters.windows[0];
  const title = window ? `Plan usage ${window.short} ${usedWords(window)}` : "Plan usage: billed by use";
  const line = window ? rowLine(window) : "No plan window applies";
  return (
    <div className="rw usagerow"><button type="button" className="turnrow brief" data-usage aria-haspopup="dialog" aria-keyshortcuts="U" onClick={(event) => openUsage(event.currentTarget)}>
      <span className="kindico t-muted"><Icon name="gauge" size="s15" /></span><span className="ti">{title}</span><span className="age"><Icon name="chevron-right" size="s15" /></span><span className="turn"><span>{line}</span></span>
    </button></div>
  );
});

/** One window in the detail: its name and word, its percent, the 8 px meter, then its sentences. */
const Detail = ({ name, window }) => (
  <section className="uwin" aria-label={window.long}>
    <div className="uhead"><h3>{window.long}</h3>{window.word ? <em className={`s-${window.tone}`}>{window.word}</em> : null}<b className="num">{usedWords(window)}</b></div>
    <Meter share={window.used == null ? null : window.used / 100} cap={window.cap} pace={window.pace} state={window.state} size="big" label={meterLabel(name, window)} text={usedWords(window)} />
    <p>{sentencesOf(window).join(" ")}</p>
  </section>
);

/** The detail: one block per window, the legend, and the way to the Costs panel. It holds its place in the page while closed. */
export const UsageSheet = memo(function UsageSheet() {
  const read = useUsage();
  const meters = metersOf(read.data);
  const offline = Boolean(useStore(session).failed);
  useMinute();
  const { refetch, dataUpdatedAt } = read;
  useEffect(() => {
    const dialog = sheet();
    const outside = (event) => { if (event.target === dialog && !("settling" in dialog.dataset)) dialog.close(); };
    // An open reads again when its reading is a minute old, as a refresh would.
    const opened = (event) => { if (event.newState === "open" && Date.now() - dataUpdatedAt > 60_000) refetch(); };
    dialog.addEventListener("click", outside);
    dialog.addEventListener("toggle", opened);
    return () => {
      dialog.removeEventListener("click", outside);
      dialog.removeEventListener("toggle", opened);
    };
  }, [refetch, dataUpdatedAt]);
  useEffect(() => () => { if (sheet()?.open) sheet().close(); }, []);
  const age = meters ? `The account the runs use, ${readingAge(meters)}${offline ? ". Not read again while the connection is lost." : "."}` : null;
  return (
    <dialog id="usage" className="sheet usage" aria-labelledby="usage-title">
      <div className="shead"><h2 id="usage-title" tabIndex={-1}>Plan usage</h2><button type="button" className="iconbtn" data-action="usage-close" aria-label="Close" onClick={() => sheet().close()}><Icon name="x" size="s20" /></button></div>
      {meters ? <>
        <p className="uage">{age}</p>
        {meters.api ? <p>This account is billed by use: no plan window or usage cap applies to it.</p> : meters.windows.map((window) => <Detail key={window.id} name={meters.name} window={window} />)}
        {meters.api || meters.windows.every((window) => window.state === "none") ? null : <p className="legend">The line is the cap, the hatch is where new runs wait, and the tick under the bar is an even spend.</p>}
        <a className="ulink" href="/history?lens=costs" onClick={() => sheet().close()}>Open Costs for spend</a>
      </> : null}
    </dialog>
  );
});
