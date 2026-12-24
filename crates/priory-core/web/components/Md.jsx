// Agent markdown as React elements, never an HTML string. Agent text is untrusted: raw HTML, a
// link that is not https: and a directive show as their source text, and an image never loads.
import { Component, Fragment, createContext, memo, useContext, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { holder, plain, sourceOf, subscribe, visible } from "../md.js";
import { autolink } from "../links.js";
import { useLinks } from "../hooks/useData.js";
import { spanNodes } from "./Text.jsx";
import { Icon } from "./Icon.jsx";

// `number(row)`, when set, gives a table row's `{ button, on }`: a plan ask's pick of that row's line. `strict`
// is a plan ask, where a person approves what they see, so no part of the source may be hidden.
const Source = createContext({ repo: null, source: "", number: null, strict: false });

const InLink = createContext(false);
const InBlock = createContext(false);
const DEPTH = 32;
const BLOCKS = new Set(["root", "blockquote", "listItem", "containerDirective"]);

const CALLOUTS = { note: ["message-text", "Note"], risk: ["triangle-alert", "Risk"], decision: ["check", "Decision"] };
const labelOf = (node) => (node.children[0]?.data?.directiveLabel ? node.children[0] : null);

// The one opening line each block takes. The parser keeps the last of a repeated key and drops some
// text, so its attributes cannot say what a person sees.
const OPEN = {
  callout: /^(:{3,})callout\{kind=(?:note|risk|decision)\}[ \t]*$/,
  details: /^(:{3,})details\[.*\][ \t]*$/,
  before: /^(:{3,})before[ \t]*$/,
  after: /^(:{3,})after[ \t]*$/,
};
// The parser closes an open block at the end of its parent, so the last line must be a fence of at
// least the opening's colons.
const CLOSE = /^[ \t>]*(:{3,})[ \t]*$/;
// An opening inside of at least the block's colons can take the block's fence as its own.
const INNER = /^[ \t>]*(:{3,})[A-Za-z]/;

/** Whether a container directive is a named block this view draws; any other shows its source. */
function named(source, node) {
  if (!node.position || !Object.hasOwn(OPEN, node.name) || Object.keys(node.attributes ?? {}).length > (node.name === "callout" ? 1 : 0)) return false;
  const lines = sourceOf(source, node).split("\n");
  const open = lines[0].match(OPEN[node.name]);
  const close = lines.length > 1 && lines.at(-1).match(CLOSE);
  if (!open || !close || close[1].length < open[1].length) return false;
  if (lines.slice(1, -1).some((line) => (line.match(INNER)?.[1].length ?? 0) >= open[1].length)) return false;
  const label = labelOf(node);
  return node.name === "details" ? Boolean(label && plain(label).trim()) : !label;
}

// Past these, a text's blocks and a fence's lines draw as written: each costs the page's thread.
const MOST = { blocks: 100, diff: 1000 };
let counted = { source: null, many: false };
const tooMany = (source) => {
  if (counted.source !== source) counted = { source, many: (source.match(/^[ \t>]*:{3,}[A-Za-z]/gm) ?? []).length > MOST.blocks };
  return counted.many;
};
const drawn = (source, node, inBlock) => node?.type === "containerDirective" && !inBlock && !tooMany(source) && named(source, node);

const DIFF = { "+": ["add", "Added: "], "-": ["del", "Removed: "], "!": ["chg", "Changed: "] };
const plural = (count, word) => `${count} ${word}${count === 1 ? "" : "s"}`;
// Words, and not only lines, so one long line still says how much a closed part holds.
const countOf = (lines, label) => `${plural(lines.length, label)}, ${plural(lines.join("\n").match(/[\p{L}\p{N}]+/gu)?.length ?? 0, "word")}`;

const httpsHost = (url) => {
  try {
    const parsed = new URL(url);
    return parsed.protocol === "https:" ? parsed.host : null;
  } catch {
    return null;
  }
};

const Kids = memo(function Kids({ node, depth }) {
  const { source } = useContext(Source);
  const inBlock = useContext(InBlock);
  const block = BLOCKS.has(node.type);
  const children = node.children ?? [];
  const out = [];
  // A child's place in the tree is its identity. A before and the after that follows it share a row.
  for (let at = 0; at < children.length; at += 1) {
    const one = <Node key={at} node={children[at]} depth={depth + 1} block={block} />;
    if (children[at].name !== "before" || children[at + 1]?.name !== "after" || !drawn(source, children[at], inBlock) || !drawn(source, children[at + 1], inBlock)) {
      out.push(one);
      continue;
    }
    out.push(<div key={at} className="bapair">{one}<Node node={children[at + 1]} depth={depth + 1} block={block} /></div>);
    at += 1;
  }
  return out;
});

const Node = memo(function Node({ node, depth, block }) {
  const { source, strict } = useContext(Source);
  const show = strict ? visible : String;
  if (depth > DEPTH) return <Lines text={sourceOf(source, node)} />;
  const kids = <Kids node={node} depth={depth} />;
  switch (node.type) {
    case "root": return kids;
    case "paragraph": return <p>{kids}</p>;
    case "heading": {
      const Tag = `h${Math.min(node.depth, 3) + 2}`;
      return <Tag>{kids}</Tag>;
    }
    case "thematicBreak": return <hr />;
    case "blockquote": return <blockquote>{kids}</blockquote>;
    case "list": return <List node={node} depth={depth} />;
    // A diff fence's colours already say what it is, except where nothing of the source may hide.
    case "code": {
      const diff = node.lang === "diff" && node.value.split("\n", MOST.diff + 1).length <= MOST.diff;
      const code = <>{node.lang && (strict || node.meta || !diff) ? <p className="info">{show([node.lang, node.meta].filter(Boolean).join(" "))}</p> : null}<pre className={diff ? "diff" : undefined} onCopy={diff ? copyDiff : undefined}><code>{diff ? <Diff text={show(node.value)} /> : show(node.value)}</code></pre></>;
      return node.lang === "mermaid" ? <Chart node={node} code={code} /> : code;
    }
    case "table": return <Table node={node} depth={depth} />;
    case "html": return block ? <p><Lines text={node.value} /></p> : <Lines text={node.value} />;
    case "text": return <Lines text={node.value} />;
    case "emphasis": return <em>{kids}</em>;
    case "strong": return <strong>{kids}</strong>;
    case "delete": return <del>{kids}</del>;
    case "inlineCode": return <code>{show(node.value)}</code>;
    case "break": return <br />;
    case "link": {
      const host = httpsHost(node.url);
      // A title shows nowhere, and an empty label hides the link.
      if (!host || (strict && (node.title || !plain(node).trim()))) return <Lines text={sourceOf(source, node)} />;
      const link = <a href={node.url} rel="noopener noreferrer" target="_blank"><InLink.Provider value>{kids}</InLink.Provider></a>;
      return plain(node) === node.url ? link : <>{link} <span className="host">{strict ? visible(node.url) : host}</span></>;
    }
    case "image": {
      const host = strict ? null : httpsHost(node.url);
      return host ? <><span className="img">{node.alt}</span> <span className="host">{host}</span></> : <Lines text={sourceOf(source, node)} />;
    }
    case "containerDirective": return <Directive node={node} depth={depth} />;
    default: return block ? <p><Lines text={sourceOf(source, node)} /></p> : <Lines text={sourceOf(source, node)} />;
  }
});

// A named block inside another shows its source, so a closed part never folds a second one away.
const Directive = memo(function Directive({ node, depth }) {
  const { source, strict } = useContext(Source);
  const inBlock = useContext(InBlock);
  if (!drawn(source, node, inBlock)) return <pre><code>{(strict ? visible : String)(sourceOf(source, node))}</code></pre>;
  const label = labelOf(node);
  const body = <InBlock.Provider value><Kids node={label ? { ...node, children: node.children.slice(1) } : node} depth={depth} /></InBlock.Provider>;
  if (node.name === "callout") {
    const [icon, title] = CALLOUTS[node.attributes.kind];
    return <aside className={`callout c-${node.attributes.kind}`}><p className="btitle"><Icon name={icon} size="s15" />{title}</p>{body}</aside>;
  }
  if (node.name === "details") {
    return (
      <details className="mdetails">
        <summary><Icon name="chevron-right" size="s15" /><span><Kids node={label} depth={depth + 1} /></span><span className="count">{countOf(sourceOf(source, node).split("\n").slice(1, -1), "more line")}</span></summary>
        <div className="dbody">{body}</div>
      </details>
    );
  }
  return <section className={`ba ${node.name}`}><p className="btitle">{node.name === "before" ? "Before" : "After"}</p>{body}</section>;
});

// The page imports chart.js once, the first time it shows a mermaid fence. A chart over chart.js's
// limit of characters never loads it.
const CHART = "/chart.js";
const CHART_MOST = 20000;
const CHART_WAIT = 3000;
let charts = null;
const loadCharts = () => (charts ??= import(CHART).catch((error) => {
  charts = null;
  throw error;
}));
const DARK = "(prefers-color-scheme: dark)";
const lookOf = () => `${document.documentElement.dataset.theme} ${document.documentElement.dataset.mode} ${matchMedia(DARK).matches}`;
const onLook = (changed) => {
  const seen = new MutationObserver(changed);
  seen.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "data-mode"] });
  const media = matchMedia(DARK);
  media.addEventListener("change", changed);
  return () => {
    seen.disconnect();
    media.removeEventListener("change", changed);
  };
};

