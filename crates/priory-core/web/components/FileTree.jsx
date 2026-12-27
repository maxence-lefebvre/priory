// The review's files as a tree by folder (DESIGN.md, Review): one tab stop, the arrow keys move and
// fold as in a file manager, Enter opens a file in the diff, and the filter keeps the files it names.
import { memo, useEffect, useMemo, useRef, useState } from "react";
import { marked } from "../diffs.js";
import { countOf, foldersOf, keyed, rowsOf } from "../filetree.js";
import { kindOf } from "../reading.js";
import { Icon } from "./Icon.jsx";

const NO_DRAFTS = new Map();

const Lines = memo(function Lines({ added, deleted }) {
  return <span className="rvlines num">{added ? <span className="add">{`+${added}`}</span> : null}{deleted ? <span className="del">{`-${deleted}`}</span> : null}</span>;
});

/** The person's drafts on a file or under a folder, in gold, which marks what is theirs. */
const Drafts = memo(function Drafts({ count }) {
  return count ? <span className="ftdrafts" role="img" aria-label={count === 1 ? "1 draft" : `${count} drafts`}>{count}</span> : null;
});

const Row = memo(function Row({ row, on, current, folded, viewed, count, drafts, steps, step, onOpen, onFold, onFocus, onViewed, onKeyDown }) {
  const shown = marked(row.name);
  const folder = row.kind === "folder";
  const kind = folder ? null : kindOf(row.node);
  const tag = kind ? (kind.short ?? kind.tag) : null;
  return (
    <li role="treeitem" id={`ft-${row.key}`} aria-level={row.depth + 1} aria-expanded={folder ? !folded : undefined} aria-selected={current}
      aria-current={current ? "true" : undefined} tabIndex={on ? 0 : -1} data-depth={Math.min(row.depth, 8)} data-key={row.key} data-path={row.path}
      className={`ftrow ${folder ? "folder" : "file"}${current ? " current" : ""}${shown.hidden ? " hidden-chars" : ""}`}
      onFocus={onFocus} onKeyDown={onKeyDown} onClick={() => (folder ? onFold(row.path, !folded) : onOpen(row.node))}>
      {folder ? <Icon name={folded ? "chevron-right" : "chevron-down"} size="s15" />
        : <input type="checkbox" tabIndex={-1} checked={viewed} aria-label={`Viewed ${shown.text}`} onClick={(event) => event.stopPropagation()} onChange={(event) => onViewed(row.node, event.target.checked)} />}
      <span className="ftname mono"><span className="ftn">{shown.text}</span>{folder ? <span className="ftsub">{`${count.files} ${count.files === 1 ? "file" : "files"}, ${count.viewed} viewed `}<Lines added={count.added} deleted={count.deleted} /><Drafts count={count.drafts} /></span> : null}</span>
      {folder ? null : <span className="ftend">{tag ? <span className="ftmeta">{tag}</span> : null}<Drafts count={drafts} />{steps?.length ? <span className="ftsteps" aria-label={steps.length === 1 ? `step ${steps[0]}` : `steps ${steps.join(", ")}`}>{steps.map((n) => <span key={n} className={n === step ? "on" : undefined}>{n}</span>)}</span> : null}<Lines added={row.node.added} deleted={row.node.deleted} /></span>}
    </li>
  );
});

/**
 * `tree` from filetree.js, `current` the file the diff shows, `marks` the folds and views kept for
 * the pull request, `isViewed(file)`, and the acts: `onOpen(file)`, `onFold(paths, on)`, `onViewed(file, on)`.
 * V is the page's: it marks the file the bar names, wherever the focus is. Enter opens the row.
 * A row is found by its key, of its kind and its file: a folder can have a deleted file's path.
 * With a guide, `steps` maps a file to the numbers of the steps that show it, `step` is the step
 * walked now, and `only` the files a choice above the tree keeps, as the guide's outside.
 */
