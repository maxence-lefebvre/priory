// An abbot's face, on its page and on the rail.
import { memo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { avatar as avatarRead } from "../reads/abbots.js";

/** The abbot's face: its avatar once read and drawn, else its name's first letter on `--raised`. */
export const Face = memo(function Face({ name, path, size = "" }) {
  const read = useQuery({ ...avatarRead(path), enabled: Boolean(path) });
  const [broken, setBroken] = useState(null);
  if (path && read.data && read.data !== broken) return <img className={`face ${size}`} src={read.data} alt="" onError={() => setBroken(read.data)} />;
  return <span className={`face ${size}`} aria-hidden="true">{(name || "?").slice(0, 1).toUpperCase()}</span>;
});