// A chart draws as an image, which runs nothing and loads nothing, and shows as `code` until then.
// It never holds an answer back: a chart that fails or times out keeps its code under a note.
const Chart = memo(function Chart({ node, code }) {
  const { strict } = useContext(Source);
  const look = useSyncExternalStore(onLook, lookOf, () => "");
  const line = node.position?.start.line ?? 0;
  const tooLong = node.value.length > CHART_MOST;
  const [shown, setShown] = useState(null);
  const held = useRef(null);
  useEffect(() => () => held.current && URL.revokeObjectURL(held.current), []);
  useEffect(() => {
    if (tooLong) return undefined;
    let open = true;
    const finish = (drawn) => {
      if (!open) return drawn.url && URL.revokeObjectURL(drawn.url);
      open = false;
      if (held.current) URL.revokeObjectURL(held.current);
      held.current = drawn.url ?? null;
      setShown(drawn);
    };
    // A timer cannot stop a layout that started, so chart.js's limits bound it first.
    const timer = setTimeout(() => finish({ error: `it took longer than ${CHART_WAIT / 1000} s` }), CHART_WAIT);
    loadCharts().then((module) => module.render(node.value, line)).catch(() => ({ error: "the chart module did not load" })).then(finish);
    return () => {
      open = false;
      clearTimeout(timer);
    };
  }, [node.value, line, look, tooLong]);
  const error = tooLong ? `it is over the limit of ${CHART_MOST.toLocaleString("en")} characters` : shown?.error;
  if (error) return <><p className="chartnote" role="note"><Icon name="triangle-alert" size="s15" /><span>{`This chart did not draw: ${error}.`}</span></p>{code}</>;
  if (!shown) return code;
  return (
    <figure className="chart">
      <img src={shown.url} alt={shown.alt} width={shown.width} height={shown.height} />
      <details className="chartsrc">
        <summary><span className="kind">{shown.alt}{strict ? <span className="count">{countOf(node.value.split("\n"), "line")}</span> : null}</span><span className="srcbtn"><Icon name="file-text" size="s15" />Source</span></summary>
        {code}
      </details>
    </figure>
  );
});