export const FileTree = memo(function FileTree({ tree, current, folded, isViewed, onOpen, onFold, onViewed, filterRef, drafts = NO_DRAFTS, steps = null, step = null, only = null, above = null }) {
  const [filter, setFilter] = useState("");
  const foldedSet = useMemo(() => new Set(folded), [folded]);
  const rows = useMemo(() => rowsOf(tree, { folded: foldedSet, filter, only }), [tree, foldedSet, filter, only]);
  const [at, setAt] = useState(0);
  const list = useRef(null);
  const focused = useRef(false);
  const currentAt = rows.findIndex((row) => row.kind === "file" && row.node === current);
  const currentKey = rows[currentAt]?.key ?? "";
  // The tab stop follows the file on screen until the person moves in the tree.
  const stop = Math.min(focused.current ? at : currentAt >= 0 ? currentAt : at, rows.length - 1);
  useEffect(() => {
    if (focused.current) list.current?.querySelector(`[data-key="${CSS.escape(rows[stop]?.key ?? "")}"]`)?.focus();
  }, [stop, rows]);
  // The file on screen stays in sight in the tree, which scrolls on its own: the frame never moves.
  useEffect(() => {
    const box = list.current;
    const row = box?.querySelector(`[data-key="${CSS.escape(currentKey)}"]`);
    if (!row || focused.current) return;
    const top = row.getBoundingClientRect().top - box.getBoundingClientRect().top;
    if (top < 0 || top + row.offsetHeight > box.clientHeight) box.scrollTop += top - box.clientHeight / 3;
  }, [currentKey]);
  const onKeyDown = (event) => {
    if (event.target.tagName === "INPUT" && event.target.type === "search") return;
    const done = keyed(rows, stop, event, foldedSet);
    if (!done) return;
    event.preventDefault();
    event.stopPropagation();
    if ("at" in done) setAt(done.at);
    if (done.fold) onFold([done.fold], true);
    if (done.unfold) onFold([done.unfold], false);
    if (done.foldAll) onFold(foldersOf(tree), true);
    if (done.open) onOpen(done.open);
  };
  const counts = useMemo(() => new Map(rows.filter((row) => row.kind === "folder").map((row) => [row.key, countOf(row.node, isViewed, drafts)])), [rows, isViewed, drafts]);
  const all = foldersOf(tree);
  const allFolded = all.length > 0 && all.every((path) => foldedSet.has(path));
  return (
    <div className="ftree">
      <div className="ftfind">
        <label className="field search"><Icon name="search" size="s15" /><input ref={filterRef} type="search" data-search placeholder="Filter files" aria-label="Filter files" aria-keyshortcuts="/" value={filter} onChange={(event) => setFilter(event.target.value)} onKeyDown={(event) => {
          if (event.key === "Escape" && filter) {
            event.preventDefault();
            event.stopPropagation();
            setFilter("");
          }
          if (event.key === "ArrowDown" && rows.length) {
            event.preventDefault();
            focused.current = true;
            setAt(0);
            list.current?.querySelector("[data-key]")?.focus();
          }
        }} /><kbd>/</kbd></label>
        {all.length ? <button type="button" className="ghost" onClick={() => onFold(all, !allFolded)}>{allFolded ? "Unfold all" : "Fold all"}</button> : null}
      </div>
      {above}
      {rows.length ? (
        <ul ref={list} role="tree" aria-label="Files" className="ftlist" onFocus={() => (focused.current = true)} onBlur={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget)) focused.current = false;
        }}>
          {rows.map((row, index) => (
            <Row key={row.key} row={row} on={index === stop} current={row.key === currentKey} folded={row.kind === "folder" && foldedSet.has(row.path)} viewed={row.kind === "file" && isViewed(row.node)}
              steps={row.kind === "file" ? steps?.get(row.node) : undefined} step={step}
              count={counts.get(row.key)} drafts={row.kind === "file" ? drafts.get(row.path) ?? 0 : 0} onOpen={onOpen} onFold={(path, on) => onFold([path], on)} onFocus={() => setAt(index)} onViewed={onViewed} onKeyDown={onKeyDown} />
          ))}
        </ul>
      ) : <p className="note">{filter ? `No file's path holds “${filter}”.` : "No file is left out of the guide."}</p>}
    </div>
  );
});
