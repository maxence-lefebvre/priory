// Agent markdown as React elements, never an HTML string. Agent text is untrusted: raw HTML, a
// link that is not https: and a directive show as their source text, and an image never loads.
import { Fragment, createContext, memo, useContext } from "react";
import { parse, sourceOf } from "../md.js";
import { Linked } from "./Text.jsx";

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
const plain = (node) => node.value ?? (node.children ?? []).map(plain).join("");

const Kids = memo(function Kids({ node, depth }) {
  const block = BLOCKS.has(node.type);
  // A child's place in the tree is its identity.
  return (node.children ?? []).map((child, at) => <Node key={at} node={child} depth={depth + 1} block={block} />);
});

const Node = memo(function Node({ node, depth, block }) {
  const { repo, source } = useContext(Source);
  const inLink = useContext(InLink);
  if (depth > DEPTH) return sourceOf(source, node);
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
    case "html": return block ? <p>{node.value}</p> : node.value;
    // A newline in a paragraph breaks the line, as GitHub shows a comment.
    case "text": return node.value.split("\n").map((line, at) => <Fragment key={at}>{at ? <br /> : null}{inLink ? line : <Linked text={line} repo={repo} />}</Fragment>);
    case "emphasis": return <em>{kids}</em>;
    case "strong": return <strong>{kids}</strong>;
    case "delete": return <del>{kids}</del>;
    case "inlineCode": return <code>{node.value}</code>;
    case "break": return <br />;
    case "link": {
      const host = httpsHost(node.url);
      if (!host) return sourceOf(source, node);
      const link = <a href={node.url} rel="noopener noreferrer" target="_blank"><InLink.Provider value>{kids}</InLink.Provider></a>;
      return plain(node) === node.url ? link : <>{link} <span className="host">{host}</span></>;
    }
    case "image": {
      const host = httpsHost(node.url);
      return host ? <><span className="img">{node.alt}</span> <span className="host">{host}</span></> : sourceOf(source, node);
    }
    case "containerDirective": return <pre><code>{sourceOf(source, node)}</code></pre>;
    default: return block ? <p>{sourceOf(source, node)}</p> : sourceOf(source, node);
  }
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
    <div className="tablebox"><table>
      <thead><tr>{cells(head, "th")}</tr></thead>
      {body.length ? <tbody>{body.map((row, at) => <tr key={at}>{cells(row, "td")}</tr>)}</tbody> : null}
    </table></div>
  );
});

/** Agent markdown. `inline` keeps the first paragraph's inline marks, for a row. A text over a limit or that does not parse shows as plain text. */
export const Markdown = memo(function Markdown({ text, repo = null, inline = false }) {
  const parsed = parse(text);
  if (!parsed) return inline ? <Linked text={text} repo={repo} /> : <div className="md plain"><Linked text={text} repo={repo} /></div>;
  const { tree, source } = parsed;
  const first = tree.children[0];
  return (
    <Source.Provider value={{ repo, source }}>
      {inline
        ? (first?.type === "paragraph" ? <Kids node={first} depth={1} /> : <Linked text={text} repo={repo} />)
        : <div className="md"><Kids node={tree} depth={0} /></div>}
    </Source.Provider>
  );
});