// Each marked line keeps its mark, and a hidden word says it, so the meaning never rests on colour.
// A wide box shows the split view: old lines on the left and new lines on the right, each side
// numbered. A run of removed and added lines pairs up row by row; a context line and a changed line
// show on both sides. A hunk header restarts the numbers, and a hunk or file header spans the row.
// CSS shows one view, so the other is out of the reading order.
const HUNK = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/;
function splitRows(lines) {
  const rows = [];
  let removed = [];
  let added = [];
  let old = 1;
  let now = 1;
  // The old and new lines the current hunk still holds: inside it, `---` and `+++` are lines.
  let oldLeft = 0;
  let newLeft = 0;
  // The cells the latest line went to, which a "\ No newline at end of file" note follows.
  let last = [];
  const flush = () => {
    for (let at = 0; at < Math.max(removed.length, added.length); at += 1) rows.push({ left: removed[at] ?? null, right: added[at] ?? null });
    removed = [];
    added = [];
  };
  lines.forEach((line, at) => {
    // A note follows the line before it once; any other line that starts with \ is a row of its own.
    if (line[0] === "\\" && last.length && !last[0].note) {
      for (const side of last) side.note = line;
      return;
    }
    const hunk = line.match(HUNK);
    const inside = oldLeft > 0 || newLeft > 0;
    const file = !inside && ((line.startsWith("--- ") && lines[at + 1]?.startsWith("+++ ")) || (line.startsWith("+++ ") && lines[at - 1]?.startsWith("--- ")));
    if (hunk || file) {
      flush();
      rows.push({ head: line });
      if (hunk) [old, oldLeft, now, newLeft] = [Number(hunk[1]), Number(hunk[2] ?? 1), Number(hunk[3]), Number(hunk[4] ?? 1)];
      last = [];
    } else if (line[0] === "-") {
      last = [{ line, n: old++ }];
      removed.push(last[0]);
      oldLeft -= 1;
    } else if (line[0] === "+") {
      last = [{ line, n: now++ }];
      added.push(last[0]);
      newLeft -= 1;
    } else {
      flush();
      const row = { left: { line, n: old++ }, right: { line, n: now++ }, copy: true };
      rows.push(row);
      last = [row.left, row.right];
      oldLeft -= 1;
      newLeft -= 1;
    }
  });
  flush();
  return rows;
}

