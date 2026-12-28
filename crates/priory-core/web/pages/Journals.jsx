// Journals (DESIGN.md, Journals panel): what each trigger's runs keep between them, read-only. A
// journal's string bodies render as agent markdown, through Markdown; summaries stay text.
import { BackTop } from "../components/PhonePage.jsx";
import { TitleBar } from "../components/TitleBar.jsx";
import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Icon } from "../components/Icon.jsx";
import { PageState } from "../components/PageState.jsx";
import { Markdown } from "../components/Md.jsx";
import { Time } from "../components/Text.jsx";
import { useStore } from "../hooks/useData.js";
import { useJournalDocument, useJournalDocuments, useJournalEntries, useJournals, useOwners } from "../hooks/useJournals.js";
import { arrive, bodyText, counts, journalHref, keepWords, size, summary, usage, writer } from "../journals.js";
import { decoded } from "../pages.js";
import { session } from "../session.js";
import { listClass, usePlace } from "./place.js";

// A body longer than this shows clipped, with "Show the whole entry".
const CLIP_LINES = 4;
const CLIP_CHARS = 240;

/** The trigger and part an address such as `/journals/daily/documents` or `/menu/journals/daily` names. */
function partsOf(href) {
  const path = href.split(/[?#]/)[0].split("/").filter(Boolean);
  const [, trigger, part] = path[0] === "menu" ? path.slice(1) : path;
  return { trigger: trigger ? decoded(trigger) : null, part: part === "documents" ? "documents" : "entries" };
}

/** The entry an address's hash names, as `#entry-ID`, or null. */
export const entryIn = (href) => decoded(/#entry-(.+)$/.exec(href ?? "")?.[1] ?? "") || null;

export const Journals = memo(function Journals() {
  const { size, href } = usePlace();
  const path = href ?? "/journals";
  const { trigger, part } = partsOf(path);
  // An old address waits for what the abbots own, then moves, so nothing opens on it before it does.
  // The page reads them once and hands them down: a part that read them itself would read a failed
  // read again as it mounts, and its wait would unmount it again.
  const owners = useOwners();
  const moving = trigger && !path.startsWith("/menu") && owners === undefined;
  return (
    <div className={listClass(size, "list page")}>
      {moving ? <div className="scroll"><PageState what={`the journal of ${trigger}`} /></div>
        : trigger ? <Journal trigger={trigger} part={part} target={entryIn(path)} owners={owners} /> : <List size={size} owners={owners} />}
    </div>
  );
});

const Back = ({ href, label }) => <BackTop href={href} label={label} />;

/** What a read says before its rows: the page's skeleton or its error until the first read lands, then whether it is stale. */
const Status = memo(function Status({ read, what, shape = "rows" }) {
  const { failed } = useStore(session);
  if (!read.data) return <PageState what={what} error={read.error} shape={shape} onRetry={() => read.refetch()} />;
  if (!failed && !read.error) return null;
  const at = read.dataUpdatedAt ? new Date(read.dataUpdatedAt).toISOString() : null;
  return <p className="stale" role="status">Reconnecting.{at ? <> Last update <Time iso={at} />.</> : null}</p>;
});

const Bar = ({ use }) => (
  <span className={`jbar${use.near ? " near" : ""}`} role="img" aria-label={use.label}><span style={{ width: use.pct }} /></span>
);

const List = memo(function List({ size, owners }) {
  const read = useJournals();
  const listed = read.data?.journals ?? [];
  const n = listed.length;
  const meta = read.data ? <span className="meta">{`${n} ${n === 1 ? "trigger" : "triggers"}`}</span> : null;
  return (
    <>
      {size === "compact" ? <><Back href="/menu?group=journals" label="Settings" /><div className="jhead"><h1>Journals</h1>{meta}</div></>
        : <TitleBar title="Journals" back={{ href: "/menu?group=journals", label: "Settings" }}>{meta}</TitleBar>}
      <div className="scroll">
        <p className="cap jcap">What each automation keeps between its runs. Runs write here; you read.</p>
        <Status read={read} what="the journals" />
        {read.data && !n ? <p className="empty">No journals yet. An automation writes one with <code>journal_append</code> or <code>journal_put</code>, or you move its files in with <code>priory journal import</code>.</p> : null}
        <ul className="jlist">{listed.map((journal) => <Row key={journal.trigger} journal={journal} owners={owners} />)}</ul>
      </div>
    </>
  );
});

const Row = memo(function Row({ journal, owners }) {
  const use = usage(journal.bytes, journal.limit);
  const last = journal.summary ? summary(journal.summary) : "No entries yet";
  return (
    <li><a href={journalHref(journal.trigger, "entries", owners)}>
      <Icon name="journal" size="s20" />
      <span className="jrow">
        <span className="l1"><span className="mono">{journal.trigger}</span><span className="sp" /><Time iso={journal.written} /></span>
        <span className="l2">{last}</span>
        <span className="l3"><span className="num">{counts(journal)}</span><span className="sp" /><Bar use={use} /><span className={`num${use.near ? " t-warn" : ""}`}>{use.short}</span></span>
      </span>
    </a></li>
  );
});

const Journal = memo(function Journal({ trigger, part, target, owners }) {
  const compact = usePlace().size === "compact";
  return (
    <>
      {compact ? <><Back href="/menu/journals" label="Journals" /><div className="jhead"><h1 className="mono">{trigger}</h1></div></>
        : <TitleBar back={{ href: "/menu/journals", label: "Journals" }} crumb={<h1 className="tkey mono">{trigger}</h1>} kind="titlebarback" />}
      <div className="scroll" data-journal=""><JournalReader trigger={trigger} documents={part === "documents"} target={target} owners={owners} /></div>
    </>
  );
});

/**
 * A journal's usage, its entries and its documents, in the scroll box around it: Settings' page or
 * its abbot's. It arrives at its documents with `documents`, or at the entry `target`. `owners` is
 * what the abbots own, as its page read it, for the links to the journals it reads.
 */
export const JournalReader = memo(function JournalReader({ trigger, owners, documents = false, target = null, journals = null }) {
  const listed = useJournals();
  const journal = listed.data?.journals.find((each) => each.trigger === trigger);
  const use = journal && usage(journal.bytes, journal.limit);
  const reads = journal?.reads ?? [];
  const heading = useRef(null);
  useEffect(() => {
    if (documents) heading.current?.scrollIntoView({ block: "start" });
  }, [documents, trigger]);
  return (
    <>
      {journal ? (
        <section className="jabout" aria-label="About this journal">
          <p className="jline"><span className={use.near ? "t-warn" : undefined}>{`Journal, ${use.short}`}</span>{keepWords(journal.keep)}{reads.length ? <>{". Also reads "}{reads.map((name, at) => <span key={name}>{at ? ", " : ""}<a className="mono" href={journalHref(name, "entries", owners)}>{name}</a></span>)}</> : null}</p>
          {use.near ? <p className="note warn">{`Writes past ${size(journal.limit)} fail. Lower the trigger's keep, or prune with `}<code>priory journal prune</code>.</p> : null}
        </section>
      ) : null}
      <Entries trigger={trigger} target={listed.data ? target : null} journals={journals} />
      <h2 className="ah" id="documents" ref={heading}>{"Documents "}{journal ? <span className="t-dim num">{journal.documents}</span> : null}</h2>
      <Documents trigger={trigger} />
    </>
  );
});

// How many pages of older entries a link to one entry reads to find it.
const SEEK_PAGES = 10;

const Entries = memo(function Entries({ trigger, target, journals = null }) {
  const [kind, setKind] = useState(null);
  const read = useJournalEntries(trigger, kind);
  const pages = read.data?.pages ?? [];
  const entries = pages.flatMap((page) => page.entries);
  const kinds = pages[0]?.kinds ?? [];
  const { fresh, unseen, top, list } = useArrivals(entries, kind);
  // A link to one entry lands on it once, reading older pages until it shows. The usage above it
  // is read first, so nothing arrives above it after.
  const found = useRef(null);
  const shown = target != null && entries.some((entry) => String(entry.id) === target);
  useEffect(() => {
    if (target == null || found.current === target) return;
    if (shown) {
      found.current = target;
      list.current?.querySelector(`[data-id="${CSS.escape(target)}"]`)?.scrollIntoView({ block: "start" });
    } else if (read.hasNextPage && !read.isFetchingNextPage && pages.length < SEEK_PAGES) read.fetchNextPage();
  }, [target, shown, read, pages.length, list]);
  return (
    <>
      {journals || kinds.length > 1 ? (
        <div className="jmenus">
          {journals}
          {kinds.length > 1 ? <label className="chip"><span>Kind</span><select value={kind ?? ""} onChange={(event) => setKind(event.target.value || null)}>
            <option value="">All kinds</option>{kinds.map((each) => <option key={each} value={each}>{each}</option>)}
          </select><Icon name="chevron-down" size="s13" /></label> : null}
        </div>
      ) : null}
      <Status read={read} what={`the journal of ${trigger}`} />
      {unseen ? <button type="button" className="jnew" onClick={top}>{`${unseen} new`}</button> : null}
      {read.data && !entries.length ? <p className="empty">{`No entries in ${trigger}${kind ? ` of kind ${kind}` : ""}. Its runs add one each time they call `}<code>journal_append</code>.</p> : null}
      <ol className="jentries" ref={list}>{entries.map((entry) => <Entry key={entry.id} entry={entry} fresh={fresh.has(entry.id)} here={String(entry.id) === target} />)}</ol>
      {read.isFetchingNextPage ? <p className="empty" role="status">Loading older entries…</p> : read.hasNextPage ? <button type="button" className="btn secondary jolder" onClick={() => read.fetchNextPage()}>Show older entries</button> : null}
    </>
  );
});

/**
 * Which entries arrived since the first draw, to fade in; how many arrived while the person had
 * scrolled, kept above their place; and the ref of the list, whose scroll box is its parent's.
 */
function useArrivals(entries, scope) {
  const list = useRef(null);
  const [atTop, setAtTop] = useState(true);
  const ids = entries.map((entry) => entry.id);
  const [seen, setSeen] = useState(() => arrive(null, ids, scope, true));
  // What arrived is derived as the entries change, as React keeps a value from the last render.
  const next = arrive(seen, ids, scope, atTop);
  if (next !== seen) setSeen(next);
  const anchor = useRef(null);
  useLayoutEffect(() => {
    const box = list.current?.closest(".scroll");
    if (!box) return undefined;
    // The first row the person sees, and where: what arrives above it, rows or the pill, leaves it there.
    const mark = () => {
      const top = box.getBoundingClientRect().top;
      const row = [...list.current.children].find((each) => each.getBoundingClientRect().bottom > top);
      anchor.current = row && box.scrollTop > 0 ? { id: row.dataset.id, top: row.getBoundingClientRect().top } : null;
    };
    const held = anchor.current && [...list.current.children].find((each) => each.dataset.id === anchor.current.id);
    if (held && seen.above) box.scrollTop += held.getBoundingClientRect().top - anchor.current.top;
    mark();
    const scrolled = () => {
      setAtTop(box.scrollTop <= 0);
      mark();
    };
    box.addEventListener("scroll", scrolled, { passive: true });
    return () => box.removeEventListener("scroll", scrolled);
  }, [seen]);
  const top = () => list.current?.closest(".scroll")?.scrollTo({ top: 0 });
  return { fresh: seen.fresh, unseen: seen.unseen, top, list };
}

// A string body is agent markdown, or with `source` its stored text. An object body stays its JSON.
const Body = ({ body, text, className, source }) => {
  if (typeof body !== "string") return <pre className={className}>{text}</pre>;
  return source ? <pre className={className}>{body}</pre> : <div className={`${className} jmd`}><Markdown text={body} /></div>;
};

const Entry = memo(function Entry({ entry, fresh, here }) {
  const [whole, setWhole] = useState(false);
  const [source, setSource] = useState(false);
  const text = bodyText(entry.body);
  const long = text.split("\n").length > CLIP_LINES || text.length > CLIP_CHARS;
  const markdown = typeof entry.body === "string";
  return (
    <li className={fresh ? "jentry fresh" : "jentry"} data-id={entry.id} id={`entry-${entry.id}`} aria-current={here ? "true" : undefined}>
      <p className="l1"><span className="tag mono">{entry.kind}</span><span className="meta">{entry.task_id ? <a className="mono" href={`/tasks/${entry.task_id}`}>{writer(entry)}</a> : writer(entry)}</span><span className="sp" /><Time iso={entry.written} />
        {markdown ? <button type="button" className="ghost jsrc" aria-pressed={source ? "true" : "false"} onClick={() => setSource(!source)}>Source</button> : null}</p>
      {markdown ? null : <p className="jsum">{summary(entry.body)}</p>}
      <Body body={entry.body} text={text} source={source} className={long && !whole ? "jbody clip" : "jbody"} />
      {long ? <button type="button" className="ghost" aria-expanded={whole} onClick={() => setWhole(!whole)}>{whole ? "Show less" : "Show the whole entry"}</button> : null}
    </li>
  );
});

const Documents = memo(function Documents({ trigger }) {
  const read = useJournalDocuments(trigger);
  const documents = read.data?.documents ?? [];
  return (
    <>
      <Status read={read} what={`the documents of ${trigger}`} />
      {read.data && !documents.length ? <p className="empty">{`No documents in ${trigger}. Its runs put one with `}<code>journal_put</code>.</p> : null}
      <ul className="jdocs">{documents.map((document) => <Document key={document.name} trigger={trigger} document={document} />)}</ul>
      {documents.length ? <p className="cap jcap">A document keeps only its latest version on every runner. Older versions leave when the log is compacted.</p> : null}
    </>
  );
});

const Document = memo(function Document({ trigger, document }) {
  const [open, setOpen] = useState(false);
  const kb = Math.max(1, Math.round(document.bytes / 1024));
  return (
    <li>
      <button type="button" className="jdoc" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name="file-text" size="s20" />
        <span className="jrow"><span className="mono">{document.name}</span><span className="meta">{`Put by ${writer(document)} `}<Time iso={document.written} />{`. ${kb} KB.`}</span></span>
        <Icon name={open ? "chevron-up" : "chevron-down"} size="s15" />
      </button>
      {open ? <Opened trigger={trigger} document={document} /> : null}
    </li>
  );
});

/** An opened document: its body, read only once it opens, with Copy and Open its run. */
const Opened = memo(function Opened({ trigger, document }) {
  const read = useJournalDocument(trigger, document.name);
  const [copied, setCopied] = useState(false);
  const text = read.data ? bodyText(read.data.body) : "";
  const copy = () => navigator.clipboard?.writeText(text).then(() => setCopied(true), () => setCopied(false));
  return (
    <div className="jopen">
      <Status read={read} what={`the document ${document.name}`} shape="detail" />
      {read.data ? <Body body={read.data.body} text={text} className="jbody" /> : null}
      <p className="acts">{read.data ? <button type="button" className="btn secondary" onClick={copy}>{copied ? "Copied" : "Copy"}</button> : null}{document.task_id ? <a className="btn ghost" href={`/tasks/${document.task_id}`}>Open its run</a> : null}</p>
    </div>
  );
});
