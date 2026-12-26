use super::Command;

pub const COMMANDS: &[Command] = &[
    Command {
        verb: "intake",
        summary: "Polls the sources and publishes events",
        usage: &[
            "priory intake [DIR] [--once]",
            "priory intake pre [DIR] TRIGGER < EVENT.json",
        ],
        about: r#"`priory intake [DIR] [--once]`: polls the sources and publishes events. `--once` polls once and
exits. On a machine that is not the factory's `[intake] host`, it refuses to start with
`the factory runs the intake on <host> ([intake] host), and this machine is <name>: stop this
machine's intake, such as its priory-intake unit`.

`priory intake pre [DIR] TRIGGER < EVENT.json`: runs the trigger's `pre` script on one source
event, read on stdin as the log holds it, and prints `{ "outcome", "failed", "message" }`:
`published`, `asked` or `dropped`, how the script failed or null, and the message the intake
would publish. It publishes nothing and posts no report. It fails for a trigger without `[pre]`,
and for the `cli` trigger, whose requests' flags are not in their source events."#,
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
        about: r#"`priory daemon [DIR] [--once]`: routes events to tasks and runs agents. `--once` routes what is
pending, grades the tasks a `held` scorer is due to grade, posts the attention notices that are
due, starts no run and exits. On a state of an older schema it takes the daemon's lock and
migrates it, so it is refused while a daemon runs. Otherwise it runs beside a running daemon.
Beside a running daemon of the same state file (`PRIORY_DB`), `--once` never writes that
daemon's factory settings: its bands, lane weights, `[patterns] least`, the steps it records
from each workflow, its embedder, its `runner` and `view_only` rows, and its runbook replay. It
also publishes no pending section and reroutes no request. With a factory folder other than the
running daemon's, it refuses before any write and names both folders and `PRIORY_DB`.

`priory daemon --view-only [--diocese] [DIR]`: on a machine with no runner file, mirrors every
runner's asks and tasks, serves them and runs nothing. `--diocese` also publishes
`priory.diocese.alive` once a minute, so no lease runs across a log outage."#,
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
                "routes what is pending, grades the tasks a held scorer is due to grade, starts no run and exits",
            ),
            (
                "--view-only",
                "mirrors and serves every runner's asks and tasks, and runs nothing",
            ),
            (
                "--diocese",
                "also publishes the diocese heartbeat once a minute",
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
        about: r#"`priory gateway [DIR] [--listen ADDR]`: serves the diocese's MCP endpoint at `POST /mcp`, for
cloud runs, on `127.0.0.1:7429` unless `--listen` names another loopback address. It needs the
cloud key in `PRIORY_CLOUD_KEY`.

`priory gateway grant [DIR] --for DURATION`: makes a run grant that lasts `DURATION`, such as
`30m`, from when the log takes it. It publishes `priory.run.granted` with the token's SHA-256,
and prints `{ "grant", "token" }`. The token is printed once and reaches nothing else.

`priory gateway revoke [DIR] GRANT`: publishes `priory.run.revoked`. The gateway refuses the
grant from its next read of the log, within a second."#,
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
        about: r#"Asks for a task from one line of text and prints its key. When its text links an issue that an
active task of another workflow holds, on any runner, it adds nothing and exits non-zero with a
line that names that task, its workflow, step and runner; `--alongside` adds it anyway. It
checks the text as given, before the `pre` script; the daemon checks what the script leaves.
Runs the `pre` script of `triggers/cli.toml` first, if it has one. Inside a run, the daemon adds
it, reads the run from the process tree, and runs the script on a thread of its own. Off Linux,
where the daemon cannot read the process, it refuses an add from inside a run. In the pane of an
abbot's wake, it starts the abbot's worker, labelled `abbot=<id>`."#,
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
                "starts the task though another workflow's active task holds its issue",
            ),
        ],
    },
    Command {
        verb: "request",
        summary: "Asks for a task with a key of your own",
        usage: &[
            "priory request [DIR] --workflow <name> --key <key> [--band <band>] [--lane <lane>] [--repo <owner/name>] [--intervention plan|hands-off] [--auto-answer high|medium] [--relates KIND:TASK]... [--label KEY=VALUE]... [--issue <ID>] [--again] [--alongside] [--stack-on <task>] [--hold <reason> [CONDITION]...] <text>",
        ],
        about: r#"Asks for a task with a key of your own, and every field as a flag. A second request with the same
key, or about the same tracker issue, reaches the same task. A request about an issue whose
active task of the same workflow has another key joins that task, even while another workflow's
task holds the issue. Otherwise, a request about an issue that an active task of another workflow
holds, on any runner, publishes nothing and exits non-zero. It checks the request as given,
before the `pre` script, and reads the state file only when it is there and current. The refusal
reads like `priory request: linear:ENG-7 is held by task 4 (cli:groom-7) of workflow groom, at step groom, on runner server, so nothing was requested; pass --alongside to start the implement task too`.

`--alongside` starts the task anyway. A hold whose `--merge` names a repository that the state
file says the intake cannot read is still requested, with a warning such as
`priory request: warning: the intake on server cannot read owner/repo since 2026-12-24T10:00:00Z: <error>; its merge cannot release the hold`.

A second request with the key and text of an earlier one starts nothing, and `--again` sends it
anew. Runs the `pre` script of `triggers/cli.toml` first, if it has one. Inside a run, on a
Postgres log whose `url_env` the run lacks, the daemon checks and publishes the request for the
run's task, on the daemon's own factory only. Outside a run, with that variable unset, it fails
with `[log] backend = "postgres" reads its connection string from $PRIORY_LOG_URL, which is not set`."#,
        see: &[
            "intake/cli.md",
            "daemon/runs.md#requesting-a-task-from-a-run",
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
                "sends the request anew, though an earlier one had its key and text",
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
        about: r#"`priory batch add [DIR] ISSUE... [--repo <owner/name>] [--entries <workflow>] [--band <band>]
[--lane <lane>]`: hands several issues to a planning task that orders them under one ask.

`priory batch show [BATCH] [--json]`: prints each batch, or one batch with its entries.

`priory batch edit BATCH --expected REVISION (--drop ENTRY [--with-successors] | --move ENTRY
(--top | --before OTHER | --after OTHER) | --moment ENTRY OTHER MOMENT)`: drops or moves an
entry of a plan, or changes when an entry starts, before the go."#,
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
            "priory runbook add [DIR] RUNBOOK --title TEXT [--kind KIND] [--env TAG] [--command TEXT] [--top | --after STEP] [--by NAME]",
            "priory runbook edit [DIR] RUNBOOK STEP [--title TEXT] [--kind KIND] [--env TAG] [--command TEXT] [--by NAME]",
            "priory runbook remove [DIR] RUNBOOK STEP [--by NAME]",
            "priory runbook move [DIR] RUNBOOK STEP (--top | --before OTHER | --after OTHER) [--by NAME]",
            "priory runbook gate [DIR] RUNBOOK STEP --after OTHER [--merge | --remove] [--by NAME]",
            "priory runbook done [DIR] RUNBOOK STEP [--version VERSION | --undo] [--by NAME]",
            "priory runbook note [DIR] RUNBOOK (TEXT | --remove NOTE) [--by NAME]",
        ],
        about: r#"`priory runbook show RUNBOOK [--json]`: prints a runbook, one row per step in order: its number,
id, kind, environment, status, title and the steps it waits on. `RUNBOOK` is a batch key, such
as `batch:2026-11-21-1`, a batch id here, or a runbook that belongs to no batch, as
`runbook:invoice-review` or `invoice-review`. A closed standalone runbook still shows, and
without `--json` a line on stderr says when it closed, by whom and why. On a machine that does
not hold the batch, it lists only the operational steps. When this machine holds batches and
none has that key, it also warns that the key matches no batch here: `priory batch show` lists
the batches. `--json` prints the runbook as `/api/runbooks` shows it, with its notes.

`priory runbook new [DIR] --title TEXT [--key SLUG] [--issue KEY] [--repo OWNER/NAME] [--by
NAME] [LINE...]`: opens a runbook that belongs to no batch and prints its key, such as
`runbook:invoice-review`. Its first steps come from each `LINE`, or, with no `LINE` and stdin
not a terminal, from the lines on stdin, read only for a new key. It waits until stdin ends, so
a script or a `while read` loop that runs it with no list gives it `</dev/null`. A blank line
makes no step. A line that starts with a pull request makes a `pull_request` step, with the rest
of the line as its title: `https://github.com/owner/name/pull/12`, `owner/name#12`, or `#12` in
the repository `--repo` names. A line that starts with `$ ` makes a `command` step whose command
and title are the rest. Any other line makes a `command` step titled with it. A line that names
a pull request again, `#12` without `--repo`, a title over 200 bytes or a list of more than 500
steps is refused, and the error names the line. `DIR` is a folder with a `factory.toml`; any
other first word is a line. The slug comes from `--key`, or else from the title, with `-2`, `-3`
and on when it is taken here. A slug is lowercase letters, digits and hyphens, starts with a
letter, and is at most 64 bytes. `--issue` names the issue it works on, such as
`linear:ENG-412`. A key this machine knows that is open takes the new title, and one that is
closed reopens with its steps; either refuses lines, since `priory runbook add` adds a step. Any
other key opens a new runbook. It prints the key before the daemon folds the open, so it cannot
say whether the open held: when two `new` pick one key before either folds, the later one is
`refused` on the log, its runbook is not opened, and `priory runbook show KEY` shows the first
one's title and issue. A run cannot use it: it is a person verb, as `close` is.

`priory runbook close [DIR] RUNBOOK [--reason TEXT] [--by NAME]`: closes a runbook that belongs
to no batch. It leaves `/api/runbooks`, and every write to it but `new` is refused. A batch's
runbook ends with its batch. A run cannot use it: it is a person verb.

`priory runbook add [DIR] RUNBOOK --title TEXT [--kind KIND] [--env TAG] [--command TEXT] [--top
| --after STEP] [--by NAME]`: adds an operational step, last unless `--top` or `--after` says
otherwise, and prints its id, such as `s3f9a1c`. The id comes from the message's own id, so two
adds never share one. `KIND` is `command` (the default), `apply`, `migration`, `flag`, `deploy`
or `watch`.

`priory runbook edit [DIR] RUNBOOK STEP [--title TEXT] [--kind KIND] [--env TAG] [--command
TEXT] [--by NAME]`: changes the fields it names of an operational step, which keeps its place.
`--env ''` or `--command ''` clears that field.

`priory runbook remove [DIR] RUNBOOK STEP [--by NAME]`: removes an operational step and its
gates.

`priory runbook move [DIR] RUNBOOK STEP (--top | --before OTHER | --after OTHER) [--by NAME]`:
moves a step of either kind. Each runner places the one move in the order it holds, so a move
made at the same time elsewhere keeps its place too.

`priory runbook gate [DIR] RUNBOOK STEP --after OTHER [--merge | --remove] [--by NAME]`: makes
`STEP` wait on `OTHER`, at its start, or at its merge with `--merge`. `--remove` removes the
gate. A gate that closes a loop is refused.

`priory runbook done [DIR] RUNBOOK STEP [--version VERSION | --undo] [--by NAME]`: marks an
operational step done, with the version a deploy shipped. `--undo` unmarks a step marked done by
mistake, so it is to do again.

`priory runbook note [DIR] RUNBOOK (TEXT | --remove NOTE) [--by NAME]`: writes a note under the
steps and prints its id, such as `n7c20e4`, or removes one.

Each write but `show` is checked against this machine's state, then published on the log as a
`priory.runbook.*` message, and every runner applies it as it reads the log. `--by` names who
wrote it, `$USER` by default. A stack step's id is its bottom entry's, such as `e1`: it can move
and take gates, but not be edited, removed or marked done, since its pull requests say when it
is done."#,
        see: &[
            "reference/serve.md#runbooks",
            "reference/events.md#runbooks",
        ],
        flags: &[
            ("--json", "prints JSON"),
            ("--title TEXT", "the step's or the new runbook's title"),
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
            ("--env TAG", "where it runs, such as prod, infra or logs"),
            ("--command TEXT", "the command a person or agent runs"),
            ("--top", "first"),
            ("--before OTHER", "before another step"),
            (
                "--after OTHER",
                "after another step; for gate, the step it waits on",
            ),
            ("--merge", "holds the step's merge, not its start"),
            ("--remove", "removes the gate or note"),
            ("--version VERSION", "the version a deploy shipped"),
            ("--undo", "unmarks a step marked done by mistake"),
            ("--by NAME", "who writes it, $USER by default"),
        ],
    },
    Command {
        verb: "adopt",
        summary: "Parks a task on open pull requests no task owns",
        usage: &["priory adopt [DIR] TRIGGER [PR...]"],
        about: r#"Parks a task on each open pull request of a comment or review trigger's `author` that no task
owns in any state and whose head branch no active task owns, or on the ones named as `42`,
`owner/name#42` or a URL. Prints `adopted <key>` or `<key>: task N owns it` per pull request."#,
        see: &["adopting-pull-requests.md"],
        flags: &[],
    },
    Command {
        verb: "trigger",
        summary: "Polls a trigger once and requests one staged task",
        usage: &["priory trigger try [DIR] NAME"],
        about: r#"Polls GitHub trigger `NAME`'s repository once, as the intake would, and publishes a trial copy
of the oldest new event the trigger matches, then a task request with `staged` set. It prints
`requested <key>, staged`, or `no new event matched trigger NAME`. It moves no stream position,
so the intake still publishes that event for every trigger. It refuses a trigger of another
source, or a review request trigger. A running daemon runs the task."#,
        see: &["daemon/tools.md#staged-tasks"],
        flags: &[],
    },
    Command {
        verb: "pause",
        summary: "Stops tasks from starting",
        usage: &["priory pause [REASON] [--until TIME | --for DURATION]"],
        about: r#"Stops new, revived, released and reopened tasks from starting, until `priory unpause` or the
pause's end. With `--until` or `--for`, the pause also ends by itself. `TIME` is the next `HH:MM`
on this machine's clock or an RFC 3339 instant, and `DURATION` a span such as `2h`. The end must
be in the future and at most 7 days away, and `pause` refuses both flags together."#,
        see: &["daemon/desk.md#pause"],
        flags: &[
            (
                "--until TIME",
                "ends the pause by itself at TIME: the next HH:MM on this machine's clock, or an RFC 3339 instant, at most 7 days away",
            ),
            (
                "--for DURATION",
                "ends the pause by itself after DURATION, such as 2h, at most 7 days",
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
        about: r#"`priory budget [DIR] [--json]`: prints one line per usage cap: its reading, today's ceiling,
whether new runs wait, and which source took the reading and when, such as `seven_day: 41% used
of today's ceiling of 40%; new runs wait; read by a run at Thu 21:50`. With no fresh reading, a
cap with `stale = "start"` says why new runs start, such as `new runs start, since stale =
"start" counts the last reading, 64%, which is below the ceiling`. It adds a reset the probe
saw, such as `a reset was seen at Thu 21:48, from 64% to 0%`, each reading that waits for a
probe, or their count and range when several wait, such as `9 numbers from 3% to 53% wait for a
probe`, and a failing probe, such as `the probe fails since Thu 21:52: it gave no
rate_limit_event (exit status: 1)`. `--json` prints each cap as an object, with the fields of
`/api/queue`'s `usage_caps`. It fails for a factory with no usage cap.

`priory budget set [DIR] PERCENT [--window five_hour|seven_day]`: sets today's ceiling of the
window's usage cap, `seven_day` without `--window`, until the next budget day starts at the
cap's `day_starts`. Then the cap's own `ceiling` applies again. `PERCENT` is 1 to 100. It works
while the daemon is stopped, and the daemon reads it at its next admission pass, so held tasks
start with no other command. A budget hold and `priory pause` are apart: neither lifts the
other."#,
        see: &[
            "reference/factory.md#capsusagewindow",
            "reference/serve.md#queue",
            "daemon/desk.md#pause",
            "daemon/spend.md#usage-caps",
        ],
        flags: &[
            ("--json", "prints each cap as JSON, with its numbers"),
            (
                "--window five_hour|seven_day",
                "the cap whose ceiling budget set sets; seven_day when unset",
            ),
        ],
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
        about: r#"`priory autopilot on [DIR] [--until TIME | --for DURATION] [--level high|medium] [--lane
LANE]...`: lets the daemon answer eligible asks with their recommendation until it ends by
itself. `TIME` is the next `HH:MM` in `[autopilot] timezone`, or an RFC
3339 instant. Without an end, it ends at the next 08:00. The longest is 7 days, and the default
level is `high`. `LANE` reads `<team>/<theme>`, and a task, done or not, a trigger or
`lanes.toml` uses it: a rule, a `[lane]` table, or the fallback for any team. Any other is
refused. It is refused too when an `off` was made after it, or the stored `off` is later than
this machine's clock. On a view-only machine, a failed publish changes nothing there.

`priory autopilot off [DIR]`: ends it here first, whatever the daemon, the factory or the log
do. It then tells the other runners, and exits nonzero when it cannot: the factory does not
load, this machine has no role in it, or a view-only machine's publish fails.

`priory autopilot [status [--json]]`: prints whether it is on, until when, and its counts.

`priory autopilot report [WINDOW] [--json]`: prints what a window, the latest by default,
answered and left, why, and how to reverse each answer."#,
        see: &[
            "reference/factory.md#autopilot",
            "daemon/waits.md#autopilot",
        ],
        flags: &[
            (
                "--until TIME",
                "ends at the next HH:MM, or an RFC 3339 instant",
            ),
            ("--for DURATION", "ends after DURATION"),
            (
                "--level high|medium",
                "the lowest confidence it answers, high by default",
            ),
            ("--lane LANE", "answers only this lane's asks; repeatable"),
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
        about: r#"`priory move TASK [--band <band>] [--top | --before TASK | --after TASK] [--expected REVISION]`:
moves a task to another band or place in the queue.

`priory move --lane LANE [--band <band>] [--top] [--expected REVISION]`: moves every `queued` or
`ready` task of a lane in one change. A running task is left as it is. `priory hold --lane` and
`priory release --lane` hold and release a lane's tasks the same way."#,
        see: &["daemon/runs.md#a-lanes-tasks-at-once"],
        flags: &[
            (
                "--lane LANE",
                "moves every queued task of the lane, in order",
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
        verb: "hold",
        summary: "Holds a task back until its conditions are met",
        usage: &[
            "priory hold TASK --reason TEXT [--until TIME] [--after TASK-OR-ISSUE]... [--after-merge TASK]... [--merge PR]... [--if-closed release|drop|ask] [--blockers] [--deployed REF --environment ENV [--then DELAY] [--give-up-days N]] [--now] [--expected REVISION]",
            "priory hold --lane LANE --reason TEXT [--until TIME] [--expected REVISION]",
        ],
        about: r#"Holds a task back until a time, another task's end, the merge of another task's pull requests, a
merge, its last open blocker or a deploy. `--deployed` takes `owner/name@<sha>` or
`owner/name#<number>`, and `--then` takes `30m`, `24h`, `2d` or `full_utc_day`. A running task
is held at the end of its turn, or at once with `--now`.

`priory hold --lane LANE --reason TEXT [--until TIME] [--expected REVISION]`: holds every
`queued` or `ready` task of a lane in one change. A running task is left as it is."#,
        see: &[
            "daemon/runs.md#holds",
            "daemon/runs.md#waiting-for-a-deploy",
            "daemon/runs.md#a-lanes-tasks-at-once",
        ],
        flags: &[
            (
                "--lane LANE",
                "holds every queued task of the lane, and no running one",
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
                "until owner/name@<sha> or owner/name#<number> is live in --environment",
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
        about: r#"Lets a held task go, or keeps a running task from being held after its turn. While priory is
paused, a released task waits for the pause to end, at `priory unpause` or at its `--until` or
`--for` end.

`priory release --lane LANE [--expected REVISION]`: releases every task that `hold --lane` held,
in one change. A task held another way stays held.

With `RUNNER:KEY`, it sends the release to another runner's task, as `priory resume` describes."#,
        see: &[
            "daemon/runs.md#a-lanes-tasks-at-once",
            "daemon/runners.md#acting-on-another-runners-task",
        ],
        flags: &[
            (
                "--lane LANE",
                "lets go every task of the lane that hold --lane held; other holds stay",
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
        about: r#"`priory resume TASK`: resumes a blocked task.

`priory (resume | cancel | release | revive [--step STEP]) [--generation N] [DIR] RUNNER:KEY`:
sends the action to another runner's task. It waits up to 15 seconds for that runner's outcome,
and fails with its reason when it refuses. It answers at once when that runner is not alive. For
this runner's task, `--generation N` fails with `task <n> is at generation <now>, not <N>` when
the task moved on."#,
        see: &[
            "daemon/desk.md#resume",
            "daemon/runners.md#acting-on-another-runners-task",
            "daemon/runners.md#saying-to-a-task-by-its-key",
        ],
        flags: &[
            ("--step STEP", "revives from this step"),
            (
                "--generation N",
                "refuses it once the task's generation differs",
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
        about: r#"`priory cancel TASK [--expected REVISION]`: drops an active task and ends its run.

`priory cancel [DIR] KEY`: drops the requests of a key that no runner claimed. A key that waits
here wins over `RUNNER:KEY`, when a runner is named like the key's first part.

With `RUNNER:KEY`, it sends the cancel to another runner's task, as `priory resume` describes."#,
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
        about: r#"Restarts a failed or dropped task as a new generation. While priory is paused, the task waits
for the pause to end, and the reply names that end when the pause has one.

With `RUNNER:KEY`, it sends the revive to another runner's task, as `priory resume` describes."#,
        see: &[
            "daemon/desk.md#revive",
            "daemon/runners.md#acting-on-another-runners-task",
        ],
        flags: &[("--step STEP", "starts from this step")],
    },
    Command {
        verb: "say",
        summary: "Sends a task's agent a message",
        usage: &[
            "priory say [--generation N] TASK TEXT",
            "priory say [--generation N] [DIR] (KEY | RUNNER:KEY) TEXT",
        ],
        about: r#"Sends a task's agent a message, and wakes it if it sleeps. It reopens a done task whose pull
request is open, and refuses any other ended task. A TEXT it accepts reaches the current run, or
the first prompt of the task's next generation. A task that has not started keeps it for its
first run.

`priory say [--generation N] [DIR] (KEY | RUNNER:KEY) TEXT`: sends the say to another runner's
task, as `priory resume` describes. It also takes a task's `KEY` alone, on whichever runner holds
it, and a key wins over `RUNNER:KEY`."#,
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
        usage: &["priory unsay TASK PROMPT"],
        about: r#"Takes back the say `PROMPT` that the task keeps for its next run, as `priory say` and `priory task
TASK --json` number it, before that run reads it."#,
        see: &["daemon/desk.md#say"],
        flags: &[],
    },
    Command {
        verb: "claim",
        summary: "Holds a task key while a person works on it",
        usage: &[
            "priory claim [DIR] KEY [--for DURATION] [--by NAME]",
            "priory claim --release [DIR] KEY",
        ],
        about: r#"`priory claim [DIR] KEY [--for DURATION] [--by NAME]`: holds a task key for a person on every
runner, through the log. While the claim holds, keep-busy passes over the key, and a task of it
that has not started waits with the reason `a person holds KEY until <time>`. `DURATION` is a
span such as `2h` or `1d`, 4 hours by default and at most 7 days. `NAME` is who holds it, `$USER`
by default. Claiming the key again renews it, and the claim lapses at its time. A claim never
stops a task that started: the reply names each one and the `priory cancel` line that stops it.
`priory tasks` lists each claim with the state `claimed`, and the desk lists it.

`priory claim --release [DIR] KEY`: releases the claim before its time."#,
        see: &["daemon/runs.md#a-persons-claim"],
        flags: &[
            (
                "--for DURATION",
                "how long it holds, 4h by default, at most 7d",
            ),
            ("--by NAME", "who holds it, $USER by default"),
            ("--release", "lets go of the key"),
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