const DiffLine = ({ line, note = null, className = "", end = "\n" }) => {
  const mark = DIFF[line[0]];
  return <span className={[mark?.[0], className].filter(Boolean).join(" ") || undefined}>{mark ? <span className="visually-hidden">{mark[1]}</span> : null}{line}{end}{note ? `${note}\n` : null}</span>;
};

// A split row whose old side is empty starts the copy with a line break of its own, as each cell is
// a grid block. Selection.toString() serializes as the copy does, so the copy drops that break.
const copyDiff = (event) => {
  const text = getSelection()?.toString() ?? "";
  if (!text.startsWith("\n")) return;
  event.preventDefault();
  event.clipboardData.setData("text/plain", text.slice(1));
};

const Num = ({ side }) => <span className="dn" aria-hidden="true">{side?.n ?? ""}</span>;

const Diff = memo(function Diff({ text }) {
  const lines = text.split("\n");
  return (
    <>
      <span className="unified">{lines.map((line, at) => (DIFF[line[0]] ? <DiffLine key={at} line={line} end={at < lines.length - 1 ? "\n" : ""} /> : <Fragment key={at}>{line}{at < lines.length - 1 ? "\n" : ""}</Fragment>))}</span>
      <span className="split">{splitRows(lines).map((row, at) => (row.head !== undefined
        ? <span key={at} className="dhead">{row.head}{"\n"}</span>
        : <Fragment key={at}>
          <Num side={row.left} />
          {row.left ? <DiffLine line={row.left.line} note={row.left.note} className="side" /> : <span className="side gap" />}
          <Num side={row.right} />
          {!row.right ? <span className="gap" /> : row.copy ? <span className={row.right.line[0] === "!" ? "chg dup" : "dup"} aria-hidden="true">{row.right.note ? `${row.right.line}\n${row.right.note}` : row.right.line}</span> : <DiffLine line={row.right.line} note={row.right.note} />}
        </Fragment>))}</span>
    </>
  );
});

// Autolinking takes time that grows with the square of a text's length, so each piece stays short.
const PIECE = 2048;
const pieces = (line) => {
  const out = [];
  while (line.length > PIECE) {
    // A cut at a space keeps a URL whole.
    const space = line.lastIndexOf(" ", PIECE);
    const end = space > 0 ? space + 1 : PIECE;
    out.push(line.slice(0, end));
    line = line.slice(end);
  }
  out.push(line);
  return out;
};

// Text, and a node shown as its source: a newline breaks the line, as GitHub shows a comment.
const Lines = memo(function Lines({ text }) {
  const { repo, strict } = useContext(Source);
  const inLink = useContext(InLink);
  const links = useLinks();
  return (strict ? visible(text) : text).split("\n").map((line, at) => <Fragment key={at}>{at ? <br /> : null}{inLink ? line : spanNodes(pieces(line).flatMap((piece) => autolink(piece, links, repo)))}</Fragment>);
});

const CHECK = <svg className="ico s15" viewBox="0 0 24 24" aria-hidden="true"><path d="M20 6 9 17l-5-5" /></svg>;

const isChecks = (list) => !list.ordered && list.children.every((item) => typeof item.checked === "boolean");

const List = memo(function List({ node, depth, checks = isChecks(node) }) {
  const Tag = node.ordered ? "ol" : "ul";
  const start = node.ordered && node.start !== 1 ? node.start : undefined;
  return <Tag className={checks ? "checks" : undefined} start={start}>{node.children.map((item, at) => <Item key={at} node={item} depth={depth + 1} checks={checks} />)}</Tag>;
});

