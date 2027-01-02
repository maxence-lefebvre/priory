# `priory` commands

Every command of the `priory` binary, in the groups `priory help` prints, with what each does and
the pages that say more. Each section comes from the command's entry in `crates/priory/src/help/`.

`DIR` is the factory folder. Every command that takes `DIR` reads, in this order: `DIR`, then the
folder `PRIORY_FACTORY` names when it is set and not empty, then the current folder.
`priory help COMMAND` prints one command's section in a terminal, as `--help` or `-h` after the
command, before any `--`, does. Both exit 0.

<!-- commands: groups -->
<a id="the-factory"></a>

## Set up

| Command | What it does |
| ------- | ------------ |
| [`priory --version`](#priory---version) | Prints the version |
| [`priory help`](#priory-help) | Prints the commands, or one command's usage and flags |
| [`priory check`](#priory-check) | Checks the factory's files, or a repository's readiness |
| [`priory draw`](#priory-draw) | Prints a workflow as a Mermaid flowchart |
| [`priory links`](#priory-links) | Prints the factory's link rules |
| [`priory abbots`](#priory-abbots) | Prints each abbot with what needs you, what it closed and its automations |
| [`priory abbot`](#priory-abbot) | Says a message to an abbot, or retires or resumes it |
| [`priory schedules`](#priory-schedules) | Prints each schedule trigger with its next and last firing |
| [`priory flows`](#priory-flows) | Prints every workflow as the Flows panels draw it |
| [`priory views`](#priory-views) | Prints the resolved views |
| [`priory cloud`](#priory-cloud) | Prints a setup script for a cloud environment |
| [`priory log`](#priory-log) | Sets up, copies or compacts a Postgres log |

## Run

| Command | What it does |
| ------- | ------------ |
| [`priory intake`](#priory-intake) | Polls the sources and publishes events |
| [`priory daemon`](#priory-daemon) | Routes events to tasks and runs agents |
| [`priory serve`](#priory-serve) | Runs the HTTP server without a daemon |
| [`priory gateway`](#priory-gateway) | Serves the diocese's MCP endpoint, or grants its access |
| [`priory add`](#priory-add) | Asks for a task from one line of text |
| [`priory request`](#priory-request) | Asks for a task with a key of your own |
| [`priory batch`](#priory-batch) | Plans several issues as one batch |
| [`priory runbook`](#priory-runbook) | Writes a batch's runbook, or a runbook that belongs to no batch |
| [`priory count`](#priory-count) | Runs a standalone runbook's count once, on its holder |
| [`priory adopt`](#priory-adopt) | Parks a task on open pull requests no task owns |
| [`priory trigger`](#priory-trigger) | Polls a trigger once and requests one staged task |
| [`priory pause`](#priory-pause) | Stops tasks from starting |
| [`priory budget`](#priory-budget) | Shows or sets today's usage cap ceiling |
| [`priory accounts`](#priory-accounts) | Lists this runner's Claude accounts, or sets up another one's folder |
| [`priory unpause`](#priory-unpause) | Lets tasks start again |
| [`priory autopilot`](#priory-autopilot) | Lets the daemon answer eligible asks for a while |
| [`priory move`](#priory-move) | Moves a task to another band or place in the queue |
| [`priory preview`](#priory-preview) | Starts a task's app for a person to try, and prints its address |
| [`priory hold`](#priory-hold) | Holds a task back until its conditions are met |
| [`priory release`](#priory-release) | Lets a held task go |
| [`priory resume`](#priory-resume) | Resumes a blocked task |
| [`priory cancel`](#priory-cancel) | Drops an active task |
| [`priory revive`](#priory-revive) | Restarts a failed or dropped task |
| [`priory fresh`](#priory-fresh) | Starts a task's next run in a new session |
| [`priory say`](#priory-say) | Sends a task's agent a message |
| [`priory unsay`](#priory-unsay) | Takes back a say a task keeps for its next run |
| [`priory claim`](#priory-claim) | Holds a task key while a person works on it |
| [`priory give`](#priory-give) | Moves a task to another runner |
| [`priory relate`](#priory-relate) | Records how a task relates to another |
| [`priory subscribe`](#priory-subscribe) | Routes a resource's events to a task |
| [`priory unsubscribe`](#priory-unsubscribe) | Stops routing a resource's events to a task |

## Watch

| Command | What it does |
| ------- | ------------ |
| [`priory desk`](#priory-desk) | Lists what waits on a person |
| [`priory tasks`](#priory-tasks) | Lists tasks, or draws how they relate |
| [`priory task`](#priory-task) | Prints one task with its events |
| [`priory queue`](#priory-queue) | Prints the waiting tasks in start order |
| [`priory pools`](#priory-pools) | Prints each pool's items in pick order |
| [`priory runners`](#priory-runners) | Prints each runner's lease, features and room |
| [`priory inbox`](#priory-inbox) | Prints the inbox |
| [`priory post`](#priory-post) | Stores a report line on the inbox |
| [`priory attach`](#priory-attach) | Attaches your terminal to a task's agent |
| [`priory screen`](#priory-screen) | Prints what a task's agent shows now |
| [`priory seen`](#priory-seen) | Records a person's visit to the desk |
| [`priory wait`](#priory-wait) | Waits for the state's revision to change |
| [`priory snooze`](#priory-snooze) | Hides a desk item for a while |
| [`priory ack`](#priory-ack) | Acknowledges an alarm or a warning on the desk |
| [`priory quiet`](#priory-quiet) | Silences every notification for a time |
| [`priory todo`](#priory-todo) | Keeps your own to-dos on the desk |
| [`priory search`](#priory-search) | Finds tasks by what they are about |

## Answer

| Command | What it does |
| ------- | ------------ |
| [`priory asks`](#priory-asks) | Prints the open asks |
| [`priory answer`](#priory-answer) | Answers an ask |
| [`priory dismiss`](#priory-dismiss) | Closes an ask with no answer |
| [`priory handover`](#priory-handover) | Hands an ask to its task's lead |
| [`priory overturn`](#priory-overturn) | Says an auto answer was wrong |
| [`priory deliver`](#priory-deliver) | Retries or clears a failed answer delivery |
| [`priory consult`](#priory-consult) | Asks an investigator one question |
| [`priory memories`](#priory-memories) | Lists, accepts or drops saved memories |
| [`priory patterns`](#priory-patterns) | Finds and handles failure patterns |
| [`priory label`](#priory-label) | Marks a task's work wrong |

## Inspect

| Command | What it does |
| ------- | ------------ |
| [`priory runs`](#priory-runs) | Prints every run |
| [`priory outbox`](#priory-outbox) | Prints every prompt |
| [`priory waits`](#priory-waits) | Prints each open wait |
| [`priory actions`](#priory-actions) | Prints each code step's and answer's action |
| [`priory trace`](#priory-trace) | Prints every trace record |
| [`priory recap`](#priory-recap) | Prints what a window's tasks concluded |
| [`priory report`](#priory-report) | Stores and reads reports, or measures steps |
| [`priory costs`](#priory-costs) | Prints the cost per day and each spend cap |
| [`priory grades`](#priory-grades) | Prints how each grade's tasks turned out |
| [`priory score`](#priory-score) | Grades a task's runs with the factory's scorers |
| [`priory calibrate`](#priory-calibrate) | Measures a decision model against labeled cases |
| [`priory bench`](#priory-bench) | Captures, replays and compares benchmark cases |
| [`priory cases`](#priory-cases) | Mines cases from a repository's past commits, and seals a share of them |
| [`priory improve`](#priory-improve) | Names a workflow's weakest step, with the runs that show it |
| [`priory eval`](#priory-eval) | Runs a prompt evaluation against a real model |
| [`priory evidence`](#priory-evidence) | Adds or prints a run's evidence |

<a id="commands-a-run-calls"></a>

## Called by runs and the daemon

| Command | What it does |
| ------- | ------------ |
| [`priory memory`](#priory-memory) | Runs a heavy command once there is memory for it |
| [`priory gate`](#priory-gate) | Runs the factory's gate in the run's worktree |
| [`priory tldr`](#priory-tldr) | Sets a task's summary |
| [`priory progress`](#priory-progress) | Sets a task's progress fields |
| [`priory ask`](#priory-ask) | Stores an ask from a session Priory did not start |
| [`priory journal`](#priory-journal) | Reads and writes a trigger's journal |
| [`priory mcp`](#priory-mcp) | Serves a run's or a person's MCP tools on stdio |
| [`priory hook`](#priory-hook) | Sends a harness hook signal to the daemon |
| [`priory sandbox`](#priory-sandbox) | Runs the proxy or the relay of a jailed run's network |
| [`priory upgrade`](#priory-upgrade) | Upgrades or rolls back priory, and helps an automatic upgrade |
<!-- /commands -->

## Rules for every command

- `screen`, `queue`, `memories` and `check --repo` skip the current folder, and load no factory
  without `DIR` or `PRIORY_FACTORY`: `screen` then hides only the default secrets, and `queue`
  lists no schedule firing. `pools`, `pools off` and `pools on` skip the current folder too, and
  without `DIR` or `PRIORY_FACTORY` they fail with `name the factory folder, or set PRIORY_FACTORY`.
- When `priory` cannot read a command's arguments, it prints every usage line and exits 2. A value it
  cannot parse, such as a time, prints its own error and exits 1.
- A free-text argument that is exactly `-h`, before any `--`, prints the command's help.
- `--expected N` refuses the change once a revision differs from `N`. It is the state's revision
  for the task commands, the ask's revision for `answer` and `dismiss`, where `--revision N` is the
  same flag, the plan's revision for `batch edit`, and the report's revision for `report pick` and
  `report comment`.
- An unknown command prints `unknown command`, the closest command when it is at most two edits
  away, and a line that points to `priory help`, then exits 2.
- Most commands read `PRIORY_DB`, the daemon's state file (see
  [the daemon](../daemon/overview.md#state)). A command that acts on a task, such as `priory resume 1`,
  sends the daemon a line on its socket instead.
- The tab-separated listings, `task`, `inbox --unrouted`, `report show` and `report list` write out
  each control character of the text they print, so stored text
  cannot recolor or retitle the terminal: a newline as `\n`, a tab as `\t`, and every other C0 or
  C1 control, DEL and bidirectional control as its code point, such as `\u{1b}` for ESC.
  `--json` prints the text unchanged.
- `priory gateway`, `intake`, `daemon` and `serve`, without `--once`, each send their own metrics
  when `[telemetry] metrics` names a group. `PRIORY_METRICS` replaces that list for one process,
  such as `process,log,runs,intake,work` or `none`. See [metrics.md](../daemon/metrics.md), and
  [the metrics reference](metrics.md) for every metric.
- The listings print one row per item, tab-separated after a header line, with `-` for an empty
  cell.
- `priory desk`, `inbox`, `asks`, `tasks` and `queue` take `--json`, and then print on one line the
  fields that the HTTP server returns for the same listing. [serve.md](serve.md) lists them.
- An agent's settings and its shell call the commands under
  [Called by runs and the daemon](#called-by-runs-and-the-daemon). A person rarely does.

<!-- commands: each -->
## Each command

### `priory --version`

- `priory --version`

Prints the version of this binary. `-V` is the same.

| Flag | Meaning |
| ---- | ------- |
| `--version` | Prints the version |

### `priory help`

- `priory help [COMMAND]`
- `priory help --json`

Prints the commands grouped by job, one line each.

With `COMMAND`, prints its usage lines, what it does, its flags and the docs pages it names, and ignores any words after it, so `priory help report put` prints `report`'s page. `--help` or `-h` after any command, before a `--`, does the same. Each exits 0, on stdout.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints every command, group by group, with its summary and each part of its page: usage lines, description paragraphs, flags and docs pages; the docs build the command reference from it |

### `priory check`

- `priory check [DIR] [--kit KIT] [--verbose] [--explain [--json]]`
- `priory check [DIR] --tokens`
- `priory check [DIR] --repo PATH [--json]`

Checks the factory's files and prints each problem with its file and line.

A warning with a code prints as `warning[CODE]:`, such as `warning[green-trusts-any]:`, and prints nothing once the file it is about acknowledges it.

With `--explain`, a table after the verified outcomes lists each step with its stage and whether its `stage` key or the rule gave it, `key` or `rule`, and `stages` in the JSON. A factory with a debate step gets a last table, each debate's worst case. A factory with `[sandboxes]` gets a table of each workflow with its sandbox, its kind and its `read`, `write` and `env`, or `-` for none. On a machine without `bwrap`, it refuses each workflow that turns a sandbox on.

A factory with `[secrets]` gets a table of each agent with its secrets and the variables it gets, or `the person's own credentials` for an agent with no `secrets`, and `credentials` in the JSON.

| Flag | Meaning |
| ---- | ------- |
| `--explain` | Lists each irreversible step with what approves it, the outcomes the daemon verifies and each step's stage |
| `--json` | Prints the explanation or the score as JSON |
| `--kit KIT` | Also checks the kit checked out in the folder KIT, as [kit] places its files: a skill name neither holds fails, and its files count toward a Codex agent's limit |
| `--repo PATH` | Scores what an unattended agent needs from the repository at PATH, and prints each missing criterion with its fix; it only reads, and DIR adds the factory's gate |
| `--verbose` | Also prints each acknowledged warning with its reason, and each acknowledgement whose warning no longer fires, as stale |
| `--tokens` | Asks GitHub what each declared secret may do in each repository it serves, and prints its verdict, scopes and expiry, never its value; it reads each value from the variable the secret's env names, exits 1 when a value is unset or GitHub gives no answer within 15 seconds, and only a person runs it |

See [Skills, instructions and memories: Checking against a kit](../daemon/skills.md#checking-against-a-kit), [Keep busy: Zone keys](keep-busy.md#zone-keys), [Workflows: Irreversible steps and their gates](workflows.md#irreversible-steps-and-their-gates), [Workflows: Debate steps](workflows.md#debate-steps), [Workflows: Stages](workflows.md#stages), [Sandboxes](../daemon/sandboxes.md), [Secrets](../daemon/secrets.md), [`priory check --repo`](readiness.md) and [Secrets: What a token may do](../daemon/secrets.md#what-a-token-may-do).

### `priory draw`

- `priory draw [DIR] WORKFLOW [--since <instant-or-duration>]`

Prints the workflow `WORKFLOW` of the factory in `DIR` as a Mermaid flowchart, with each stage's steps in a subgraph: Plan, Build, Review and Land, in that order, each only when it has a step.

With `--since`, each edge also says how many tasks took it in the window, and the share of them that a later label judged wrong.

| Flag | Meaning |
| ---- | ------- |
| `--since <instant-or-duration>` | Labels each edge with its tasks and wrong share since then |

See [Workflows: Stages](workflows.md#stages) and [Comment verdicts, edge rates and the weakest step: Edge rates](../daemon/verdicts.md#edge-rates).

### `priory links`

- `priory links [DIR] [--json]`

Prints the factory's link rules.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints them as JSON |

See [`factory.toml`: \[links\]](factory.md#links).

### `priory abbots`

- `priory abbots [DIR] [--json]`

Prints each abbot of the factory in `DIR`, one row each.

A row holds its id, name, lane, state, spend today (`$1.20 of $4.00` with a `day` cap), how many of its items need you, how many it closed in the last 7 days, and the triggers it owns, a schedule's with its next firing. When no rate prices a percent cap, it ends with `caps: no rate, percent caps hold nothing`.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints them as JSON, with every item: each abbot carries its state and spend, with spend.unpriced true when no rate prices a percent cap |

See [Abbots](abbots.md) and [`serve` endpoints: Abbots](serve.md#abbots).

### `priory abbot`

- `priory abbot [DIR] say ID TEXT [--about REPORT]`
- `priory abbot [DIR] retire ID`
- `priory abbot [DIR] resume ID`

Says a message to an abbot, or retires or resumes it.

`say` publishes `TEXT` as a person's message to the abbot `ID`. A wake of its messages that is active hears it; else it starts a wake through the abbot's triage. `--about` names the report the message is about, as `priory report show` takes its task: the wake reads its date, series, task and headline before the message. It refuses a report that no runner holds, and one the abbot neither wrote nor owns the series of.

`retire` turns off every trigger of the abbot but its messages, its schedules included, and keeps its journal. `resume` turns them back on. Every runner applies either as it reads the log.

| Flag | Meaning |
| ---- | ------- |
| `--about REPORT` | With say: the report the message is about, a task here or RUNNER:TASK |

See [Abbots: Messages](abbots.md#messages) and [Abbots: Retiring](abbots.md#retiring).

### `priory schedules`

- `priory schedules [DIR] [--json]`

Prints each schedule trigger: its name, next firing, last firing and its outcome, key, task and workflow.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints them as JSON |

See [Schedules: Next firing](../intake/schedule.md#next-firing).

### `priory flows`

- `priory flows [DIR] --json [--kit KIT]`

Prints every workflow as the Flows panels draw it, with the skills each step's runs get.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints JSON, the only form |
| `--kit KIT` | Also lists the skills of the kit checked out in the folder KIT, a path from the current folder; it fails when KIT is not a folder |

See [`serve` endpoints: Flows](serve.md#flows).

### `priory views`

- `priory views [DIR] --json`

Prints the resolved views.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints JSON, the only form |

See [Views](views.md).

### `priory cloud`

- `priory cloud setup-script [DIR] [--agent NAME]`

Prints a bash script for a Claude cloud environment's setup script.

The script writes the factory's instructions and skills, the kit's first, under `~/.claude`, then runs each `[repos]` `cloud_setup` script. With `[cloud] gateway = true`, it also merges the gateway's `priory` server into `~/.claude.json` and `mcp__priory` into `permissions.allow` of `~/.claude/settings.json`, with `python3`. It refuses a script over 64 KB.

| Flag | Meaning |
| ---- | ------- |
| `--agent NAME` | Keeps the skills that agent gets |

See [Cloud runs: Instructions and skills](../daemon/cloud.md#instructions-and-skills).

### `priory log`

- `priory log intake-role ROLE`
- `priory log gateway-role ROLE`
- `priory log copy [DIR] --from herdr-bus PATH [--dry-run]`
- `priory log compact-role ROLE`
- `priory log compact [DIR] [--dry-run]`
- `priory log retire [DIR] CONSUMER [--output NAME]`

Sets up, copies, compacts or trims a Postgres log.

`intake-role`, `gateway-role` and `compact-role` print the SQL that creates that role on the log. Pipe it into `psql` as the tables' owner, connected to the log's database with its `search_path` on the log's schema. Run it again after an upgrade that adds a type the intake publishes, such as `factory.intake.polled`: until then, the log refuses that type.

`ROLE` is lowercase letters, digits and underscores, at most 49 bytes. The SQL sets no password: set one with `ALTER ROLE ROLE PASSWORD`. Set `PRIORY_LOG_RESTRICTED=1` for the gateway or the compaction that connects as its role.

`copy` copies the herdr-bus file at `PATH` into the Postgres log that `[log]` names, in one transaction, with each message's seq and each consumer's cursor. It refuses a log that holds any message or cursor. Stop the intake and every daemon on the factory first.

`compact` deletes the journal messages that every reader passed and that no runner's journal keeps. `retire` removes a consumer's cursor, so `compact` no longer waits for a reader that will never return. A run's shell cannot run either.

| Flag | Meaning |
| ---- | ------- |
| `--from herdr-bus PATH` | The herdr-bus file to copy |
| `--output NAME` | The output whose cursor retire removes, factory.intake by default |
| `--dry-run` | Prints the same counts as copy or compact would, and writes or deletes nothing |

See [`factory.toml`: The intake's role](factory.md#the-intakes-role), [The diocese: Database roles](../design/diocese.md#database-roles), [How to add a second machine](../adding-a-second-machine.md), [How to move an automation's files onto its journal: Compact the log](../journals.md#compact-the-log) and [How to move an automation's files onto its journal: Retire a reader that holds compaction back](../journals.md#retire-a-reader-that-holds-compaction-back).

<a id="the-processes"></a>

### `priory intake`

- `priory intake [DIR] [--once]`
- `priory intake pre [DIR] TRIGGER < EVENT.json`

Polls the factory's sources and publishes their events.

On a machine that is not the factory's `[intake] host`, it refuses to start with `the factory runs the intake on <host> ([intake] host), and this machine is <name>: stop this machine's intake, such as its priory-intake unit`.

`intake pre` runs the trigger's `pre` script on one source event, read on stdin as the log holds it. It prints `{ "outcome", "failed", "message" }`: `published`, `asked` or `dropped`, how the script failed or null, and the message the intake would publish.

`intake pre` publishes nothing and posts no report. It fails for a trigger without `[pre]`, and for the `cli` trigger, whose requests' flags are not in their source events.

| Flag | Meaning |
| ---- | ------- |
| `--once` | Polls once and exits |

See [`factory.toml`: \[intake\]](factory.md#intake), [The intake](../intake/README.md) and [`pre` scripts](../intake/pre.md).

### `priory daemon`

- `priory daemon [DIR] [--once]`
- `priory daemon --view-only [--diocese] [DIR]`

Routes events to tasks and runs agents.

On a state of an older schema it takes the daemon's lock and migrates it, so it is refused while a daemon runs. Otherwise `--once` runs beside a running daemon.

Beside a running daemon of the same state file (`PRIORY_DB`), `--once` never writes that daemon's factory settings: its bands, lane weights, `[patterns] least`, the steps it records from each workflow, its embedder, its `runner` and `view_only` rows, and its runbook replay. It also publishes no pending section and reroutes no request. With a factory folder other than the running daemon's, it refuses before any write and names both folders and `PRIORY_DB`.

| Flag | Meaning |
| ---- | ------- |
| `--once` | Routes what is pending, grades the tasks a held scorer is due to grade, posts the attention notices that are due, starts no run and exits |
| `--view-only` | On a machine with no runner file, mirrors and serves every runner's asks and tasks, and runs nothing |
| `--diocese` | Also publishes priory.diocese.alive once a minute, so no lease runs across a log outage |

See [Trace: Attention notices](../daemon/trace.md#attention-notices), [How the daemon works](../daemon/overview.md), [Priory home: Socket, spool and lock](../daemon/home.md#socket-spool-and-lock), [Several runners: A machine that only views](../daemon/runners.md#a-machine-that-only-views) and [Several runners: A log outage with a diocese](../daemon/runners.md#a-log-outage-with-a-diocese).

### `priory serve`

- `priory serve [DIR] [--listen ADDR]`

Runs the HTTP server and the web view on its own, without a daemon. It refuses a factory with no `[serve]` table.

| Flag | Meaning |
| ---- | ------- |
| `--listen ADDR` | The address to listen on, instead of the factory's |

See [Serve: Where it runs](../daemon/serve.md#where-it-runs).

### `priory gateway`

- `priory gateway [DIR] [--listen ADDR]`
- `priory gateway grant [DIR] --for DURATION`
- `priory gateway revoke [DIR] GRANT`

Serves the diocese's MCP endpoint for cloud runs, or grants and revokes its access.

`gateway` serves `POST /mcp` on a loopback address. It needs the cloud key in `PRIORY_CLOUD_KEY`.

`grant` makes a run grant that lasts `DURATION` from when the log takes it. It publishes `priory.run.granted` with the token's SHA-256, and prints `{ "grant", "token" }`. The token is printed once and reaches nothing else.

`revoke` publishes `priory.run.revoked`. The gateway refuses the grant from its next read of the log, within a second.

| Flag | Meaning |
| ---- | ------- |
| `--listen ADDR` | A loopback address instead of 127.0.0.1:7429 |
| `--for DURATION` | How long the grant lasts, such as 30m |

See [Cloud runs: The gateway process](../daemon/cloud.md#the-gateway-process) and [MCP tools: Tools of the gateway](tools.md#tools-of-the-gateway).

<a id="asking-for-work"></a>

### `priory add`

- `priory add [DIR] [--workflow <name>] [--band <band>] [--lane <lane>] [--repo <owner/name>] [--intervention plan|hands-off] [--auto-answer high|medium] [--relates KIND:TASK]... [--label KEY=VALUE]... [--alongside] <text>`

Asks for a task from one line of text and prints its key. It runs the `pre` script of `triggers/cli.toml` first, if it has one.

When its text links an issue that an active task of another workflow holds, on any runner, it adds nothing and exits non-zero with a line that names that task, its workflow, step and runner. It checks the text as given, before the `pre` script; the daemon checks what the script leaves.

Inside a run, the daemon adds it, reads the run from the process tree, and runs the script on a thread of its own. Off Linux, where the daemon cannot read the process, it refuses an add from inside a run. In the pane of an abbot's wake, it starts the abbot's worker, labelled `abbot=<id>`.

When no reply comes, it sends the add again with the same call id for up to 30 s, so the daemon adds it once. If it then gives up, it says how long it waited in all, that the add may already be stored, and to run `priory tasks` before you add it again.

| Flag | Meaning |
| ---- | ------- |
| `--workflow <name>` | The workflow, instead of the CLI trigger's |
| `--band <band>` | The band the task waits in |
| `--lane <lane>` | The lane, as &lt;team>/&lt;theme> |
| `--repo <owner/name>` | The repository the task works in |
| `--intervention plan\|hands-off` | Whether a person approves the plan |
| `--auto-answer high\|medium` | Lets the daemon answer this task's asks at that level |
| `--relates KIND:TASK` | Records a relation to another task; repeatable |
| `--label KEY=VALUE` | Sets a label; repeatable |
| `--alongside` | Adds the task though another workflow's active task holds its issue |

See [Abbots: Wakes](abbots.md#wakes) and [`priory request` and `priory add`](../intake/cli.md).

### `priory request`

- `priory request [DIR] --workflow <name> --key <key> [--band <band>] [--lane <lane>] [--repo <owner/name>] [--intervention plan|hands-off] [--auto-answer high|medium] [--relates KIND:TASK]... [--label KEY=VALUE]... [--issue <ID>] [--again] [--alongside] [--stack-on <task>] [--approved-by <ask>] [--hold <reason> [CONDITION]...] <text>`

Asks for a task with a key of your own, and every field as a flag. It runs the `pre` script of `triggers/cli.toml` first, if it has one.

A second request with the same key, or about the same tracker issue, reaches the same task. One with the key and text of an earlier one starts nothing.

A request about an issue that an active task of another workflow holds, on any runner, publishes nothing and exits non-zero, such as `priory request: linear:ENG-7 is held by task 4 (cli:groom-7) of workflow groom, at step groom, on runner server, so nothing was requested; pass --alongside to start the implement task too`. When the issue's task of the same workflow has another key, the request joins that task instead. It checks the request as given, before the `pre` script, and reads the state file only when it is there and current.

A hold whose `--merge` names a repository that the state file says the intake cannot read is still requested, with a warning such as `priory request: warning: the intake on server cannot read owner/repo since 2026-12-24T10:00:00Z: <error>; its merge cannot release the hold`.

Inside a run, on a Postgres log whose `url_env` the run lacks, the daemon checks and publishes the request for the run's task, on the daemon's own factory only. Outside a run, with that variable unset, it fails with `[log] backend = "postgres" reads its connection string from $PRIORY_LOG_URL, which is not set`.

`--approved-by` names the ask in which a person approved this work's plan: its number, `RUNNER:ID` or an outside ask's name, found in this machine's state file. When the task reaches an approval step with `approves_plan`, and its plan is byte for byte the one that ask showed, the step passes with no ask. A run names only an ask of its own task.

| Flag | Meaning |
| ---- | ------- |
| `--workflow <name>` | The workflow |
| `--key <key>` | The task's key |
| `--band <band>` | The band the task waits in |
| `--lane <lane>` | The lane, as &lt;team>/&lt;theme> |
| `--repo <owner/name>` | The repository the task works in |
| `--intervention plan\|hands-off` | Whether a person approves the plan |
| `--auto-answer high\|medium` | Lets the daemon answer this task's asks at that level |
| `--relates KIND:TASK` | Records a relation to another task; repeatable |
| `--label KEY=VALUE` | Sets a label; repeatable |
| `--issue <ID>` | The Linear issue the task is about; its close drops the task |
| `--again` | Sends anew a request with the key and text of an earlier one |
| `--alongside` | Starts the task though another workflow's active task holds its issue |
| `--hold <reason>` | Holds the task until its conditions are met |
| `--stack-on <task>` | Starts from that task's branch once it waits on its open pull request; an id or cli:KEY |
| `--approved-by <ask>` | The ask whose approved plan the task's approval step takes, unchanged; an id, RUNNER:ID or an outside ask's name |

See [`priory request` and `priory add`](../intake/cli.md), [Runs: Requesting a task from a run](../daemon/runs.md#requesting-a-task-from-a-run) and [Delivering outside answers: A plan approved before its task](../daemon/asks.md#a-plan-approved-before-its-task).

### `priory batch`

- `priory batch add [DIR] ISSUE... [--repo <owner/name>] [--entries <workflow>] [--band <band>] [--lane <lane>]`
- `priory batch show [BATCH] [--json]`
- `priory batch edit BATCH --expected REVISION (--drop ENTRY [--with-successors] | --move ENTRY (--top | --before OTHER | --after OTHER) | --moment ENTRY OTHER MOMENT)`

Plans several issues as one batch, shows batches, or edits a plan before its go.

`add` hands several issues to a planning task that orders them under one ask. `show` prints each batch, or one batch with its entries. `edit` drops or moves an entry of a plan, or changes when an entry starts, before the go.

| Flag | Meaning |
| ---- | ------- |
| `--repo <owner/name>` | The repository of the issues |
| `--entries <workflow>` | The workflow each entry's task runs |
| `--band <band>` | The band the tasks wait in |
| `--lane <lane>` | The lane, as &lt;team>/&lt;theme> |
| `--json` | Prints JSON |
| `--expected REVISION` | Refuses the edit once the plan's revision differs |
| `--drop ENTRY` | Drops an entry |
| `--with-successors` | Drops the entries that start after it too |
| `--move ENTRY` | Moves an entry |
| `--top` | To the top |
| `--before OTHER` | Before another entry |
| `--after OTHER` | After another entry |
| `--moment ENTRY OTHER MOMENT` | Starts ENTRY at MOMENT of OTHER |

See [Batches](../daemon/batches.md).

### `priory runbook`

- `priory runbook show RUNBOOK [--json]`
- `priory runbook new [DIR] --title TEXT [--key SLUG] [--issue KEY] [--repo OWNER/NAME] [--by NAME] [LINE...]`
- `priory runbook close [DIR] RUNBOOK [--reason TEXT] [--by NAME]`
- `priory runbook add [DIR] RUNBOOK (--title TEXT | --pull-request REF) [--kind KIND] [--env TAG] [--command TEXT] [--top | --after STEP] [--by NAME]`
- `priory runbook edit [DIR] RUNBOOK STEP [--title TEXT] [--kind KIND] [--env TAG] [--command TEXT] [--by NAME]`
- `priory runbook remove [DIR] RUNBOOK STEP [--by NAME]`
- `priory runbook move [DIR] RUNBOOK STEP (--top | --before OTHER | --after OTHER) [--by NAME]`
- `priory runbook gate [DIR] RUNBOOK STEP --after OTHER [--merge | --remove] [--by NAME]`
- `priory runbook done [DIR] RUNBOOK STEP [--version VERSION | --undo] [--by NAME]`
- `priory runbook note [DIR] RUNBOOK (TEXT | --remove NOTE) [--by NAME]`

Shows or changes a runbook: the steps of a batch's rollout, or of a runbook that belongs to no batch.

`RUNBOOK` is a batch key, such as `batch:2026-11-21-1`, a batch id here, or a standalone runbook's key, such as `runbook:invoice-review` or `invoice-review`. A stack step's id is its bottom entry's, such as `e1`. An operational step's id starts with `s`, such as `s3f9a1c`.

`show` prints one row per step: its number, id, kind, environment, status, title and the steps it waits on. `new` opens a standalone runbook and prints its key, with its first steps from each `LINE`, or from stdin when no `LINE` is given. `close` closes it. A run cannot use `new` or `close`.

`add` puts an operational step last and prints its id. With `--pull-request` it adds a `pull_request` step, whose status comes from the pull request from then on, as a pasted line's does. It refuses a pull request the runbook already has. `edit`, `remove` and `done` change an operational step, and `move` and `gate` take either kind. A stack step cannot be edited, removed or marked done, since its pull requests say when it is done.

`note` writes a note and prints its id, such as `n7c20e4`. Each write but `show` is checked against this machine's state, then published on the log as a `priory.runbook.*` message. Every runner applies it as it reads the log.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints the runbook as /api/runbooks shows it, with its notes |
| `--title TEXT` | The step's or the new runbook's title, at most 200 bytes |
| `--pull-request REF` | A link or owner/name#12: adds a pull_request step, its title optional |
| `--key SLUG` | The new runbook's slug; by default it comes from the title |
| `--issue KEY` | The issue the new runbook works on, such as linear:ENG-412 |
| `--repo OWNER/NAME` | The repository that #12 means in the new runbook's lines |
| `--reason TEXT` | Why the runbook closes |
| `--kind KIND` | Command (the default), apply, migration, flag, deploy or watch |
| `--env TAG` | Where it runs, such as prod, infra or logs; `--env` '' clears it |
| `--command TEXT` | The command a person or agent runs; `--command` '' clears it |
| `--top` | First |
| `--before OTHER` | Before another step |
| `--after OTHER` | After another step; for gate, the step it waits on |
| `--merge` | Holds the step's merge, not its start |
| `--remove` | Removes the gate or the note |
| `--version VERSION` | The version a deploy shipped |
| `--undo` | Unmarks a step marked done by mistake, so it is to do again |
| `--by NAME` | Who writes it, $USER by default |

See [Standalone runbooks: The command](../daemon/runbooks.md#the-command), [`serve` endpoints: Runbooks](serve.md#runbooks) and [Events: Runbooks](events.md#runbooks).

### `priory count`

- `priory count run [DIR] RUNBOOK`

Runs the script that the factory's `counts/<slug>.toml` names for the standalone runbook `RUNBOOK`, such as `runbook:framework-move` or `framework-move`, and publishes what came of it.

Only a person runs it, and never from a run's shell. It runs only on the runner that holds the runbook open, one count of a runbook at a time. It fetches the repository into the checkout it keeps under Priory's home, checks out the default branch's head with no change of its own, and runs the script there with the repository, the commit and the open pull requests on stdin. The script gets `PATH`, `LANG`, `HOME`, `PRIORY_FACTORY`, `PRIORY_RUNBOOK` and the variables its `env` names, and no more.

A count that adds up is published as `priory.count.taken`, or `priory.count.same` when it changed nothing. A run that fails, runs past its timeout, or prints a count that does not add up is published as `priory.count.failed` with the reason, and the command exits 1. The script's stderr stays on this machine, in the file the command names.

See [Counts](../daemon/counts.md), [Counts](counts.md) and [Events: Counts](events.md#counts).

### `priory adopt`

- `priory adopt [DIR] TRIGGER [PR...]`

Parks a task on open pull requests that no task owns, and prints `adopted <key>` or `<key>: task N owns it` per pull request.

It takes each open pull request of a comment or review trigger's `author` that no task owns in any state and whose head branch no active task owns, or the ones named as `42`, `owner/name#42` or a URL.

See [How to adopt open pull requests](../adopting-pull-requests.md).

### `priory trigger`

- `priory trigger try [DIR] NAME`

Polls a GitHub trigger once and requests one staged task from what it finds.

It polls trigger `NAME`'s repository once, as the intake would, and publishes a trial copy of the oldest new event the trigger matches, then a task request with `staged` set. It prints `requested <key>, staged`, or `no new event matched trigger NAME`.

It moves no stream position, so the intake still publishes that event for every trigger. It refuses a trigger of another source, or a review request trigger. A running daemon runs the task.

See [Tools: Staged tasks](../daemon/tools.md#staged-tasks).

### `priory pause`

- `priory pause [REASON] [--until TIME | --for DURATION]`

Stops new, revived, released and reopened tasks from starting, until `priory unpause` or the pause's end.

With `--until` or `--for`, the pause also ends by itself. The end must be in the future and at most 7 days away, and `pause` refuses both flags together.

| Flag | Meaning |
| ---- | ------- |
| `--until TIME` | Ends the pause by itself at TIME: the next HH:MM on this machine's clock, or an RFC 3339 instant |
| `--for DURATION` | Ends the pause by itself after DURATION, a span such as 2h |

See [Desk: Pause](../daemon/desk.md#pause).

### `priory budget`

- `priory budget [DIR] [--json]`
- `priory budget set [DIR] PERCENT [--window five_hour|seven_day]`

Prints one line per usage cap, or sets today's ceiling of one.

Each line holds its reading, today's ceiling, whether new runs wait, and which source took the reading and when, such as `seven_day: 41% used of today's ceiling of 40%; new runs wait; read by a run at Thu 21:50`. It fails for a factory with no usage cap.

When this runner's runner file names other `accounts`, it prints one block per account, `main` first, each headed by the account's name, and `--json` gives each cap's object an `account`, its name. Only `main`'s block holds or starts runs: another account's lines say nothing of new runs, and in `--json` its `holds` is null and its `line` says only why it has no fresh reading.

With no fresh reading, a cap with `stale = "start"` says why new runs start, such as `new runs start, since stale = "start" counts the last reading, 64%, which is below the ceiling`. It adds a reset the probe saw, such as `a reset was seen at Thu 21:48, from 64% to 0%`.

It names each reading that waits for a probe, or their count and range when several wait, such as `9 numbers from 3% to 53% wait for a probe`, and a failing probe, such as `the probe fails since Thu 21:52: it gave no rate_limit_event (exit status: 1)`.

`budget set` sets today's ceiling of a cap until the next budget day starts at its `day_starts`. Then the cap's own `ceiling` applies again. `PERCENT` is 1 to 100.

It works while the daemon is stopped, and the daemon reads it at its next admission pass, so held tasks start with no other command. A budget hold and `priory pause` are apart: neither lifts the other.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints each cap as an object, with the fields of /api/queue's usage_caps |
| `--window five_hour\|seven_day` | The cap whose ceiling budget set sets; seven_day when unset |

See [`factory.toml`: \[caps.usage.&lt;window>\]](factory.md#capsusagewindow), [`serve` endpoints: Queue](serve.md#queue), [Desk: Pause](../daemon/desk.md#pause) and [Spend caps: Usage caps](../daemon/spend.md#usage-caps).

### `priory accounts`

- `priory accounts [DIR] [--json]`
- `priory accounts add NAME FOLDER [DIR]`

Prints one line per Claude account of this runner: `main`, the account the daemon runs with, then each account its runner file names under `accounts`.

Each line holds the account's name, its config folder, whether it is signed in, and each window's newest reading with its time, such as `seven_day 41% at Thu 21:50`. Whether it is signed in comes from `loggedIn` of `claude auth status --json`, run with the account's `CLAUDE_CONFIG_DIR`. It keeps nothing else of that answer, and reads no credential file.

An account signed in to the same account as an earlier one, or whose folder is the main one, shows that one's readings, with a notice. `main` is the daemon's own account, as the daemon last recorded it: a shell whose `CLAUDE_CONFIG_DIR` differs gets a notice. With `CLAUDE_CODE_OAUTH_TOKEN` or `ANTHROPIC_API_KEY` set in the daemon's environment, every folder would read one account: it says so, and the daemon probes only `main`. With `[accounts] pick = "room"`, a new run starts on another account when `main` has no room.

After the table, one line per part of another account's folder that no longer links to the main account's, such as `second drifted: settings.json is a file, not a link to ...`. It repairs nothing. A line such as `second: ... is open to its group or others` names a folder that another user owns, or that its group or others can open. A line such as `second: ... has not finished Claude Code's first start` names a folder whose `.claude.json` lacks `hasCompletedOnboarding`, where a run would wait on Claude Code's theme question, with the command that finishes it. While another account's folder names a `statusLine`, a notice says that the snapshot file counts for `main` only when it names `main`'s folder in `config_dir`. A line such as `second skips runs that name connector Linear until Sat 12:10: ...` names a connector whose last check on that account failed, with what the check found. Until then, no run of an agent that names it starts there.

`add` makes `FOLDER` the config folder of the account `NAME`. It creates the folder for its owner only, links `settings.json`, `CLAUDE.md`, `skills`, `agents`, `commands`, `plugins` and `projects` to the main account's, each that the main folder holds, writes a `.claude.json` that holds only `hasCompletedOnboarding`, when the folder has none, and adds the entry to this machine's runner file as an `[[accounts]]` table. It refuses a folder that another user owns or that its group or others can open, a folder that holds a `.credentials.json` or any part it would link, a name or folder that `priory check` would refuse, and a runner file that gives `accounts` as an inline list or is not TOML. A folder signed in with another tool takes an entry added to the runner file by hand, and `priory accounts` then lists each part it lacks. After a failure it removes what it made. It prints the `claude auth login` command to sign the folder in, and signs in to nothing itself. Only a person runs `add`: it refuses inside a run.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints {"accounts": [...], "notices": [...]}, each account with name, folder, account, same_as, signed_in, error, windows, drift and exposed |

See [Spend caps: Several accounts](../daemon/spend.md#several-accounts), [Runners: Accounts](runners.md#accounts) and [More than one Claude account on a runner: What each folder must hold again](../design/multiple-accounts.md#what-each-folder-must-hold-again).

### `priory unpause`

- `priory unpause`

Lets the tasks that `priory pause` stopped start again.

See [Desk: Pause](../daemon/desk.md#pause).

### `priory autopilot`

- `priory autopilot on [DIR] [--until TIME | --for DURATION] [--level high|medium] [--lane LANE]...`
- `priory autopilot off [DIR]`
- `priory autopilot [status [--json]]`
- `priory autopilot report [WINDOW] [--json]`

Lets the daemon answer eligible asks with their recommendation for a while.

`on` starts it, at level `high` by default. Without an end, it ends at the next 08:00, and the longest is 7 days. It is refused when an `off` was made after it, or the stored `off` is later than this machine's clock. On a view-only machine, a failed publish changes nothing there.

`off` ends it here first, whatever the daemon, the factory or the log do. It then tells the other runners, and exits nonzero when it cannot: the factory does not load, this machine has no role in it, or a view-only machine's publish fails.

`status` prints whether it is on, until when, and its counts. `report` prints what a window, the latest by default, answered and left, why, and how to reverse each answer.

| Flag | Meaning |
| ---- | ------- |
| `--until TIME` | Ends at TIME: the next HH:MM in [autopilot] timezone, or an RFC 3339 instant |
| `--for DURATION` | Ends after DURATION |
| `--level high\|medium` | The lowest confidence it answers, high by default |
| `--lane LANE` | Answers only this lane's asks; LANE reads `<team>/<theme>` and must be one a task, done or not, a trigger or lanes.toml uses: a rule, a [lane] table, or the fallback for any team; repeatable |
| `--json` | Prints JSON |

See [`factory.toml`: \[autopilot\]](factory.md#autopilot) and [Asks, waits and checks: Autopilot](../daemon/waits.md#autopilot).

### `priory move`

- `priory move TASK [--band <band>] [--top | --before TASK | --after TASK] [--expected REVISION]`
- `priory move --lane LANE [--band <band>] [--top] [--expected REVISION]`

Moves a task to another band or place in the queue.

With `--lane`, it moves every `queued` or `ready` task of a lane in one change, and leaves a running task as it is. `priory hold --lane` and `priory release --lane` hold and release a lane's tasks the same way.

| Flag | Meaning |
| ---- | ------- |
| `--lane LANE` | Moves every queued or ready task of the lane, in order, in one change |
| `--band <band>` | The band to move it to |
| `--top` | To the top of its band |
| `--before TASK` | Before another task |
| `--after TASK` | After another task |
| `--expected REVISION` | Refuses the move once the state's revision differs |

See [Runs: A lane's tasks at once](../daemon/runs.md#a-lanes-tasks-at-once).

### `priory preview`

- `priory preview TASK [--stop]`

Starts the factory's `[preview] command` in the task's worktree, and prints the address that opens it, such as on a phone. The daemon serves the app on `[preview] listen` behind a secret, and stops it after 15 minutes without a request, when the task ends, or with `--stop`.

Each start prints a new secret, and the address an earlier start printed stops working. One preview runs at a time. Only a person starts one: the daemon refuses the command from inside a run.

| Flag | Meaning |
| ---- | ------- |
| `--stop` | Stops the task's preview |

See [Previews](../daemon/previews.md) and [`factory.toml`: \[preview\]](factory.md#preview).

### `priory hold`

- `priory hold TASK --reason TEXT [--until TIME] [--after TASK-OR-ISSUE]... [--after-merge TASK]... [--merge PR]... [--if-closed release|drop|ask] [--blockers] [--deployed REF --environment ENV [--then DELAY] [--give-up-days N]] [--now] [--expected REVISION]`
- `priory hold --lane LANE --reason TEXT [--until TIME] [--expected REVISION]`

Holds a task back until a time, another task's end, the merge of another task's pull requests, a merge, its last open blocker or a deploy.

A running task is held at the end of its turn. With `--lane`, it holds every `queued` or `ready` task of a lane in one change, and leaves a running task as it is.

| Flag | Meaning |
| ---- | ------- |
| `--lane LANE` | Holds every queued or ready task of the lane in one change, and no running one |
| `--reason TEXT` | Why, shown on the desk |
| `--until TIME` | Until a time |
| `--after TASK-OR-ISSUE` | Until that task or issue ends; repeatable |
| `--after-merge TASK` | Until that task's pull requests merge, or it ends with none; repeatable |
| `--merge PR` | Until that pull request merges; repeatable |
| `--if-closed release\|drop\|ask` | What to do when a pull request closes unmerged |
| `--blockers` | Until the task's last open blocker closes |
| `--deployed REF` | Until `owner/name@<sha>` or `owner/name#<number>` is live in `--environment` |
| `--environment ENV` | The GitHub environment of `--deployed` |
| `--then DELAY` | Waits that long after the deploy: 30m, 24h, 2d or full_utc_day |
| `--give-up-days N` | Asks a person after N days without the deploy: 14 by default, at most 90 |
| `--now` | Holds a running task at once, not at the end of its turn |
| `--expected REVISION` | Refuses the hold once the state's revision differs |

See [Runs: Holds](../daemon/runs.md#holds), [Runs: Waiting for a deploy](../daemon/runs.md#waiting-for-a-deploy) and [Runs: A lane's tasks at once](../daemon/runs.md#a-lanes-tasks-at-once).

### `priory release`

- `priory release TASK [--expected REVISION]`
- `priory release --lane LANE [--expected REVISION]`
- `priory (resume | cancel | release | revive [--step STEP]) [--generation N] [DIR] RUNNER:KEY`

Lets a held task go, or keeps a running task from being held after its turn.

While priory is paused, a released task waits for the pause to end, at `priory unpause` or at its `--until` or `--for` end. With `RUNNER:KEY`, it sends the release to another runner's task, as `priory resume` describes.

| Flag | Meaning |
| ---- | ------- |
| `--lane LANE` | Lets go every task of the lane that hold `--lane` held, in one change; a task held another way stays held |
| `--expected REVISION` | Refuses it once the state's revision differs |
| `--step STEP` | Revives from this step |
| `--generation N` | Refuses it once the task's generation differs: for this runner's task, it fails with `task <n> is at generation <now>, not <N>` when the task moved on |

See [Runs: A lane's tasks at once](../daemon/runs.md#a-lanes-tasks-at-once) and [Several runners: Acting on another runner's task](../daemon/runners.md#acting-on-another-runners-task).

### `priory resume`

- `priory resume TASK`
- `priory (resume | cancel | release | revive [--step STEP]) [--generation N] [DIR] RUNNER:KEY`

Resumes a blocked task.

With `RUNNER:KEY`, `resume`, `cancel`, `release` and `revive` send the action to another runner's task. It waits up to 15 seconds for that runner's outcome, and fails with its reason when it refuses. It answers at once when that runner is not alive.

| Flag | Meaning |
| ---- | ------- |
| `--step STEP` | Revives from this step |
| `--generation N` | Refuses it once the task's generation differs: for this runner's task, it fails with `task <n> is at generation <now>, not <N>` when the task moved on |

See [Desk: Resume](../daemon/desk.md#resume), [Several runners: Acting on another runner's task](../daemon/runners.md#acting-on-another-runners-task) and [Several runners: Saying to a task by its key](../daemon/runners.md#saying-to-a-task-by-its-key).

### `priory cancel`

- `priory (resume | cancel | release | revive [--step STEP]) [--generation N] [DIR] RUNNER:KEY`
- `priory cancel TASK [--expected REVISION]`
- `priory cancel [DIR] KEY`

Drops an active task and ends its run.

With `KEY`, it drops the requests of a key that no runner claimed. A key that waits here wins over `RUNNER:KEY`, when a runner is named like the key's first part. With `RUNNER:KEY`, it sends the cancel to another runner's task, as `priory resume` describes.

| Flag | Meaning |
| ---- | ------- |
| `--expected REVISION` | Refuses it once the state's revision differs |
| `--step STEP` | Revives from this step |
| `--generation N` | Refuses it once the task's generation differs: for this runner's task, it fails with `task <n> is at generation <now>, not <N>` when the task moved on |

See [Several runners: Placing tasks with filters](../daemon/runners.md#placing-tasks-with-filters) and [Several runners: Acting on another runner's task](../daemon/runners.md#acting-on-another-runners-task).

### `priory revive`

- `priory (resume | cancel | release | revive [--step STEP]) [--generation N] [DIR] RUNNER:KEY`
- `priory revive TASK [--step STEP]`

Restarts a failed or dropped task as a new generation.

While priory is paused, the task waits for the pause to end, and the reply names that end when the pause has one. With `RUNNER:KEY`, it sends the revive to another runner's task, as `priory resume` describes.

| Flag | Meaning |
| ---- | ------- |
| `--step STEP` | Starts from this step |
| `--generation N` | Refuses it once the task's generation differs: for this runner's task, it fails with `task <n> is at generation <now>, not <N>` when the task moved on |

See [Desk: Revive](../daemon/desk.md#revive) and [Several runners: Acting on another runner's task](../daemon/runners.md#acting-on-another-runners-task).

### `priory fresh`

- `priory fresh TASK`

Drops the session that the task's next run would resume, so that run starts a new session.

The new session picks its Claude account as any new session does, so the task can move off a full account. The task keeps its state, key, branch, worktree, asks, waits and pull requests: a task that waits keeps waiting, and a ready task starts as usual. The new session's first prompt says an earlier session did the work so far. It refuses a running task, an agent whose session is shared or runs in the cloud, and a step with no session to drop.

See [Sessions: Starting a new session by hand](../daemon/sessions.md#starting-a-new-session-by-hand).

### `priory say`

- `priory say [--generation N] TASK TEXT`
- `priory say [--generation N] [DIR] (KEY | RUNNER:KEY) TEXT`

Sends a task's agent a message, and wakes it if it sleeps.

It reopens a done task whose pull request is open, and refuses any other ended task. A task done in the last 10 minutes whose pull request no event named yet keeps `TEXT` until one does.

A `TEXT` it accepts reaches the current run, or the first prompt of the task's next generation. A task that has not started keeps it for its first run.

With `KEY`, it reaches the task on whichever runner holds it, and a key wins over `RUNNER:KEY`. With `RUNNER:KEY`, it sends the say to another runner's task, as `priory resume` describes.

| Flag | Meaning |
| ---- | ------- |
| `--generation N` | Refuses it once the task's generation differs |

See [Desk: Say](../daemon/desk.md#say) and [Several runners: Saying to a task by its key](../daemon/runners.md#saying-to-a-task-by-its-key).

### `priory unsay`

- `priory unsay TASK PROMPT`
- `priory unsay [DIR] (KEY | RUNNER:KEY) SAY`

Takes back a say that the task keeps for its next run, before that run reads it. A say to a running task comes back until a tool call of its turn showed it; after that, it refuses with the time.

`PROMPT` is the say's number, as `priory say` and `priory task TASK --json` number it.

With `KEY`, `SAY` names it as `RUNNER:PROMPT`, after the runner that first kept it, or `RUNNER:late/N` for a say kept for a done task, as `priory.task.held` lists it. It reaches the task on whichever runner holds `KEY` now.

See [Desk: Say](../daemon/desk.md#say), [Several runners: A say moves with its task](../daemon/runners.md#a-say-moves-with-its-task) and [Messages and routing: A person's say during a turn](../daemon/routing.md#a-persons-say-during-a-turn).

### `priory claim`

- `priory claim [DIR] KEY [--for DURATION] [--by NAME]`
- `priory claim --release [DIR] KEY`

Holds a task key for a person on every runner, through the log.

While the claim holds, keep-busy passes over the key, and a task of it that has not started waits with the reason `a person holds KEY until <time>`. Claiming the key again renews it, and the claim lapses at its time.

A claim never stops a task that started: the reply names each one and the `priory cancel` line that stops it. `priory tasks` lists each claim with the state `claimed`, and the desk lists it.

| Flag | Meaning |
| ---- | ------- |
| `--for DURATION` | How long it holds, a span such as 2h or 1d: 4 hours by default, at most 7 days |
| `--by NAME` | Who holds it, $USER by default |
| `--release` | Releases the claim before its time |

See [Runs: A person's claim](../daemon/runs.md#a-persons-claim).

### `priory give`

- `priory give [DIR] KEY RUNNER [--force]`

Moves a task to another runner, once its runner's lease ended or with `--force`. A held task stays held there, with its unmet conditions.

| Flag | Meaning |
| ---- | ------- |
| `--force` | Moves it before the lease ends |

See [Several runners: Giving a task to another runner](../daemon/runners.md#giving-a-task-to-another-runner).

### `priory relate`

- `priory relate TASK builds-on|fixes|takes-up|relates OTHER [--remove]`

Records how a task relates to another, or removes the relation.

| Flag | Meaning |
| ---- | ------- |
| `--remove` | Removes the relation |

See [Relations](../daemon/relations.md).

### `priory subscribe`

- `priory subscribe TASK RESOURCE [--expected REVISION]`

Routes a pull request's, Linear issue's or Slack thread's events to a task.

| Flag | Meaning |
| ---- | ------- |
| `--expected REVISION` | Refuses it once the state's revision differs |

See [MCP tools: subscribe(on) and unsubscribe(on)](tools.md#subscribeon-and-unsubscribeon).

### `priory unsubscribe`

- `priory unsubscribe TASK RESOURCE`

Stops routing a resource's events to a task, as `priory subscribe` routed them.

See [MCP tools: subscribe(on) and unsubscribe(on)](tools.md#subscribeon-and-unsubscribeon).

<a id="the-desk-and-its-asks"></a>

### `priory desk`

- `priory desk [--all] [--json]`

Lists what waits on a person: asks, blocked and failed tasks, reports and to-dos.

| Flag | Meaning |
| ---- | ------- |
| `--all` | Includes snoozed items |
| `--json` | Prints JSON |

See [Desk](../daemon/desk.md).

<a id="tasks"></a>

### `priory tasks`

- `priory tasks [--all] [--lane <lane>] [--grade red|yellow|green] [--label KEY=VALUE]... [--json]`
- `priory tasks --graph [TASK] [--mermaid]`

Lists tasks in start order, or draws how they relate.

It prints each task: id, key, workflow, step, state, band, lane, reason, position, generation, the retirement time of a retired task, grade and the grade's reason. In a factory of several runners, three more follow: runner, hold and when that runner was last alive. The position is the task's queue place, from 1, when it is `queued` or `ready`.

`priory tasks --json` prints every task, where `/api/tasks` leaves out the tasks that ended more than a week ago.

| Flag | Meaning |
| ---- | ------- |
| `--all` | Includes the tasks priory adopt parked |
| `--lane <lane>` | Only this lane's tasks |
| `--grade red\|yellow\|green` | Only tasks with this grade |
| `--label KEY=VALUE` | Only tasks that carry this label, another runner's included unless `--lane` or `--grade` is given; repeated, only tasks that carry every one, so `priory tasks --label focus=2026-12-04` lists the day's focus |
| `--json` | Prints JSON |
| `--graph` | Draws the relations, of TASK or of every task, as a tree |
| `--mermaid` | Draws them as a Mermaid flowchart |

See [Sweep: Retiring asleep tasks](../daemon/sweep.md#retiring-asleep-tasks), [Keep busy: Focus](../design/keep-busy.md#focus) and [Relations](../daemon/relations.md).

### `priory task`

- `priory task TASK [--json]`

Prints one task with its events and runs.

`TASK` is a task's number, its key, or `RUNNER:KEY`. `RUNNER:KEY` reads as its key's current owner once another runner claimed it.

A task of this machine prints with the events routed to it, after a line for each time the daemon stopped its kept process and why.

A task another runner owns prints what the log knows of it: its owner and `last_seen`, workflow, step, state, hold and hold reason, and the runner to run `priory task KEY` on for its events and runs.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Adds its brief, plan, pull request, runs, asks, consults and debates, with each debate's positions as they arrive; another runner's task prints as `/api/tasks/<runner>:<key>` serves it |

See [Sessions: When a kept process stops](../daemon/sessions.md#when-a-kept-process-stops), [Messages and routing: The task's inbox](../daemon/routing.md#the-tasks-inbox) and [`serve` endpoints: Task in detail](serve.md#task-in-detail).

### `priory queue`

- `priory queue [DIR] [--json]`

Prints the waiting tasks in start order, then the held ones.

Each row holds: position, position in the band, id, key, workflow, step, state, band, the band `[queue] age` moved it up to or `-`, lane and reason. When a task is asleep, a blank line and an `asleep` table follow: id, key, since when it sleeps, and what each open wait waits on and since when, or `an ask`. Another runner's asleep task says `an ask on <runner>` when it has an open ask, else `asleep on <runner>`.

`priory queue DIR` reads the factory in `DIR` too, so its up next includes schedule firings.

After a blank line, it prints one line for each lane with a `max_running`, such as `lane OSS/priory: 2 of 2 running; max_running 2 mon-fri 08:00-18:00, no cap outside`. Outside the window, the line reads `3 running, no cap now` or `3 of 6 running`.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints JSON |

See [Runs: Queue](../daemon/runs.md#queue).

### `priory pools`

- `priory pools [DIR] [--json]`
- `priory pools skip KEY [--until TIME]`
- `priory pools unskip KEY`
- `priory pools off NAME [DIR]`
- `priory pools on NAME [DIR]`

Prints each pool's items in pick order, or keeps an item or a pool out of the picker's walk.

`pools` prints each item with its zone and why the picker passes over it, then `green: picked as green whoever set its label` when `[zones.green]` has `trust = "any"`, then the item it takes next.

`skip` keeps the item of `KEY` out of the local runner's walk, for good or until `TIME`. A second skip replaces the time. `unskip` lets the picker take it again after a person skipped it or dropped its task.

`off` and `on` stop and restart the picker's walk of pool `NAME` on the local runner, and the pool keeps filling while it is off. Both fail for a name `keep-busy.toml` lacks, and for a pool another runner picks: run them on that runner. On a shared pool, the other runners keep picking it.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Adds picked_as, the zone a green item is picked in once the picker read who set it, green, the [zones.green] trust or null, and per pool off and down, the reason the picker skips it while the intake fails to poll its source for longer than [intake] alarm_after, or null |
| `--until TIME` | Skip: until this RFC 3339 time |

See [Runs: Keep busy](../daemon/runs.md#keep-busy).

### `priory runners`

- `priory runners [DIR] [--json]`

Prints one row per runner file: when this machine last read its alive message, the features its build names, its room and what it cannot start.

The room comes from its newest want, with the want's age. Ages count from log time, the newest alive message this machine read, while its daemon runs and reaches the log, and from now while the daemon is stopped or cut off from the log.

A runner whose want is 3 minutes old or older shows `no room: its want is 4m old`, and one with no want `no room: no want`. On a view-only machine and in a factory of one runner, every room shows as `unknown`, since that machine keeps no wants.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Gives unknown, its reason or null, and each runner alive, alive_age_seconds, features, room, true only for a live want and null when unknown, and want with age_seconds, live, room, full and clones, or null |

See [Several runners: Room on the log](../daemon/runners.md#room-on-the-log).

<a id="listings-of-the-state"></a> <a id="columns"></a>

### `priory inbox`

- `priory inbox [--unrouted] [--since SEQ] [--json]`
- `priory inbox read SEQ`

Prints the inbox, or the events that reached no task, oldest first: seq, type, subject, task, outcome and line.

`inbox read` marks a report line read, so it leaves the desk. On a runner of several, a note of its own leaves the desks of view-only machines too. On a view-only machine, the read goes through its daemon, and another runner's note leaves that runner's desk and every other view-only machine's.

| Flag | Meaning |
| ---- | ------- |
| `--unrouted` | Only the events that reached no task |
| `--since SEQ` | Only the lines after SEQ |
| `--json` | Prints JSON |

See [Messages and routing: Events that reach no task](../daemon/routing.md#events-that-reach-no-task).

### `priory post`

- `priory post [--title TITLE] SOURCE LINE`

Stores one report line on the inbox for a person to read, and prints the line's inbox seq.

The desk row shows `TITLE`, or the line's first sentence without one, cut at a word. `SOURCE` is 1 to 32 lowercase letters, digits or hyphens, and `LINE` is one line of at most 4,000 characters: a longer one is refused.

Only Priory itself posts as `autopilot`, `cli`, `factory`, `github`, `intake`, `keep-busy`, `linear`, `notify`, `priory`, `schedule`, `slack`, `stall` or `upgrade`, so the command refuses those sources.

| Flag | Meaning |
| ---- | ------- |
| `--title TITLE` | The line's title, one line of at most 80 characters |

See [Desk: Reports](../daemon/desk.md#reports).

### `priory attach`

- `priory attach (TASK | --run RUN) [--read-only] [--print]`
- `priory attach TASK --read-only --follow [--print]`

Attaches your terminal to a task's agent, or prints the command that would.

It wakes an asleep task first. On a kept run, it attaches only with `--read-only`, and wakes nothing. Only a person runs it without `--read-only`: the guard refuses it in a run's shell, and the daemon records no attach from a run's process.

| Flag | Meaning |
| ---- | ------- |
| `--run RUN` | Attaches to this run instead of the task's latest |
| `--read-only` | Watches without typing; it fails on an asleep task and names the command that wakes it |
| `--follow` | With `--read-only`, attaches to each of the task's runs in turn and prints what the task waits on between them; it exits 0 when the task ends or when you detach, and takes no `--run` |
| `--print` | Prints the command instead |

See [Sessions: Attaching to a run](../daemon/sessions.md#attaching-to-a-run), [Sessions: Kept runs](../daemon/sessions.md#kept-runs) and [Sessions: Following a task across its runs](../daemon/sessions.md#following-a-task-across-its-runs).

### `priory screen`

- `priory screen [DIR] (TASK | --run RUN) [--history N] [--json]`

Prints what a task's agent shows now, with secrets hidden.

| Flag | Meaning |
| ---- | ------- |
| `--run RUN` | This run instead of the task's latest |
| `--history N` | Adds N lines of scrollback |
| `--json` | Prints JSON |

### `priory seen`

- `priory seen [--person NAME] [--at TIME] [--task ID]`

Records a person's visit to the desk, or to one task.

A visit to the desk is what each task's changed mark counts from, and feeds Since you looked. It counts as a look with a person behind it, which moves History's line.

| Flag | Meaning |
| ---- | ------- |
| `--person NAME` | Whose visit |
| `--at TIME` | When, instead of now: one no later than the stored visit changes nothing, and one later than now counts as now |
| `--task ID` | Records a visit to this task only, which clears its changed mark |

See [Desk: Visits and changed marks](../daemon/desk.md#visits-and-changed-marks).

### `priory wait`

- `priory wait --since REV [--timeout D]`

Prints the state's revision once it differs from `REV`, or the same revision after the timeout, 25 seconds by default.

| Flag | Meaning |
| ---- | ------- |
| `--since REV` | The revision to wait past |
| `--timeout D` | How long to wait, 25 seconds by default |

See [Serve: Waiting for a change](../daemon/serve.md#waiting-for-a-change).

### `priory snooze`

- `priory snooze (ask | blocked | failed | prompt) ID (--for DURATION | --until TIME | --clear)`

Hides a desk item until then, or brings it back. An ask's `ID` is the id `priory asks` lists, a number or an outside ask's name.

| Flag | Meaning |
| ---- | ------- |
| `--for DURATION` | Hides it for DURATION |
| `--until TIME` | Hides it until TIME |
| `--clear` | Brings it back |

See [Desk: Snooze](../daemon/desk.md#snooze).

### `priory ack`

- `priory ack KIND ID [--person NAME]`

Records that `NAME`, `me` by default, saw a desk alarm or warning, without resolving it.

`ID` is the id the desk lists. It refuses an item the desk does not list, a caution or an info item, and another runner's ask. An acknowledged item sorts after the unacknowledged items of its priority.

| Flag | Meaning |
| ---- | ------- |
| `--person NAME` | Who saw it, me by default |

See [Desk: Acknowledge](../daemon/desk.md#acknowledge).

### `priory quiet`

- `priory quiet --for DURATION`
- `priory quiet --off`

Sends no notification and no repeat for a while, and acknowledges nothing.

Each unacknowledged alarm notifies again once when it ends. A second quiet replaces the end. Only a person runs it: it refuses inside a run. It refuses any other argument.

| Flag | Meaning |
| ---- | ------- |
| `--for DURATION` | How long it lasts, such as 1h, at most 7 days |
| `--off` | Ends it now |

See [Desk: Quiet](../daemon/desk.md#quiet).

### `priory todo`

- `priory todo add TEXT [--band B] [--due TIME]`
- `priory todo done ID`
- `priory todo list [--json]`

Adds a to-do of your own to the desk, marks it done, or lists them.

| Flag | Meaning |
| ---- | ------- |
| `--band B` | The band it shows in |
| `--due TIME` | When it is due |
| `--json` | Prints JSON |

See [Desk: To-dos](../daemon/desk.md#to-dos).

### `priory search`

- `priory search QUERY [--state STATE[,STATE...]] [--limit N]`

Finds tasks by what they are about.

| Flag | Meaning |
| ---- | ------- |
| `--state STATE` | Only tasks in these states, comma separated |
| `--limit N` | At most N tasks |

See [Search](../daemon/search.md).

### `priory asks`

- `priory asks [--all] [--band <band>[,<band>...]]... [--risk <risk>[,<risk>...]]... [--json]`

Prints the open asks, and with `--json` the closed ones too.

| Flag | Meaning |
| ---- | ------- |
| `--all` | Includes snoozed asks |
| `--band <band>` | Only asks in these bands; repeatable |
| `--risk <risk>` | Only asks of these risks; repeatable |
| `--json` | Prints JSON, with the closed asks |

See [Asks, waits and checks: Asks and answers](../daemon/waits.md#asks-and-answers).

### `priory answer`

- `priory answer [--revision N | --expected N] [--run] [--comment FILE:LINES TEXT]... [--] [DIR] [RUNNER:]ASK OPTION-OR-TEXT`

Answers an ask with one of its options or free text.

An option matches with case and surrounding spaces ignored. Text that is no option is a written answer: a human step's ask and a `plan` task's approval send it back to a model step, and a score gate's ask sends each task it holds back to its gated step.

`RUNNER:ASK` answers another runner's ask. It shows no plan. The daemon refuses it, as every person's write, from a run's process.

Without a revision, it says the ask needs the one `priory asks` prints, and exits 2. While this machine holds the ask open, the error ends with the command to run, the current revision filled in: `; run: priory answer --revision 1 smoke.1 ok`.

| Flag | Meaning |
| ---- | ------- |
| `--revision N` | The ask's revision that priory asks prints |
| `--expected N` | The same as `--revision` |
| `--run` | Confirms an answer that runs the ask's command |
| `--comment FILE:LINES TEXT` | Stores a comment on lines N or N-M of a part of the plan the ask shows, such as `--comment .priory/plan.md:14-15 'Why a new table?'`, or of the result's summary with summary:N; the comments ride the answer, and one on lines the plan lacks refuses the whole answer; repeatable |

See [Delivering outside answers: Comments on a plan](../daemon/asks.md#comments-on-a-plan), [Asks, waits and checks: Asks and answers](../daemon/waits.md#asks-and-answers), [MCP tools: Commands an answer runs](tools.md#commands-an-answer-runs), [Several runners: Answering another runner's ask](../daemon/runners.md#answering-another-runners-ask), [Delivering outside answers: The plan an ask approves](../daemon/asks.md#the-plan-an-ask-approves) and [Tools: Who calls a person's tool](../daemon/tools.md#who-calls-a-persons-tool).

### `priory dismiss`

- `priory dismiss [--revision N | --expected N] [DIR] [RUNNER:]ASK`

Closes an ask with no answer.

`RUNNER:ASK` needs a revision too, and exits 2 without it, as `answer` does, with the command to run when this machine's mirror holds the ask open. The daemon refuses it from a run's process, as it refuses `answer`.

| Flag | Meaning |
| ---- | ------- |
| `--revision N` | The ask's revision that priory asks prints |
| `--expected N` | The same as `--revision` |

### `priory handover`

- `priory handover [--revision N] ASK [--person NAME]`

Hands this machine's open ask to the lead its task's trigger names, which answers it in the person's place, as under `hands-off`.

You can still answer first. It refuses an ask that the `hands-off` rules keep for a person, naming the rule, such as a review ask or an ask that recommends `I closed #8`.

| Flag | Meaning |
| ---- | ------- |
| `--revision N` | The ask's revision that priory asks prints |
| `--person NAME` | Who handed it over, me by default |

See [Tools: Hand an ask to the lead](../daemon/tools.md#hand-an-ask-to-the-lead).

### `priory overturn`

- `priory overturn ASK TEXT`

Says the auto answer to this machine's ask `ASK` was wrong.

It appends `factory.ask.overturned` to the trace and sends `TEXT` to the ask's task as `priory say` does. The stored answer stays. It refuses an open ask, an ask anyone but `auto` answered, and an ask already overturned.

See [Asks, waits and checks: Answered by auto](../daemon/waits.md#answered-by-auto).

### `priory deliver`

- `priory deliver ASK (--retry | --clear)`

Sends a failed answer delivery again, or clears it from the desk.

| Flag | Meaning |
| ---- | ------- |
| `--retry` | Sends it again |
| `--clear` | Clears it from the desk |

See [Delivering outside answers](../daemon/asks.md).

### `priory consult`

- `priory consult [DIR] [--repo OWNER/NAME] AGENT QUESTION`

Asks the investigator `AGENT` one question, waits for its report, and prints it.

It exits 0 with the report, and 1 with the line that says why no report came. The investigator works in an empty folder of its own. Any agent with `investigator = true` answers a person, and `[consult] deadline` and `cap` bound it.

It exits 2 in a run's shell: where `PRIORY_SESSION` is set, under a process that sets it, or inside the agents slice, whatever its arguments. It reads the real `/proc`, so `PRIORY_PROC` or `PRIORY_SLICE` cannot hide a run. `--help` or `-h` prints its help, as `priory help consult` does, and exits 0 outside a run.

A run consults with its `consult` tool, and the `priory-outside` guard denies the command to it.

| Flag | Meaning |
| ---- | ------- |
| `--repo OWNER/NAME` | The repository the investigator's task takes, and whose secrets it gets; triggers/cli.toml's repo when unset |

See [Tools: A consult from a person](../daemon/tools.md#a-consult-from-a-person).

### `priory memories`

- `priory memories [DIR] [--all] [--json]`
- `priory memories (accept | drop) [DIR] CANDIDATE`

Lists the memories agents saved that wait for a person, or accepts or drops one.

`drop` of an accepted one retires it.

| Flag | Meaning |
| ---- | ------- |
| `--all` | Includes accepted and dropped memories |
| `--json` | Prints JSON |

See [Skills, instructions and memories: Memories agents write](../daemon/skills.md#memories-agents-write).

### `priory patterns`

- `priory patterns [--all] [--json]`
- `priory patterns find [DIR] [--since <instant-or-duration>]`
- `priory patterns show ID [--json]`
- `priory patterns (close | dismiss) [DIR] ID`
- `priory patterns capture [DIR] ID --into FOLDER`

Finds and handles failure patterns.

`patterns` lists the failure patterns on the desk. `find` groups the window's failed, blocked, repaired and marked-wrong tasks into patterns. `show` shows one pattern with its tasks.

`close` closes a pattern as fixed, and `dismiss` dismisses it as no pattern. `capture` captures each of the pattern's tasks as a benchmark case.

| Flag | Meaning |
| ---- | ------- |
| `--all` | Includes closed and dismissed patterns |
| `--json` | Prints JSON |
| `--since <instant-or-duration>` | The window to search |
| `--into FOLDER` | Where to write the cases |

See [Failure patterns](../daemon/patterns.md).

### `priory label`

- `priory label [DIR] TASK wrong (--evidence URL [--happened DATE] | --clear)`
- `priory label [DIR] TASK commented-wrong --clear`

Marks a task's work wrong for the risk report, or withdraws the mark.

`commented-wrong --clear` withdraws the verdicts that a person's review comments gave the task.

| Flag | Meaning |
| ---- | ------- |
| `--evidence URL` | What shows it was wrong |
| `--happened DATE` | When it went wrong |
| `--clear` | Withdraws the mark |

See [Marks](label.md) and [Comment verdicts, edge rates and the weakest step](../daemon/verdicts.md).

### `priory runs`

- `priory runs [--json]`

Prints every run, one row each.

A row holds its id, task, step, tmux session, harness session (a Codex run's thread), started, ended, how it ended, the hash and kit commit of the factory's skills, instructions and memories it got, the commit of the memories repository it got, the sandbox its agent started in, or `-`, and the Claude account it ran on, `main` unless `[accounts] pick = "room"` started it on another.

`priory runs --json` prints every run as `/api/runs?all=1` serves it, with its task, outcome, model, tokens, `account` and `usage`. `usage` holds `cpu_usec`, `user_usec` and `system_usec` (CPU time in microseconds), `memory_peak`, `io_read`, `io_write` and `disk` (bytes).

A value Priory did not measure is `null`, never 0: a run outside a scope has `null` for all but `disk`. `priory task TASK --json` shows the same `usage` on each of its runs, and the task's own `usage`: CPU and IO summed over its runs, the highest `memory_peak`, and the `disk` of its last run that measured one.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints JSON |

See [Skills, instructions and memories: What a run records](../daemon/skills.md#what-a-run-records), [Sandboxes](../daemon/sandboxes.md), [Room: What each run used](../daemon/room.md#what-each-run-used) and [Spend caps: Picking an account with room](../daemon/spend.md#picking-an-account-with-room).

### `priory outbox`

- `priory outbox`

Prints every prompt the daemon queued for a run: id, task, run, state and text, with newlines shown as `\n`.

See [Outbox](../daemon/outbox.md).

### `priory waits`

- `priory waits`

Prints each open wait with what it waits on.

See [Asks, waits and checks: Waits](../daemon/waits.md#waits).

### `priory actions`

- `priory actions`

Prints each code step's and each answer's action, with its status, error and output, one action per line.

It writes a line break in a field as `\n` and a backslash as `\\`. Read it when a code step failed, or to read what a `staged` action would have done.

See [Tools: Code steps](../daemon/tools.md#code-steps).

### `priory trace`

- `priory trace`

Prints every trace record, one JSON object per line.

See [Trace](../daemon/trace.md).

### `priory recap`

- `priory recap [--since <instant-or-duration>] [--max-bytes N] [--outcome]`

Prints, oldest first, what the window's tasks concluded and what people answered and said, for a nightly dream to read.

It redacts the text, and prints at most `N` bytes.

| Flag | Meaning |
| ---- | ------- |
| `--since <instant-or-duration>` | The window, 24h by default |
| `--max-bytes N` | At most N bytes, 200000 by default |
| `--outcome` | One line instead, for the code step before a dream: empty when nothing is worth a dream, else day |

See [Memories: priory recap](memories.md#priory-recap).

<a id="reports-and-measures"></a>

### `priory report`

- `priory report put TASK FILE|- [--link TITLE=URL]...`
- `priory report show [TASK | --series SERIES [--date YYYY-MM-DD]] [--json]`
- `priory report list [--series SERIES] [--abbot ABBOT] [--json]`
- `priory report pick PICK OPTION --expected REVISION [--task TASK]`
- `priory report comment ROW --expected REVISION TEXT [--task TASK]`
- `priory report comment --anchor KIND [--section SECTION] [--label LABEL] [--index N] --expected REVISION TEXT --task TASK`
- `priory report comment --batch FILE`
- `priory report (reply COMMENT TEXT | resolve COMMENT | reopen COMMENT) [--task TASK]`
- `priory report [DIR] --workflow <name> [--since <instant-or-duration>] [--cost] [--by lane]`
- `priory report risk [DIR] [--workflow <name>] [--since <instant-or-duration>] [--by lane] [--json]`
- `priory report attention [--since <instant-or-duration>] [--by workflow|lane|kind] [--json]`
- `priory report asks [--since <instant-or-duration>] [--json]`
- `priory report intake [--since <instant-or-duration>] [--json]`
- `priory report consults [--since <instant-or-duration>] [--json]`
- `priory report debates [DIR] [--since <instant-or-duration>] [--json]`

Stores and reads the reports workflows write, acts on their picks and comments, or measures steps.

`put` stores a report a workflow wrote, `show` prints the last one, and `list` lists them by headline. They include every runner's reports: `TASK` is `<runner>:<number>` for another runner's. `list --series` and `--abbot` keep the reports of one series or one abbot, and `list --series` also lists the runs of that series that wrote no report, under `missing`. `show --series` prints the series' newest report, or with `--date` the last one written of that date, and fails naming the nearest dates when that date has none. `show` prints a section's block as text: each number or chart point on a line, a table in aligned columns, and prose line by line.

`pick` picks an option of a report, and `comment` comments on a row, or with `--anchor` on any part: `headline`, a `stat` or `chart` point by `--label`, a `prose` paragraph, a `table` row or a `row` without an id by `--index`, each in `--section`. `comment --batch` sends up to 20 comments on one report from a JSON file, as `POST /api/reports/comments` takes them: it stores all or none and wakes the report's agent once. `show` prints every thread under Comments. `reply`, `resolve` and `reopen` act on a comment. On another runner's report, `COMMENT` is `<runner>:<id>`, and the write goes to that runner through the log. A run cannot write on another runner's report.

The other forms measure: `--workflow` prints outcome counts and rates per step, `risk` the share of tasks judged wrong per irreversible step, and `attention` the person-minutes per merged pull request. `asks`, `intake`, `consults` and `debates` print how auto answers, `pre` scripts, investigators and debate steps did.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints JSON |
| `--link TITLE=URL` | Adds a link to the report put stores, checked and warned on as priory ask does |
| `--anchor KIND` | With comment: the kind of part, row, headline, stat, chart, prose or table |
| `--batch FILE` | With comment: sends the comments of a JSON file of report, revision, call and comments together |
| `--section SECTION` | With `--anchor`: the section's id |
| `--label LABEL` | With `--anchor` stat or chart: the number's or the point's label |
| `--index N` | With `--anchor` prose, table or row: the paragraph's or row's place, from 0 |
| `--expected REVISION` | Refuses it once the report's revision differs |
| `--task TASK` | The report a pick or comment is on: a number here, RUNNER:TASK on another runner; needed when reports of more than one machine hold the pick or row |
| `--series SERIES` | Lists only the reports of that series, such as trigger/morning, and its runs that wrote none; show prints its newest report |
| `--abbot ABBOT` | Lists only the reports that abbot wrote, by its id, and those with no writer whose series is a trigger it owns in PRIORY_FACTORY's factory |
| `--date YYYY-MM-DD` | With show `--series`, the report of that date, the last written when it has several |
| `--workflow <name>` | The workflow to measure |
| `--since <instant-or-duration>` | The window to measure |
| `--cost` | Prints tokens and cost instead |
| `--by` | Splits the numbers by lane, workflow or kind |

See [MCP tools: Links](tools.md#links), [Reports and picks](../daemon/reports.md), [Several runners: Picking and commenting on another runner's report](../daemon/runners.md#picking-and-commenting-on-another-runners-report), [Trace: Reports](../daemon/trace.md#reports), [Trace: Risk](../daemon/trace.md#risk), [Trace: Attention](../daemon/trace.md#attention), [Trace: Asks](../daemon/trace.md#asks), [Trace: Intake](../daemon/trace.md#intake), [Trace: Consults](../daemon/trace.md#consults) and [Debates: Measuring debates](../daemon/debates.md#measuring-debates).

### `priory costs`

- `priory costs [DIR] [--since <instant-or-duration>] [--by workflow|agent|model|machine|repo|lane|task] [--machine RUNNER] [--json]`

Prints the cost and the work merged per day, the cost split by one dimension, then each spend cap with what it spent.

| Flag | Meaning |
| ---- | ------- |
| `--since <instant-or-duration>` | The window |
| `--by` | The dimension to split by |
| `--machine RUNNER` | Counts only that runner's costs and merges |
| `--json` | Prints JSON |

See [Trace: Costs](../daemon/trace.md#costs) and [Spend caps](../daemon/spend.md).

### `priory grades`

- `priory grades [--since <instant-or-duration>] [--by lane] [--json]`

Prints how each grade's tasks turned out.

| Flag | Meaning |
| ---- | ------- |
| `--since <instant-or-duration>` | The window |
| `--by lane` | Splits the numbers by lane |
| `--json` | Prints JSON |

See [Trace: Grades](../daemon/trace.md#grades).

### `priory score`

- `priory score [DIR] TASK [--scorer NAME] [--budget USD] [--json]`
- `priory score [DIR] --trigger NAME [--scorer NAME] [--budget USD] [--limit N] [--json]`
- `priory score [DIR] --calibrate SCORER [--budget USD] [--json]`

Grades a task's finished runs with the factory's scorers, or calibrates a scorer.

| Flag | Meaning |
| ---- | ------- |
| `--scorer NAME` | Only this scorer |
| `--budget USD` | The most a judge may spend; a judge needs it |
| `--json` | Prints JSON |
| `--trigger NAME` | Grades each task of the trigger whose current generation ended, skipping the runs each scorer already graded, and prints how many tasks are left; each row names its task |
| `--limit N` | With `--trigger`, stops after N tasks that call a model; 10 when unset |
| `--calibrate SCORER` | Measures a judge, an intent scorer or a decision scorer against a person's labels |

See [Scores](../daemon/score.md), [Scores: Every ended task of a trigger](../daemon/score.md#every-ended-task-of-a-trigger), [Scores: Calibration](../daemon/score.md#calibration) and [Scores: Calibrating a decision scorer](../daemon/score.md#calibrating-a-decision-scorer).

### `priory calibrate`

- `priory calibrate triage [DIR] [--json]`
- `priory calibrate intake [DIR] [--json]`
- `priory calibrate asks [DIR] [--json]`

Measures the triage, intake or asks decision model against a person's labeled cases, requests or asks.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints JSON |

See [Decision models: Calibration](../daemon/decisions.md#calibration), [Decision models: Calibrating intake](../daemon/decisions.md#calibrating-intake) and [Decision models: Calibrating asks](../daemon/decisions.md#calibrating-asks).

### `priory bench`

- `priory bench capture [DIR] TASK --into FOLDER`
- `priory bench replay [DIR] CASE --budget USD [--turn-timeout DURATION]`
- `priory bench FILE --base REF --head REF --budget USD [--runs N] [--case NAME] [--turn-timeout DURATION] [--post OWNER/NAME#N]`

Captures, replays and compares benchmark cases.

`capture` turns a past task into a benchmark case, and `replay` plays one case. With `FILE`, it compares two commits of the factory on a benchmark.

| Flag | Meaning |
| ---- | ------- |
| `--into FOLDER` | Where to write the case |
| `--budget USD` | The most the runs may spend |
| `--turn-timeout DURATION` | How long one turn may take |
| `--base REF` | The commit to compare against |
| `--head REF` | The commit to compare |
| `--runs N` | Runs per case |
| `--case NAME` | Only this case |
| `--post OWNER/NAME#N` | Posts the result on this pull request |

See [Benchmark cases](../daemon/bench.md).

### `priory cases`

- `priory cases mine [REPO] --out DIR --state DIR [--commit REV]... [--since REV] [--stop-at N] [--minutes N] [--tries N] [--sealed DIR] [--work DIR] [--target DIR] [--workflow NAME] [--ends-at STEP] [--repo OWNER/NAME]`
- `priory cases seal BANK --sealed DIR --salt FILE [--share FRACTION]`

Mines cases from a repository's past commits, and seals a share of them.

`mine` tries each commit that is not a merge or a release, newest first. A commit whose added Rust tests pass 3 times at the commit, and fail or do not compile on its parent with only the tests applied, becomes a case folder in the `--out` folder, with its tests and the fixtures they read in `hidden.patch`. No model runs, but the old commits' code runs as you, with no sandbox. It logs each commit tried in `mined.jsonl` in the `--state` folder, which also holds the worktree it makes and the cargo target, outside the case bank and every git checkout. It builds and tests in four phases: the commit, then the parent with the hidden files, each in its own target folder. Each run works for `--minutes` and resumes the phases an earlier run left. It skips the commits already logged and the cases in `--sealed`, and prints how many it tried, the valid cases by kind and the others by reason. It exits 75 when a commit is left to try again: run it again, as with `priory memory acquire`. A signal stops it, with cargo and the tests cargo runs.

`seal` moves the cases that a salted hash of their key puts in the sealed share, 0.3 by default, from BANK to DIR. It makes DIR with mode 700 and refuses one inside the bank or a git work tree. It makes the salt FILE with mode 600 when it is missing, refuses a salt inside the bank or a git work tree, and makes no new salt once DIR holds a sealed case. Seal a bank before you commit it.

| Flag | Meaning |
| ---- | ------- |
| `--out DIR` | The case bank, where the cases go |
| `--state DIR` | Where the log, the worktree and the target go, outside the bank |
| `--commit REV` | A commit to try, instead of the history |
| `--since REV` | Try only the commits after REV |
| `--stop-at N` | Stop once DIR and the `--sealed` folder hold N cases |
| `--minutes N` | How long one run works, 9 by default, so it ends inside a 10 minute memory grant |
| `--tries N` | The tries a commit gets before a timeout or a fault is its verdict, 3 by default |
| `--work DIR` | A new folder for the worktree to build in, STATE/work by default |
| `--target DIR` | The cargo target folder, STATE/target by default |
| `--workflow NAME` | The workflow a case names, implement by default |
| `--ends-at STEP` | The step a replay ends at, open-pr by default |
| `--repo OWNER/NAME` | The repository a case names |
| `--sealed DIR` | Where the sealed cases go. `mine` skips the commits whose case is there |
| `--salt FILE` | The salt of the hash |
| `--share FRACTION` | The share of cases to seal, 0.3 by default |

See [Benchmark cases: Mined cases](cases.md#mined-cases).

### `priory improve`

- `priory improve evidence [DIR] --workflow <name> [--since <instant-or-duration>] [--task TASK] [--out FILE]`

Names the weakest step of a workflow, with the runs that show it.

`evidence` prints a report in the shape `priory report put` stores: the step whose wrong tasks luck explains least, among the steps it chose from, how sure that is, the runs that show it and what they share. With too few runs, or no step that stands out, it names no step and says why. `--out` writes the same evidence as JSON, and `--task` holds the chosen step for that improver task while it is active.

| Flag | Meaning |
| ---- | ------- |
| `--workflow <name>` | The workflow to read |
| `--since <instant-or-duration>` | The window to read, 30 days by default |
| `--task TASK` | The improver task the step is held for |
| `--out FILE` | Where to write the evidence as JSON |

See [Comment verdicts, edge rates and the weakest step: The evidence step](../daemon/verdicts.md#the-evidence-step).

### `priory eval`

- `priory eval FILE --budget USD [--case NAME] [--runs N] [--model MODEL]`

Runs a prompt evaluation file against a real model.

| Flag | Meaning |
| ---- | ------- |
| `--budget USD` | The most the runs may spend |
| `--case NAME` | Only this case |
| `--runs N` | Runs per case |
| `--model MODEL` | The model, instead of the file's |

See [Prompt evaluations](prompt-evals.md).

### `priory evidence`

- `priory evidence add FILE --caption TEXT [--viewport WxH] [--scheme light|dark] [--replaces ID]`
- `priory evidence TASK [--json]`

Adds a recording to a run's result, or prints a task's evidence.

`evidence TASK` prints the task's items, oldest first: id, run, kind, caption, commit, bytes, SHA-256, created, and `yes` when the task's latest approval covers it, else `-`.

`evidence add` adds an asciicast v2 recording inside the run's worktree to the run's result, once it passes the admission checks. It refuses an image or a video.

| Flag | Meaning |
| ---- | ------- |
| `--caption TEXT` | What the recording shows |
| `--viewport WxH` | The screen it was made on, such as 390x844 |
| `--scheme light\|dark` | The colour scheme it was made in |
| `--replaces ID` | The id of the task's item of the same kind it replaces, shown as its before |
| `--json` | Prints {"evidence": [...]}, each item as the API gives it |

See [`serve` endpoints: Evidence](serve.md#evidence), [Evidence](../daemon/evidence.md), [Evidence: What an item was made at](../daemon/evidence.md#what-an-item-was-made-at) and [Evidence: A cast the agent adds](../daemon/evidence.md#a-cast-the-agent-adds).

### `priory memory`

- `priory memory [(acquire | lease) [--gb N] [--timeout D] -- COMMAND...]`

Runs a heavy command once the machine has the memory for it, or prints the grants. `acquire` exits 75 when its wait passes the factory's `[memory] give_up_after`.

| Flag | Meaning |
| ---- | ------- |
| `--gb N` | The command's peak memory in GB |
| `--timeout D` | How long to wait for room |

See [Room: Memory gate](../daemon/room.md#memory-gate).

### `priory gate`

- `priory gate`

Runs the factory's `gate` in the run's worktree, and records its result for the branch's head.

It copies the gate's output to the pane, and records its exit code and first error line. A second failure in a row with the same exit code and line asks a person.

See [Tools: Proofs](../daemon/tools.md#proofs).

### `priory tldr`

- `priory tldr TASK TEXT`

Sets a task's summary by hand.

### `priory progress`

- `priory progress TASK JSON`

Sets a task's progress fields, as the `progress` tool does.

See [MCP tools: progress(goal?, acceptanceCriteria?, latestChange?, nextAction?)](tools.md#progressgoal-acceptancecriteria-latestchange-nextaction).

### `priory ask`

- `priory ask ID JSON [--link TITLE=URL]... [--plan FILE]...`

Stores an ask from a session Priory did not start.

It checks the links only against the secrets of the factory its own `PRIORY_FACTORY` names, and warns on stderr when that names no factory that loads. When the ask names a local Markdown file and attaches none, stderr says so and names `--plan`. When a picture the ask names will not show because of its own file, it stores nothing, prints each such picture and why on stderr, and exits 1.

| Flag | Meaning |
| ---- | ------- |
| `--link TITLE=URL` | Adds a link after the ones links in JSON lists, split at the first =, its kind inferred |
| `--plan FILE` | Attaches a Markdown file beneath the command's folder, after the ones plans lists, at most 2, shown in the ask's Plan section |

See [MCP tools: Asks from outside Priory](tools.md#asks-from-outside-priory), [MCP tools: Links](tools.md#links) and [Delivering outside answers: Plans an asker attaches](../daemon/asks.md#plans-an-asker-attaches).

### `priory journal`

- `priory journal append --kind KIND [--trigger NAME] [BODY]`
- `priory journal read [--last N] [--since TIME] [--kind KIND] [--json] [--trigger NAME | --from NAME]`
- `priory journal put NAME [--trigger NAME] < BODY`
- `priory journal get [NAME] [--json] [--trigger NAME | --from NAME]`
- `priory journal prune [DIR] --trigger NAME`
- `priory journal import [DIR] TRIGGER [--entries FILE [--kind KIND] [--skip N]] [--document NAME FILE]... [--again]`
- `priory journal export TRIGGER --into FOLDER`

Reads and writes a trigger's journal: its entries and its named documents.

From a run's pane, where `PRIORY_SESSION` is set, each verb works on the journal of the run's task's trigger, as the journal tools do. `append` reads the body from stdin when `BODY` is absent, and a body that is not JSON is Markdown text. `put` replaces a document with stdin. `read` prints one line per entry with its time, kind and body, and `get` prints a document, or each document's name, size and time.

A person reaches any trigger's journal with `--trigger` from their own shell, which loads the factory from `PRIORY_FACTORY` or the current folder. `import`, `prune` and `export` are a person's too. A run's shell refuses each of them.

`import` moves an automation's files onto a journal, and `export` writes one in the shape `import` reads. `prune` applies the trigger's `keep` from the factory on every runner at once, such as after shortening it.

| Flag | Meaning |
| ---- | ------- |
| `--kind KIND` | The entry's kind; for read, only entries of this kind; for import, the kind of each line of `--entries` |
| `--trigger NAME` | Trigger NAME's journal, as a person; a run's pane refuses it |
| `--last N` | Only the last N entries |
| `--since TIME` | Only entries since TIME |
| `--json` | Prints the reply as JSON |
| `--from NAME` | Reads trigger NAME's journal through the daemon, if the run's trigger lists it in [journal] reads |
| `--entries FILE` | The entries to import, one JSON line each |
| `--skip N` | Leaves out the file's first N entries |
| `--document NAME FILE` | Imports FILE as document NAME; repeatable |
| `--again` | Imports into a journal that already holds entries or a named document |
| `--into FOLDER` | Where export writes the journal |

See [How to move an automation's files onto its journal](../journals.md), [How to move an automation's files onto its journal: 2. Import the files](../journals.md#2-import-the-files), [MCP tools: journal_append(kind, body), journal_read(last?, since?, kind?, trigger?), journal_put(name, body) and journal_get(name?, trigger?)](tools.md#journal_appendkind-body-journal_readlast-since-kind-trigger-journal_putname-body-and-journal_getname-trigger) and [Triggers: journal](triggers.md#journal).

### `priory mcp`

- `priory mcp --session ID [--debate] [--gives-up] [--consult | --investigator]`
- `priory mcp --outside`
- `priory mcp --eval LOG [--describe TOOL TEXT]`

Serves the MCP tools of one run, of a person's own session, or of `priory eval`, on stdio.

`--outside` serves `desk`, `asks`, `task`, `ask`, `add`, `claim`, `answer` and `dismiss` to a session Priory did not start. `answer` and `dismiss` decide only an ask a lead could answer, recorded as the session's decision.

With `--outside`, it exits 2 when `PRIORY_SESSION` is set, or when `PRIORY_HOME` or `PRIORY_DB` is unset or empty. The daemon refuses `claim`, `answer` and `dismiss` from a run's process, even one that writes the line to the socket itself.

| Flag | Meaning |
| ---- | ------- |
| `--session ID` | Serves this run's tools |
| `--debate` | Adds the position tool, for a debate turn's run |
| `--gives-up` | Tells the agent what to do when the memory gate gives up |
| `--consult` | Adds the consult tool |
| `--investigator` | Serves result, memory and search alone |
| `--outside` | Serves a person's own session |
| `--eval LOG` | The fake server of priory eval, logging to LOG |
| `--describe TOOL TEXT` | Replaces TOOL's description with TEXT |

See [Tools: The MCP server](../daemon/tools.md#the-mcp-server), [Tools: The outside server](../daemon/tools.md#the-outside-server), [Tools: Who calls a person's tool](../daemon/tools.md#who-calls-a-persons-tool) and [Prompt evaluations: priory mcp --eval](prompt-evals.md#priory-mcp---eval).

### `priory hook`

- `priory hook EVENT`
- `priory hook StatusLine`
- `priory hook PreToolUse --outside`
- `priory hook SessionEnd --outside`

Sends one of the harness's hook signals to the daemon.

`StatusLine` is the status line command of a Claude run. It sends the `rate_limits` of its input to the daemon as a usage cap's reading of the run in `PRIORY_SESSION`, and sends nothing without one. It prints nothing and always exits 0.

`StopFailure` is the hook Claude Code fires in place of `Stop` when an API error ends a turn. It sends the error, such as `server_error`, and sends nothing for a subagent's error.

`PreToolUse --outside` is the `PreToolUse` hook of a person's own session. It denies a shell call that runs a verb only a person runs, and asks no daemon.

`SessionEnd --outside` is the `SessionEnd` hook of a person's own session. It asks the daemon to release the keys the session claimed with the `claim` tool, prints nothing and always exits 0. Without a daemon, the claims lapse at their time.

In a run, where `PRIORY_SESSION` is set, `SessionEnd --outside` does nothing, and the `priory-person` guard refuses it in a run's shell. The daemon refuses the release from a run's process too.

| Flag | Meaning |
| ---- | ------- |
| `--outside` | The hook of a person's own session |

See [Signals](../daemon/signals.md), [Health: API errors](../daemon/health.md#api-errors), [Spend caps: Where the reading comes from](../daemon/spend.md#where-the-reading-comes-from) and [Tools: The outside hook](../daemon/tools.md#the-outside-hook).

### `priory sandbox`

- `priory sandbox proxy SOCKET [--allow HOST]... -- COMMAND...`
- `priory sandbox relay SOCKET -- COMMAND...`

Runs one end of the network of a jailed run whose sandbox sets `network`. The daemon starts both in the run's pane command; a person does not run them.

`proxy` listens on the unix socket `SOCKET` on the host, runs `COMMAND`, the jail, and ends with it. It opens an HTTPS tunnel to each listed `HOST` only, and sends each host it refuses to the daemon once.

`relay` runs inside the jail. It listens on the jail's loopback, carries each connection to the proxy at `SOCKET`, and runs `COMMAND` with `HTTPS_PROXY` and the other proxy variables set to it.

| Flag | Meaning |
| ---- | ------- |
| `--allow HOST` | A host of the sandbox's `network`, once each |

See [Sandboxes: What a jailed run reaches](../daemon/sandboxes.md#what-a-jailed-run-reaches).

### `priory upgrade`

- `priory upgrade PATH`
- `priory upgrade --release VERSION`
- `priory upgrade --rollback [--yes]`
- `priory upgrade retry VERSION`
- `priory upgrade resume`
- `priory upgrade probe DIR`
- `priory upgrade startable DIR [ADDR]`

Upgrades or rolls back this machine's `priory`, and runs the steps of an automatic upgrade.

`upgrade PATH` stages the build at `PATH`, which no attestation proves, and returns. The daemon installs it at its next quiet moment, as an automatic upgrade, even without `[upgrade]`. It refuses a version older than its own, and exits 1 when no daemon answers.

`retry` forgets that an automatic upgrade to `VERSION` was refused or put off, so the daemon tries it again. It exits 1 for a version that is neither. Only a person runs `priory upgrade`.

`resume` is the helper of an automatic upgrade, which the daemon starts. It takes the upgrade in progress to its end, and does nothing without one. `probe` migrates the state and opens the log, on the copies an upgrade's rehearsal makes.

`startable` exits 1 when a daemon could not start in this environment: the factory does not load, `PRIORY_DB` is unset, a token or a webhook secret is unset, or the `[serve]` address is taken. `ADDR` is the address the running daemon holds, which counts as free.

| Flag | Meaning |
| ---- | ------- |
| `--release VERSION` | Downloads and verifies the release VERSION of any channel, as the daemon does, then stages it as upgrade PATH does |
| `--rollback` | Says which binary and backups the last upgrade to this version kept, and exits 1 |
| `--yes` | With `--rollback`, has the upgrade's helper put them back and refuse this version from then on; the command waits until it ended |

See [Upgrades: A person's upgrade](../daemon/upgrades.md#a-persons-upgrade) and [Upgrades](../daemon/upgrades.md).
<!-- /commands -->
