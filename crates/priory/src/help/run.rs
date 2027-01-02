use super::Command;

pub const COMMANDS: &[Command] = &[
    Command {
        verb: "intake",
        summary: "Polls the sources and publishes events",
        usage: &[
            "priory intake [DIR] [--once]",
            "priory intake pre [DIR] TRIGGER < EVENT.json",
        ],
        about: r#"Polls the factory's sources and publishes their events.

On a machine that is not the factory's `[intake] host`, it refuses to start with
`the factory runs the intake on <host> ([intake] host), and this machine is <name>: stop this machine's intake, such as its priory-intake unit`.

`intake pre` runs the trigger's `pre` script on one source event, read on stdin as the log holds
it. It prints `{ "outcome", "failed", "message" }`: `published`, `asked` or `dropped`, how the
script failed or null, and the message the intake would publish.

`intake pre` publishes nothing and posts no report. It fails for a trigger without `[pre]`, and
for the `cli` trigger, whose requests' flags are not in their source events."#,
        see: &[
            "reference/factory.md#intake",
            "intake/README.md",
            "intake/pre.md",
        ],
        flags: &[("--once", "polls once and exits")],
    },
    Command {
        verb: "daemon",
        summary: "Routes events to tasks and runs agents",
        usage: &[
            "priory daemon [DIR] [--once]",
            "priory daemon --view-only [--diocese] [DIR]",
        ],
        about: r#"Routes events to tasks and runs agents.

On a state of an older schema it takes the daemon's lock and migrates it, so it is refused while a
daemon runs. Otherwise `--once` runs beside a running daemon.

Beside a running daemon of the same state file (`PRIORY_DB`), `--once` never writes that daemon's
factory settings: its bands, lane weights, `[patterns] least`, the steps it records from each
workflow, its embedder, its `runner` and `view_only` rows, and its runbook replay. It also
publishes no pending section and reroutes no request. With a factory folder other than the running
daemon's, it refuses before any write and names both folders and `PRIORY_DB`."#,
        see: &[
            "daemon/trace.md#attention-notices",
            "daemon/overview.md",
            "daemon/home.md#socket-spool-and-lock",
            "daemon/runners.md#a-machine-that-only-views",
            "daemon/runners.md#a-log-outage-with-a-diocese",
        ],
        flags: &[
            (
                "--once",
                "routes what is pending, grades the tasks a held scorer is due to grade, posts the attention notices that are due, starts no run and exits",
            ),
            (
                "--view-only",
                "on a machine with no runner file, mirrors and serves every runner's asks and tasks, and runs nothing",
            ),
            (
                "--diocese",
                "also publishes priory.diocese.alive once a minute, so no lease runs across a log outage",
            ),
        ],
    },
    Command {
        verb: "serve",
        summary: "Runs the HTTP server without a daemon",
        usage: &["priory serve [DIR] [--listen ADDR]"],
        about: r#"Runs the HTTP server and the web view on its own, without a daemon. It refuses a factory with no
`[serve]` table."#,
        see: &["daemon/serve.md#where-it-runs"],
        flags: &[(
            "--listen ADDR",
            "the address to listen on, instead of the factory's",
        )],
    },
    Command {
        verb: "gateway",
        summary: "Serves the diocese's MCP endpoint, or grants its access",
        usage: &[
            "priory gateway [DIR] [--listen ADDR]",
            "priory gateway grant [DIR] --for DURATION",
            "priory gateway revoke [DIR] GRANT",
        ],
        about: r#"Serves the diocese's MCP endpoint for cloud runs, or grants and revokes its access.

`gateway` serves `POST /mcp` on a loopback address. It needs the cloud key in `PRIORY_CLOUD_KEY`.

`grant` makes a run grant that lasts `DURATION` from when the log takes it. It publishes
`priory.run.granted` with the token's SHA-256, and prints `{ "grant", "token" }`. The token is
printed once and reaches nothing else.

`revoke` publishes `priory.run.revoked`. The gateway refuses the grant from its next read of the
log, within a second."#,
        see: &[
            "daemon/cloud.md#the-gateway-process",
            "reference/tools.md#tools-of-the-gateway",
        ],
        flags: &[
            (
                "--listen ADDR",
                "a loopback address instead of 127.0.0.1:7429",
            ),
            ("--for DURATION", "how long the grant lasts, such as 30m"),
        ],
    },
    Command {
        verb: "add",
        summary: "Asks for a task from one line of text",
        usage: &[
            "priory add [DIR] [--workflow <name>] [--band <band>] [--lane <lane>] [--repo <owner/name>] [--intervention plan|hands-off] [--auto-answer high|medium] [--relates KIND:TASK]... [--label KEY=VALUE]... [--alongside] <text>",
        ],
        about: r#"Asks for a task from one line of text and prints its key. It runs the `pre` script of
`triggers/cli.toml` first, if it has one.

When its text links an issue that an active task of another workflow holds, on any runner, it adds
nothing and exits non-zero with a line that names that task, its workflow, step and runner. It
checks the text as given, before the `pre` script; the daemon checks what the script leaves.

Inside a run, the daemon adds it, reads the run from the process tree, and runs the script on a
thread of its own. Off Linux, where the daemon cannot read the process, it refuses an add from
inside a run. In the pane of an abbot's wake, it starts the abbot's worker, labelled
`abbot=<id>`.

When no reply comes, it sends the add again with the same call id for up to 30 s, so the daemon
adds it once. If it then gives up, it says how long it waited in all, that the add may already be
stored, and to run `priory tasks` before you add it again."#,
        see: &["reference/abbots.md#wakes", "intake/cli.md"],
        flags: &[
            (
                "--workflow <name>",
                "the workflow, instead of the CLI trigger's",
            ),
            ("--band <band>", "the band the task waits in"),
            ("--lane <lane>", "the lane, as <team>/<theme>"),
            ("--repo <owner/name>", "the repository the task works in"),
            (
                "--intervention plan|hands-off",
                "whether a person approves the plan",
            ),
            (
                "--auto-answer high|medium",
                "lets the daemon answer this task's asks at that level",
            ),
            (
                "--relates KIND:TASK",
                "records a relation to another task; repeatable",
            ),
            ("--label KEY=VALUE", "sets a label; repeatable"),
            (
                "--alongside",
                "adds the task though another workflow's active task holds its issue",
            ),
        ],
    },
    Command {
        verb: "request",
        summary: "Asks for a task with a key of your own",
        usage: &[
            "priory request [DIR] --workflow <name> --key <key> [--band <band>] [--lane <lane>] [--repo <owner/name>] [--intervention plan|hands-off] [--auto-answer high|medium] [--relates KIND:TASK]... [--label KEY=VALUE]... [--issue <ID>] [--again] [--alongside] [--stack-on <task>] [--approved-by <ask>] [--hold <reason> [CONDITION]...] <text>",
        ],
        about: r#"Asks for a task with a key of your own, and every field as a flag. It runs the `pre` script of
`triggers/cli.toml` first, if it has one.

A second request with the same key, or about the same tracker issue, reaches the same task. One
with the key and text of an earlier one starts nothing.

A request about an issue that an active task of another workflow holds, on any runner, publishes
nothing and exits non-zero, such as `priory request: linear:ENG-7 is held by task 4 (cli:groom-7) of workflow groom, at step groom, on runner server, so nothing was requested; pass --alongside to start the implement task too`.
When the issue's task of the same workflow has another key, the request joins that task instead.
It checks the request as given, before the `pre` script, and reads the state file only when it is
there and current.

A hold whose `--merge` names a repository that the state file says the intake cannot read is still
requested, with a warning such as
`priory request: warning: the intake on server cannot read owner/repo since 2026-12-24T10:00:00Z: <error>; its merge cannot release the hold`.

Inside a run, on a Postgres log whose `url_env` the run lacks, the daemon checks and publishes the
request for the run's task, on the daemon's own factory only. Outside a run, with that variable
unset, it fails with `[log] backend = "postgres" reads its connection string from $PRIORY_LOG_URL, which is not set`.

`--approved-by` names the ask in which a person approved this work's plan: its number, `RUNNER:ID`
or an outside ask's name, found in this machine's state file. When the task reaches an approval
step with `approves_plan`, and its plan is byte for byte the one that ask showed, the step passes
with no ask. A run names only an ask of its own task."#,
        see: &[
            "intake/cli.md",
            "daemon/runs.md#requesting-a-task-from-a-run",
            "daemon/asks.md#a-plan-approved-before-its-task",
        ],
        flags: &[
            ("--workflow <name>", "the workflow"),
            ("--key <key>", "the task's key"),
            ("--band <band>", "the band the task waits in"),
            ("--lane <lane>", "the lane, as <team>/<theme>"),
            ("--repo <owner/name>", "the repository the task works in"),
            (
                "--intervention plan|hands-off",
                "whether a person approves the plan",
            ),
            (
                "--auto-answer high|medium",
                "lets the daemon answer this task's asks at that level",
            ),
            (
                "--relates KIND:TASK",
                "records a relation to another task; repeatable",
            ),
            ("--label KEY=VALUE", "sets a label; repeatable"),
            (
                "--issue <ID>",
                "the Linear issue the task is about; its close drops the task",
            ),
            (
                "--again",
                "sends anew a request with the key and text of an earlier one",
            ),
            (
                "--alongside",
                "starts the task though another workflow's active task holds its issue",
            ),
            (
                "--hold <reason>",
                "holds the task until its conditions are met",
            ),
            (
                "--stack-on <task>",
                "starts from that task's branch once it waits on its open pull request; an id or cli:KEY",
            ),
            (
                "--approved-by <ask>",
                "the ask whose approved plan the task's approval step takes, unchanged; an id, RUNNER:ID or an outside ask's name",
            ),
        ],
    },
    Command {
        verb: "batch",
        summary: "Plans several issues as one batch",
        usage: &[
            "priory batch add [DIR] ISSUE... [--repo <owner/name>] [--entries <workflow>] [--band <band>] [--lane <lane>]",
            "priory batch show [BATCH] [--json]",
            "priory batch edit BATCH --expected REVISION (--drop ENTRY [--with-successors] | --move ENTRY (--top | --before OTHER | --after OTHER) | --moment ENTRY OTHER MOMENT)",
        ],
        about: r#"Plans several issues as one batch, shows batches, or edits a plan before its go.

`add` hands several issues to a planning task that orders them under one ask. `show` prints each
batch, or one batch with its entries. `edit` drops or moves an entry of a plan, or changes when an
entry starts, before the go."#,
        see: &["daemon/batches.md"],
        flags: &[
            ("--repo <owner/name>", "the repository of the issues"),
            (
                "--entries <workflow>",
                "the workflow each entry's task runs",
            ),
            ("--band <band>", "the band the tasks wait in"),
            ("--lane <lane>", "the lane, as <team>/<theme>"),
            ("--json", "prints JSON"),
            (
                "--expected REVISION",
                "refuses the edit once the plan's revision differs",
            ),
            ("--drop ENTRY", "drops an entry"),
            (
                "--with-successors",
                "drops the entries that start after it too",
            ),
            ("--move ENTRY", "moves an entry"),
            ("--top", "to the top"),
            ("--before OTHER", "before another entry"),
            ("--after OTHER", "after another entry"),
            (
                "--moment ENTRY OTHER MOMENT",
                "starts ENTRY at MOMENT of OTHER",
            ),
        ],
    },
    Command {
        verb: "runbook",
        summary: "Writes a batch's runbook, or a runbook that belongs to no batch",
        usage: &[
            "priory runbook show RUNBOOK [--json]",
            "priory runbook new [DIR] --title TEXT [--key SLUG] [--issue KEY] [--repo OWNER/NAME] [--by NAME] [LINE...]",
            "priory runbook close [DIR] RUNBOOK [--reason TEXT] [--by NAME]",
            "priory runbook add [DIR] RUNBOOK (--title TEXT | --pull-request REF) [--kind KIND] [--env TAG] [--command TEXT] [--top | --after STEP] [--by NAME]",
            "priory runbook edit [DIR] RUNBOOK STEP [--title TEXT] [--kind KIND] [--env TAG] [--command TEXT] [--by NAME]",
            "priory runbook remove [DIR] RUNBOOK STEP [--by NAME]",
            "priory runbook move [DIR] RUNBOOK STEP (--top | --before OTHER | --after OTHER) [--by NAME]",
            "priory runbook gate [DIR] RUNBOOK STEP --after OTHER [--merge | --remove] [--by NAME]",
            "priory runbook done [DIR] RUNBOOK STEP [--version VERSION | --undo] [--by NAME]",
            "priory runbook note [DIR] RUNBOOK (TEXT | --remove NOTE) [--by NAME]",
        ],
        about: r#"Shows or changes a runbook: the steps of a batch's rollout, or of a runbook that belongs to no batch.

`RUNBOOK` is a batch key, such as `batch:2026-11-21-1`, a batch id here, or a standalone runbook's
key, such as `runbook:invoice-review` or `invoice-review`. A stack step's id is its bottom entry's,
such as `e1`. An operational step's id starts with `s`, such as `s3f9a1c`.

`show` prints one row per step: its number, id, kind, environment, status, title and the steps it
waits on. `new` opens a standalone runbook and prints its key, with its first steps from each
`LINE`, or from stdin when no `LINE` is given. `close` closes it. A run cannot use `new` or `close`.

`add` puts an operational step last and prints its id. With `--pull-request` it adds a
`pull_request` step, whose status comes from the pull request from then on, as a pasted line's
does. It refuses a pull request the runbook already has. `edit`, `remove` and `done` change an
operational step, and `move` and `gate` take either kind. A stack step cannot be edited, removed or
marked done, since its pull requests say when it is done.

`note` writes a note and prints its id, such as `n7c20e4`. Each write but `show` is checked against
this machine's state, then published on the log as a `priory.runbook.*` message. Every runner
applies it as it reads the log."#,
        see: &[
            "daemon/runbooks.md#the-command",
            "reference/serve.md#runbooks",
            "reference/events.md#runbooks",
        ],
        flags: &[
            (
                "--json",
                "prints the runbook as /api/runbooks shows it, with its notes",
            ),
            (
                "--title TEXT",
                "the step's or the new runbook's title, at most 200 bytes",
            ),
            (
                "--pull-request REF",
                "a link or owner/name#12: adds a pull_request step, its title optional",
            ),
            (
                "--key SLUG",
                "the new runbook's slug; by default it comes from the title",
            ),
            (
                "--issue KEY",
                "the issue the new runbook works on, such as linear:ENG-412",
            ),
            (
                "--repo OWNER/NAME",
                "the repository that #12 means in the new runbook's lines",
            ),
            ("--reason TEXT", "why the runbook closes"),
            (
                "--kind KIND",
                "command (the default), apply, migration, flag, deploy or watch",
            ),
            (
                "--env TAG",
                "where it runs, such as prod, infra or logs; --env '' clears it",
            ),
            (
                "--command TEXT",
                "the command a person or agent runs; --command '' clears it",
            ),
            ("--top", "first"),
            ("--before OTHER", "before another step"),
            (
                "--after OTHER",
                "after another step; for gate, the step it waits on",
            ),
            ("--merge", "holds the step's merge, not its start"),
            ("--remove", "removes the gate or the note"),
            ("--version VERSION", "the version a deploy shipped"),
            (
                "--undo",
                "unmarks a step marked done by mistake, so it is to do again",
            ),
            ("--by NAME", "who writes it, $USER by default"),
        ],
    },
    Command {
        verb: "count",
        summary: "Runs a standalone runbook's count once, on its holder",
        usage: &["priory count run [DIR] RUNBOOK"],
        about: r#"Runs the script that the factory's `counts/<slug>.toml` names for the standalone runbook
`RUNBOOK`, such as `runbook:framework-move` or `framework-move`, and publishes what came of it.

Only a person runs it, and never from a run's shell. It runs only on the runner that holds the
runbook open, one count of a runbook at a time. It fetches the repository into the checkout it
keeps under Priory's home, checks out the default branch's head with no change of its own, and
runs the script there with the repository, the commit and the open pull requests on stdin. The
script gets `PATH`, `LANG`, `HOME`, `PRIORY_FACTORY`, `PRIORY_RUNBOOK` and the variables its `env`
names, and no more.

A count that adds up is published as `priory.count.taken`, or `priory.count.same` when it changed
nothing. A run that fails, runs past its timeout, or prints a count that does not add up is
published as `priory.count.failed` with the reason, and the command exits 1. The script's stderr
stays on this machine, in the file the command names."#,
        see: &[
            "daemon/counts.md",
            "reference/counts.md",
            "reference/events.md#counts",
        ],
        flags: &[],
    },
    Command {
        verb: "adopt",
        summary: "Parks a task on open pull requests no task owns",
        usage: &["priory adopt [DIR] TRIGGER [PR...]"],
        about: r#"Parks a task on open pull requests that no task owns, and prints `adopted <key>` or
`<key>: task N owns it` per pull request.

It takes each open pull request of a comment or review trigger's `author` that no task owns in any
state and whose head branch no active task owns, or the ones named as `42`, `owner/name#42` or a
URL."#,
        see: &["adopting-pull-requests.md"],
        flags: &[],
    },
    Command {
        verb: "trigger",
        summary: "Polls a trigger once and requests one staged task",
        usage: &["priory trigger try [DIR] NAME"],
        about: r#"Polls a GitHub trigger once and requests one staged task from what it finds.

It polls trigger `NAME`'s repository once, as the intake would, and publishes a trial copy of the
oldest new event the trigger matches, then a task request with `staged` set. It prints
`requested <key>, staged`, or `no new event matched trigger NAME`.

It moves no stream position, so the intake still publishes that event for every trigger. It
refuses a trigger of another source, or a review request trigger. A running daemon runs the task."#,
        see: &["daemon/tools.md#staged-tasks"],
        flags: &[],
    },
    Command {
        verb: "pause",
        summary: "Stops tasks from starting",
        usage: &["priory pause [REASON] [--until TIME | --for DURATION]"],
        about: r#"Stops new, revived, released and reopened tasks from starting, until `priory unpause` or the
pause's end.

With `--until` or `--for`, the pause also ends by itself. The end must be in the future and at most
7 days away, and `pause` refuses both flags together."#,
        see: &["daemon/desk.md#pause"],
        flags: &[
            (
                "--until TIME",
                "ends the pause by itself at TIME: the next HH:MM on this machine's clock, or an RFC 3339 instant",
            ),
            (
                "--for DURATION",
                "ends the pause by itself after DURATION, a span such as 2h",
            ),
        ],
    },
    Command {
        verb: "budget",
        summary: "Shows or sets today's usage cap ceiling",
        usage: &[
            "priory budget [DIR] [--json]",
            "priory budget set [DIR] PERCENT [--window five_hour|seven_day]",
        ],
        about: r#"Prints one line per usage cap, or sets today's ceiling of one.

Each line holds its reading, today's ceiling, whether new runs wait, and which source took the
reading and when, such as
`seven_day: 41% used of today's ceiling of 40%; new runs wait; read by a run at Thu 21:50`. It
fails for a factory with no usage cap.

When this runner's runner file names other `accounts`, it prints one block per account, `main`
first, each headed by the account's name, and `--json` gives each cap's object an `account`, its
name. Only `main`'s block holds or starts runs: another account's lines say nothing of new runs,
and in `--json` its `holds` is null and its `line` says only why it has no fresh reading.

With no fresh reading, a cap with `stale = "start"` says why new runs start, such as
`new runs start, since stale = "start" counts the last reading, 64%, which is below the ceiling`.
It adds a reset the probe saw, such as `a reset was seen at Thu 21:48, from 64% to 0%`.

It names each reading that waits for a probe, or their count and range when several wait, such as
`9 numbers from 3% to 53% wait for a probe`, and a failing probe, such as
`the probe fails since Thu 21:52: it gave no rate_limit_event (exit status: 1)`.

`budget set` sets today's ceiling of a cap until the next budget day starts at its `day_starts`.
Then the cap's own `ceiling` applies again. `PERCENT` is 1 to 100.

It works while the daemon is stopped, and the daemon reads it at its next admission pass, so held
tasks start with no other command. A budget hold and `priory pause` are apart: neither lifts the
other."#,
        see: &[
            "reference/factory.md#capsusagewindow",
            "reference/serve.md#queue",
            "daemon/desk.md#pause",
            "daemon/spend.md#usage-caps",
        ],
        flags: &[
            (
                "--json",
                "prints each cap as an object, with the fields of /api/queue's usage_caps",
            ),
            (
                "--window five_hour|seven_day",
                "the cap whose ceiling budget set sets; seven_day when unset",
            ),
        ],
    },
    Command {
        verb: "accounts",
        summary: "Lists this runner's Claude accounts, or sets up another one's folder",
        usage: &[
            "priory accounts [DIR] [--json]",
            "priory accounts add NAME FOLDER [DIR]",
        ],
        about: r#"Prints one line per Claude account of this runner: `main`, the account the daemon runs
with, then each account its runner file names under `accounts`.

Each line holds the account's name, its config folder, whether it is signed in, and each window's
newest reading with its time, such as `seven_day 41% at Thu 21:50`. Whether it is signed in comes from
`loggedIn` of `claude auth status --json`, run with the account's `CLAUDE_CONFIG_DIR`. It keeps
nothing else of that answer, and reads no credential file.

An account signed in to the same account as an earlier one, or whose folder is the main one, shows
that one's readings, with a notice. `main` is the daemon's own account, as the daemon last recorded
it: a shell whose `CLAUDE_CONFIG_DIR` differs gets a notice. With `CLAUDE_CODE_OAUTH_TOKEN` or
`ANTHROPIC_API_KEY` set in the daemon's environment, every folder would read one account: it says
so, and the daemon probes only `main`. With `[accounts] pick = "room"`, a new run starts on
another account when `main` has no room.

After the table, one line per part of another account's folder that no longer links to the main
account's, such as `second drifted: settings.json is a file, not a link to ...`. It repairs
nothing. A line such as `second: ... is open to its group or others` names a folder that another
user owns, or that its group or others can open. A line such as `second: ... has not finished
Claude Code's first start` names a folder whose `.claude.json` lacks `hasCompletedOnboarding`,
where a run would wait on Claude Code's theme question, with the command that finishes it. While another account's folder names a `statusLine`, a notice says that the snapshot file
counts for `main` only when it names `main`'s folder in `config_dir`. A line such as `second skips
runs that name connector Linear until Sat 12:10: ...` names a connector whose last check on that
account failed, with what the check found. Until then, no run of an agent that names it starts
there.

`add` makes `FOLDER` the config folder of the account `NAME`. It creates the folder for its owner
only, links `settings.json`, `CLAUDE.md`, `skills`, `agents`, `commands`, `plugins` and `projects`
to the main account's, each that the main folder holds, writes a `.claude.json` that holds only
`hasCompletedOnboarding`, when the folder has none, and adds the entry to this machine's runner
file as an `[[accounts]]` table. It refuses a folder that another user owns or that its group or
others can open, a folder that holds a `.credentials.json` or any part it would link, a name or
folder that `priory check` would refuse, and a runner file that gives `accounts` as an inline list
or is not TOML. A folder signed in with another tool takes an entry added to the runner file by
hand, and `priory accounts` then lists each part it lacks. After a failure it removes what it made.
It prints the `claude auth login` command to sign the folder in, and signs in to nothing itself.
Only a person runs `add`: it refuses inside a run."#,
        see: &[
            "daemon/spend.md#several-accounts",
            "reference/runners.md#accounts",
            "design/multiple-accounts.md#what-each-folder-must-hold-again",
        ],
        flags: &[(
            "--json",
            "prints {\"accounts\": [...], \"notices\": [...]}, each account with name, folder, account, same_as, signed_in, error, windows, drift and exposed",
        )],
    },
    Command {
        verb: "unpause",
        summary: "Lets tasks start again",
        usage: &["priory unpause"],
        about: r#"Lets the tasks that `priory pause` stopped start again."#,
        see: &["daemon/desk.md#pause"],
        flags: &[],
    },
    Command {
        verb: "autopilot",
        summary: "Lets the daemon answer eligible asks for a while",
        usage: &[
            "priory autopilot on [DIR] [--until TIME | --for DURATION] [--level high|medium] [--lane LANE]...",
            "priory autopilot off [DIR]",
            "priory autopilot [status [--json]]",
            "priory autopilot report [WINDOW] [--json]",
        ],
        about: r#"Lets the daemon answer eligible asks with their recommendation for a while.

`on` starts it, at level `high` by default. Without an end, it ends at the next 08:00, and the
longest is 7 days. It is refused when an `off` was made after it, or the stored `off` is later than
this machine's clock. On a view-only machine, a failed publish changes nothing there.

`off` ends it here first, whatever the daemon, the factory or the log do. It then tells the other
runners, and exits nonzero when it cannot: the factory does not load, this machine has no role in
it, or a view-only machine's publish fails.

`status` prints whether it is on, until when, and its counts. `report` prints what a window, the
latest by default, answered and left, why, and how to reverse each answer."#,
        see: &[
            "reference/factory.md#autopilot",
            "daemon/waits.md#autopilot",
        ],
        flags: &[
            (
                "--until TIME",
                "ends at TIME: the next HH:MM in [autopilot] timezone, or an RFC 3339 instant",
            ),
            ("--for DURATION", "ends after DURATION"),
            (
                "--level high|medium",
                "the lowest confidence it answers, high by default",
            ),
            (
                "--lane LANE",
                "answers only this lane's asks; LANE reads `<team>/<theme>` and must be one a task, done or not, a trigger or lanes.toml uses: a rule, a [lane] table, or the fallback for any team; repeatable",
            ),
            ("--json", "prints JSON"),
        ],
    },
    Command {
        verb: "move",
        summary: "Moves a task to another band or place in the queue",
        usage: &[
            "priory move TASK [--band <band>] [--top | --before TASK | --after TASK] [--expected REVISION]",
            "priory move --lane LANE [--band <band>] [--top] [--expected REVISION]",
        ],
        about: r#"Moves a task to another band or place in the queue.

With `--lane`, it moves every `queued` or `ready` task of a lane in one change, and leaves a
running task as it is. `priory hold --lane` and `priory release --lane` hold and release a lane's
tasks the same way."#,
        see: &["daemon/runs.md#a-lanes-tasks-at-once"],
        flags: &[
            (
                "--lane LANE",
                "moves every queued or ready task of the lane, in order, in one change",
            ),
            ("--band <band>", "the band to move it to"),
            ("--top", "to the top of its band"),
            ("--before TASK", "before another task"),
            ("--after TASK", "after another task"),
            (
                "--expected REVISION",
                "refuses the move once the state's revision differs",
            ),
        ],
    },
    Command {
        verb: "preview",
        summary: "Starts a task's app for a person to try, and prints its address",
        usage: &["priory preview TASK [--stop]"],
        about: r#"Starts the factory's `[preview] command` in the task's worktree, and prints the address that
opens it, such as on a phone. The daemon serves the app on `[preview] listen` behind a secret,
and stops it after 15 minutes without a request, when the task ends, or with `--stop`.

Each start prints a new secret, and the address an earlier start printed stops working. One
preview runs at a time. Only a person starts one: the daemon refuses the command from inside a
run."#,
        see: &["daemon/previews.md", "reference/factory.md#preview"],
        flags: &[("--stop", "stops the task's preview")],
    },
    Command {
        verb: "hold",
        summary: "Holds a task back until its conditions are met",
        usage: &[
            "priory hold TASK --reason TEXT [--until TIME] [--after TASK-OR-ISSUE]... [--after-merge TASK]... [--merge PR]... [--if-closed release|drop|ask] [--blockers] [--deployed REF --environment ENV [--then DELAY] [--give-up-days N]] [--now] [--expected REVISION]",
            "priory hold --lane LANE --reason TEXT [--until TIME] [--expected REVISION]",
        ],
        about: r#"Holds a task back until a time, another task's end, the merge of another task's pull requests, a
merge, its last open blocker or a deploy.

A running task is held at the end of its turn. With `--lane`, it holds every `queued` or `ready`
task of a lane in one change, and leaves a running task as it is."#,
        see: &[
            "daemon/runs.md#holds",
            "daemon/runs.md#waiting-for-a-deploy",
            "daemon/runs.md#a-lanes-tasks-at-once",
        ],
        flags: &[
            (
                "--lane LANE",
                "holds every queued or ready task of the lane in one change, and no running one",
            ),
            ("--reason TEXT", "why, shown on the desk"),
            ("--until TIME", "until a time"),
            (
                "--after TASK-OR-ISSUE",
                "until that task or issue ends; repeatable",
            ),
            (
                "--after-merge TASK",
                "until that task's pull requests merge, or it ends with none; repeatable",
            ),
            ("--merge PR", "until that pull request merges; repeatable"),
            (
                "--if-closed release|drop|ask",
                "what to do when a pull request closes unmerged",
            ),
            ("--blockers", "until the task's last open blocker closes"),
            (
                "--deployed REF",
                "until `owner/name@<sha>` or `owner/name#<number>` is live in --environment",
            ),
            ("--environment ENV", "the GitHub environment of --deployed"),
            (
                "--then DELAY",
                "waits that long after the deploy: 30m, 24h, 2d or full_utc_day",
            ),
            (
                "--give-up-days N",
                "asks a person after N days without the deploy: 14 by default, at most 90",
            ),
            (
                "--now",
                "holds a running task at once, not at the end of its turn",
            ),
            (
                "--expected REVISION",
                "refuses the hold once the state's revision differs",
            ),
        ],
    },
    Command {
        verb: "release",
        summary: "Lets a held task go",
        usage: &[
            "priory release TASK [--expected REVISION]",
            "priory release --lane LANE [--expected REVISION]",
        ],
        about: r#"Lets a held task go, or keeps a running task from being held after its turn.

While priory is paused, a released task waits for the pause to end, at `priory unpause` or at its
`--until` or `--for` end. With `RUNNER:KEY`, it sends the release to another runner's task, as
`priory resume` describes."#,
        see: &[
            "daemon/runs.md#a-lanes-tasks-at-once",
            "daemon/runners.md#acting-on-another-runners-task",
        ],
        flags: &[
            (
                "--lane LANE",
                "lets go every task of the lane that hold --lane held, in one change; a task held another way stays held",
            ),
            (
                "--expected REVISION",
                "refuses it once the state's revision differs",
            ),
        ],
    },
    Command {
        verb: "resume",
        summary: "Resumes a blocked task",
        usage: &[
            "priory resume TASK",
            "priory (resume | cancel | release | revive [--step STEP]) [--generation N] [DIR] RUNNER:KEY",
        ],
        about: r#"Resumes a blocked task.

With `RUNNER:KEY`, `resume`, `cancel`, `release` and `revive` send the action to another runner's
task. It waits up to 15 seconds for that runner's outcome, and fails with its reason when it
refuses. It answers at once when that runner is not alive."#,
        see: &[
            "daemon/desk.md#resume",
            "daemon/runners.md#acting-on-another-runners-task",
            "daemon/runners.md#saying-to-a-task-by-its-key",
        ],
        flags: &[
            ("--step STEP", "revives from this step"),
            (
                "--generation N",
                "refuses it once the task's generation differs: for this runner's task, it fails with `task <n> is at generation <now>, not <N>` when the task moved on",
            ),
        ],
    },
    Command {
        verb: "cancel",
        summary: "Drops an active task",
        usage: &[
            "priory cancel TASK [--expected REVISION]",
            "priory cancel [DIR] KEY",
        ],
        about: r#"Drops an active task and ends its run.

With `KEY`, it drops the requests of a key that no runner claimed. A key that waits here wins over
`RUNNER:KEY`, when a runner is named like the key's first part. With `RUNNER:KEY`, it sends the
cancel to another runner's task, as `priory resume` describes."#,
        see: &[
            "daemon/runners.md#placing-tasks-with-filters",
            "daemon/runners.md#acting-on-another-runners-task",
        ],
        flags: &[(
            "--expected REVISION",
            "refuses it once the state's revision differs",
        )],
    },
    Command {
        verb: "revive",
        summary: "Restarts a failed or dropped task",
        usage: &["priory revive TASK [--step STEP]"],
        about: r#"Restarts a failed or dropped task as a new generation.

While priory is paused, the task waits for the pause to end, and the reply names that end when the
pause has one. With `RUNNER:KEY`, it sends the revive to another runner's task, as `priory resume`
describes."#,
        see: &[
            "daemon/desk.md#revive",
            "daemon/runners.md#acting-on-another-runners-task",
        ],
        flags: &[("--step STEP", "starts from this step")],
    },
    Command {
        verb: "fresh",
        summary: "Starts a task's next run in a new session",
        usage: &["priory fresh TASK"],
        about: r#"Drops the session that the task's next run would resume, so that run starts a new session.

The new session picks its Claude account as any new session does, so the task can move off a full
account. The task keeps its state, key, branch, worktree, asks, waits and pull requests: a task
that waits keeps waiting, and a ready task starts as usual. The new session's first prompt says an
earlier session did the work so far. It refuses a running task, an agent whose session is shared
or runs in the cloud, and a step with no session to drop."#,
        see: &["daemon/sessions.md#starting-a-new-session-by-hand"],
        flags: &[],
    },
    Command {
        verb: "say",
        summary: "Sends a task's agent a message",
        usage: &[
            "priory say [--generation N] TASK TEXT",
            "priory say [--generation N] [DIR] (KEY | RUNNER:KEY) TEXT",
        ],
        about: r#"Sends a task's agent a message, and wakes it if it sleeps.

It reopens a done task whose pull request is open, and refuses any other ended task. A task done in
the last 10 minutes whose pull request no event named yet keeps `TEXT` until one does.

A `TEXT` it accepts reaches the current run, or the first prompt of the task's next generation. A
task that has not started keeps it for its first run.

With `KEY`, it reaches the task on whichever runner holds it, and a key wins over `RUNNER:KEY`.
With `RUNNER:KEY`, it sends the say to another runner's task, as `priory resume` describes."#,
        see: &[
            "daemon/desk.md#say",
            "daemon/runners.md#saying-to-a-task-by-its-key",
        ],
        flags: &[(
            "--generation N",
            "refuses it once the task's generation differs",
        )],
    },
    Command {
        verb: "unsay",
        summary: "Takes back a say a task keeps for its next run",
        usage: &[
            "priory unsay TASK PROMPT",
            "priory unsay [DIR] (KEY | RUNNER:KEY) SAY",
        ],
        about: r#"Takes back a say that the task keeps for its next run, before that run reads it. A say to a
running task comes back until a tool call of its turn showed it; after that, it refuses with the
time.

`PROMPT` is the say's number, as `priory say` and `priory task TASK --json` number it.

With `KEY`, `SAY` names it as `RUNNER:PROMPT`, after the runner that first kept it, or
`RUNNER:late/N` for a say kept for a done task, as `priory.task.held` lists it. It reaches the task
on whichever runner holds `KEY` now."#,
        see: &[
            "daemon/desk.md#say",
            "daemon/runners.md#a-say-moves-with-its-task",
            "daemon/routing.md#a-persons-say-during-a-turn",
        ],
        flags: &[],
    },
    Command {
        verb: "claim",
        summary: "Holds a task key while a person works on it",
        usage: &[
            "priory claim [DIR] KEY [--for DURATION] [--by NAME]",
            "priory claim --release [DIR] KEY",
        ],
        about: r#"Holds a task key for a person on every runner, through the log.

While the claim holds, keep-busy passes over the key, and a task of it that has not started waits
with the reason `a person holds KEY until <time>`. Claiming the key again renews it, and the claim
lapses at its time.

A claim never stops a task that started: the reply names each one and the `priory cancel` line
that stops it. `priory tasks` lists each claim with the state `claimed`, and the desk lists it."#,
        see: &["daemon/runs.md#a-persons-claim"],
        flags: &[
            (
                "--for DURATION",
                "how long it holds, a span such as 2h or 1d: 4 hours by default, at most 7 days",
            ),
            ("--by NAME", "who holds it, $USER by default"),
            ("--release", "releases the claim before its time"),
        ],
    },
    Command {
        verb: "give",
        summary: "Moves a task to another runner",
        usage: &["priory give [DIR] KEY RUNNER [--force]"],
        about: r#"Moves a task to another runner, once its runner's lease ended or with `--force`. A held task
stays held there, with its unmet conditions."#,
        see: &["daemon/runners.md#giving-a-task-to-another-runner"],
        flags: &[("--force", "moves it before the lease ends")],
    },
    Command {
        verb: "relate",
        summary: "Records how a task relates to another",
        usage: &["priory relate TASK builds-on|fixes|takes-up|relates OTHER [--remove]"],
        about: r#"Records how a task relates to another, or removes the relation."#,
        see: &["daemon/relations.md"],
        flags: &[("--remove", "removes the relation")],
    },
    Command {
        verb: "subscribe",
        summary: "Routes a resource's events to a task",
        usage: &["priory subscribe TASK RESOURCE [--expected REVISION]"],
        about: r#"Routes a pull request's, Linear issue's or Slack thread's events to a task."#,
        see: &["reference/tools.md#subscribeon-and-unsubscribeon"],
        flags: &[(
            "--expected REVISION",
            "refuses it once the state's revision differs",
        )],
    },
    Command {
        verb: "unsubscribe",
        summary: "Stops routing a resource's events to a task",
        usage: &["priory unsubscribe TASK RESOURCE"],
        about: r#"Stops routing a resource's events to a task, as `priory subscribe` routed them."#,
        see: &["reference/tools.md#subscribeon-and-unsubscribeon"],
        flags: &[],
    },
];
