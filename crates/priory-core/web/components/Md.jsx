// Agent markdown as React elements, never an HTML string. Agent text is untrusted: raw HTML, a
// link that is not https: and a directive show as their source text, and an image never loads.
import { Component, Fragment, createContext, memo, useContext, useState, useSyncExternalStore } from "react";
import { holder, plain, sourceOf, subscribe } from "../md.js";
import { autolink } from "../links.js";
import { useLinks } from "../hooks/useData.js";
import { spanNodes } from "./Text.jsx";

const Source = createContext({ repo: null, source: "" });
const InLink = createContext(false);
const DEPTH = 32;
const BLOCKS = new Set(["root", "blockquote", "listItem"]);

const httpsHost = (url) => {
  try {
    const parsed = new URL(url);
    return parsed.protocol === "https:" ? parsed.host : null;
  } catch {
    return null;
  }
};

const Kids = memo(function Kids({ node, depth }) {
  const block = BLOCKS.has(node.type);
  // A child's place in the tree is its identity.
  return (node.children ?? []).map((child, at) => <Node key={at} node={child} depth={depth + 1} block={block} />);
});

const Node = memo(function Node({ node, depth, block }) {
  const { source } = useContext(Source);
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
    case "code": return <>{node.lang ? <p className="info">{[node.lang, node.meta].filter(Boolean).join(" ")}</p> : null}<pre><code>{node.value}</code></pre></>;
    case "table": return <Table node={node} depth={depth} />;
    case "html": return block ? <p><Lines text={node.value} /></p> : <Lines text={node.value} />;
    case "text": return <Lines text={node.value} />;
    case "emphasis": return <em>{kids}</em>;
    case "strong": return <strong>{kids}</strong>;
    case "delete": return <del>{kids}</del>;
    case "inlineCode": return <code>{node.value}</code>;
    case "break": return <br />;
    case "link": {
      const host = httpsHost(node.url);
      if (!host) return <Lines text={sourceOf(source, node)} />;
      const link = <a href={node.url} rel="noopener noreferrer" target="_blank"><InLink.Provider value>{kids}</InLink.Provider></a>;
      return plain(node) === node.url ? link : <>{link} <span className="host">{host}</span></>;
    }
    case "image": {
      const host = httpsHost(node.url);
      return host ? <><span className="img">{node.alt}</span> <span className="host">{host}</span></> : <Lines text={sourceOf(source, node)} />;
    }
    case "containerDirective": return <pre><code>{sourceOf(source, node)}</code></pre>;
    default: return block ? <p><Lines text={sourceOf(source, node)} /></p> : <Lines text={sourceOf(source, node)} />;
  }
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
  const { repo } = useContext(Source);
  const inLink = useContext(InLink);
  const links = useLinks();
  return text.split("\n").map((line, at) => <Fragment key={at}>{at ? <br /> : null}{inLink ? line : spanNodes(pieces(line).flatMap((piece) => autolink(piece, links, repo)))}</Fragment>);
});

const CHECK = <svg className="ico s15" viewBox="0 0 24 24" aria-hidden="true"><path d="M20 6 9 17l-5-5" /></svg>;

const List = memo(function List({ node, depth }) {
  const checks = !node.ordered && node.children.every((item) => typeof item.checked === "boolean");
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
  const [head, ...body] = node.children;
  const cells = (row, Cell) => row.children.map((cell, at) => (
    <Cell key={at} scope={Cell === "th" ? "col" : undefined} className={node.align?.[at] ? `al-${node.align[at]}` : undefined}><Kids node={cell} depth={depth + 2} /></Cell>
  ));
  return (
    // oxlint-disable-next-line jsx-a11y/no-noninteractive-tabindex -- a wide table scrolls sideways, so a keyboard must reach it
    <div className="tablebox" role="region" aria-label={`Table, ${head.children.length} columns`} tabIndex="0"><table>
      <thead><tr>{cells(head, "th")}</tr></thead>
      {body.length ? <tbody>{body.map((row, at) => <tr key={at}>{cells(row, "td")}</tr>)}</tbody> : null}
    </table></div>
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
 * Agent markdown. `inline` keeps the first paragraph's inline marks, for a row. A text over a limit,
 * that does not parse or that throws shows as plain text, and so does a long text while it parses.
 */
export const Markdown = memo(function Markdown({ text, repo = null, inline = false }) {
  const [snapshot] = useState(holder);
  const parsed = useSyncExternalStore(subscribe, () => snapshot(text), () => snapshot(text));
  const lines = <Source.Provider value={{ repo, source: "" }}><Lines text={String(text ?? "")} /></Source.Provider>;
  const fallback = inline ? lines : <div className="md plain">{lines}</div>;
  if (!parsed) return fallback;
  const { tree, source } = parsed;
  const first = tree.children[0];
  return (
    <Guard key={source} fallback={fallback}>
      <Source.Provider value={{ repo, source }}>
        {inline
          ? (first?.type === "paragraph" ? <Kids node={first} depth={1} /> : fallback)
          : <div className="md"><Kids node={tree} depth={0} /></div>}
      </Source.Provider>
    </Guard>
  );
});