const Item = memo(function Item({ node, depth, checks }) {
  // A tight item's paragraph draws without its <p>.
  const kids = node.spread ? <Kids node={node} depth={depth} /> : node.children.map((child, at) => (child.type === "paragraph" ? <Kids key={at} node={child} depth={depth + 1} /> : <Node key={at} node={child} depth={depth + 1} block />));
  const box = typeof node.checked === "boolean" ? (node.checked ? "[x] " : "[ ] ") : "";
  if (!checks) return <li>{box}{kids}</li>;
  if (node.checked) return <li className="done">{CHECK}<span><span className="visually-hidden">Done: </span>{kids}</span></li>;
  return <li><span className="box" aria-hidden="true" /><span><span className="visually-hidden">Not done: </span>{kids}</span></li>;
});

// A table scrolls inside its own box, never the page.
const Table = memo(function Table({ node, depth }) {
  const { number } = useContext(Source);
  const [head, ...body] = node.children;
  // A header row's pick sits before the table, so a column header's name is its own text.
  const top = number ? number(head) : null;
  const line = (row, Cell) => {
    const pick = Cell === "th" ? top : number ? number(row) : null;
    const cells = row.children.map((cell, at) => (
      <Cell key={at} scope={Cell === "th" ? "col" : undefined} className={node.align?.[at] ? `al-${node.align[at]}` : undefined}>{at || Cell === "th" ? null : pick?.button}<Kids node={cell} depth={depth + 2} /></Cell>
    ));
    return <tr className={pick?.on ? "on" : undefined} data-line={pick ? row.position.start.line : undefined}>{cells}</tr>;
  };
  return (
    // oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- a wide table scrolls sideways, so a keyboard must reach it
    <div className="tablebox" role="region" aria-label={`Table, ${head.children.length} columns`} tabIndex="0">{top?.button}<table>
      <thead>{line(head, "th")}</thead>
      {body.length ? <tbody>{body.map((row, at) => <Fragment key={at}>{line(row, "td")}</Fragment>)}</tbody> : null}
    </table></div>
  );
});

/**
 * `text` parsed, as `parse` gives it, drawn again when the worker answers. Each caller keeps its own
 * result, so a page of more texts than the cache holds still draws once.
 */
export const useParsed = (text) => {
  const [snapshot] = useState(() => holder());
  return useSyncExternalStore(subscribe, () => snapshot(text), () => snapshot(text));
};

// A text shown as written, line by line.
const Plain = ({ text, repo, strict = false }) => <Source.Provider value={{ repo, source: "", number: null, strict }}><Lines text={String(text ?? "")} /></Source.Provider>;

/**
 * One block of a parsed text, as a row of a plan ask: a list item shows inside a list of its own,
 * numbered as in its list. `number(row)` gives the pick of each row of a table.
 */
export const Block = memo(function Block({ node, list = null, at = 0, source, repo = null, number = null }) {
  const one = list ? { ...list, start: (list.start ?? 1) + at, children: [node] } : null;
  return (
    <Guard fallback={<div className="md plain"><Plain text={sourceOf(source, node)} repo={repo} strict /></div>}>
      <Source.Provider value={{ repo, source, number, strict: true }}>
        <div className="md">{one ? <List node={one} depth={1} checks={isChecks(list)} /> : <Node node={node} depth={1} block />}</div>
      </Source.Provider>
    </Guard>
  );
});

// A text that throws as it renders shows as plain text, and the rest of the page stays drawn.
class Guard extends Component {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  render() {
    return this.state.failed ? this.props.fallback : this.props.children;
  }
}

/**
 * Agent markdown. `inline` draws a text of one paragraph with its inline marks, for a row; any other
 * text shows as plain text, so nothing of it is hidden. `strict` is for a text a person accepts:
 * nothing of its source is hidden, as in a plan. A text over a limit, that does not parse or that
 * throws shows as plain text, and so does a long text while it parses.
 */
export const Markdown = memo(function Markdown({ text, repo = null, inline = false, strict = false }) {
  const parsed = useParsed(text);
  const lines = <Plain text={text} repo={repo} strict={strict} />;
  // An inline text sits in a span of its own, so its links and code take the markdown styles.
  const fallback = inline ? <span className="mdl">{lines}</span> : <div className="md plain">{lines}</div>;
  if (!parsed) return fallback;
  const { tree, source } = parsed;
  const one = tree.children.length === 1 && tree.children[0].type === "paragraph";
  return (
    <Guard key={source} fallback={fallback}>
      <Source.Provider value={{ repo, source, number: null, strict }}>
        {inline
          ? (one ? <span className="mdl"><Kids node={tree.children[0]} depth={1} /></span> : fallback)
          : <div className={strict ? "md strict" : "md"}><Kids node={tree} depth={0} /></div>}
      </Source.Provider>
    </Guard>
  );
});
