// A report's writer mark, each abbot's face read once for a whole list, and a report as a card:
// its writer, series, headline, line, open picks, the unread dot and one way in (DESIGN.md, Reports).
import { memo, useMemo, useState } from "react";
import { useQueries, useQuery } from "@tanstack/react-query";
import { PixelFace } from "./Face.jsx";
import { Icon } from "./Icon.jsx";
import { faceIndex } from "../faces.js";
import { usePageReads } from "../hooks/useData.js";
import { abbotOwners, avatar } from "../reads/abbots.js";

/**
 * The writer's face, as `Face` draws it, or a clock for a report no abbot wrote; an empty slot when
 * no writer is known. A list reads each avatar once, so a row holds no read of its own.
 */
export const Writer = memo(function Writer({ writer, faces }) {
  const [broken, setBroken] = useState(null);
  const url = writer?.abbot ? faces.get(writer.abbot) : null;
  if (url && url !== broken) return <img className="face" src={url} alt="" onError={() => setBroken(url)} />;
  if (writer?.abbot) return <span className="face pix" aria-hidden="true"><PixelFace index={faceIndex(writer.name)} /></span>;
  if (writer) return <span className="stile" aria-hidden="true"><Icon name="clock" size="s15" /></span>;
  return <span className="stile none" aria-hidden="true" />;
});

const NO_FACES = new Map();

/** Each abbot's avatar as an object URL, by its id. Read once: an abbot of another runner has none here, so its face falls back. */
export function useFaces() {
  const reads = usePageReads();
  const { data } = useQuery({ ...abbotOwners([]), enabled: reads });
  const drawn = (data ?? []).filter((abbot) => abbot.avatar);
  const urls = useQueries({ queries: drawn.map((abbot) => ({ ...avatar(abbot.avatar), enabled: reads })) });
  // The ids and object URLs as one string, so the map changes only when a face does.
  const key = drawn.flatMap((abbot, at) => (urls[at].data ? [abbot.id, urls[at].data] : [])).join(" ");
  return useMemo(() => {
    if (!key) return NO_FACES;
    const parts = key.split(" ");
    return new Map(parts.flatMap((part, at) => (at % 2 ? [] : [[part, parts[at + 1]]])));
  }, [key]);
}

/**
 * `card`, as `editionOf` makes it, opening `href`. Seeing a card does not read its report: only
 * the reader does.
 */
export const ReportCard = memo(function ReportCard({ card, href, faces }) {
  const title = `card-${card.task}-title`;
  return (
    <li className="acard rcard">
      <article aria-labelledby={title}>
        <p className="acard-by"><Writer writer={card.writer} faces={faces} />{card.title ? <b>{card.title}</b> : null}<span>{card.by}{card.runner ? `, on ${card.runner}` : ""}</span>
          {card.unread ? <><span className="udot" aria-hidden="true" /><span className="visually-hidden">Unread</span></> : null}</p>
        <h3 id={title}>{card.headline}</h3>
        {card.line ? <p className="acard-line">{card.line}</p> : null}
        <p className="acard-foot">{card.picks ? <span className="picks">{card.picks}</span> : null}<a href={href} aria-describedby={title}>Open report</a></p>
      </article>
    </li>
  );
});
