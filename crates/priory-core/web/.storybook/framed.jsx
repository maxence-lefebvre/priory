// What the app mounts a page in: #app, the frame at the screen's size, and its Place.
import { useQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import { Frame } from "../components/Frame.jsx";
import { deckOf, waitingOf } from "../desk.js";
import { SHIPPED_LAYOUT, shellOf, where } from "../frame.js";
import { useBottomBar, useSize } from "../hooks/useScreen.js";
import { useOrderedAbbots } from "../hooks/useAbbotOrder.js";
import { Place } from "../pages/place.js";
import { keyOf } from "../queries.js";
import { abbotOrder, avatar } from "../reads/abbots.js";

// The abbots draw in the order the story seeds, as the app sorts them. `name` is the factory's.
export const Framed = ({ href, abbots: factory, name = "shop", children }) => {
  const abbots = useOrderedAbbots(factory);
  // The Desk's badge counts the seeded deck, as the app's does; a story that seeds none shows 1.
  // The read stays off, so a refresh never waits for a desk the story's server does not serve.
  const desk = useQuery({ queryKey: keyOf("desk"), enabled: false }).data;
  const asks = useQuery({ queryKey: keyOf("asks"), enabled: false }).data?.asks;
  // The Reports place's dot, from what a story seeds, for the same reason.
  const unread = Boolean(useQuery({ queryKey: ["unread"], enabled: false }).data);
  const size = useSize();
  const bottom = useBottomBar();
  const at = useMemo(() => where(href), [href]);
  const shell = shellOf(at, { size, list: "desk", layout: SHIPPED_LAYOUT });
  const here = href.split("/")[2];
  const place = { href, at, size, shell, entry: {}, section: here, layout: SHIPPED_LAYOUT, abbots, factoryAbbots: factory, factory: name, trail: { list: "desk", listUrl: "/" } };
  return (
    <div id="app">
      <Place.Provider value={place}>
        <Frame shell={shell} size={size} factory={name} tab={Boolean(factory?.length)} layout={SHIPPED_LAYOUT} open={desk ? waitingOf(deckOf(desk), asks).length : 1} unread={unread} bottom={bottom} onRetry={() => {}} onAdd={() => {}}>{children}</Frame>
      </Place.Provider>
    </div>
  );
};

/** Fills `path`'s avatar read with `body` as the server would answer it, through an object URL. */
export const seedAvatar = (cache, path, body, type = "image/svg+xml") =>
  cache.setQueryData(avatar(path).queryKey, URL.createObjectURL(new Blob([body], { type })));

/** Fills the person's saved abbot order with `ids`. */
export const seedOrder = (cache, ids) => cache.setQueryData(abbotOrder.queryKey, { order: ids });
