use super::Command;

pub const COMMANDS: &[Command] = &[
    Command {
        verb: "desk",
        summary: "Lists what waits on a person",
        usage: &["priory desk [--all] [--json]"],
        about: "Lists what waits on a person: asks, blocked and failed tasks, reports and to-dos.",
        flags: &[
            ("--all", "includes snoozed items"),
            ("--json", "prints JSON"),
        ],
    },
    Command {
        verb: "tasks",
        summary: "Lists tasks, or draws how they relate",
        usage: &[
            "priory tasks [--all] [--lane <lane>] [--grade red|yellow|green] [--label KEY=VALUE]... [--json]",
            "priory tasks --graph [TASK] [--mermaid]",
        ],
        about: "Lists tasks in start order. A task parked by priory adopt shows only with --all. --graph draws how tasks relate, as a tree or a Mermaid flowchart.",
        flags: &[
            ("--all", "includes parked tasks"),
            ("--lane <lane>", "only this lane's tasks"),
            ("--grade red|yellow|green", "only tasks with this grade"),
            (
                "--label KEY=VALUE",
                "only tasks that carry this label; repeat for all",
            ),
            ("--json", "prints JSON"),
            ("--graph", "draws the relations, of TASK or of every task"),
            ("--mermaid", "draws them as a Mermaid flowchart"),
        ],
    },
    Command {
        verb: "task",
        summary: "Prints one task with its events",
        usage: &["priory task TASK [--json]"],
        about: "Prints one task with the events routed to it. TASK is its number, its key or RUNNER:KEY; another runner's task prints its owner, state and hold.",
        flags: &[(
            "--json",
            "adds its brief, plan, pull request, runs, asks and consults",
        )],
    },
    Command {
        verb: "queue",
        summary: "Prints the waiting tasks in start order",
        usage: &["priory queue [DIR] [--json]"],
        about: "Prints the waiting tasks in start order, then the held ones.",
        flags: &[("--json", "prints JSON")],
    },
    Command {
        verb: "pools",
        summary: "Prints each pool's items in pick order",
        usage: &[
            "priory pools [DIR] [--json]",
            "priory pools skip KEY [--until TIME]",
            "priory pools unskip KEY",
            "priory pools off NAME [DIR]",
            "priory pools on NAME [DIR]",
        ],
        about: "Prints each pool's items in pick order, with each item's zone and why the picker passes over it, then the item it takes next. skip keeps KEY's item out of the picker's walk, for good or until TIME. unskip puts it back, and lets the picker take it again after a person dropped its task. off stops the picker's walk of pool NAME, and on restarts it.",
        flags: &[
            ("--json", "prints JSON"),
            ("--until TIME", "skip: until this RFC 3339 time"),
        ],
    },
    Command {
        verb: "runners",
        summary: "Prints each runner's lease, features and room",
        usage: &["priory runners [DIR] [--json]"],
        about: "Prints each runner of the factory: when it was last alive, the features its build names, and its newest want with its age, its room, what it cannot start and its clones. A runner with no want less than 3 minutes old has no room. On a view-only machine and in a factory of one runner, every room is unknown.",
        flags: &[("--json", "prints JSON")],
    },
    Command {
        verb: "inbox",
        summary: "Prints the inbox",
        usage: &[
            "priory inbox [--unrouted] [--since SEQ] [--json]",
            "priory inbox read SEQ",
        ],
        about: "Prints the inbox, or the events that reached no task. read marks a report line read, so it leaves the desk.",
        flags: &[
            ("--unrouted", "only the events that reached no task"),
            ("--since SEQ", "only the lines after SEQ"),
            ("--json", "prints JSON"),
        ],
    },
    Command {
        verb: "post",
        summary: "Stores a report line on the inbox",
        usage: &["priory post [--title TITLE] SOURCE LINE"],
        about: "Stores one report line on the inbox for a person to read. The desk row shows its title, or the line's first sentence without one.",
        flags: &[(
            "--title TITLE",
            "the line's title, one line of at most 80 characters",
        )],
    },
    Command {
        verb: "attach",
        summary: "Attaches your terminal to a task's agent",
        usage: &[
            "priory attach (TASK | --run RUN) [--read-only] [--print]",
            "priory attach TASK --read-only --follow [--print]",
        ],
        about: "Attaches your terminal to a task's agent, or prints the command that would. It wakes an asleep task first, unless --read-only. A kept run takes only --read-only. With --follow, it attaches to each of the task's runs until the task ends.",
        flags: &[
            (
                "--run RUN",
                "attaches to this run instead of the task's latest",
            ),
            ("--read-only", "watches without typing, and wakes nothing"),
            (
                "--follow",
                "waits for the next run between runs, and exits when the task ends",
            ),
            ("--print", "prints the command instead"),
        ],
    },
    Command {
        verb: "screen",
        summary: "Prints what a task's agent shows now",
        usage: &["priory screen [DIR] (TASK | --run RUN) [--history N] [--json]"],
        about: "Prints what a task's agent shows now, with secrets hidden.",
        flags: &[
            ("--run RUN", "this run instead of the task's latest"),
            ("--history N", "adds N lines of scrollback"),
            ("--json", "prints JSON"),
        ],
    },
    Command {
        verb: "seen",
        summary: "Records a person's visit to the desk",
        usage: &["priory seen [--person NAME] [--at TIME] [--task ID]"],
        about: "Records a person's visit to the desk, for Since you looked, or to one task, which clears its changed mark.",
        flags: &[
            ("--person NAME", "whose visit"),
            ("--at TIME", "when, instead of now"),
            ("--task ID", "records a visit to this task only"),
        ],
    },
    Command {
        verb: "wait",
        summary: "Waits for the state's revision to change",
        usage: &["priory wait --since REV [--timeout D]"],
        about: "Prints the state's revision once it differs from REV, or the same revision after the timeout.",
        flags: &[
            ("--since REV", "the revision to wait past"),
            ("--timeout D", "how long to wait, 25 seconds by default"),
        ],
    },
    Command {
        verb: "snooze",
        summary: "Hides a desk item for a while",
        usage: &[
            "priory snooze (ask | blocked | failed | prompt) ID (--for DURATION | --until TIME | --clear)",
        ],
        about: "Hides a desk item until then, or brings it back. An ask's ID is the id priory asks lists.",
        flags: &[
            ("--for DURATION", "hides it for DURATION"),
            ("--until TIME", "hides it until TIME"),
            ("--clear", "brings it back"),
        ],
    },
    Command {
        verb: "ack",
        summary: "Acknowledges an alarm or a warning on the desk",
        usage: &["priory ack KIND ID [--person NAME]"],
        about: "Records who saw a desk alarm or warning and when, without resolving it. It sorts after the unacknowledged items of its priority.",
        flags: &[("--person NAME", "who saw it, me by default")],
    },
    Command {
        verb: "quiet",
        summary: "Silences every notification for a time",
        usage: &["priory quiet --for DURATION", "priory quiet --off"],
        about: "Sends no notification and no repeat until DURATION ends, and acknowledges nothing. Each unacknowledged alarm notifies again once when it ends. A second quiet replaces the end.",
        flags: &[
            (
                "--for DURATION",
                "how long it lasts, such as 1h, at most 7 days",
            ),
            ("--off", "ends the quiet now"),
        ],
    },
    Command {
        verb: "todo",
        summary: "Keeps your own to-dos on the desk",
        usage: &[
            "priory todo add TEXT [--band B] [--due TIME]",
            "priory todo done ID",
            "priory todo list [--json]",
        ],
        about: "Adds a to-do of your own to the desk, marks it done, or lists them.",
        flags: &[
            ("--band B", "the band it shows in"),
            ("--due TIME", "when it is due"),
            ("--json", "prints JSON"),
        ],
    },
    Command {
        verb: "search",
        summary: "Finds tasks by what they are about",
        usage: &["priory search QUERY [--state STATE[,STATE...]] [--limit N]"],
        about: "Finds tasks by what they are about.",
        flags: &[
            (
                "--state STATE",
                "only tasks in these states, comma separated",
            ),
            ("--limit N", "at most N tasks"),
        ],
    },
];
