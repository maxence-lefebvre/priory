// Every page of the app. A port changes its own entry, never this list.
import { register } from "../registry.js";
import { abbots } from "./abbots.js";
import { asks } from "./asks.js";
import { batches } from "./batches.js";
import { desk } from "./desk.js";
import { flows } from "./flows.js";
import { history } from "./history.js";
import { journals } from "./journals.js";
import { memories } from "./memories.js";
import { more } from "./more.js";
import { queue } from "./queue.js";
import { runbooks } from "./runbooks.js";
import { runs } from "./runs.js";
import { settings } from "./settings.js";
import { tasks } from "./tasks.js";
import { terminal } from "./terminal.js";

register([terminal, history, flows, settings, memories, tasks, runs, batches, desk, queue, more, asks, journals, runbooks, abbots]);
