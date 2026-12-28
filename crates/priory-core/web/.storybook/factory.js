// The factory a Desk story's agents belong to, so the reader draws each agent's floor face.
// A story seeds it: the flows read never answers in a story, and a refresh waits for it.
import { flows } from "../reads/flows.js";

const FLOWS = { workflows: [{ name: "build", steps: [{ id: "plan", agent: "scout" }, { id: "implement", agent: "builder" }, { id: "merge", agent: "porter" }, { id: "approve" }] }] };

/** Seeds `cache` with the stories' factory. */
export const seedFlows = (cache) => cache.setQueryData(flows().queryKey, FLOWS);
