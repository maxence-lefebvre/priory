import { Runbooks } from "../pages/Runbooks.jsx";
import { keysHeld } from "../runbookedits.js";
import { runbooksKey } from "../runbookkeys.js";

export const runbooks = { name: "runbooks", Page: Runbooks, key: runbooksKey, held: () => keysHeld() };
