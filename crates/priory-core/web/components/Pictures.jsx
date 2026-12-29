// An ask's pictures and videos in its markdown: each `![alt](path)` whose file Priory stored when the
// ask was asked (docs/daemon/asks.md#pictures-in-an-ask). A picture keeps its box's height until it
// loads, a video loads nothing until a tap, and a picture Priory refused says why in its place. One
// that does not load or draw says so, and locks the ask's answer until the person retries it or
// chooses to answer without it (reads/pictures.js).
import { createContext, memo, useContext, useEffect, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { visible } from "../md.js";
import { holderOf, markBroken, picture as pictureRead, unloaded } from "../reads/pictures.js";
import { timers } from "../times.js";
import { Icon } from "./Icon.jsx";
import { Large } from "./Viewer.jsx";

const Stored = createContext(null);

/** Gives the markdown under it an ask's pictures, as its listing carries them. */
export const PicturesOf = ({ pictures, children }) => <Stored.Provider value={pictures?.length ? pictures : null}>{children}</Stored.Provider>;

/**
 * A function that gives the stored picture a markdown image node names, or null. An image with a
 * title stays as its source, since a drawing would hide the title.
 */
export function usePictureOf() {
  const pictures = useContext(Stored);
  return (node) => (node?.type === "image" && !node.title && pictures ? pictures.find((item) => item.path === node.url) ?? null : null);
}

/** `bytes` as megabytes with one decimal, as a file manager says it. */
export const sizeOf = (bytes) => (bytes == null ? null : `${(bytes / 1_000_000).toFixed(1)} MB`);

/** A video's length in words: "45 s", "2 min 6 s" or "1 h 2 min". */
export function lengthOf(ms) {
  if (ms == null) return null;
  const seconds = Math.round(ms / 1000);
  if (seconds < 60) return `${seconds} s`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min${seconds % 60 ? ` ${seconds % 60} s` : ""}`;
  const minutes = Math.round((seconds % 3600) / 60);
  return `${Math.floor(seconds / 3600)} h${minutes ? ` ${minutes} min` : ""}`;
}

const Caption = ({ item, strict }) => (
  <figcaption className="piccap">{item.alt ? <span>{item.alt}</span> : null}<span className="path">{strict ? visible(item.path) : item.path}</span></figcaption>
);

const Why = ({ children }) => <p className="why" role="note"><Icon name="triangle-alert" size="s15" /><span>{children}</span></p>;

// The box a picture takes before it loads, from the size Priory measured, so the text under it never moves.
const boxOf = (item) => ({ maxWidth: item.width ? `${item.width}px` : undefined, aspectRatio: item.width && item.height ? `${item.width} / ${item.height}` : undefined });

// Notes a picture that did not load or draw, so the ask's answer waits, and one that now did.
function useBroken(url, failed, shown) {
  useEffect(() => {
    if (failed) markBroken(url, failed);
    else if (shown) markBroken(url, null);
  }, [url, failed, shown]);
}

// Whether a read of another runner's picture has taken over a second, so its box says it is on its
// way. Each read is keyed by when the last one ended, so a Retry starts its second again.
function useSlow(url, read) {
  const [slowFor, setSlowFor] = useState(null);
  const started = holderOf(url) != null && read.isFetching ? `${read.dataUpdatedAt}:${read.errorUpdatedAt}` : null;
  useEffect(() => {
    if (started == null) return undefined;
    const timer = timers.set(() => setSlowFor(started), 1000);
    return () => timers.clear(timer);
  }, [started]);
  return started != null && slowFor === started;
}

const Shot = memo(function Shot({ item, strict }) {
  const read = useQuery(pictureRead(item.url));
  const slow = useSlow(item.url, read);
  const [undrawn, setUndrawn] = useState(false);
  const alt = item.alt || item.path;
  const caption = <Caption item={item} strict={strict} />;
  const failed = read.error ? unloaded(read.error) : undrawn ? "Could not draw it: the browser cannot read it as a picture." : null;
  useBroken(item.url, failed, Boolean(read.data));
  const retry = () => {
    setUndrawn(false);
    read.refetch();
  };
  if (failed && !read.isFetching) {
    return <figure className="pic refused"><div className="refbox"><Why>{failed}</Why><button type="button" className="ghost" onClick={retry}>Retry</button></div>{caption}</figure>;
  }
  if (!read.data || read.isFetching) {
    return (
      <figure className="pic">
        {slow
          ? <div className="picbox wait" aria-busy="true" style={boxOf(item)}><p className="fetching" role="status">{`Fetching it from ${holderOf(item.url)}`}</p></div>
          : <div className="picbox wait" role="img" aria-label={alt} aria-busy="true" style={boxOf(item)} />}
        {caption}
      </figure>
    );
  }
  const drawn = { url: read.data, alt, width: item.width ?? 800, height: item.height ?? 600 };
  return (
    <figure className="pic">
      <Large drawn={drawn}>{(open) => (
        <button type="button" className="picbox" aria-label={`Open large: ${alt}`} onClick={open}>
          <img src={read.data} alt={alt} width={item.width ?? undefined} height={item.height ?? undefined} style={boxOf(item)} onError={() => setUndrawn(true)} />
        </button>
      )}</Large>
      {caption}
    </figure>
  );
});

const Clip = memo(function Clip({ item, strict }) {
  const [asked, setAsked] = useState(false);
  const [unplayed, setUnplayed] = useState(false);
  const read = useQuery({ ...pictureRead(item.url), enabled: asked });
  const alt = item.alt || item.path;
  const meta = [lengthOf(item.duration_ms), sizeOf(item.bytes)].filter(Boolean).join(", ");
  const failed = read.error ? unloaded(read.error) : unplayed ? "Could not play it: the browser cannot read it as a video." : null;
  useBroken(item.url, failed, Boolean(read.data));
  const loading = asked && (read.isFetching || (!read.data && !failed));
  // Only a tap in this mount plays: held bytes alone, after a remount or for a second copy, show a paused player.
  const tap = () => {
    setAsked(true);
    if (!failed) return;
    setUnplayed(false);
    read.refetch();
  };
  return (
    <figure className="vid">
      {read.data && !failed && !read.isFetching
        // oxlint-disable-next-line jsx-a11y/media-has-caption -- an agent's screen recording has no speech to caption, and its caption says what it shows
        ? <video className="vidbox" src={read.data} controls autoPlay={asked} playsInline aria-label={alt} onError={() => setUnplayed(true)} />
        : (
          <button type="button" className="vidbox" aria-busy={loading ? "true" : undefined} onClick={tap}>
            <span className="playbtn"><Icon name="play" size="s20" />{loading ? "Loading the video" : "Play video"}<span className="visually-hidden">{` ${alt}`}</span></span>
            {meta ? <span className="vmeta">{meta}</span> : null}
            <span className={failed && !loading ? "vnote t-warn" : "vnote"}>{failed && !loading ? `${failed} Tap to try again.` : "Loads when you play it"}</span>
          </button>
        )}
      <Caption item={item} strict={strict} />
    </figure>
  );
});

/** A stored picture or video, or why Priory shows none, in place of its markdown image. */
export const Picture = memo(function Picture({ item, strict = false }) {
  if (item.reason || !item.url) {
    return <figure className="pic refused"><div className="refbox"><Why>{`Not shown: ${item.reason || "Priory stored no file for it"}.`}</Why></div><Caption item={item} strict={strict} /></figure>;
  }
  return item.kind === "video" ? <Clip item={item} strict={strict} /> : <Shot item={item} strict={strict} />;
});
