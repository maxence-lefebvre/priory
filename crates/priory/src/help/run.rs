use super::Command;

pub const COMMANDS: &[Command] = &[
    Command {
        verb: "intake",
        summary: "Polls the sources and publishes events",
        usage: &[
            "priory intake [DIR] [--once]",
            "priory intake pre [DIR] TRIGGER < EVENT.json",
        ],
        about: "Polls the factory's sources and publishes their events. It refuses to start on a machine that is not the factory's [intake] host. pre runs TRIGGER's pre script on one source event read on stdin, and prints the outcome and the message the intake would publish; it publishes nothing.",
        flags: &[("--once", "polls once and exits")],
    },
    Command {
        verb: "daemon",
        summary: "Routes events to tasks and runs agents",
        usage: &[
            "priory daemon [DIR] [--once]",
            "priory daemon --view-only [--diocese] [DIR]",
        ],
        about: "Routes events to tasks and runs agents. On a state of an older schema it takes the daemon's lock and migrates it. --view-only, on a machine with no runner file, mirrors every runner's asks and tasks, serves them and runs nothing.",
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
        about: "Runs the HTTP server and the web view on its own, without a daemon.",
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
        about: "Serves the diocese's MCP endpoint at POST /mcp on a loopback address, for cloud runs. grant makes a run grant and prints its token once. revoke ends a grant, which the gateway refuses within a second.",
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
        about: "Asks for a task from one line of text and prints its key.",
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
        about: "Asks for a task with a key of your own, and every field as a flag. A second request with the same key, or about the same tracker issue, reaches the same task. A request about an issue that another workflow's active task holds starts nothing. Inside a run on a Postgres log, the daemon publishes it for the run's task.",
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
        about: "add hands several issues to a planning task that orders them under one ask. show prints each batch, or one with its entries. edit drops or moves an entry of a plan, or changes when it starts, before the go.",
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
        about: "show prints a runbook: its stack steps and operational steps in order, and the gates each waits on. The other verbs publish a person's write on the log, and every runner applies it as it reads the log. RUNBOOK is a batch key, such as batch:2026-11-21-1, a batch id here, or a runbook that belongs to no batch, such as runbook:invoice-review or invoice-review. new opens such a runbook and prints its key. Its first steps come from each LINE, or from the lines on stdin: a pull request link, owner/name#12, or #12 in --repo makes a pull request step, a line that starts with \"$ \" a command, and any other line a step titled with it. close ends it, and new with its key reopens it with its steps. A stack step's id is its bottom entry's, such as e1; an operational step's is s1, s2 and on. add puts a step last unless told otherwise. A stack step can move and take gates, but not be edited, removed or marked done: its pull requests say how it stands.",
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
        about: "Parks a task on each open pull request of a comment or review trigger's author that no task owns, or on the ones named as 42, owner/name#42 or a URL. Prints the key adopted, or the task that owns it, per pull request.",
        flags: &[],
    },
    Command {
        verb: "trigger",
        summary: "Polls a trigger once and requests one staged task",
        usage: &["priory trigger try [DIR] NAME"],
        about: "Polls GitHub trigger NAME's repository once, as the intake would, and publishes a trial copy of the oldest new event it matches, then a staged task request. It moves no stream position.",
        flags: &[],
    },
    Command {
        verb: "pause",
        summary: "Stops tasks from starting",
        usage: &["priory pause [REASON] [--until TIME | --for DURATION]"],
        about: "Stops new, revived, released and reopened tasks from starting, until priory unpause or the pause's end.",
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
        about: "Shows each usage cap's ceiling today, its reading and whether it holds new runs. budget set sets today's ceiling until the next budget day starts, then the cap's own ceiling applies again.",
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
        about: "Lets the tasks that priory pause stopped start again.",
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
        about: "on lets the daemon answer eligible asks with their recommendation until it ends, at the next 08:00 without an end, 7 days at most. off ends it here first, then tells the other runners. status prints whether it is on and its counts. report prints what a window answered and left, and how to reverse each answer.",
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
        about: "Moves a task, or every queued task of a lane, to another band or place in the queue.",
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
        about: "Holds a task back until a time, another task's end, a merge, its last open blocker or a deploy. A running task is held at the end of its turn.",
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
        about: "Lets a held task go, or keeps a running task from being held after its turn. While priory is paused, a released task waits for priory unpause.",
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
        about: "Resumes a blocked task. With RUNNER:KEY, sends resume, cancel, release or revive to another runner's task and waits up to 15 seconds for its outcome.",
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
        about: "Drops an active task and ends its run. With KEY, drops the requests of a key that no runner claimed.",
        flags: &[(
            "--expected REVISION",
            "refuses it once the state's revision differs",
        )],
    },
    Command {
        verb: "revive",
        summary: "Restarts a failed or dropped task",
        usage: &["priory revive TASK [--step STEP]"],
        about: "Restarts a failed or dropped task as a new generation. While priory is paused, the task waits for priory unpause.",
        flags: &[("--step STEP", "starts from this step")],
    },
    Command {
        verb: "say",
        summary: "Sends a task's agent a message",
        usage: &[
            "priory say [--generation N] TASK TEXT",
            "priory say [--generation N] [DIR] (KEY | RUNNER:KEY) TEXT",
        ],
        about: "Sends a task's agent a message, and wakes it if it sleeps. A task that has not started keeps it for its first run's prompt. It reopens a done task whose pull request is open, keeps it up to 10 minutes for a done task whose pull request no event named yet, and refuses any other ended task. KEY reaches the task on whichever runner holds it.",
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
        about: "Takes back the say PROMPT, as priory say and priory task TASK --json number it, before the task's next run reads it. SAY names it as RUNNER:PROMPT, the runner that first kept it, or RUNNER:late/N for a say kept for a done task, as priory.task.held lists it, and reaches the task on whichever runner holds KEY now.",
        flags: &[],
    },
    Command {
        verb: "claim",
        summary: "Holds a task key while a person works on it",
        usage: &[
            "priory claim [DIR] KEY [--for DURATION] [--by NAME]",
            "priory claim --release [DIR] KEY",
        ],
        about: "Holds a task key for a person, on every runner: keep-busy passes over it, and no task of it starts until the claim lapses or is released. It never stops a task that started. Claiming the key again renews it.",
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
        about: "Moves a task to another runner, once its runner's lease ended. A held task stays held there, with its unmet conditions.",
        flags: &[("--force", "moves it before the lease ends")],
    },
    Command {
        verb: "relate",
        summary: "Records how a task relates to another",
        usage: &["priory relate TASK builds-on|fixes|takes-up|relates OTHER [--remove]"],
        about: "Records how a task relates to another, or removes the relation.",
        flags: &[("--remove", "removes the relation")],
    },
    Command {
        verb: "subscribe",
        summary: "Routes a resource's events to a task",
        usage: &["priory subscribe TASK RESOURCE [--expected REVISION]"],
        about: "Routes a pull request's, Linear issue's or Slack thread's events to a task.",
        flags: &[(
            "--expected REVISION",
            "refuses it once the state's revision differs",
        )],
    },
    Command {
        verb: "unsubscribe",
        summary: "Stops routing a resource's events to a task",
        usage: &["priory unsubscribe TASK RESOURCE"],
        about: "Stops routing a resource's events to a task.",
        flags: &[],
    },
];
