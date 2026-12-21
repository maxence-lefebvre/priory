// Link cards (DESIGN.md, Link cards): a result's, a report's or an ask's links, each a plain https
// link that opens in a new tab. Nothing is embedded, previewed or fetched.
import { memo } from "react";
import { droppedLinks, linkCard } from "../cards.js";
import { Icon } from "./Icon.jsx";

const Card = memo(function Card({ link }) {
  const card = linkCard(link);
  if (card.unsafe) {
    return <li className="lcard bad"><Icon name="triangle-alert" size="s20" /><span className="lt"><span className="ltitle">{card.title}</span><span className="lcap t-warn">Not a safe link: only https: opens.</span></span></li>;
  }
  return (
    <li><a className="lcard" href={card.url} target="_blank" rel="noopener noreferrer"><Icon name={card.icon} size="s20" /><span className="lt"><span className="ltitle">{card.title}</span><span className="lcap">{card.caption}</span></span><Icon name="external-link" size="s20" /></a></li>
  );
});

/** `heading` titles the cards when there are two or more; `more` counts the links a post dropped, which are only on `runner`. */
export const LinkCards = memo(function LinkCards({ links, heading, label = "Links", more = 0, runner }) {
  const list = Array.isArray(links) ? links : [];
  if (!list.length && !more) return null;
  return (
    <div className="lcards">
      {heading && list.length > 1 ? <h3 className="lhead3">{heading}</h3> : null}
      <ul aria-label={label}>{list.map((link, index) => <Card key={`${index} ${link.url}`} link={link} />)}</ul>
      {more ? <p className="note">{droppedLinks(more, runner)}</p> : null}
    </div>
  );
});
