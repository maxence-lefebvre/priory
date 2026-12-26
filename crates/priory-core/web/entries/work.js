import { Work, workKey } from "../pages/Work.jsx";
import { keysHeld } from "../runbookedits.js";

export const work = { name: "work", List: Work, Page: Work, key: workKey, held: () => keysHeld() };
