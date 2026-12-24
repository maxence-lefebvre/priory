import { Runbooks } from "../pages/Runbooks.jsx";
import { keysHeld } from "../runbookedits.js";

export const runbooks = { name: "runbooks", Page: Runbooks, held: () => keysHeld() };
