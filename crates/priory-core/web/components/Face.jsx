// An abbot's face, on its page and on the rail.
import { memo } from "react";
import { useQuery } from "@tanstack/react-query";
import { avatar as avatarRead } from "../reads/abbots.js";

/** The abbot's face: its avatar once read, else its name's first letter on `--raised`. */
export const Face = memo(function Face({ name, path, size = "" }) {
  const read = useQuery({ ...avatarRead(path), enabled: Boolean(path) });
  if (path && read.data) return <img className={`face ${size}`} src={read.data} alt="" />;
  return <span className={`face ${size}`} aria-hidden="true">{(name || "?").slice(0, 1).toUpperCase()}</span>;
});
