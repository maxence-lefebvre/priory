// The search (DESIGN.md, Search): Ctrl K, Cmd K, `/` on a page with no filter, or its button opens
// it over any page. It answers as the person types, and only opens: a command opens its own form.
import { memo, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { cache } from "../data.js";
import { useDesk } from "../hooks/useData.js";
import { usePlace } from "../pages/place.js";
import { newest } from "../queries.js";
import { go } from "../router.js";
import { FILTERS, START, answered, filterCounts, findLocal, localItems, rows, serverItem, slow, statusLine, typed, wordsOf } from "../search.js";
import { api, failureWords, session } from "../session.js";
import { taskLabel } from "../tasks.js";
import { adding, changeAdd, openAdd } from "./AddSheet.jsx";
import { Icon } from "./Icon.jsx";
import { openKeys } from "./KeysSheet.jsx";
import { Mark, PARTY_MARK } from "./Mark.jsx";
import { chord, searchOpener } from "./SearchButton.jsx";

const sheet = () => document.getElementById("search");
const close = () => sheet().close();

// How long typing settles before the server is asked, and how long it may take before the page says so.
const SETTLE_MS = 80;
const SLOW_MS = 1000;

/** Text with the words of its matches marked: `spans` are a passage's, data the server sent, drawn as text. */
const Spans = ({ spans }) => spans.map((span, at) => (span.match ? <b key={at} className="hit">{span.text}</b> : span.text));

export const Option = memo(function Option({ item, at, active, text, onPoint }) {
  const lead = item.party ? <Mark kind={PARTY_MARK[item.party] ?? "you"} /> : <Icon name={item.icon} size="s20" />;
  const meta = item.key ? <><span className="mono">{taskLabel(item.key)}</span>{item.meta ? `, ${item.meta}` : ""}</> : item.meta;
  return (
    // oxlint-disable-next-line jsx-a11y/click-events-have-key-events -- the field's arrows and Enter pick it, as a combobox's options
    <div id={`search-${at}`} role="option" tabIndex={-1} aria-selected={active ? "true" : "false"} className="sopt" onMouseDown={(event) => event.preventDefault()} onClick={() => pick(item, text)} onPointerMove={() => onPoint(at)}>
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
  if (item.act !== "add") return go(item.href);
  const { draft } = adding.get();
  if (!draft.text.trim()) changeAdd({ draft: { ...draft, text: q.trim() } });
  openAdd();
}

export const Search = memo(function Search() {
  const { layout } = usePlace();
  const desk = useDesk().data;
  const [text, setText] = useState("");
  const [filter, setFilter] = useState("all");
  const [active, setActive] = useState(0);
  const [state, setState] = useState(START);
  const ask = useRef({ state: START, timers: [], abort: null });
  const update = (next) => {
    ask.current.state = next;
    setState(next);
  };

  useEffect(() => {
    const dialog = sheet();
    const outside = (event) => { if (event.target === dialog) dialog.close(); };
    const closed = () => searchOpener()?.focus();
    dialog.addEventListener("click", outside);
    dialog.addEventListener("close", closed);
    document.addEventListener("keydown", chord);
    return () => {
      dialog.removeEventListener("click", outside);
      dialog.removeEventListener("close", closed);
      document.removeEventListener("keydown", chord);
      if (dialog.open) dialog.close();
    };
  }, []);

  const typedText = (q) => {
    setText(q);
    setActive(0);
    const held = ask.current;
    held.timers.forEach(clearTimeout);
    held.abort?.abort();
    const next = typed(held.state, q.slice(0, 200), !session.get().failed && globalThis.navigator?.onLine !== false);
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
  };

  const words = wordsOf(text);
  const server = useMemo(() => (state.answered ? state.results.map((result) => serverItem(result, wordsOf(text))) : []), [state.results, state.answered, text]);
  const local = useMemo(() => findLocal(localItems({ layout, desk, journals: newest(cache, "journals"), reports: newest(cache, "reports") }), text), [layout, desk, text]);
  const counts = filterCounts(server);
  const list = rows(server, local, filter);
  const at = Math.min(active, list.length - 1);
  const line = statusLine(state);
  const found = list.filter((item) => item.group !== "Do").length;
  // Whether the server searched the tasks for this text: offline, failed or still asking, it did not.
  const searched = state.status === "idle" && state.answered === state.q;

  useEffect(() => {
    document.getElementById(`search-${at}`)?.scrollIntoView({ block: "nearest" });
  }, [at]);

  const keyDown = (event) => {
    const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
    if (step && list.length) {
      event.preventDefault();
      setActive((at + step + list.length) % list.length);
    } else if (event.key === "Enter" && list[at]) {
      event.preventDefault();
      pick(list[at], text);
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
        <button key={name} type="button" className="kind" aria-pressed={filter === name ? "true" : "false"} onMouseDown={(event) => event.preventDefault()} onClick={() => { setFilter(name); setActive(0); }}>{label} <span className="num">{counts[name]}</span></button>
      ))}</div>
    ) : null}
    {line ? <p className={`sstatus${state.status === "failed" ? " t-danger" : ""}`}><Icon name={state.status === "slow" ? "clock" : "unplug"} size="s15" />{line}</p> : null}
    <p className="sr" role="status">{words.length ? (found ? `${found} found` : `Nothing found for ${text.trim()}`) : ""}</p>
    <div id="search-list" role="listbox" aria-label="Results">{list.map((item, index) => <SearchRow key={`${item.group} ${item.href ?? item.act} ${item.title}`} item={item} at={index} active={index === at} text={text} onPoint={setActive} />)}</div>
    {words.length && !found ? <p className="empty">{`No ${searched ? "task, page" : "page"} or setting holds “${text.trim()}”.`}</p> : null}
  </>, sheet());
});

const SearchRow = ({ item, at, active, text, onPoint }) => <>
  {item.first ? <div role="presentation" className="sgroup">{item.first.name} <span className="num">{item.first.count}</span></div> : null}
  <Option item={item} at={at} active={active} text={text} onPoint={onPoint} />
</>;
