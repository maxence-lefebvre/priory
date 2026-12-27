import { useEffect, useEffectEvent } from "react";

/** Calls `onKept(key)` when another tab of this browser keeps or drops one of `keys` in localStorage. */
export function useOtherTab(keys, onKept) {
  const kept = useEffectEvent(onKept);
  const joined = keys.filter(Boolean).join("\n");
  useEffect(() => {
    if (!joined) return undefined;
    const watched = new Set(joined.split("\n"));
    const heard = (event) => {
      if (event.storageArea === localStorage && watched.has(event.key)) kept(event.key);
    };
    addEventListener("storage", heard);
    return () => removeEventListener("storage", heard);
  }, [joined]);
}
