// Journals (DESIGN.md, Journals panel): what each trigger's runs keep between them, read-only. A
// journal's bodies and summaries are agent text, so each is a text child, never HTML or Markdown.
import { memo, useLayoutEffect, useRef, useState } from "react";
import { Icon } from "../components/Icon.jsx";
import { Time } from "../components/Text.jsx";
import { useStore } from "../hooks/useData.js";
import { useJournalDocuments, useJournalEntries, useJournals } from "../hooks/useJournals.js";
import { bodyText, counts, journalHref, keepWords, size, summary, usage, writer } from "../journals.js";
import { decoded } from "../pages.js";
import { failureWords, session } from "../session.js";
import { listClass, usePlace } from "./place.js";

// A body longer than this shows clipped, with "Show the whole entry".
const CLIP_LINES = 4;
const CLIP_CHARS = 240;

/** The trigger and part an address such as `/journals/daily/documents` names. */
function partsOf(href) {
  const [, trigger, part] = href.split(/[?#]/)[0].split("/").filter(Boolean);
  return { trigger: trigger ? decoded(trigger) : null, part: part === "documents" ? "documents" : "entries" };
}

export const Journals = memo(function Journals() {
  const { size, href } = usePlace();
  const { trigger, part } = partsOf(href ?? "/journals");
  return <div className={listClass(size, "list page")}>{trigger ? <Journal trigger={trigger} part={part} /> : <List size={size} />}</div>;
});

const Back = ({ href, label }) => <div className="top"><a className="back" href={href}><Icon name="chevron-left" size="s22" />{label}</a></div>;

/** What a read says before its rows: offline, an error with Retry, or loading. */
function Status({ read, what }) {
  const { failed } = useStore(session);
  const at = read.dataUpdatedAt ? new Date(read.dataUpdatedAt).toISOString() : null;
  if (read.error) {
    return <p className="note warn jstate" role="alert"><Icon name="circle-x" size="s15" /><span>{`Could not load ${what}: ${failureWords(read.error)}. Check that the daemon runs on its runner, then retry.`}</span><button type="button" className="btn secondary" onClick={() => read.refetch()}>Retry</button></p>;
  }
  if (failed && read.data) return <p className="stale" role="status">Reconnecting.{at ? <> Last update <Time iso={at} />.</> : null}</p>;
  if (!read.data) return <p className="empty" role="status">{`Loading ${what}…`}</p>;
  return null;
}

const Bar = ({ use, wide = false }) => (
  <span className={`jbar${use.near ? " near" : ""}${wide ? " wide" : ""}`} role="img" aria-label={use.label}><span style={{ width: use.pct }} /></span>
);

const List = memo(function List({ size }) {
  const read = useJournals();
  const listed = read.data?.journals ?? [];
  const n = listed.length;
  return (
    <>
      {size === "compact" ? <Back href="/more" label="More" /> : null}
      <div className="jhead"><h1>Journals</h1>{read.data ? <span className="meta">{`${n} ${n === 1 ? "trigger" : "triggers"}`}</span> : null}</div>
      <div className="scroll">
        <p className="cap jcap">What each automation keeps between its runs. Runs write here; you read.</p>
        <Status read={read} what="the journals" />
        {read.data && !n ? <p className="empty">No journals yet. An automation writes one with <code>journal_append</code> or <code>journal_put</code>, or you move its files in with <code>priory journal import</code>.</p> : null}
        <ul className="jlist">{listed.map((journal) => <Row key={journal.trigger} journal={journal} />)}</ul>
      </div>
    </>
  );
});

const Row = memo(function Row({ journal }) {
  const use = usage(journal.bytes, journal.limit);
  const last = journal.last == null ? "No entries yet" : summary(journal.last);
  return (
    <li><a href={journalHref(journal.trigger)}>
      <Icon name="journal" size="s20" />
      <span className="jrow">
        <span className="l1"><span className="mono">{journal.trigger}</span><span className="sp" /><Time iso={journal.written} /></span>
        <span className="l2">{last}</span>
        <span className="l3"><span className="num">{counts(journal)}</span><span className="sp" /><Bar use={use} /><span className={`num${use.near ? " t-warn" : ""}`}>{use.short}</span></span>
      </span>
    </a></li>
  );
});

const Journal = memo(function Journal({ trigger, part }) {
  const listed = useJournals();
  const journal = listed.data?.journals.find((each) => each.trigger === trigger);
  const use = journal && usage(journal.bytes, journal.limit);
  const reads = journal?.reads ?? [];
  return (
    <>
      <Back href="/journals" label="Journals" />
      <div className="jhead"><h1 className="mono">{trigger}</h1></div>
      <div className="scroll" data-journal="">
        {journal ? (
          <section className="jabout" aria-label="About this journal">
            <p className="jusage"><Bar use={use} wide /><span className={`num${use.near ? " t-warn" : ""}`}>{use.short}</span></p>
            {use.near ? <p className="note warn">{`${use.short}. Writes past ${size(journal.limit)} fail. Lower the trigger's keep, or prune with `}<code>priory journal prune</code>.</p> : null}
            <p className="cap">{keepWords(journal.keep)}{reads.length ? <>{" Also reads the journal of "}{reads.map((name, at) => <span key={name}>{at ? ", " : ""}<a className="mono" href={journalHref(name)}>{name}</a></span>)}.</> : null}</p>
          </section>
        ) : null}
        <div className="seg jtabs" role="tablist" aria-label="Journal parts">
          <a role="tab" href={journalHref(trigger)} aria-selected={part === "entries"}>Entries {journal ? <span className="num">{journal.entries}</span> : null}</a>
          <a role="tab" href={journalHref(trigger, "documents")} aria-selected={part === "documents"}>Documents {journal ? <span className="num">{journal.documents}</span> : null}</a>
        </div>
        {part === "documents" ? <Documents trigger={trigger} /> : <Entries trigger={trigger} />}
      </div>
    </>
  );
});

const Entries = memo(function Entries({ trigger }) {
  const [kind, setKind] = useState(null);
  const read = useJournalEntries(trigger, kind);
  const pages = read.data?.pages ?? [];
  const entries = pages.flatMap((page) => page.entries);
  const kinds = pages[0]?.kinds ?? [];
  const { fresh, unseen, top, list } = useArrivals(entries, kind);
  return (
    <>
      {kinds.length > 1 ? (
        <div className="chips jkinds" aria-label="Filter by kind">
          <button type="button" className="kind" aria-pressed={kind === null} onClick={() => setKind(null)}>All kinds</button>
          {kinds.map((each) => <button key={each} type="button" className="kind mono" aria-pressed={kind === each} onClick={() => setKind(each)}>{each}</button>)}
        </div>
      ) : null}
      <Status read={read} what={`the journal of ${trigger}`} />
      {unseen ? <button type="button" className="jnew" onClick={top}>{`${unseen} new`}</button> : null}
      {read.data && !entries.length ? <p className="empty">{`No entries in ${trigger}${kind ? ` of kind ${kind}` : ""}. Its runs add one each time they call `}<code>journal_append</code>.</p> : null}
      <ol className="jentries" ref={list}>{entries.map((entry) => <Entry key={entry.id} entry={entry} fresh={fresh.has(entry.id)} />)}</ol>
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
  const height = useRef(0);
  const [atTop, setAtTop] = useState(true);
  const [seen, setSeen] = useState({ scope, ids: "", all: null, fresh: new Set(), unseen: 0 });
  const ids = entries.map((entry) => entry.id).join("\n");
  // What arrived is derived as the entries change, as React keeps a value from the last render.
  // Another kind's entries, or none read yet, seed what is seen again.
  if (scope !== seen.scope || (!seen.all && ids)) setSeen({ scope, ids, all: ids ? new Set(ids.split("\n")) : null, fresh: new Set(), unseen: 0 });
  else if (ids !== seen.ids) {
    const now = ids ? ids.split("\n") : [];
    const added = seen.all ? now.filter((id) => !seen.all.has(id)) : [];
    setSeen({ ids, all: new Set([...(seen.all ?? []), ...now]), fresh: new Set([...seen.fresh, ...added]), unseen: atTop ? 0 : seen.unseen + added.length });
  } else if (atTop && seen.unseen) setSeen({ ...seen, unseen: 0 });
  useLayoutEffect(() => {
    const box = list.current?.closest(".scroll");
    if (!box) return undefined;
    // Rows put above a scrolled place move it down by their height, so the person's row stays.
    if (box.scrollTop > 0 && box.scrollHeight > height.current && height.current) box.scrollTop += box.scrollHeight - height.current;
    height.current = box.scrollHeight;
    const scrolled = () => setAtTop(box.scrollTop <= 0);
    box.addEventListener("scroll", scrolled, { passive: true });
    return () => box.removeEventListener("scroll", scrolled);
  }, [seen.ids]);
  const top = () => list.current?.closest(".scroll")?.scrollTo({ top: 0 });
  return { fresh: seen.fresh, unseen: seen.unseen, top, list };
}

const Entry = memo(function Entry({ entry, fresh }) {
  const [whole, setWhole] = useState(false);
  const text = bodyText(entry.body);
  const long = text.split("\n").length > CLIP_LINES || text.length > CLIP_CHARS;
  return (
    <li className={fresh ? "jentry fresh" : "jentry"}>
      <p className="l1"><span className="tag mono">{entry.kind}</span><span className="meta">{entry.task_id ? <a className="mono" href={`/tasks/${entry.task_id}`}>{writer(entry)}</a> : writer(entry)}</span><span className="sp" /><Time iso={entry.written} /></p>
      <p className="jsum">{summary(entry.body)}</p>
      <pre className={long && !whole ? "jbody clip" : "jbody"}>{text}</pre>
      {long ? <button type="button" className="ghost" aria-expanded={whole} onClick={() => setWhole(!whole)}>{whole ? "Show less" : "Show the whole entry"}</button> : null}
    </li>
  );
});

const Documents = memo(function Documents({ trigger }) {
  const read = useJournalDocuments(trigger, true);
  const documents = read.data?.documents ?? [];
  return (
    <>
      <Status read={read} what={`the documents of ${trigger}`} />
      {read.data && !documents.length ? <p className="empty">{`No documents in ${trigger}. Its runs put one with `}<code>journal_put</code>.</p> : null}
      <ul className="jdocs">{documents.map((document) => <Document key={document.name} document={document} />)}</ul>
      {documents.length ? <p className="cap jcap">A document keeps only its latest version on every runner. Older versions leave when the log is compacted.</p> : null}
    </>
  );
});

const Document = memo(function Document({ document }) {
  const [open, setOpen] = useState(false);
  const [copied, setCopied] = useState(false);
  const text = bodyText(document.body);
  const copy = () => navigator.clipboard?.writeText(text).then(() => setCopied(true), () => setCopied(false));
  const kb = Math.max(1, Math.round(document.bytes / 1024));
  return (
    <li>
      <button type="button" className="jdoc" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name="file-text" size="s20" />
        <span className="jrow"><span className="mono">{document.name}</span><span className="meta">{`Put by ${writer(document)} `}<Time iso={document.written} />{`. ${kb} KB.`}</span></span>
        <Icon name={open ? "chevron-up" : "chevron-down"} size="s15" />
      </button>
      {open ? (
        <div className="jopen">
          <pre className="jbody">{text}</pre>
          <p className="acts"><button type="button" className="btn secondary" onClick={copy}>{copied ? "Copied" : "Copy"}</button>{document.task_id ? <a className="btn ghost" href={`/tasks/${document.task_id}`}>Open its run</a> : null}</p>
        </div>
      ) : null}
    </li>
  );
});
