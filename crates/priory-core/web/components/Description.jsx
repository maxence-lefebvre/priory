// The pull request's description on the review page (DESIGN.md, Review): its sections, what GitHub
// folds drawn open, Mermaid drawn as other pages draw it, and a file it names opens in the diff. Its
// text is untrusted, so it draws only through Markdown.
import { memo, useCallback, useRef } from "react";
import { namedFile, sectionsOf, summaryOf, unfolded } from "../reading.js";
import { ago } from "../times.js";
import { Markdown, OpenCode } from "./Md.jsx";
import { Icon } from "./Icon.jsx";
import { Time } from "./Text.jsx";

const Source = memo(function Source({ found }) {
  // `at` is when GitHub last changed the pull request, or when it closed: never when Priory read it.
  const where = found.source === "stored" ? "as it stood when the pull request closed" : "from GitHub, last changed there";
  return <p className="ctx"><span>{`#${found.number} ${where} `}<Time iso={found.at} text={ago(found.at)} />{found.head ? <>{", head "}<span className="mono">{String(found.head).slice(0, 7)}</span></> : null}</span></p>;
});

// Each heading's level under the description's h2: one more than its own depth's rank among the
// text's depths, and never more than one past the heading before it, so no level is skipped.
function levelsOf(tree) {
  const under = 2;
  const headings = [];
  const walk = (node) => {
    if (node.type === "heading") headings.push(node);
    for (const child of node.children ?? []) walk(child);
  };
  walk(tree);
  const ranks = [...new Set(headings.map((one) => one.depth))].sort((a, b) => a - b);
  const levels = new Map();
  let last = under;
  for (const one of headings) {
    last = Math.min(under + 1 + ranks.indexOf(one.depth), last + 1, 6);
    // A heading set to another level keeps the look of the level its depth gives elsewhere.
    const look = Math.min(one.depth, 3) + 2;
    levels.set(one, [`h${last}`, last === look ? undefined : `look${look}`]);
  }
  return levels;
}

/** `read` is the description's query; `order` the diff's paths, which a name in it opens with `onOpen`. */
export const Description = memo(function Description({ read, order, onOpen, summary = false, onAll, onBack, repo }) {
  const box = useRef(null);
  const opens = useCallback((text) => {
    const path = namedFile(order, text);
    return path ? () => onOpen(path) : null;
  }, [order, onOpen]);
  const found = read.data;
  if (!found) {
    if (read.isError) return <div className="rvdesc"><p className="note fail" role="status">{"Could not read the description. "}<button type="button" className="ghost" onClick={() => read.refetch()}>Retry</button></p></div>;
    return <div className="rvdesc" aria-busy="true"><div className="dfwait" aria-hidden="true"><i /><i /><i /></div></div>;
  }
  if (found.state === "none") return <div className="rvdesc"><p className="note">{"This task has no pull request yet, so there is no description to read."}</p></div>;
  if (found.state !== "ready") return <div className="rvdesc"><p className="note fail" role="status">{`${found.reason ?? "The description did not arrive"}. `}<button type="button" className="ghost" onClick={() => read.refetch()}>Retry</button></p></div>;
  const body = found.body ?? "";
  if (summary) {
    return (
      <div className="rvdesc summary">
        <h2 className="sec">The description <span className="c">its summary</span></h2>
        {body.trim() ? <OpenCode.Provider value={opens}><div className="md"><Markdown text={summaryOf(body)} repo={repo} blocks={false} headings={levelsOf} /></div></OpenCode.Provider> : <p className="note">The pull request has no description.</p>}
        {body.trim() ? <button type="button" className="ghost" aria-keyshortcuts="D" onClick={onAll}>Read all of it <kbd>D</kbd></button> : null}
      </div>
    );
  }
  const sections = sectionsOf(body);
  const jump = (at) => {
    const heading = box.current?.querySelectorAll(".md :is(h3, h4, h5, h6)")[at];
    // Only the description's own column scrolls: the frame around it never moves.
    const scroller = heading?.closest(".rvsidescroll, .rvpanelscroll, .rvplace");
    if (scroller) scroller.scrollTop += heading.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 8;
    heading?.setAttribute("tabindex", "-1");
    heading?.focus({ preventScroll: true });
  };
  return (
    <div className="rvdesc" ref={box}>
      <div className="rvdeschead">
        <h2>Description</h2>
        {onBack ? <button type="button" className="ghost" aria-keyshortcuts="D" onClick={onBack}>Back to the diff <kbd>D</kbd></button> : null}
      </div>
      <Source found={found} />
      {sections.length > 1 ? <nav className="rvsections" aria-label="Sections">{sections.map((section, at) => <button key={at} type="button" className="tag" onClick={() => jump(at)}>{section.title}</button>)}</nav> : null}
      {found.cut ? <p className="note"><Icon name="triangle-alert" size="s13" />{"The description is longer than 64 KB: this is its start. GitHub shows the rest."}</p> : null}
      {body.trim() ? (
        <OpenCode.Provider value={opens}>
          {unfolded(body).map((part, at) => (
            <div key={at}>
              {part.fold ? <p className="rvfold">{`GitHub folds what follows under “${part.fold}”. Here it is open.`}</p> : null}
              <div className="md"><Markdown text={part.text} repo={repo} blocks={false} headings={levelsOf} /></div>
            </div>
          ))}
        </OpenCode.Provider>
      ) : <p className="note">The pull request has no description.</p>}
      {found.url ? <p className="ctx"><a href={found.url} rel="noopener noreferrer" target="_blank">Open it on GitHub <Icon name="external-link" size="s13" /></a></p> : null}
    </div>
  );
});
