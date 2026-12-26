# `priory` commands

Every command of the `priory` binary, in the groups `priory help` prints, with what each does and
the pages that say more. `priory help COMMAND` prints the same section in a terminal. Each section
comes from the command's entry in `crates/priory/src/help/`.

- `DIR` is the factory folder. Every command that takes `DIR` reads, in this order: `DIR`, then the
  folder `PRIORY_FACTORY` names when it is set and not empty, then the current folder. `screen`,
  `queue`, `memories` and `check --repo` skip the current folder and load no factory without the
  first two: `screen` then hides only the default secrets, and `queue` lists no schedule firing.
  `pools`, `pools off` and `pools on` skip the current folder too, and without the first two they
  fail with `name the factory folder, or set PRIORY_FACTORY`.
- When `priory` cannot read a command's arguments, it prints every usage line and exits 2. A value it
  cannot parse, such as a time, prints its own error and exits 1.
- `--help` or `-h` after a command, before any `--`, prints that command's help, as
  `priory help COMMAND` does, and exits 0. So a free-text argument that is exactly `-h` prints help.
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
- `--expected N` refuses the change once a revision differs from `N`. It is the state's revision
  for the task commands, the ask's revision for `answer` and `dismiss`, where `--revision N` is the
  same flag, the plan's revision for `batch edit`, and the report's revision for `report pick` and
  `report comment`.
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

