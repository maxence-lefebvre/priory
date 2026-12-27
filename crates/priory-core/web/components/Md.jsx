// Agent markdown as React elements, never an HTML string. Agent text is untrusted: raw HTML, a
// link that is not https: and a directive show as their source text, and an image loads only when
// it names a picture Priory stored with its ask (Pictures.jsx).
import { Component, Fragment, createContext, memo, useContext, useState, useSyncExternalStore } from "react";
import { holder, plain, sourceOf, subscribe, visible } from "../md.js";
import { autolink } from "../links.js";
import { useLinks } from "../hooks/useData.js";
import { spanNodes } from "./Text.jsx";
import { Icon } from "./Icon.jsx";
import { Chart, countOf } from "./Chart.jsx";
import { Picture, usePictureOf } from "./Pictures.jsx";

// `number(row)`, when set, gives a table row's `{ button, on }`: a plan ask's pick of that row's line. `strict`
// is a plan ask, where a person approves what they see, so no part of the source may be hidden. `flow`
// is a text from a file, such as a plan wrapped at 100 columns: a paragraph's lines join, as GitHub
// shows a file, and only two spaces or a backslash at a line's end break it.
const Source = createContext({ repo: null, source: "", number: null, strict: false, blocks: true, flow: false });

const InLink = createContext(false);
/** `open(text)` gives the action of an inline code that names something the page opens, such as a file of a diff, or null. */
export const OpenCode = createContext(null);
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

// A paragraph that holds a stored picture: its pictures as figures, two side by side as a pair, and
// its other words as paragraphs between them, since a figure cannot sit inside a paragraph.
const blankOf = (node) => node?.type === "break" || (node?.type === "text" && !node.value.trim());
const Pictured = memo(function Pictured({ node, depth, pictureOf }) {
  const { strict } = useContext(Source);
  const runs = [];
  for (const child of node.children) {
    const item = pictureOf(child);
    const last = runs.at(-1);
    if (item) {
      // A line break before a picture ends its words, so it draws no empty line.
      if (last?.nodes) {
        const end = last.nodes.at(-1);
        if (end.type === "text") last.nodes[last.nodes.length - 1] = { ...end, value: end.value.trimEnd() };
        while (blankOf(last.nodes.at(-1))) last.nodes.pop();
        if (!last.nodes.length) runs.pop();
      }
      if (runs.at(-1)?.pictures) runs.at(-1).pictures.push(item);
      else runs.push({ pictures: [item] });
      continue;
    }
    if (blankOf(child) && (!last || last.pictures)) continue;
    const words = child.type === "text" && last?.pictures ? { ...child, value: child.value.trimStart() } : child;
    if (last?.nodes) last.nodes.push(words);
    else runs.push({ nodes: [words] });
  }
  return runs.map((run, at) => {
    if (run.nodes) return <p key={at}><Kids node={{ ...node, children: run.nodes }} depth={depth} /></p>;
    const figures = run.pictures.map((item, one) => <Picture key={one} item={item} strict={strict} />);
    return figures.length === 2 ? <div key={at} className="bapair">{figures}</div> : figures;
  });
});

const Node = memo(function Node({ node, depth, block }) {
  const { source, strict, levels, flow } = useContext(Source);
  const opens = useContext(OpenCode);
  const inLink = useContext(InLink);
  const pictureOf = usePictureOf();
  const show = strict ? visible : String;
  if (depth > DEPTH) return <Lines text={sourceOf(source, node)} />;
  const kids = <Kids node={node} depth={depth} />;
  switch (node.type) {
    case "root": return kids;
    case "paragraph": return node.children.some(pictureOf) ? <Pictured node={node} depth={depth} pictureOf={pictureOf} /> : <p>{kids}</p>;
    case "heading": {
      const [Tag, className] = levels?.get(node) ?? [`h${Math.min(node.depth, 3) + 2}`];
      return <Tag className={className}>{kids}</Tag>;
    }
    case "thematicBreak": return <hr />;
    case "blockquote": return <blockquote>{kids}</blockquote>;
    case "list": return <List node={node} depth={depth} />;
    // A diff fence's colours already say what it is, except where nothing of the source may hide.
    case "code": {
      const diff = node.lang === "diff" && node.value.split("\n", MOST.diff + 1).length <= MOST.diff;
      const code = <>{node.lang && (strict || node.meta || !diff) ? <p className="info">{show([node.lang, node.meta].filter(Boolean).join(" "))}</p> : null}<pre className={diff ? "diff" : undefined} onCopy={diff ? copyDiff : undefined}><code>{diff ? <Diff text={show(node.value)} /> : show(node.value)}</code></pre></>;
      return node.lang === "mermaid" ? <Chart node={node} code={code} strict={strict} /> : code;
    }
    case "table": return <Table node={node} depth={depth} />;
    case "html": return block ? <p><Lines text={node.value} /></p> : <Lines text={node.value} />;
    case "text": return <Lines text={flow ? node.value.replace(/[ \t]*\n[ \t]*/g, " ") : node.value} />;
    case "emphasis": return <em>{kids}</em>;
    case "strong": return <strong>{kids}</strong>;
    case "delete": return <del>{kids}</del>;
    case "inlineCode": {
      const open = inLink ? null : opens?.(node.value);
      return open ? <button type="button" className="mdcode" onClick={open}><code>{show(node.value)}</code></button> : <code>{show(node.value)}</code>;
    }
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
  const { source, strict, blocks = true } = useContext(Source);
  const inBlock = useContext(InBlock);
  if (!blocks || !drawn(source, node, inBlock)) return <pre><code>{(strict ? visible : String)(sourceOf(source, node))}</code></pre>;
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
export const Block = memo(function Block({ node, list = null, at = 0, source, repo = null, number = null, flow = false }) {
  const one = list ? { ...list, start: (list.start ?? 1) + at, children: [node] } : null;
  return (
    <Guard fallback={<div className="md plain"><Plain text={sourceOf(source, node)} repo={repo} strict /></div>}>
      <Source.Provider value={{ repo, source, number, strict: true, flow }}>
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
 * throws shows as plain text, and so does a long text while it parses. With `blocks` false, a named
 * block such as a callout shows as its source: a text from outside Priory never speaks as Priory.
 * `flow` joins the lines of a paragraph, for a text from a file; a text typed in an ask, a say or a
 * comment keeps its breaks.
 */
/** `headings(tree)`, when given, maps each heading node to its tag and class, as Description's does. */
export const Markdown = memo(function Markdown({ text, repo = null, inline = false, strict = false, blocks = true, headings = null, flow = false }) {
  const parsed = useParsed(text);
  const levels = parsed && headings ? headings(parsed.tree) : null;
  const lines = <Plain text={text} repo={repo} strict={strict} />;
  // An inline text sits in a span of its own, so its links and code take the markdown styles.
  const fallback = inline ? <span className="mdl">{lines}</span> : <div className="md plain">{lines}</div>;
  if (!parsed) return fallback;
  const { tree, source } = parsed;
  const one = tree.children.length === 1 && tree.children[0].type === "paragraph";
  return (
    <Guard key={source} fallback={fallback}>
      <Source.Provider value={{ repo, source, number: null, strict, blocks, levels, flow }}>
        {inline
          ? (one ? <span className="mdl"><Kids node={tree.children[0]} depth={1} /></span> : fallback)
          : <div className={strict ? "md strict" : "md"}><Kids node={tree} depth={0} /></div>}
      </Source.Provider>
    </Guard>
  );
});
