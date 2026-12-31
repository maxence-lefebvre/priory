// Every page of the app. A port changes its own entry, never this list.
import { register } from "../registry.js";
import { abbots } from "./abbots.js";
import { asks } from "./asks.js";
import { batches } from "./batches.js";
import { desk } from "./desk.js";
import { flows } from "./flows.js";
import { history } from "./history.js";
import { journals } from "./journals.js";
import { menu } from "./menu.js";
import { reports } from "./reports.js";
import { review } from "./review.js";
import { runs } from "./runs.js";
import { tasks } from "./tasks.js";
import { work } from "./work.js";

register([work, history, reports, flows, menu, tasks, runs, batches, desk, asks, journals, abbots, review]);
