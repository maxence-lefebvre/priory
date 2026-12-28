// An abbot's face, on its page and on the rail, and an agent's pixel face wherever an agent is named.
import { memo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { faceIndex, faceParts } from "../faces.js";
import { avatar as avatarRead } from "../reads/abbots.js";

/** The abbot's face: its avatar once read and drawn, else a pixel face from its name, as an agent's. */
export const Face = memo(function Face({ name, path, size = "" }) {
  const read = useQuery({ ...avatarRead(path), enabled: Boolean(path) });
  const [broken, setBroken] = useState(null);
  if (path && read.data && read.data !== broken) return <img className={`face ${size}`} src={read.data} alt="" onError={() => setBroken(read.data)} />;
  return <span className={`face pix ${size}`} aria-hidden="true"><PixelFace index={faceIndex(name || "?")} /></span>;
});

/** Face `index` of faces.js: its body in its colour for the mode, its eyes cut in the card's ground. The name beside it says who. */
export const PixelFace = memo(function PixelFace({ index }) {
  const { body, eyes, colors } = faceParts(index);
  return <svg className="pface" viewBox="0 0 24 24" aria-hidden="true"><path d={body} style={{ fill: `light-dark(${colors[0]}, ${colors[1]})` }} /><path className="eyes" d={eyes} /></svg>;
});
