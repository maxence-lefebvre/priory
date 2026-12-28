import { Flows } from "../pages/Flows.jsx";
import { later } from "../pages/Later.jsx";

// Settings draws the Flows page at /menu/workflows; a view file's Flows panel draws in a tree.
export const flows = { name: "workflow", Page: Flows, List: later("workflow") };