<!-- commands -->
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
| [`priory adopt`](#priory-adopt) | Parks a task on open pull requests no task owns |
| [`priory trigger`](#priory-trigger) | Polls a trigger once and requests one staged task |
| [`priory pause`](#priory-pause) | Stops tasks from starting |
| [`priory budget`](#priory-budget) | Shows or sets today's usage cap ceiling |
| [`priory unpause`](#priory-unpause) | Lets tasks start again |
| [`priory autopilot`](#priory-autopilot) | Lets the daemon answer eligible asks for a while |
| [`priory move`](#priory-move) | Moves a task to another band or place in the queue |
| [`priory hold`](#priory-hold) | Holds a task back until its conditions are met |
| [`priory release`](#priory-release) | Lets a held task go |
| [`priory resume`](#priory-resume) | Resumes a blocked task |
| [`priory cancel`](#priory-cancel) | Drops an active task |
| [`priory revive`](#priory-revive) | Restarts a failed or dropped task |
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
| [`priory upgrade`](#priory-upgrade) | Upgrades or rolls back priory, and helps an automatic upgrade |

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

Prints the commands grouped by job, one line each. With `COMMAND`, prints its usage lines, what it does and its flags, and ignores any words after it, so `priory help report put` prints `report`'s page. `--help` or `-h` after any command, before a `--`, does the same. Each exits 0, on stdout.

`priory help --json` prints every command, group by group, with its summary and each part of its page: usage lines, description paragraphs, flags and the docs pages it names. The docs build the command reference from it.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints every command's page as JSON |

### `priory check`

- `priory check [DIR] [--kit KIT] [--verbose] [--explain [--json]]`
- `priory check [DIR] --tokens`
- `priory check [DIR] --repo PATH [--json]`

Checks the factory's files and prints each problem with its file and line. `--kit KIT` also loads the kit checked out in the folder `KIT`, a path from the current folder, as `[kit]` places its files, and fails when `KIT` is not a folder: a skill name neither holds is then an error, the kit's files count toward a Codex agent's limit, and each factory skill or memory that hides the kit's prints a warning. It needs `[kit]`. A warning with a code prints as `warning[CODE]:`, such as `warning[green-trusts-any]:`, and prints nothing once the file it is about acknowledges it. `--verbose` also prints each acknowledged warning with its reason, and each acknowledgement whose warning no longer fires, as stale. It refuses `--tokens`. `--explain` lists each irreversible step with what approves it, and the outcomes the daemon verifies. A factory with a debate step gets a last table, each debate's worst case. A factory with `[sandboxes]` gets a table of each workflow with its sandbox, its kind and its `read`, `write` and `env`, or `-` for none. On a machine without `bwrap`, it refuses each workflow that turns a sandbox on. A factory with `[secrets]` gets a table of each agent with its secrets and the variables it gets, or `the person's own credentials` for an agent with no `secrets`, and `credentials` in the JSON.

`priory check [DIR] --repo PATH [--json]`: scores what an unattended agent needs from the repository at `PATH`, and prints each criterion missing with its fix. It only reads. `DIR` adds the factory's `gate`.

`priory check [DIR] --tokens`: asks GitHub, with each declared secret, what it may do in each repository it serves, and prints one line per pair: its verdict, scopes and expiry, never its value. It reads each value from the variable the secret's `env` names. It exits 1 when a value is unset or GitHub gives no answer within 15 seconds. Only a person runs it.

| Flag | Meaning |
| ---- | ------- |
| `--explain` | Lists each irreversible step with what approves it, and the outcomes the daemon verifies |
| `--json` | Prints the explanation or the score as JSON |
| `--kit KIT` | Also checks the kit checked out in KIT: a skill name nobody holds fails, and its files count toward a Codex agent's limit |
| `--repo PATH` | Scores the repository at PATH instead |
| `--verbose` | Also prints each warning the factory acknowledged, with its reason, and each stale acknowledgement |
| `--tokens` | Asks GitHub what each declared secret may do; only a person runs it |

See [Skills, instructions and memories: Checking against a kit](../daemon/skills.md#checking-against-a-kit), [Keep busy: Zone keys](keep-busy.md#zone-keys), [Workflows: Irreversible steps and their gates](workflows.md#irreversible-steps-and-their-gates), [Workflows: Debate steps](workflows.md#debate-steps), [Sandboxes](../daemon/sandboxes.md), [Secrets](../daemon/secrets.md), [`priory check --repo`](readiness.md) and [Secrets: What a token may do](../daemon/secrets.md#what-a-token-may-do).

### `priory draw`

- `priory draw [DIR] WORKFLOW`

Prints the workflow `WORKFLOW` of the factory in `DIR` as a Mermaid flowchart.

### `priory links`

- `priory links [DIR] [--json]`

Prints the factory's link rules.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints them as JSON |

See [`factory.toml`: \[links\]](factory.md#links).

### `priory abbots`

- `priory abbots [DIR] [--json]`

Prints each abbot of the factory in `DIR`: its id, name, lane, state, spend today (`$1.20 of $4.00` with a `day` cap), how many of its items need you, how many it closed in the last 7 days, and the triggers it owns, a schedule's with its next firing. When no rate prices a percent cap, it ends with `caps: no rate, percent caps hold nothing`. With `--json`, each abbot carries its `state` and `spend`, with `spend.unpriced` true in that case.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints them as JSON, with every item |

See [Abbots](abbots.md) and [`serve` endpoints: Abbots](serve.md#abbots).

### `priory abbot`

- `priory abbot [DIR] say ID TEXT`
- `priory abbot [DIR] retire ID`
- `priory abbot [DIR] resume ID`

`priory abbot [DIR] say ID TEXT`: publishes TEXT as a person's message to the abbot ID. A wake of its messages that is active hears it; else it starts a wake through the abbot's triage.

`priory abbot [DIR] retire ID` and `priory abbot [DIR] resume ID`: turn off every trigger of the abbot but its messages, its schedules included, and keep its journal, or turn them back on. Every runner applies it as it reads the log.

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

Prints every workflow as the Flows panels draw it, with the skills each step's runs get. `--kit KIT` adds the skills of the kit checked out in the folder `KIT`, a path from the current folder, and fails when it is not a folder.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints JSON, the only form |
| `--kit KIT` | Also lists the skills of the kit checked out in KIT |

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

Prints a bash script for a Claude cloud environment's setup script. It writes the factory's instructions and skills, the kit's first, under `~/.claude`, then runs each `[repos]` `cloud_setup` script. With `[cloud] gateway = true`, it also merges the gateway's `priory` server into `~/.claude.json` and `mcp__priory` into `permissions.allow` of `~/.claude/settings.json`, with `python3`. `--agent` keeps the skills that agent gets. It refuses a script over 64 KB.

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

`priory log intake-role ROLE`: prints the SQL that creates the intake's Postgres role, `ROLE`, on a Postgres log. Pipe it into `psql` as the tables' owner, connected to the log's database with its `search_path` on the log's schema. Running it again brings a role an older version made to the current rights, and otherwise changes nothing. Run it again after an upgrade that adds a type the intake publishes, such as `factory.intake.polled`: until then, the log refuses that type and the intake prints the error and keeps polling. It sets no password: set one with `ALTER ROLE ROLE PASSWORD`. The role holds at most 3 connections. `ROLE` is lowercase letters, digits and underscores, at most 49 bytes, so the policy names stay under Postgres's 63.

`priory log gateway-role ROLE`: prints the SQL that creates the diocese gateway's Postgres role, `ROLE`, as `priory log intake-role` does. The role reads every message, publishes only `priory.run.called`, moves only the `priory.gateway` cursor, never sets a message's `seq`, and holds at most 10 connections: one per write worker, its read of the log, and one spare. Set `PRIORY_LOG_RESTRICTED=1` for the gateway that connects as it.

`priory log copy [DIR] --from herdr-bus PATH [--dry-run]`: copies the herdr-bus file at `PATH` into the Postgres log the factory's `[log]` names, from its `url_env`, in one transaction. Each message keeps its seq, id, body and published time, and each consumer keeps its cursor, so the intake fires no schedule slot again and polls no baseline again. Later publishes get seqs past the last copied one. It refuses a Postgres log that holds any message or cursor, and a failed copy writes nothing. It prints the messages per output and the cursor per consumer. It refuses a cursor past the last copied message, which a reader that acked during the copy leaves. It skips taps, the bus's id, its outputs' descriptions and its requests' replies, which Postgres has no place for. `--dry-run` prints the same counts and writes no message or cursor. Stop the intake and every daemon on the factory first.

`priory log compact-role ROLE`: prints the SQL that creates the Postgres role that runs `priory log compact`, as `priory log intake-role` does. The role reads every message and cursor, deletes only `priory.journal.appended`, `priory.journal.put` and `priory.journal.pruned` messages, and publishes nothing. Set `PRIORY_LOG_RESTRICTED=1` for the compaction that connects as it. The intake's and the gateway's roles cannot delete.

`priory log compact [DIR] [--dry-run]`: deletes the journal messages that every reader's cursor has passed and that no runner's journal keeps: entries that applied and that their trigger's `keep` dropped since, and every put of a document but its latest. It deletes no other message: never a refused write, a prune, or a trigger's last message that carried a keep. It replays the log through the daemon's routing with and without them, and deletes only those whose removal leaves the same journal tables, carried keeps and journal clock, so a runner that reads the log from the start folds the same journals. It refuses to run while a runner of the factory has no cursor on the log yet, and deletes nothing of a trigger whose task's Linear issue moved team. It deletes the longest run of candidates, in log order, that passes the check, so one early message whose removal would move the journal clock keeps every later candidate too. It prints the messages and bytes per trigger and type, and how many it kept because removing them would change the journal clock: a large `kept` count in a `--dry-run` shows that case. Each backend deletes in one transaction. `--dry-run` prints the same and deletes nothing. When one reader's cursor alone is the lowest and holds back messages it would delete, it names that reader and how many messages. A run's shell cannot run it.

`priory log retire [DIR] CONSUMER [--output NAME]`: removes `CONSUMER`'s cursor on the log, so `priory log compact` no longer waits for a reader that will never return. `--output` names the output, `factory.intake` by default. It refuses a consumer the factory still configures (each runner's `priory.RUNNER`, or `priory` in a factory of one runner), `priory.intake` and `priory.gateway`, the consumer of a daemon running with this `PRIORY_HOME` (`priory.view.HOST` for `priory daemon --view-only`), a consumer with no cursor there, and a herdr-bus tap. A daemon with another `PRIORY_HOME` is not seen. While it runs, a daemon that starts with this `PRIORY_HOME` waits for it. It prints the cursor it removed and the lowest cursor left. A reader that comes back reads the log from its start, as a new runner does. On Postgres it needs the log's owner role: the compaction role cannot delete a cursor. A run's shell cannot run it.

| Flag | Meaning |
| ---- | ------- |
| `--from herdr-bus PATH` | The herdr-bus file to copy |
| `--output NAME` | The output whose cursor retire removes, the factory's by default |
| `--dry-run` | Prints what it would copy or delete, and changes nothing |

See [`factory.toml`: The intake's role](factory.md#the-intakes-role), [The diocese: Database roles](../design/diocese.md#database-roles), [How to move an automation's files onto its journal: Compact the log](../journals.md#compact-the-log) and [How to move an automation's files onto its journal: Retire a reader that holds compaction back](../journals.md#retire-a-reader-that-holds-compaction-back).

<a id="the-processes"></a>

### `priory intake`

- `priory intake [DIR] [--once]`
- `priory intake pre [DIR] TRIGGER < EVENT.json`

`priory intake [DIR] [--once]`: polls the sources and publishes events. `--once` polls once and exits. On a machine that is not the factory's `[intake] host`, it refuses to start with `the factory runs the intake on <host> ([intake] host), and this machine is <name>: stop this machine's intake, such as its priory-intake unit`.

`priory intake pre [DIR] TRIGGER < EVENT.json`: runs the trigger's `pre` script on one source event, read on stdin as the log holds it, and prints `{ "outcome", "failed", "message" }`: `published`, `asked` or `dropped`, how the script failed or null, and the message the intake would publish. It publishes nothing and posts no report. It fails for a trigger without `[pre]`, and for the `cli` trigger, whose requests' flags are not in their source events.

| Flag | Meaning |
| ---- | ------- |
| `--once` | Polls once and exits |

See [`factory.toml`: \[intake\]](factory.md#intake), [The intake](../intake/README.md) and [`pre` scripts](../intake/pre.md).

### `priory daemon`

- `priory daemon [DIR] [--once]`
- `priory daemon --view-only [--diocese] [DIR]`

`priory daemon [DIR] [--once]`: routes events to tasks and runs agents. `--once` routes what is pending, grades the tasks a `held` scorer is due to grade, posts the attention notices that are due, starts no run and exits. On a state of an older schema it takes the daemon's lock and migrates it, so it is refused while a daemon runs. Otherwise it runs beside a running daemon. Beside a running daemon of the same state file (`PRIORY_DB`), `--once` never writes that daemon's factory settings: its bands, lane weights, `[patterns] least`, the steps it records from each workflow, its embedder, its `runner` and `view_only` rows, and its runbook replay. It also publishes no pending section and reroutes no request. With a factory folder other than the running daemon's, it refuses before any write and names both folders and `PRIORY_DB`.

`priory daemon --view-only [--diocese] [DIR]`: on a machine with no runner file, mirrors every runner's asks and tasks, serves them and runs nothing. `--diocese` also publishes `priory.diocese.alive` once a minute, so no lease runs across a log outage.

| Flag | Meaning |
| ---- | ------- |
| `--once` | Routes what is pending, grades the tasks a held scorer is due to grade, starts no run and exits |
| `--view-only` | Mirrors and serves every runner's asks and tasks, and runs nothing |
| `--diocese` | Also publishes the diocese heartbeat once a minute |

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

`priory gateway [DIR] [--listen ADDR]`: serves the diocese's MCP endpoint at `POST /mcp`, for cloud runs, on `127.0.0.1:7429` unless `--listen` names another loopback address. It needs the cloud key in `PRIORY_CLOUD_KEY`.

`priory gateway grant [DIR] --for DURATION`: makes a run grant that lasts `DURATION`, such as `30m`, from when the log takes it. It publishes `priory.run.granted` with the token's SHA-256, and prints `{ "grant", "token" }`. The token is printed once and reaches nothing else.

`priory gateway revoke [DIR] GRANT`: publishes `priory.run.revoked`. The gateway refuses the grant from its next read of the log, within a second.

| Flag | Meaning |
| ---- | ------- |
| `--listen ADDR` | A loopback address instead of 127.0.0.1:7429 |
| `--for DURATION` | How long the grant lasts, such as 30m |

See [Cloud runs: The gateway process](../daemon/cloud.md#the-gateway-process) and [MCP tools: Tools of the gateway](tools.md#tools-of-the-gateway).

<a id="asking-for-work"></a>

### `priory add`

- `priory add [DIR] [--workflow <name>] [--band <band>] [--lane <lane>] [--repo <owner/name>] [--intervention plan|hands-off] [--auto-answer high|medium] [--relates KIND:TASK]... [--label KEY=VALUE]... [--alongside] <text>`

Asks for a task from one line of text and prints its key. When its text links an issue that an active task of another workflow holds, on any runner, it adds nothing and exits non-zero with a line that names that task, its workflow, step and runner; `--alongside` adds it anyway. It checks the text as given, before the `pre` script; the daemon checks what the script leaves. Runs the `pre` script of `triggers/cli.toml` first, if it has one. Inside a run, the daemon adds it, reads the run from the process tree, and runs the script on a thread of its own. Off Linux, where the daemon cannot read the process, it refuses an add from inside a run. In the pane of an abbot's wake, it starts the abbot's worker, labelled `abbot=<id>`.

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
| `--alongside` | Starts the task though another workflow's active task holds its issue |

See [Abbots: Wakes](abbots.md#wakes) and [`priory request` and `priory add`](../intake/cli.md).

### `priory request`

- `priory request [DIR] --workflow <name> --key <key> [--band <band>] [--lane <lane>] [--repo <owner/name>] [--intervention plan|hands-off] [--auto-answer high|medium] [--relates KIND:TASK]... [--label KEY=VALUE]... [--issue <ID>] [--again] [--alongside] [--stack-on <task>] [--hold <reason> [CONDITION]...] <text>`

Asks for a task with a key of your own, and every field as a flag. A second request with the same key, or about the same tracker issue, reaches the same task. A request about an issue whose active task of the same workflow has another key joins that task, even while another workflow's task holds the issue. Otherwise, a request about an issue that an active task of another workflow holds, on any runner, publishes nothing and exits non-zero. It checks the request as given, before the `pre` script, and reads the state file only when it is there and current. The refusal reads like `priory request: linear:ENG-7 is held by task 4 (cli:groom-7) of workflow groom, at step groom, on runner server, so nothing was requested; pass --alongside to start the implement task too`.

`--alongside` starts the task anyway. A hold whose `--merge` names a repository that the state file says the intake cannot read is still requested, with a warning such as `priory request: warning: the intake on server cannot read owner/repo since 2026-12-24T10:00:00Z: <error>; its merge cannot release the hold`.

A second request with the key and text of an earlier one starts nothing, and `--again` sends it anew. Runs the `pre` script of `triggers/cli.toml` first, if it has one. Inside a run, on a Postgres log whose `url_env` the run lacks, the daemon checks and publishes the request for the run's task, on the daemon's own factory only. Outside a run, with that variable unset, it fails with `[log] backend = "postgres" reads its connection string from $PRIORY_LOG_URL, which is not set`.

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
| `--again` | Sends the request anew, though an earlier one had its key and text |
| `--alongside` | Starts the task though another workflow's active task holds its issue |
| `--hold <reason>` | Holds the task until its conditions are met |
| `--stack-on <task>` | Starts from that task's branch once it waits on its open pull request; an id or cli:KEY |

See [`priory request` and `priory add`](../intake/cli.md) and [Runs: Requesting a task from a run](../daemon/runs.md#requesting-a-task-from-a-run).

### `priory batch`

- `priory batch add [DIR] ISSUE... [--repo <owner/name>] [--entries <workflow>] [--band <band>] [--lane <lane>]`
- `priory batch show [BATCH] [--json]`
- `priory batch edit BATCH --expected REVISION (--drop ENTRY [--with-successors] | --move ENTRY (--top | --before OTHER | --after OTHER) | --moment ENTRY OTHER MOMENT)`

`priory batch add [DIR] ISSUE... [--repo <owner/name>] [--entries <workflow>] [--band <band>] [--lane <lane>]`: hands several issues to a planning task that orders them under one ask.

`priory batch show [BATCH] [--json]`: prints each batch, or one batch with its entries.

`priory batch edit BATCH --expected REVISION (--drop ENTRY [--with-successors] | --move ENTRY (--top | --before OTHER | --after OTHER) | --moment ENTRY OTHER MOMENT)`: drops or moves an entry of a plan, or changes when an entry starts, before the go.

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
- `priory runbook add [DIR] RUNBOOK --title TEXT [--kind KIND] [--env TAG] [--command TEXT] [--top | --after STEP] [--by NAME]`
- `priory runbook edit [DIR] RUNBOOK STEP [--title TEXT] [--kind KIND] [--env TAG] [--command TEXT] [--by NAME]`
- `priory runbook remove [DIR] RUNBOOK STEP [--by NAME]`
- `priory runbook move [DIR] RUNBOOK STEP (--top | --before OTHER | --after OTHER) [--by NAME]`
- `priory runbook gate [DIR] RUNBOOK STEP --after OTHER [--merge | --remove] [--by NAME]`
- `priory runbook done [DIR] RUNBOOK STEP [--version VERSION | --undo] [--by NAME]`
- `priory runbook note [DIR] RUNBOOK (TEXT | --remove NOTE) [--by NAME]`

`priory runbook show RUNBOOK [--json]`: prints a runbook, one row per step in order: its number, id, kind, environment, status, title and the steps it waits on. `RUNBOOK` is a batch key, such as `batch:2026-11-21-1`, a batch id here, or a runbook that belongs to no batch, as `runbook:invoice-review` or `invoice-review`. A closed standalone runbook still shows, and without `--json` a line on stderr says when it closed, by whom and why. On a machine that does not hold the batch, it lists only the operational steps. When this machine holds batches and none has that key, it also warns that the key matches no batch here: `priory batch show` lists the batches. `--json` prints the runbook as `/api/runbooks` shows it, with its notes.

`priory runbook new [DIR] --title TEXT [--key SLUG] [--issue KEY] [--repo OWNER/NAME] [--by NAME] [LINE...]`: opens a runbook that belongs to no batch and prints its key, such as `runbook:invoice-review`. Its first steps come from each `LINE`, or, with no `LINE` and stdin not a terminal, from the lines on stdin, read only for a new key. It waits until stdin ends, so a script or a `while read` loop that runs it with no list gives it `</dev/null`. A blank line makes no step. A line that starts with a pull request makes a `pull_request` step, with the rest of the line as its title: `https://github.com/owner/name/pull/12`, `owner/name#12`, or `#12` in the repository `--repo` names. A line that starts with `$ ` makes a `command` step whose command and title are the rest. Any other line makes a `command` step titled with it. A line that names a pull request again, `#12` without `--repo`, a title over 200 bytes or a list of more than 500 steps is refused, and the error names the line. `DIR` is a folder with a `factory.toml`; any other first word is a line. The slug comes from `--key`, or else from the title, with `-2`, `-3` and on when it is taken here. A slug is lowercase letters, digits and hyphens, starts with a letter, and is at most 64 bytes. `--issue` names the issue it works on, such as `linear:ENG-412`. A key this machine knows that is open takes the new title, and one that is closed reopens with its steps; either refuses lines, since `priory runbook add` adds a step. Any other key opens a new runbook. It prints the key before the daemon folds the open, so it cannot say whether the open held: when two `new` pick one key before either folds, the later one is `refused` on the log, its runbook is not opened, and `priory runbook show KEY` shows the first one's title and issue. A run cannot use it: it is a person verb, as `close` is.

`priory runbook close [DIR] RUNBOOK [--reason TEXT] [--by NAME]`: closes a runbook that belongs to no batch. It leaves `/api/runbooks`, and every write to it but `new` is refused. A batch's runbook ends with its batch. A run cannot use it: it is a person verb.

`priory runbook add [DIR] RUNBOOK --title TEXT [--kind KIND] [--env TAG] [--command TEXT] [--top | --after STEP] [--by NAME]`: adds an operational step, last unless `--top` or `--after` says otherwise, and prints its id, such as `s3f9a1c`. The id comes from the message's own id, so two adds never share one. `KIND` is `command` (the default), `apply`, `migration`, `flag`, `deploy` or `watch`.

`priory runbook edit [DIR] RUNBOOK STEP [--title TEXT] [--kind KIND] [--env TAG] [--command TEXT] [--by NAME]`: changes the fields it names of an operational step, which keeps its place. `--env ''` or `--command ''` clears that field.

`priory runbook remove [DIR] RUNBOOK STEP [--by NAME]`: removes an operational step and its gates.

`priory runbook move [DIR] RUNBOOK STEP (--top | --before OTHER | --after OTHER) [--by NAME]`: moves a step of either kind. Each runner places the one move in the order it holds, so a move made at the same time elsewhere keeps its place too.

`priory runbook gate [DIR] RUNBOOK STEP --after OTHER [--merge | --remove] [--by NAME]`: makes `STEP` wait on `OTHER`, at its start, or at its merge with `--merge`. `--remove` removes the gate. A gate that closes a loop is refused.

`priory runbook done [DIR] RUNBOOK STEP [--version VERSION | --undo] [--by NAME]`: marks an operational step done, with the version a deploy shipped. `--undo` unmarks a step marked done by mistake, so it is to do again.

`priory runbook note [DIR] RUNBOOK (TEXT | --remove NOTE) [--by NAME]`: writes a note under the steps and prints its id, such as `n7c20e4`, or removes one.

Each write but `show` is checked against this machine's state, then published on the log as a `priory.runbook.*` message, and every runner applies it as it reads the log. `--by` names who wrote it, `$USER` by default. A stack step's id is its bottom entry's, such as `e1`: it can move and take gates, but not be edited, removed or marked done, since its pull requests say when it is done.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints JSON |
| `--title TEXT` | The step's or the new runbook's title |
| `--key SLUG` | The new runbook's slug; by default it comes from the title |
| `--issue KEY` | The issue the new runbook works on, such as linear:ENG-412 |
| `--repo OWNER/NAME` | The repository that #12 means in the new runbook's lines |
| `--reason TEXT` | Why the runbook closes |
| `--kind KIND` | Command (the default), apply, migration, flag, deploy or watch |
| `--env TAG` | Where it runs, such as prod, infra or logs |
| `--command TEXT` | The command a person or agent runs |
| `--top` | First |
| `--before OTHER` | Before another step |
| `--after OTHER` | After another step; for gate, the step it waits on |
| `--merge` | Holds the step's merge, not its start |
| `--remove` | Removes the gate or note |
| `--version VERSION` | The version a deploy shipped |
| `--undo` | Unmarks a step marked done by mistake |
| `--by NAME` | Who writes it, $USER by default |

See [`serve` endpoints: Runbooks](serve.md#runbooks) and [Events: Runbooks](events.md#runbooks).

### `priory adopt`

- `priory adopt [DIR] TRIGGER [PR...]`

Parks a task on each open pull request of a comment or review trigger's `author` that no task owns in any state and whose head branch no active task owns, or on the ones named as `42`, `owner/name#42` or a URL. Prints `adopted <key>` or `<key>: task N owns it` per pull request.

See [How to adopt open pull requests](../adopting-pull-requests.md).

### `priory trigger`

- `priory trigger try [DIR] NAME`

Polls GitHub trigger `NAME`'s repository once, as the intake would, and publishes a trial copy of the oldest new event the trigger matches, then a task request with `staged` set. It prints `requested <key>, staged`, or `no new event matched trigger NAME`. It moves no stream position, so the intake still publishes that event for every trigger. It refuses a trigger of another source, or a review request trigger. A running daemon runs the task.

See [Tools: Staged tasks](../daemon/tools.md#staged-tasks).

### `priory pause`

- `priory pause [REASON] [--until TIME | --for DURATION]`

Stops new, revived, released and reopened tasks from starting, until `priory unpause` or the pause's end. With `--until` or `--for`, the pause also ends by itself. `TIME` is the next `HH:MM` on this machine's clock or an RFC 3339 instant, and `DURATION` a span such as `2h`. The end must be in the future and at most 7 days away, and `pause` refuses both flags together.

| Flag | Meaning |
| ---- | ------- |
| `--until TIME` | Ends the pause by itself at TIME: the next HH:MM on this machine's clock, or an RFC 3339 instant, at most 7 days away |
| `--for DURATION` | Ends the pause by itself after DURATION, such as 2h, at most 7 days |

See [Desk: Pause](../daemon/desk.md#pause).

### `priory budget`

- `priory budget [DIR] [--json]`
- `priory budget set [DIR] PERCENT [--window five_hour|seven_day]`

`priory budget [DIR] [--json]`: prints one line per usage cap: its reading, today's ceiling, whether new runs wait, and which source took the reading and when, such as `seven_day: 41% used of today's ceiling of 40%; new runs wait; read by a run at Thu 21:50`. With no fresh reading, a cap with `stale = "start"` says why new runs start, such as `new runs start, since stale = "start" counts the last reading, 64%, which is below the ceiling`. It adds a reset the probe saw, such as `a reset was seen at Thu 21:48, from 64% to 0%`, each reading that waits for a probe, or their count and range when several wait, such as `9 numbers from 3% to 53% wait for a probe`, and a failing probe, such as `the probe fails since Thu 21:52: it gave no rate_limit_event (exit status: 1)`. `--json` prints each cap as an object, with the fields of `/api/queue`'s `usage_caps`. It fails for a factory with no usage cap.

`priory budget set [DIR] PERCENT [--window five_hour|seven_day]`: sets today's ceiling of the window's usage cap, `seven_day` without `--window`, until the next budget day starts at the cap's `day_starts`. Then the cap's own `ceiling` applies again. `PERCENT` is 1 to 100. It works while the daemon is stopped, and the daemon reads it at its next admission pass, so held tasks start with no other command. A budget hold and `priory pause` are apart: neither lifts the other.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints each cap as JSON, with its numbers |
| `--window five_hour\|seven_day` | The cap whose ceiling budget set sets; seven_day when unset |

See [`factory.toml`: \[caps.usage.&lt;window>\]](factory.md#capsusagewindow), [`serve` endpoints: Queue](serve.md#queue), [Desk: Pause](../daemon/desk.md#pause) and [Spend caps: Usage caps](../daemon/spend.md#usage-caps).

### `priory unpause`

- `priory unpause`

Lets the tasks that `priory pause` stopped start again.

See [Desk: Pause](../daemon/desk.md#pause).

### `priory autopilot`

- `priory autopilot on [DIR] [--until TIME | --for DURATION] [--level high|medium] [--lane LANE]...`
- `priory autopilot off [DIR]`
- `priory autopilot [status [--json]]`
- `priory autopilot report [WINDOW] [--json]`

`priory autopilot on [DIR] [--until TIME | --for DURATION] [--level high|medium] [--lane LANE]...`: lets the daemon answer eligible asks with their recommendation until it ends by itself. `TIME` is the next `HH:MM` in `[autopilot] timezone`, or an RFC 3339 instant. Without an end, it ends at the next 08:00. The longest is 7 days, and the default level is `high`. `LANE` reads `<team>/<theme>`, and a task, done or not, a trigger or `lanes.toml` uses it: a rule, a `[lane]` table, or the fallback for any team. Any other is refused. It is refused too when an `off` was made after it, or the stored `off` is later than this machine's clock. On a view-only machine, a failed publish changes nothing there.

`priory autopilot off [DIR]`: ends it here first, whatever the daemon, the factory or the log do. It then tells the other runners, and exits nonzero when it cannot: the factory does not load, this machine has no role in it, or a view-only machine's publish fails.

`priory autopilot [status [--json]]`: prints whether it is on, until when, and its counts.

`priory autopilot report [WINDOW] [--json]`: prints what a window, the latest by default, answered and left, why, and how to reverse each answer.

| Flag | Meaning |
| ---- | ------- |
| `--until TIME` | Ends at the next HH:MM, or an RFC 3339 instant |
| `--for DURATION` | Ends after DURATION |
| `--level high\|medium` | The lowest confidence it answers, high by default |
| `--lane LANE` | Answers only this lane's asks; repeatable |
| `--json` | Prints JSON |

See [`factory.toml`: \[autopilot\]](factory.md#autopilot) and [Asks, waits and checks: Autopilot](../daemon/waits.md#autopilot).

### `priory move`

- `priory move TASK [--band <band>] [--top | --before TASK | --after TASK] [--expected REVISION]`
- `priory move --lane LANE [--band <band>] [--top] [--expected REVISION]`

`priory move TASK [--band <band>] [--top | --before TASK | --after TASK] [--expected REVISION]`: moves a task to another band or place in the queue.

`priory move --lane LANE [--band <band>] [--top] [--expected REVISION]`: moves every `queued` or `ready` task of a lane in one change. A running task is left as it is. `priory hold --lane` and `priory release --lane` hold and release a lane's tasks the same way.

| Flag | Meaning |
| ---- | ------- |
| `--lane LANE` | Moves every queued task of the lane, in order |
| `--band <band>` | The band to move it to |
| `--top` | To the top of its band |
| `--before TASK` | Before another task |
| `--after TASK` | After another task |
| `--expected REVISION` | Refuses the move once the state's revision differs |

See [Runs: A lane's tasks at once](../daemon/runs.md#a-lanes-tasks-at-once).

### `priory hold`

- `priory hold TASK --reason TEXT [--until TIME] [--after TASK-OR-ISSUE]... [--after-merge TASK]... [--merge PR]... [--if-closed release|drop|ask] [--blockers] [--deployed REF --environment ENV [--then DELAY] [--give-up-days N]] [--now] [--expected REVISION]`
- `priory hold --lane LANE --reason TEXT [--until TIME] [--expected REVISION]`

Holds a task back until a time, another task's end, the merge of another task's pull requests, a merge, its last open blocker or a deploy. `--deployed` takes `owner/name@<sha>` or `owner/name#<number>`, and `--then` takes `30m`, `24h`, `2d` or `full_utc_day`. A running task is held at the end of its turn, or at once with `--now`.

`priory hold --lane LANE --reason TEXT [--until TIME] [--expected REVISION]`: holds every `queued` or `ready` task of a lane in one change. A running task is left as it is.

| Flag | Meaning |
| ---- | ------- |
| `--lane LANE` | Holds every queued task of the lane, and no running one |
| `--reason TEXT` | Why, shown on the desk |
| `--until TIME` | Until a time |
| `--after TASK-OR-ISSUE` | Until that task or issue ends; repeatable |
| `--after-merge TASK` | Until that task's pull requests merge, or it ends with none; repeatable |
| `--merge PR` | Until that pull request merges; repeatable |
| `--if-closed release\|drop\|ask` | What to do when a pull request closes unmerged |
| `--blockers` | Until the task's last open blocker closes |
| `--deployed REF` | Until owner/name@&lt;sha> or owner/name#&lt;number> is live in `--environment` |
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

Lets a held task go, or keeps a running task from being held after its turn. While priory is paused, a released task waits for the pause to end, at `priory unpause` or at its `--until` or `--for` end.

`priory release --lane LANE [--expected REVISION]`: releases every task that `hold --lane` held, in one change. A task held another way stays held.

With `RUNNER:KEY`, it sends the release to another runner's task, as `priory resume` describes.

| Flag | Meaning |
| ---- | ------- |
| `--lane LANE` | Lets go every task of the lane that hold `--lane` held; other holds stay |
| `--expected REVISION` | Refuses it once the state's revision differs |
| `--step STEP` | Revives from this step |
| `--generation N` | Refuses it once the task's generation differs |

See [Runs: A lane's tasks at once](../daemon/runs.md#a-lanes-tasks-at-once) and [Several runners: Acting on another runner's task](../daemon/runners.md#acting-on-another-runners-task).

### `priory resume`

- `priory resume TASK`
- `priory (resume | cancel | release | revive [--step STEP]) [--generation N] [DIR] RUNNER:KEY`

`priory resume TASK`: resumes a blocked task.

`priory (resume | cancel | release | revive [--step STEP]) [--generation N] [DIR] RUNNER:KEY`: sends the action to another runner's task. It waits up to 15 seconds for that runner's outcome, and fails with its reason when it refuses. It answers at once when that runner is not alive. For this runner's task, `--generation N` fails with `task <n> is at generation <now>, not <N>` when the task moved on.

| Flag | Meaning |
| ---- | ------- |
| `--step STEP` | Revives from this step |
| `--generation N` | Refuses it once the task's generation differs |

See [Desk: Resume](../daemon/desk.md#resume), [Several runners: Acting on another runner's task](../daemon/runners.md#acting-on-another-runners-task) and [Several runners: Saying to a task by its key](../daemon/runners.md#saying-to-a-task-by-its-key).

### `priory cancel`

- `priory (resume | cancel | release | revive [--step STEP]) [--generation N] [DIR] RUNNER:KEY`
- `priory cancel TASK [--expected REVISION]`
- `priory cancel [DIR] KEY`

`priory cancel TASK [--expected REVISION]`: drops an active task and ends its run.

`priory cancel [DIR] KEY`: drops the requests of a key that no runner claimed. A key that waits here wins over `RUNNER:KEY`, when a runner is named like the key's first part.

With `RUNNER:KEY`, it sends the cancel to another runner's task, as `priory resume` describes.

| Flag | Meaning |
| ---- | ------- |
| `--expected REVISION` | Refuses it once the state's revision differs |
| `--step STEP` | Revives from this step |
| `--generation N` | Refuses it once the task's generation differs |

See [Several runners: Placing tasks with filters](../daemon/runners.md#placing-tasks-with-filters) and [Several runners: Acting on another runner's task](../daemon/runners.md#acting-on-another-runners-task).

### `priory revive`

- `priory (resume | cancel | release | revive [--step STEP]) [--generation N] [DIR] RUNNER:KEY`
- `priory revive TASK [--step STEP]`

Restarts a failed or dropped task as a new generation. While priory is paused, the task waits for the pause to end, and the reply names that end when the pause has one.

With `RUNNER:KEY`, it sends the revive to another runner's task, as `priory resume` describes.

| Flag | Meaning |
| ---- | ------- |
| `--step STEP` | Starts from this step |
| `--generation N` | Refuses it once the task's generation differs |

See [Desk: Revive](../daemon/desk.md#revive) and [Several runners: Acting on another runner's task](../daemon/runners.md#acting-on-another-runners-task).

### `priory say`

- `priory say [--generation N] TASK TEXT`
- `priory say [--generation N] [DIR] (KEY | RUNNER:KEY) TEXT`

Sends a task's agent a message, and wakes it if it sleeps. It reopens a done task whose pull request is open, and refuses any other ended task. A TEXT it accepts reaches the current run, or the first prompt of the task's next generation. A task that has not started keeps it for its first run.

`priory say [--generation N] [DIR] (KEY | RUNNER:KEY) TEXT`: sends the say to another runner's task, as `priory resume` describes. It also takes a task's `KEY` alone, on whichever runner holds it, and a key wins over `RUNNER:KEY`.

| Flag | Meaning |
| ---- | ------- |
| `--generation N` | Refuses it once the task's generation differs |

See [Desk: Say](../daemon/desk.md#say) and [Several runners: Saying to a task by its key](../daemon/runners.md#saying-to-a-task-by-its-key).

### `priory unsay`

- `priory unsay TASK PROMPT`

Takes back the say `PROMPT` that the task keeps for its next run, as `priory say` and `priory task TASK --json` number it, before that run reads it.

See [Desk: Say](../daemon/desk.md#say).

### `priory claim`

- `priory claim [DIR] KEY [--for DURATION] [--by NAME]`
- `priory claim --release [DIR] KEY`

`priory claim [DIR] KEY [--for DURATION] [--by NAME]`: holds a task key for a person on every runner, through the log. While the claim holds, keep-busy passes over the key, and a task of it that has not started waits with the reason `a person holds KEY until <time>`. `DURATION` is a span such as `2h` or `1d`, 4 hours by default and at most 7 days. `NAME` is who holds it, `$USER` by default. Claiming the key again renews it, and the claim lapses at its time. A claim never stops a task that started: the reply names each one and the `priory cancel` line that stops it. `priory tasks` lists each claim with the state `claimed`, and the desk lists it.

`priory claim --release [DIR] KEY`: releases the claim before its time.

| Flag | Meaning |
| ---- | ------- |
| `--for DURATION` | How long it holds, 4h by default, at most 7d |
| `--by NAME` | Who holds it, $USER by default |
| `--release` | Lets go of the key |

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

`priory tasks [--all] [--lane <lane>] [--grade red|yellow|green] [--label KEY=VALUE]... [--json]`: lists tasks in start order. A task parked by `priory adopt` shows only with `--all`. It prints each task: id, key, workflow, step, state, band, lane, reason, position, generation, the retirement time of a retired task, grade and the grade's reason. In a factory of several runners, three more follow: runner, hold and when that runner was last alive. The position is the task's queue place, from 1, when it is `queued` or `ready`. `--lane L` prints only the tasks in lane `L`. `--label KEY=VALUE` prints only the tasks that carry that label, another runner's tasks included unless `--lane` or `--grade` is given. Repeated, it prints the tasks that carry every one, so `priory tasks --label focus=2026-12-04` lists the day's focus. `priory tasks --json` prints every task, where `/api/tasks` leaves out the tasks that ended more than a week ago.

`priory tasks --graph [TASK] [--mermaid]`: draws how tasks relate, as a tree or a Mermaid flowchart.

| Flag | Meaning |
| ---- | ------- |
| `--all` | Includes parked tasks |
| `--lane <lane>` | Only this lane's tasks |
| `--grade red\|yellow\|green` | Only tasks with this grade |
| `--label KEY=VALUE` | Only tasks that carry this label; repeat for all |
| `--json` | Prints JSON |
| `--graph` | Draws the relations, of TASK or of every task |
| `--mermaid` | Draws them as a Mermaid flowchart |

See [Sweep: Retiring asleep tasks](../daemon/sweep.md#retiring-asleep-tasks), [Keep busy: Focus](../design/keep-busy.md#focus) and [Relations](../daemon/relations.md).

### `priory task`

- `priory task TASK [--json]`

`TASK` is a task's number, its key, or `RUNNER:KEY`. `RUNNER:KEY` reads as its key's current owner once another runner claimed it. A task another runner owns prints what the log knows of it: its owner and `last_seen`, workflow, step, state, hold and hold reason, and the runner to run `priory task KEY` on for its events and runs. With `--json`, it prints the task as `/api/tasks/<runner>:<key>` serves it. A task of this machine prints one task with the events routed to it, after a line for each time the daemon stopped its kept process and why. `--json` adds its brief, plan, pull request, runs, asks, consults and debates, with each debate's positions as they arrive.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Adds its brief, plan, pull request, runs, asks and consults |

See [Sessions: When a kept process stops](../daemon/sessions.md#when-a-kept-process-stops), [Messages and routing: The task's inbox](../daemon/routing.md#the-tasks-inbox) and [`serve` endpoints: Task in detail](serve.md#task-in-detail).

### `priory queue`

- `priory queue [DIR] [--json]`

Prints the waiting tasks in start order, then the held ones: position, position in the band, id, key, workflow, step, state, band, the band `[queue] age` moved it up to or `-`, lane and reason. When a task is asleep, a blank line and an `asleep` table follow: id, key, since when it sleeps, and what each open wait waits on and since when, or `an ask`. `priory queue DIR` reads the factory in `DIR` too, so its up next includes schedule firings. After a blank line, it prints one line for each lane with a `max_running`, such as `lane OSS/priory: 2 of 2 running; max_running 2 mon-fri 08:00-18:00, no cap outside`. Outside the window, the line reads `3 running, no cap now` or `3 of 6 running`.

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

`priory pools [DIR] [--json]`: prints each pool's items in pick order, with each item's zone and why the picker passes over it, then `green: picked as green whoever set its label` when `[zones.green]` has `trust = "any"`, then the item it takes next. `--json` adds `picked_as`, the zone a green item is picked in once the picker read who set it, `green`, the `[zones.green]` `trust` or null, and per pool `off` and `down`, the reason the picker skips it while the intake fails to poll its source for longer than `[intake] alarm_after`, or null.

`priory pools skip KEY [--until TIME]`: keeps the item of `KEY` out of the local runner's walk, for good or until `TIME`, an RFC 3339 time. A second skip replaces the time.

`priory pools unskip KEY`: lets the local runner's picker take the item of `KEY` again after a person skipped it or dropped its task.

`priory pools off NAME [DIR]` and `priory pools on NAME [DIR]`: stop and restart the picker's walk of pool `NAME` on the local runner. The pool keeps filling while it is off. Both fail for a name `keep-busy.toml` lacks, and for a pool another runner picks: run them on that runner. On a shared pool they act on the local runner only, and the other runners keep picking it.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints JSON |
| `--until TIME` | Skip: until this RFC 3339 time |

See [Runs: Keep busy](../daemon/runs.md#keep-busy).

### `priory runners`

- `priory runners [DIR] [--json]`

Prints one row per runner file: when this machine last read its alive message, the features its build names, its room and what it cannot start. The room comes from its newest want, with the want's age. Ages count from log time, the newest alive message this machine read, while its daemon runs and reaches the log, and from now while the daemon is stopped or cut off from the log. A runner whose want is 3 minutes old or older shows `no room: its want is 4m old`, and one with no want `no room: no want`. On a view-only machine and in a factory of one runner, every room shows as `unknown`, since that machine keeps no wants. `--json` gives `unknown`, its reason or null, and each runner `alive`, `alive_age_seconds`, `features`, `room`, true only for a live want and null when unknown, and `want` with `age_seconds`, `live`, `room`, `full` and `clones`, or null.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints JSON |

See [Several runners: Room on the log](../daemon/runners.md#room-on-the-log).

<a id="listings-of-the-state"></a> <a id="columns"></a>

### `priory inbox`

- `priory inbox [--unrouted] [--since SEQ] [--json]`
- `priory inbox read SEQ`

`priory inbox [--unrouted] [--since SEQ] [--json]`: prints the inbox, or the events that reached no task. It prints each entry, oldest first: seq, type, subject, task, outcome and line.

`priory inbox read SEQ`: marks a report line read, so it leaves the desk. On a runner of several, a note of its own leaves the desks of view-only machines too. On a view-only machine, the read goes through its daemon, and another runner's note leaves that runner's desk and every other view-only machine's.

| Flag | Meaning |
| ---- | ------- |
| `--unrouted` | Only the events that reached no task |
| `--since SEQ` | Only the lines after SEQ |
| `--json` | Prints JSON |

See [Messages and routing: Events that reach no task](../daemon/routing.md#events-that-reach-no-task).

### `priory post`

- `priory post [--title TITLE] SOURCE LINE`

Stores one report line on the inbox for a person to read. The desk row shows `TITLE`, one line of at most 80 characters, or the line's first sentence without one, cut at a word. Only Priory itself posts as `autopilot`, `cli`, `factory`, `github`, `intake`, `keep-busy`, `linear`, `notify`, `priory`, `schedule`, `slack`, `stall` or `upgrade`, so the command refuses those sources. `SOURCE` is 1 to 32 lowercase letters, digits or hyphens, and `LINE` is one line of at most 4,000 characters: a longer one is refused. It prints the line's inbox seq.

| Flag | Meaning |
| ---- | ------- |
| `--title TITLE` | The line's title, one line of at most 80 characters |

See [Desk: Reports](../daemon/desk.md#reports).

### `priory attach`

- `priory attach (TASK | --run RUN) [--read-only] [--print]`
- `priory attach TASK --read-only --follow [--print]`

`priory attach (TASK | --run RUN) [--read-only] [--print]`: attaches your terminal to a task's agent, or prints the command that would. It wakes an asleep task first. With `--read-only`, it fails on an asleep task and names the command that wakes it. On a kept run, it attaches only with `--read-only`, and wakes nothing. Only a person runs it without `--read-only`: the guard refuses it in a run's shell, and the daemon records no attach from a run's process.

`priory attach TASK --read-only --follow [--print]`: attaches read-only to each of the task's runs in turn, and prints what the task waits on between them. It exits 0 when the task ends or when you detach. It needs `--read-only`, and takes no `--run`.

| Flag | Meaning |
| ---- | ------- |
| `--run RUN` | Attaches to this run instead of the task's latest |
| `--read-only` | Watches without typing, and wakes nothing |
| `--follow` | Waits for the next run between runs, and exits when the task ends |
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

Records a person's visit to the desk, which each task's changed mark counts from, or with `--task` to one task, which clears its changed mark. An `--at` no later than the stored visit changes nothing, and one later than now counts as now. Without `--task` it feeds Since you looked. It counts as a look with a person behind it, which moves History's line.

| Flag | Meaning |
| ---- | ------- |
| `--person NAME` | Whose visit |
| `--at TIME` | When, instead of now |
| `--task ID` | Records a visit to this task only |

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

Records that `NAME`, `me` by default, saw a desk alarm or warning, without resolving it. `ID` is the id the desk lists. It refuses an item the desk does not list, a caution or an info item, and another runner's ask. An acknowledged item sorts after the unacknowledged items of its priority.

| Flag | Meaning |
| ---- | ------- |
| `--person NAME` | Who saw it, me by default |

See [Desk: Acknowledge](../daemon/desk.md#acknowledge).

### `priory quiet`

- `priory quiet --for DURATION`
- `priory quiet --off`

Sends no notification and no repeat for `DURATION`, such as `1h`, at most 7 days, and acknowledges nothing. Each unacknowledged alarm notifies again once when it ends. A second quiet replaces the end. `priory quiet --off` ends it now. Only a person runs it: it refuses inside a run. It refuses any other argument.

| Flag | Meaning |
| ---- | ------- |
| `--for DURATION` | How long it lasts, such as 1h, at most 7 days |
| `--off` | Ends the quiet now |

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

Answers an ask with one of its options or free text. `--run` confirms an answer that runs the ask's command. Each `--comment` stores a comment on lines `N` or `N-M` of a part of the plan the ask shows, such as `--comment .priory/plan.md:14-15 'Why a new table?'`, or of the result's summary with `summary:N`. The comments ride the answer, and a comment on lines the plan lacks refuses the whole answer. An option matches with case and surrounding spaces ignored. Text that is no option is a written answer: a human step's ask and a `plan` task's approval send it back to a model step, and a score gate's ask sends each task it holds back to its gated step. `RUNNER:ASK` answers another runner's ask. Without a revision (`--revision N` or `--expected N`), it says the ask needs the one `priory asks` prints, and exits 2. While this machine holds the ask open, the error ends with the command to run, the current revision filled in: `; run: priory answer --revision 1 smoke.1 ok`. It shows no plan. The daemon refuses it, as every person's write, from a run's process.

| Flag | Meaning |
| ---- | ------- |
| `--revision N` | The ask's revision that priory asks prints |
| `--expected N` | The same as `--revision` |
| `--run` | Confirms an answer that runs the ask's command |
| `--comment FILE:LINES TEXT` | Comments on lines N or N-M of a plan part, such as .priory/plan.md, or summary; repeatable |

See [Delivering outside answers: Comments on a plan](../daemon/asks.md#comments-on-a-plan), [Asks, waits and checks: Asks and answers](../daemon/waits.md#asks-and-answers), [MCP tools: Commands an answer runs](tools.md#commands-an-answer-runs), [Several runners: Answering another runner's ask](../daemon/runners.md#answering-another-runners-ask), [Delivering outside answers: The plan an ask approves](../daemon/asks.md#the-plan-an-ask-approves) and [Tools: Who calls a person's tool](../daemon/tools.md#who-calls-a-persons-tool).

### `priory dismiss`

- `priory dismiss [--revision N | --expected N] [DIR] [RUNNER:]ASK`

Closes an ask with no answer. `RUNNER:ASK` needs a revision too, and exits 2 without it, as `answer` does, with the command to run when this machine's mirror holds the ask open. The daemon refuses it from a run's process, as it refuses `answer`.

| Flag | Meaning |
| ---- | ------- |
| `--revision N` | The ask's revision that priory asks prints |
| `--expected N` | The same as `--revision` |

### `priory handover`

- `priory handover [--revision N] ASK [--person NAME]`

Hands this machine's open ask to the lead its task's trigger names, which answers it in the person's place, as under `hands-off`. You can still answer first. `--person NAME` names who handed it over, `me` by default. It refuses an ask that the `hands-off` rules keep for a person, naming the rule, such as a review ask or an ask that recommends `I closed #8`.

| Flag | Meaning |
| ---- | ------- |
| `--revision N` | The ask's revision that priory asks prints |
| `--person NAME` | Who handed it over, me by default |

See [Tools: Hand an ask to the lead](../daemon/tools.md#hand-an-ask-to-the-lead).

### `priory overturn`

- `priory overturn ASK TEXT`

Says the auto answer to this machine's ask `ASK` was wrong. It appends `factory.ask.overturned` to the trace and sends `TEXT` to the ask's task as `priory say` does. The stored answer stays. It refuses an open ask, an ask anyone but `auto` answered, and an ask already overturned.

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

Asks the investigator `AGENT` one question, waits for its report, and prints it. It exits 0 with the report, and 1 with the line that says why no report came. The investigator works in an empty folder of its own. Its task takes `--repo`, else `triggers/cli.toml`'s `repo`, when one is set, and gets that repository's secrets. Any agent with `investigator = true` answers a person, and `[consult] deadline` and `cap` bound it. It exits 2 in a run's shell: where `PRIORY_SESSION` is set, under a process that sets it, or inside the agents slice, whatever its arguments. It reads the real `/proc`, so `PRIORY_PROC` or `PRIORY_SLICE` cannot hide a run. `--help` or `-h` prints its help, as `priory help consult` does, and exits 0 outside a run. A run consults with its `consult` tool, and the `priory-outside` guard denies the command to it.

| Flag | Meaning |
| ---- | ------- |
| `--repo OWNER/NAME` | The repository whose secrets the investigator gets; triggers/cli.toml's repo when unset |

See [Tools: A consult from a person](../daemon/tools.md#a-consult-from-a-person).

### `priory memories`

- `priory memories [DIR] [--all] [--json]`
- `priory memories (accept | drop) [DIR] CANDIDATE`

`priory memories [DIR] [--all] [--json]`: lists the memories agents saved that wait for a person.

`priory memories (accept | drop) [DIR] CANDIDATE`: accepts or drops one. `drop` of an accepted one retires it.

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

`priory patterns [--all] [--json]`: lists the failure patterns on the desk, or every one with `--all`.

`priory patterns find [DIR] [--since <instant-or-duration>]`: groups the window's failed, blocked, repaired and marked-wrong tasks into patterns.

`priory patterns show ID [--json]`: shows one pattern with its tasks.

`priory patterns (close | dismiss) [DIR] ID`: closes a pattern as fixed, or dismisses it as no pattern.

`priory patterns capture [DIR] ID --into FOLDER`: captures each of the pattern's tasks as a benchmark case.

| Flag | Meaning |
| ---- | ------- |
| `--all` | Includes closed and dismissed patterns |
| `--json` | Prints JSON |
| `--since <instant-or-duration>` | The window to search |
| `--into FOLDER` | Where to write the cases |

See [Failure patterns](../daemon/patterns.md).

### `priory label`

- `priory label [DIR] TASK wrong (--evidence URL [--happened DATE] | --clear)`

Marks a task's work wrong for the risk report, or withdraws the mark.

| Flag | Meaning |
| ---- | ------- |
| `--evidence URL` | What shows it was wrong |
| `--happened DATE` | When it went wrong |
| `--clear` | Withdraws the mark |

See [Marks](label.md).

### `priory runs`

- `priory runs [--json]`

Prints every run: id, task, step, tmux session, harness session (a Codex run's thread), started, ended, how it ended, the hash and kit commit of the factory's skills, instructions and memories it got, the commit of the memories repository it got, and the sandbox its agent started in, or `-`.

`priory runs --json` prints every run as `/api/runs?all=1` serves it, with its task, outcome, model, tokens and `usage`. `usage` holds what the run used: `cpu_usec`, `user_usec` and `system_usec` (CPU time in microseconds), `memory_peak`, `io_read`, `io_write` and `disk` (bytes). A value Priory did not measure is `null`, never 0: a run outside a scope has `null` for all but `disk`. `priory task TASK --json` shows the same `usage` on each of its runs, and the task's own `usage`: CPU and IO summed over its runs, the highest `memory_peak`, and the `disk` of its last run that measured one.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints JSON |

See [Skills, instructions and memories: What a run records](../daemon/skills.md#what-a-run-records), [Sandboxes](../daemon/sandboxes.md) and [Room: What each run used](../daemon/room.md#what-each-run-used).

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

Prints each code step's and each answer's action, with its status, error and output, one action per line. It writes a line break in a field as `\n` and a backslash as `\\`. Read it when a code step failed, or to read what a `staged` action would have done.

See [Tools: Code steps](../daemon/tools.md#code-steps).

### `priory trace`

- `priory trace`

Prints every trace record, one JSON object per line.

See [Trace](../daemon/trace.md).

### `priory recap`

- `priory recap [--since <instant-or-duration>] [--max-bytes N] [--outcome]`

Prints, oldest first, what the window's tasks concluded and what people answered and said, redacted and at most `N` bytes, for a nightly dream to read. `--since` is `24h` and `--max-bytes` is `200000` by default. `--outcome` prints one line instead, `empty` or `day`, for the code step before a dream.

| Flag | Meaning |
| ---- | ------- |
| `--since <instant-or-duration>` | The window, 24h by default |
| `--max-bytes N` | At most N bytes, 200000 by default |
| `--outcome` | One line instead: empty when nothing is worth a dream, else day |

See [Memories: priory recap](memories.md#priory-recap).

<a id="reports-and-measures"></a>

### `priory report`

- `priory report put TASK FILE|- [--link TITLE=URL]...`
- `priory report show [TASK] [--json]`
- `priory report list [--json]`
- `priory report pick PICK OPTION --expected REVISION [--task TASK]`
- `priory report comment ROW --expected REVISION TEXT [--task TASK]`
- `priory report (reply COMMENT TEXT | resolve COMMENT | reopen COMMENT) [--task TASK]`
- `priory report [DIR] --workflow <name> [--since <instant-or-duration>] [--cost] [--by lane]`
- `priory report risk [DIR] [--workflow <name>] [--since <instant-or-duration>] [--by lane] [--json]`
- `priory report attention [--since <instant-or-duration>] [--by workflow|lane|kind] [--json]`
- `priory report asks [--since <instant-or-duration>] [--json]`
- `priory report intake [--since <instant-or-duration>] [--json]`
- `priory report consults [--since <instant-or-duration>] [--json]`
- `priory report debates [DIR] [--since <instant-or-duration>] [--json]`

`priory report put TASK FILE|- [--link TITLE=URL]...`, `priory report show [TASK] [--json]`, `priory report list [--json]`: stores a report a workflow wrote, prints the last one, or lists them. They include every runner's reports, and `TASK` is `<runner>:<number>` for another runner's. Each `--link` adds a link to the report's `links`, checked and warned on as `priory ask` does.

`priory report pick PICK OPTION --expected REVISION [--task TASK]`, `priory report comment ROW --expected REVISION TEXT [--task TASK]`, `priory report (reply COMMENT TEXT | resolve COMMENT | reopen COMMENT) [--task TASK]`: picks an option of a report, comments on a row, or answers, resolves or reopens a comment. `--task` names the report: a number for this machine's, `<runner>:<number>` for another runner's. It is needed when reports of more than one machine hold the pick or row. On another runner's report, `COMMENT` is `<runner>:<id>`, and the write goes to that runner through the log of the factory that `PRIORY_FACTORY` or the current folder holds. A run cannot write on another runner's report.

`priory report [DIR] --workflow <name> [--since <instant-or-duration>] [--cost] [--by lane]`: prints outcome counts and rates per step, then the results the pre-review sent back, or tokens and cost.

`priory report risk [DIR] [--workflow <name>] [--since <instant-or-duration>] [--by lane] [--json]`: prints, for each irreversible step, the share of tasks through it that were judged wrong.

`priory report attention [--since <instant-or-duration>] [--by workflow|lane|kind] [--json]`: prints the person-minutes per merged pull request, how long asks waited, and the share of ended tasks per trigger that were no-ops.

`priory report asks [--since <instant-or-duration>] [--json]`: prints, per trigger and `auto_answer` level, the share of auto answers a person overturned and the share of audit samples a person answered otherwise.

`priory report intake [--since <instant-or-duration>] [--json]`: prints, per trigger, the events it matched and how many of their requests its `pre` script dropped, changed or failed on, each beside its share.

`priory report consults [--since <instant-or-duration>] [--json]`: prints, per investigator, the consults that ended, the share it could not answer beside its counts, their mean time, their cost and the reports it reused with no run, then the count per workflow step that asked.

`priory report debates [DIR] [--since <instant-or-duration>] [--json]`: prints, per workflow step, the debates that ended, the shares that agreed at the opening, agreed later or went to a person, and their cost.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints JSON |
| `--link TITLE=URL` | Adds a link to the report put stores |
| `--expected REVISION` | Refuses it once the report's revision differs |
| `--task TASK` | The report a pick or comment is on: a number here, RUNNER:TASK on another runner |
| `--workflow <name>` | The workflow to measure |
| `--since <instant-or-duration>` | The window to measure |
| `--cost` | Prints tokens and cost instead |
| `--by` | Splits the numbers by lane, workflow or kind |

See [MCP tools: Links](tools.md#links), [Reports and picks](../daemon/reports.md), [Several runners: Picking and commenting on another runner's report](../daemon/runners.md#picking-and-commenting-on-another-runners-report), [Trace: Reports](../daemon/trace.md#reports), [Trace: Risk](../daemon/trace.md#risk), [Trace: Attention](../daemon/trace.md#attention), [Trace: Asks](../daemon/trace.md#asks), [Trace: Intake](../daemon/trace.md#intake), [Trace: Consults](../daemon/trace.md#consults) and [Debates: Measuring debates](../daemon/debates.md#measuring-debates).

### `priory costs`

- `priory costs [DIR] [--since <instant-or-duration>] [--by workflow|agent|model|machine|repo|lane] [--json]`

Prints the cost and the work merged per day, the cost split by one dimension, then each spend cap with what it spent.

| Flag | Meaning |
| ---- | ------- |
| `--since <instant-or-duration>` | The window |
| `--by` | The dimension to split by |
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

`priory score [DIR] TASK [--scorer NAME] [--budget USD] [--json]`: grades a task's finished runs with the factory's scorers.

`priory score [DIR] --trigger NAME [--scorer NAME] [--budget USD] [--limit N] [--json]`: grades each task of the trigger whose current generation ended, skipping the runs each scorer already graded. It stops after `N` tasks that call a model, 10 by default, and prints how many tasks are left. Each row names its `task`.

`priory score [DIR] --calibrate SCORER [--budget USD] [--json]`: measures a judge, an intent scorer or a decision scorer against a person's labels. A judge needs `--budget`.

| Flag | Meaning |
| ---- | ------- |
| `--scorer NAME` | Only this scorer |
| `--budget USD` | The most a judge may spend |
| `--json` | Prints JSON |
| `--trigger NAME` | Grades each ended task of this trigger that a scorer has not graded |
| `--limit N` | With `--trigger`, the most tasks that call a model; 10 when unset |
| `--calibrate SCORER` | Measures this judge or intent scorer against a person's labels |

See [Scores](../daemon/score.md), [Scores: Every ended task of a trigger](../daemon/score.md#every-ended-task-of-a-trigger), [Scores: Calibration](../daemon/score.md#calibration) and [Scores: Calibrating a decision scorer](../daemon/score.md#calibrating-a-decision-scorer).

### `priory calibrate`

- `priory calibrate triage [DIR] [--json]`
- `priory calibrate intake [DIR] [--json]`
- `priory calibrate asks [DIR] [--json]`

`priory calibrate triage [DIR] [--json]`: measures the triage decision model against a person's labeled cases.

`priory calibrate intake [DIR] [--json]`: measures the intake decision model against a person's labeled requests.

`priory calibrate asks [DIR] [--json]`: measures the asks decision model against a person's labeled asks.

| Flag | Meaning |
| ---- | ------- |
| `--json` | Prints JSON |

See [Decision models: Calibration](../daemon/decisions.md#calibration), [Decision models: Calibrating intake](../daemon/decisions.md#calibrating-intake) and [Decision models: Calibrating asks](../daemon/decisions.md#calibrating-asks).

### `priory bench`

- `priory bench capture [DIR] TASK --into FOLDER`
- `priory bench replay [DIR] CASE --budget USD [--turn-timeout DURATION]`
- `priory bench FILE --base REF --head REF --budget USD [--runs N] [--case NAME] [--turn-timeout DURATION] [--post OWNER/NAME#N]`

`priory bench capture [DIR] TASK --into FOLDER`, `priory bench replay [DIR] CASE --budget USD [--turn-timeout DURATION]`: turns a past task into a benchmark case, or plays one case.

`priory bench FILE --base REF --head REF --budget USD [--runs N] [--case NAME] [--turn-timeout DURATION] [--post OWNER/NAME#N]`: compares two commits of the factory on a benchmark.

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

`priory evidence TASK [--json]`: prints the task's evidence items, oldest first: id, run, kind, caption, commit, bytes, SHA-256, created, and `yes` when the task's latest approval covers it, else `-`. `--json` prints `{"evidence": [...]}`, each item as the API gives it.

`priory evidence add FILE --caption TEXT [--viewport WxH] [--scheme light|dark] [--replaces ID]`: adds an asciicast v2 recording inside the run's worktree to the run's result, once it passes the admission checks. It refuses an image or a video. `--viewport`, `--scheme` and `--replaces` give the item its shot: the screen it was made on, its colour scheme and the id of the task's item of the same kind it replaces.

| Flag | Meaning |
| ---- | ------- |
| `--caption TEXT` | What the recording shows |
| `--viewport WxH` | The screen it was made on, such as 390x844 |
| `--scheme light\|dark` | The colour scheme it was made in |
| `--replaces ID` | The task's item it replaces, shown as its before |
| `--json` | Prints JSON |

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

Runs the factory's `gate` in the run's worktree, copies its output to the pane, and records its exit code and first error line for the branch's head. A second failure in a row with the same exit code and line asks a person.

See [Tools: Proofs](../daemon/tools.md#proofs).

### `priory tldr`

- `priory tldr TASK TEXT`

Sets a task's summary by hand.

### `priory progress`

- `priory progress TASK JSON`

Sets a task's progress fields, as the `progress` tool does.

See [MCP tools: progress(goal?, acceptanceCriteria?, latestChange?, nextAction?)](tools.md#progressgoal-acceptancecriteria-latestchange-nextaction).

### `priory ask`

- `priory ask ID JSON [--link TITLE=URL]...`

Stores an ask from a session Priory did not start. Each `--link` adds a link after the ones `links` in `JSON` lists, split at the first `=`, its kind inferred. It checks the links only against the secrets of the factory its own `PRIORY_FACTORY` names, and warns on stderr when that names no factory that loads.

| Flag | Meaning |
| ---- | ------- |
| `--link TITLE=URL` | Adds a link to the ask, its kind inferred |

See [MCP tools: Asks from outside Priory](tools.md#asks-from-outside-priory) and [MCP tools: Links](tools.md#links).

### `priory journal`

- `priory journal append --kind KIND [--trigger NAME] [BODY]`
- `priory journal read [--last N] [--since TIME] [--kind KIND] [--json] [--trigger NAME | --from NAME]`
- `priory journal put NAME [--trigger NAME] < BODY`
- `priory journal get [NAME] [--json] [--trigger NAME | --from NAME]`
- `priory journal prune [DIR] --trigger NAME`
- `priory journal import [DIR] TRIGGER [--entries FILE [--kind KIND] [--skip N]] [--document NAME FILE]... [--again]`
- `priory journal export TRIGGER --into FOLDER`

`priory journal append --kind KIND [--trigger NAME] [BODY]`: appends an entry to the journal of the run's task's trigger, as `journal_append` does, from the pane where `PRIORY_SESSION` is set. It reads the body from stdin when `BODY` is absent. A body that does not parse as JSON is Markdown text. With `--trigger NAME`, a person appends to trigger `NAME`'s journal from their own shell, as a one-entry `journal import --again` does: the message carries `$USER` and no task, and the command checks the size limits and the credential screen before it publishes. It loads the factory from `PRIORY_FACTORY` or the current folder. A run's shell refuses `--trigger`.

`priory journal read [--last N] [--since TIME] [--kind KIND] [--json] [--trigger NAME | --from NAME]`: prints the entries, one line each with its time, kind and body, as `journal_read` returns them. `--json` prints the reply as JSON. `--from NAME` reads trigger `NAME`'s journal through the daemon, which refuses it unless the run's trigger lists `NAME` in its `[journal] reads`. A person reads any trigger's journal from the state file with `--trigger`, which a run's pane, where `PRIORY_SESSION` is set, refuses.

`priory journal put NAME [--trigger NAME] < BODY`: replaces the document `NAME` with stdin, as `journal_put` does. `--trigger` writes trigger `NAME`'s journal as a person, as for `append`.

`priory journal get [NAME] [--json] [--trigger NAME | --from NAME]`: prints the document `NAME` as it was put, or each document's name, size and time without it, as `journal_get` returns them. `--from` and `--trigger` read another journal as for `read`. `--from` refuses `append` and `put`.

`priory journal import [DIR] TRIGGER [--entries FILE [--kind KIND] [--skip N]] [--document NAME FILE]... [--again]`: a person moves an automation's files onto trigger `TRIGGER`'s journal. With `--kind`, each non-blank line of `--entries` is one JSON object and becomes an entry of kind `KIND`; without it, each line is `{"kind": KIND, "body": BODY}`, as `journal export` writes it. Each `--document` puts file `FILE` as document `NAME`. `--again` writes to a journal that already holds entries or a named document, and `--skip N` leaves out the file's first `N` entries. A run's shell, where `PRIORY_SESSION` is set, even to an empty value, refuses it.

`priory journal prune [DIR] --trigger NAME`: a person applies trigger `NAME`'s `keep` from the factory on every runner at once, such as after shortening it. It publishes `priory.journal.pruned` with that keep, and for a duration the time now minus it, before which entries go. A run's shell refuses it.

`priory journal export TRIGGER --into FOLDER`: a person writes trigger `TRIGGER`'s journal in the shape `journal import` reads. It writes the applied entries, oldest first, to `FOLDER/entries.jsonl`, one `{"kind", "body"}` line each, and each document to `FOLDER/documents/N`, numbered by name order. It prints the `priory journal import` command that puts them back, with each document's name. It reads this runner's tables, refuses a file that exists, and fails on a journal with no entry and no document. A run's shell refuses it.

| Flag | Meaning |
| ---- | ------- |
| `--kind KIND` | The entry's kind, or only entries of this kind |
| `--trigger NAME` | Trigger NAME's journal, as a person |
| `--last N` | Only the last N entries |
| `--since TIME` | Only entries since TIME |
| `--json` | Prints JSON |
| `--from NAME` | Reads trigger NAME's journal through the daemon |
| `--entries FILE` | The entries to import, one JSON line each |
| `--skip N` | Skips the first N entries |
| `--document NAME FILE` | Imports FILE as document NAME; repeatable |
| `--again` | Imports into a journal that already has entries |
| `--into FOLDER` | Where to write the journal |

See [MCP tools: journal_append(kind, body), journal_read(last?, since?, kind?, trigger?), journal_put(name, body) and journal_get(name?, trigger?)](tools.md#journal_appendkind-body-journal_readlast-since-kind-trigger-journal_putname-body-and-journal_getname-trigger), [How to move an automation's files onto its journal: 2. Import the files](../journals.md#2-import-the-files) and [Triggers: journal](triggers.md#journal).

### `priory mcp`

- `priory mcp --session ID [--debate] [--gives-up] [--consult | --investigator]`
- `priory mcp --outside`
- `priory mcp --eval LOG [--describe TOOL TEXT]`

`priory mcp --session ID [--debate] [--gives-up] [--consult | --investigator]`: the MCP server of one run, on stdio. `--gives-up` tells the agent what to do when the memory gate gives up. `--debate` adds the `position` tool, for a debate turn's run. `--consult` adds the `consult` tool; `--investigator` serves `result`, `memory` and `search` alone.

`priory mcp --outside`: the MCP server of a person's own session, which Priory did not start, on stdio. It serves `desk`, `asks`, `task`, `ask`, `add`, `claim`, `answer` and `dismiss`. `answer` and `dismiss` decide only an ask a lead could answer, recorded as the session's decision. It exits 2 when `PRIORY_SESSION` is set, or when `PRIORY_HOME` or `PRIORY_DB` is unset or empty. The daemon refuses `claim`, `answer` and `dismiss` from a run's process, even one that writes the line to the socket itself.

`priory mcp --eval LOG [--describe TOOL TEXT]`: the fake MCP server of `priory eval`.

| Flag | Meaning |
| ---- | ------- |
| `--session ID` | Serves this run's tools |
| `--debate` | Adds the position tool, for a debate turn |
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

`priory hook EVENT`: sends one of the harness's hook signals to the daemon.

`priory hook StatusLine`: the status line command of a Claude run. It sends the `rate_limits` of its input to the daemon as a usage cap's reading of the run in `PRIORY_SESSION`, and sends nothing without one. It prints nothing and always exits 0.

`priory hook PreToolUse --outside`: the `PreToolUse` hook of a person's own session. It denies a shell call that runs a verb only a person runs, and asks no daemon.

`priory hook SessionEnd --outside`: the `SessionEnd` hook of a person's own session. It asks the daemon to release the keys the session claimed with the `claim` tool, prints nothing and always exits 0. Without a daemon, the claims lapse at their time. In a run, where `PRIORY_SESSION` is set, it does nothing, and the `priory-person` guard refuses it in a run's shell. The daemon refuses the release from a run's process too.

| Flag | Meaning |
| ---- | ------- |
| `--outside` | The hook of a person's own session |

See [Signals](../daemon/signals.md), [Spend caps: Where the reading comes from](../daemon/spend.md#where-the-reading-comes-from) and [Tools: The outside hook](../daemon/tools.md#the-outside-hook).

### `priory upgrade`

- `priory upgrade PATH`
- `priory upgrade --release VERSION`
- `priory upgrade --rollback [--yes]`
- `priory upgrade retry VERSION`
- `priory upgrade resume`
- `priory upgrade probe DIR`
- `priory upgrade startable DIR [ADDR]`

`priory upgrade PATH`: stages the build at `PATH`, which no attestation proves, and returns. The daemon installs it at its next quiet moment, as an automatic upgrade, even without `[upgrade]`. It refuses a version older than its own, and exits 1 when no daemon answers.

`priory upgrade --release VERSION`: downloads and verifies the release `VERSION` of any channel, as the daemon does, then stages it as `priory upgrade PATH` does.

`priory upgrade --rollback [--yes]`: says which binary and backups the last upgrade to this version kept, and exits 1. With `--yes`, the upgrade's helper puts them back, refuses this version from then on, and the command waits until it ended.

`priory upgrade retry VERSION`: forgets that an automatic upgrade to the version was refused or put off, so the daemon tries it again. It exits 1 for a version that is neither. Only a person runs `priory upgrade`.

`priory upgrade resume`: the helper of an automatic upgrade, which the daemon starts. It takes the upgrade in progress to its end, and does nothing without one.

`priory upgrade probe DIR`: migrates the state and opens the log, on the copies an upgrade's rehearsal makes.

`priory upgrade startable DIR [ADDR]`: exits 1 when a daemon could not start in this environment: the factory does not load, `PRIORY_DB` is unset, a token or a webhook secret is unset, or the `[serve]` address is taken. `ADDR` is the address the running daemon holds, which counts as free.

| Flag | Meaning |
| ---- | ------- |
| `--release VERSION` | Downloads and verifies the release VERSION |
| `--rollback` | Says what a rollback would put back |
| `--yes` | With `--rollback`, rolls back |

See [Upgrades: A person's upgrade](../daemon/upgrades.md#a-persons-upgrade) and [Upgrades](../daemon/upgrades.md).
<!-- /commands -->
