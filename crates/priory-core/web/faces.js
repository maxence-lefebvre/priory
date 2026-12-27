// Each agent's pixel face (docs/design/the-floor.md, decision 3): one of 4 bodies, 3 eyes and 12
// colours, from a hash of the agent's folder name, so every runner draws the same face unsent.

/** The body shapes, on a 24 px grid. */
const BODIES = [
  "M4 8h2V5h3v3h6V5h3v3h2v3h2v7h-3v2H5v-2H2v-7h2z",
  "M2 6h4v2h12V6h4v10h-3v3h-5v2h-4v-2H5v-3H2z",
  "M3 18V9h3V6h4V3h4v3h4v3h3v9h-3v3h-3v-3H9v3H6v-3z",
  "M2 10h3V6h5V3h4v3h5v4h3v7h-4v4H6v-4H2z",
];
/** The eye shapes. */
const EYES = ["M7 11h3v4H7zm7 0h3v4h-3z", "M6 11h5v3H6zm8 0h3v3h-3z", "M6 12h4v2H6zm8-2h3v5h-3z"];
/**
 * Each face's colour in light and dark mode. `node contrast.js` checks each at 3:1 on a card, a card
 * that waits on the person and a stopped card, in every theme.
 */
export const FACE_COLORS = [
  ["#7852CF", "#B89CFF"], ["#166BB6", "#7AB8F0"], ["#A44825", "#F0A07A"], ["#247459", "#6FD0A8"],
  ["#7E45B6", "#CF9CF0"], ["#007D78", "#5FD6CF"], ["#AB5025", "#F5AD7A"], ["#BB3760", "#F59AB8"],
  ["#4B65BA", "#A3B6FF"], ["#825A26", "#D8B27A"], ["#397129", "#9AD47A"], ["#556080", "#B3BED6"],
];
const COUNT = FACE_COLORS.length;

/** The FNV-1a hash of `name`'s UTF-16 units, as an unsigned 32-bit number. */
function fnv(name) {
  let hash = 0x811c9dc5;
  for (let at = 0; at < name.length; at += 1) hash = Math.imul(hash ^ name.charCodeAt(at), 0x01000193) >>> 0;
  return hash;
}

/** The face `name` hashes to, 0 to 11, the same on every machine. */
export const faceIndex = (name) => fnv(String(name)) % COUNT;

/**
 * Each name's face, by name. A name whose face an earlier name in sort order took takes the next
 * free face, so a factory's first 12 agents never share one. @param {Iterable<string>} names
 */
export function faces(names) {
  const taken = new Set();
  const found = new Map();
  for (const name of [...new Set(names)].sort()) {
    let face = faceIndex(name);
    while (taken.size < COUNT && taken.has(face)) face = (face + 1) % COUNT;
    taken.add(face);
    found.set(name, face);
  }
  return found;
}

/** Face `index`'s body, eyes and colours: its body by `index % 4`, its eyes by `index / 4`. */
export const faceParts = (index) => ({ body: BODIES[index % 4], eyes: EYES[Math.floor(index / 4)], colors: FACE_COLORS[index] });
