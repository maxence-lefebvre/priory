import { Flows } from "../pages/Flows.jsx";
import { later } from "../pages/Later.jsx";

// The factory menu draws the Flows page at /menu/workflows; a view file's Flows panel draws in a tree.
export const flows = { name: "workflow", Page: Flows, List: later("workflow") };
