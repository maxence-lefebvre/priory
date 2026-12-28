// The search (DESIGN.md, Search): Ctrl K, Cmd K, `/` on a page with no filter, or its button opens
// it over any page. It answers as the person types, and only opens: a command opens its own form.
import { useQuery } from "@tanstack/react-query";
import { memo, useCallback, useEffect, useMemo, useReducer, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { flipMode } from "../appearance.js";
import { cache } from "../data.js";
import { useDesk, useStore } from "../hooks/useData.js";
import { usePlace } from "../pages/place.js";
import { newest } from "../queries.js";
import { go } from "../router.js";
import { request } from "../reads/request.js";
import { FILTERS, START, VIEW, answered, entered, filterCounts, findLocal, isEnter, itemKey, localItems, pullAddress, released, rows, selectedAt, serverItem, slow, statusLine, typed, viewed, wordsOf } from "../search.js";
import { api, failureWords, session } from "../session.js";
import { taskLabel } from "../tasks.js";
import { adding, changeAdd, openAdd } from "./AddSheet.jsx";
import { Icon } from "./Icon.jsx";
import { openKeys } from "./KeysSheet.jsx";
import { Mark, PARTY_MARK } from "./Mark.jsx";
import { closeOnBack } from "../sheets.js";
import { chord, searchOpener } from "./SearchButton.jsx";

const sheet = () => document.getElementById("search");
const close = () => sheet().close();

// How long typing settles before the server is asked, and how long it may take before the page says so.
const SETTLE_MS = 150;
const SLOW_MS = 1000;

/** Text with the words of its matches marked: `spans` are a passage's, data the server sent, drawn as text. */
const Spans = ({ spans }) => spans.map((span, at) => (span.match ? <b key={at} className="hit">{span.text}</b> : span.text));

export const Option = memo(function Option({ item, at, active, text, onPoint }) {
  const lead = item.party ? <Mark kind={PARTY_MARK[item.party] ?? "you"} /> : <Icon name={item.icon} size="s20" />;
  const meta = item.key ? <><span className="mono">{taskLabel(item.key)}</span>{item.meta ? `, ${item.meta}` : ""}</> : item.meta;
  return (
    // oxlint-disable-next-line jsx-a11y/click-events-have-key-events -- the field's arrows and Enter pick it, as a combobox's options
    <div id={`search-${at}`} role="option" tabIndex={-1} aria-selected={active ? "true" : "false"} className="sopt" onMouseDown={(event) => event.preventDefault()} onClick={() => pick(item, text)} onPointerMove={onPoint}>
      {lead}<span className="sbody"><span className={item.mono ? "st mono" : "st"}><Spans spans={item.spans} /></span>{meta ? <span className="sm">{meta}</span> : null}
        {item.passage ? <span className="sp2">&ldquo;<Spans spans={item.passage} />&rdquo;</span> : null}</span>
      {item.shortcut ? <kbd>{item.shortcut}</kbd> : active ? <span className="hint">Enter</span> : null}
    </div>
  );
});

/** Opens what a row names: its page, or the form its command opens. */
function pick(item, q) {
  close();
  if (item.act === "keys") return openKeys();
  if (item.act === "mode") return flipMode();
  if (item.act !== "add") return go(item.href);
  const { draft } = adding.get();
  if (!draft.text.trim()) changeAdd({ draft: { ...draft, text: q.trim() } });
  openAdd();
}

// Whether the server can be asked now.
const online = () => !session.get().failed && globalThis.navigator?.onLine !== false;

export const Search = memo(function Search() {
  const { layout } = usePlace();
  const desk = useDesk().data;
  const drafted = Boolean(useStore(adding).draft.text.trim());
  const failed = Boolean(useStore(session).failed);
  const [view, dispatch] = useReducer(viewed, VIEW);
  const [state, setState] = useState(START);
  const ask = useRef({ state: START, timers: [], abort: null, text: "" });
  // The handlers on the sheet read the text as it is now.
  useEffect(() => { ask.current.text = view.text; }, [view.text]);
  const update = (next) => {
    ask.current.state = next;
    setState(next);
  };

  // Asks the server for `q`, after typing settles. A newer ask drops the older one.
  const search = useCallback((q) => {
    const held = ask.current;
    held.timers.forEach(clearTimeout);
    held.abort?.abort();
    const next = typed(held.state, q, online());
    update(next);
    if (next.status !== "asking") return;
    const { seq } = next;
    const abort = new AbortController();
    held.abort = abort;
    held.timers = [
      setTimeout(() => api(`/api/search?q=${encodeURIComponent(next.q)}`, abort.signal).then(
        (body) => update(answered(held.state, seq, { results: body.results ?? [] })),
        (error) => error.name === "AbortError" || update(answered(held.state, seq, { status: error.status, message: error.status ? `the server answered ${error.status}` : failureWords(error) })),
      ), SETTLE_MS),
      setTimeout(() => update(slow(held.state, seq)), SLOW_MS),
    ];
  }, []);

  useEffect(() => {
    const dialog = sheet();
    const outside = (event) => { if (event.target === dialog) dialog.close(); };
    const closed = () => {
      dispatch({ type: "close" });
      searchOpener()?.focus();
    };
    // Each open asks again, so a reopened search shows what is true now.
    const opened = () => {
      dispatch({ type: "open" });
      if (ask.current.text.trim()) search(ask.current.text);
    };
    const back = () => { if (dialog.open && ask.current.text.trim()) search(ask.current.text); };
    dialog.addEventListener("click", outside);
    dialog.addEventListener("close", closed);
    dialog.addEventListener("opened", opened);
    globalThis.addEventListener("online", back);
    document.addEventListener("keydown", chord);
    return () => {
      dialog.removeEventListener("click", outside);
      dialog.removeEventListener("close", closed);
      dialog.removeEventListener("opened", opened);
      globalThis.removeEventListener("online", back);
      document.removeEventListener("keydown", chord);
      if (dialog.open) dialog.close();
    };
  }, [search]);

  // Back to the server once the page reconnects. The person's own Back or Forward closes it; the
  // app's own moves under it, such as the Desk opening its first ask, keep it open and focused.
  useEffect(() => {
    if (!failed && sheet().open && ask.current.text.trim()) search(ask.current.text);
  }, [failed, search]);
  useEffect(() => closeOnBack(sheet()), []);

  const typedText = (q) => {
    dispatch({ type: "type", text: q });
    search(q);
  };

  const { text, filter } = view;
  const words = wordsOf(text);
  const server = useMemo(() => (state.answered ? state.results.map((result) => serverItem(result, wordsOf(text))) : []), [state.results, state.answered, text]);
  // The factory's repositories, read from this server only once a pull request's address is typed.
  const repos = useQuery({ ...request(), enabled: pullAddress(text) !== null }).data?.repos ?? null;
  const local = useMemo(() => findLocal(localItems({ layout, desk, journals: newest(cache, "journals"), reports: newest(cache, "reports") }), text, { drafted, repos }), [layout, desk, text, drafted, repos]);
  const counts = filterCounts(server);
  const list = rows(server, local, counts.all ? filter : "all");
  const at = selectedAt(view, list);
  const found = list.filter((item) => item.group !== "Do").length;
  // Whether the server searched the tasks for this text: offline, failed or still asking, it did not.
  const searched = state.status === "idle" && state.answered === state.q;
  const line = view.held ? "Opens the first result once the search answers…" : view.note ?? statusLine(state);
  const opening = released(view, state, list);

  useEffect(() => {
    document.getElementById(`search-${at}`)?.scrollIntoView({ block: "nearest" });
  }, [at]);
  // A held Enter opens once, and drops its hold before the sheet's close event says so. One it
  // cannot open drops, and the search stays open with the line that says why.
  useEffect(() => {
    if (!opening) return;
    if (opening.drop) return dispatch({ type: "drop", note: opening.note });
    dispatch({ type: "close" });
    pick(opening.pick, text);
  }, [opening, text]);

  const keyDown = (event) => {
    const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
    if (step && list.length) {
      event.preventDefault();
      dispatch({ type: "move", step, list });
    } else if (isEnter(event.nativeEvent)) {
      event.preventDefault();
      const enter = entered(view, state, list);
      if (enter?.hold) dispatch({ type: "hold" });
      else if (enter) pick(enter.pick, text);
    }
  };

  return createPortal(<>
    <div className="stop"><button type="button" className="ghost sclose" data-action="search-close" onClick={close}><Icon name="chevron-left" size="s20" />Close</button></div>
    <div className="sfield"><Icon name="search" size="s20" />
      <input id="search-q" type="text" inputMode="search" role="combobox" aria-label="Search or run" aria-expanded="true" aria-controls="search-list" aria-autocomplete="list" aria-activedescendant={list.length ? `search-${at}` : undefined}
        placeholder="Search tasks, pages and commands" autoComplete="off" spellCheck="false" enterKeyHint="go" value={text} onChange={(event) => typedText(event.target.value)} onKeyDown={keyDown} />
      <button type="button" className="esc" aria-label="Close" onClick={close}><kbd>Esc</kbd></button></div>
    {counts.all ? (
      <div className="chips sfilters" role="group" aria-label="Show">{FILTERS.map(([name, label]) => (
        <button key={name} type="button" className="kind" aria-pressed={filter === name ? "true" : "false"} onMouseDown={(event) => event.preventDefault()} onClick={() => dispatch({ type: "filter", filter: name })}>{label} <span className="num">{counts[name]}</span></button>
      ))}</div>
    ) : null}
    <p className={`sstatus${state.status === "failed" && !view.held ? " t-danger" : ""}`} role="status">{line ? <><Icon name={view.held || state.status === "slow" ? "clock" : "unplug"} size="s15" />{line}</> : null}</p>
    <p className="sr" role="status">{words.length ? (found ? `${found} found` : `Nothing found for ${text.trim()}`) : ""}</p>
    <div id="search-list" role="listbox" aria-label="Results">{list.map((item, index) => <SearchRow key={itemKey(item)} item={item} at={index} active={index === at} text={text} onPoint={() => dispatch({ type: "point", key: itemKey(item) })} />)}</div>
    {words.length && !found ? <p className="empty">{`No ${searched ? "task, page" : "page"} or setting holds “${text.trim()}”.`}</p> : null}
  </>, sheet());
});

const SearchRow = ({ item, at, active, text, onPoint }) => <>
  {item.first ? <div role="presentation" className="sgroup">{item.first.name} <span className="num">{item.first.count}</span></div> : null}
  <Option item={item} at={at} active={active} text={text} onPoint={onPoint} />
</>;
