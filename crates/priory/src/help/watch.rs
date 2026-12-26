use super::Command;

pub const COMMANDS: &[Command] = &[
    Command {
        verb: "desk",
        summary: "Lists what waits on a person",
        usage: &["priory desk [--all] [--json]"],
        about: r#"Lists what waits on a person: asks, blocked and failed tasks, reports and to-dos."#,
        see: &["daemon/desk.md"],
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
        about: r#"`priory tasks [--all] [--lane <lane>] [--grade red|yellow|green] [--label KEY=VALUE]...
[--json]`: lists tasks in start order. A task parked by `priory adopt` shows only with `--all`.
It prints each task: id, key, workflow, step, state, band, lane, reason, position, generation,
the retirement time of a retired task, grade and the grade's reason. In a factory of several
runners, three more follow: runner, hold and when that runner was last alive. The position is
the task's queue place, from 1, when it is `queued` or `ready`. `--lane L` prints only the tasks
in lane `L`. `--label KEY=VALUE` prints only the tasks that carry that label, another runner's
tasks included unless `--lane` or `--grade` is given. Repeated, it prints the tasks that carry
every one, so `priory tasks --label focus=2026-12-04` lists the day's focus. `priory tasks
--json` prints every task, where `/api/tasks` leaves out the tasks that ended more than a week
ago.

`priory tasks --graph [TASK] [--mermaid]`: draws how tasks relate, as a tree or a Mermaid
flowchart."#,
        see: &[
            "daemon/sweep.md#retiring-asleep-tasks",
            "design/keep-busy.md#focus",
            "daemon/relations.md",
        ],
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
        about: r#"`TASK` is a task's number, its key, or `RUNNER:KEY`. `RUNNER:KEY` reads as its key's current
owner once another runner claimed it. A task another runner owns prints what the log knows of
it: its owner and `last_seen`, workflow, step, state, hold and hold reason, and the runner to
run `priory task KEY` on for its events and runs. With `--json`, it prints the task as
`/api/tasks/<runner>:<key>` serves it. A task of this machine prints one task with the events
routed to it, after a line for each time the daemon stopped its kept process and why. `--json`
adds its brief, plan, pull request, runs, asks, consults and debates, with each debate's
positions as they arrive."#,
        see: &[
            "daemon/sessions.md#when-a-kept-process-stops",
            "daemon/routing.md#the-tasks-inbox",
            "reference/serve.md#task-in-detail",
        ],
        flags: &[(
            "--json",
            "adds its brief, plan, pull request, runs, asks and consults",
        )],
    },
    Command {
        verb: "queue",
        summary: "Prints the waiting tasks in start order",
        usage: &["priory queue [DIR] [--json]"],
        about: r#"Prints the waiting tasks in start order, then the held ones: position, position in the band, id,
key, workflow, step, state, band, the band `[queue] age` moved it up to or `-`, lane and reason.
When a task is asleep, a blank line and an `asleep` table follow: id, key, since when it sleeps,
and what each open wait waits on and since when, or `an ask`. `priory queue DIR` reads the
factory in `DIR` too, so its up next includes schedule firings. After a blank line, it prints one
line for each lane with a `max_running`, such as
`lane OSS/priory: 2 of 2 running; max_running 2 mon-fri 08:00-18:00, no cap outside`. Outside the
window, the line reads `3 running, no cap now` or `3 of 6 running`."#,
        see: &["daemon/runs.md#queue"],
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
        about: r#"`priory pools [DIR] [--json]`: prints each pool's items in pick order, with each item's zone and
why the picker passes over it, then `green: picked as green whoever set its label` when
`[zones.green]` has `trust = "any"`, then the item it takes next. `--json` adds `picked_as`, the
zone a green item is picked in once the picker read who set it, `green`, the `[zones.green]`
`trust` or null, and per pool `off` and `down`, the reason the picker skips it while the intake
fails to poll its source for longer than `[intake] alarm_after`, or null.

`priory pools skip KEY [--until TIME]`: keeps the item of `KEY` out of the local runner's walk,
for good or until `TIME`, an RFC 3339 time. A second skip replaces the time.

`priory pools unskip KEY`: lets the local runner's picker take the item of `KEY` again after a
person skipped it or dropped its task.

`priory pools off NAME [DIR]` and `priory pools on NAME [DIR]`: stop and restart the picker's
walk of pool `NAME` on the local runner. The pool keeps filling while it is off. Both fail for a
name `keep-busy.toml` lacks, and for a pool another runner picks: run them on that runner. On a
shared pool they act on the local runner only, and the other runners keep picking it."#,
        see: &["daemon/runs.md#keep-busy"],
        flags: &[
            ("--json", "prints JSON"),
            ("--until TIME", "skip: until this RFC 3339 time"),
        ],
    },
    Command {
        verb: "runners",
        summary: "Prints each runner's lease, features and room",
        usage: &["priory runners [DIR] [--json]"],
        about: r#"Prints one row per runner file: when this machine last read its alive message, the features its
build names, its room and what it cannot start. The room comes from its newest want, with the
want's age. Ages count from log time, the newest alive message this machine read, while its
daemon runs and reaches the log, and from now while the daemon is stopped or cut off from the
log. A runner whose want is 3 minutes old or older shows `no room: its want is 4m old`, and one
with no want `no room: no want`. On a view-only machine and in a factory of one runner, every
room shows as `unknown`, since that machine keeps no wants. `--json` gives `unknown`, its reason
or null, and each runner `alive`, `alive_age_seconds`, `features`, `room`, true only for a live
want and null when unknown, and `want` with `age_seconds`, `live`, `room`, `full` and `clones`,
or null."#,
        see: &["daemon/runners.md#room-on-the-log"],
        flags: &[("--json", "prints JSON")],
    },
    Command {
        verb: "inbox",
        summary: "Prints the inbox",
        usage: &[
            "priory inbox [--unrouted] [--since SEQ] [--json]",
            "priory inbox read SEQ",
        ],
        about: r#"`priory inbox [--unrouted] [--since SEQ] [--json]`: prints the inbox, or the events that reached
no task. It prints each entry, oldest first: seq, type, subject, task, outcome and line.

`priory inbox read SEQ`: marks a report line read, so it leaves the desk. On a runner of
several, a note of its own leaves the desks of view-only machines too. On a view-only machine,
the read goes through its daemon, and another runner's note leaves that runner's desk and every
other view-only machine's."#,
        see: &["daemon/routing.md#events-that-reach-no-task"],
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
        about: r#"Stores one report line on the inbox for a person to read. The desk row shows `TITLE`, one line
of at most 80 characters, or the line's first sentence without one, cut at a word. Only Priory
itself posts as `autopilot`, `cli`, `factory`, `github`, `intake`, `keep-busy`, `linear`,
`notify`, `priory`, `schedule`, `slack`, `stall` or `upgrade`, so the command refuses those
sources. `SOURCE` is 1 to 32 lowercase letters, digits or hyphens, and `LINE` is one line of at
most 4,000 characters: a longer one is refused. It prints the line's inbox seq."#,
        see: &["daemon/desk.md#reports"],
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
        about: r#"`priory attach (TASK | --run RUN) [--read-only] [--print]`: attaches your terminal to a task's
agent, or prints the command that would. It wakes an asleep task first. With `--read-only`, it
fails on an asleep task and names the command that wakes it. On a kept run, it attaches only
with `--read-only`, and wakes nothing. Only a person runs it without `--read-only`: the guard
refuses it in a run's shell, and the daemon records no attach from a run's process.

`priory attach TASK --read-only --follow [--print]`: attaches read-only to each of the task's
runs in turn, and prints what the task waits on between them. It exits 0 when the task ends or
when you detach. It needs `--read-only`, and takes no `--run`."#,
        see: &[
            "daemon/sessions.md#attaching-to-a-run",
            "daemon/sessions.md#kept-runs",
            "daemon/sessions.md#following-a-task-across-its-runs",
        ],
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
        about: r#"Prints what a task's agent shows now, with secrets hidden."#,
        see: &[],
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
        about: r#"Records a person's visit to the desk, which each task's changed mark counts from, or with
`--task` to one task, which clears its changed mark. An `--at` no later than the stored visit
changes nothing, and one later than now counts as now. Without `--task` it feeds Since you looked. It counts as a look with a person behind
it, which moves History's line."#,
        see: &["daemon/desk.md#visits-and-changed-marks"],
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
        about: r#"Prints the state's revision once it differs from `REV`, or the same revision after the timeout,
25 seconds by default."#,
        see: &["daemon/serve.md#waiting-for-a-change"],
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
        about: r#"Hides a desk item until then, or brings it back. An ask's `ID` is the id `priory asks` lists, a
number or an outside ask's name."#,
        see: &["daemon/desk.md#snooze"],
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
        about: r#"Records that `NAME`, `me` by default, saw a desk alarm or warning, without resolving it. `ID` is
the id the desk lists. It refuses an item the desk does not list, a caution or an info item, and
another runner's ask. An acknowledged item sorts after the unacknowledged items of its priority."#,
        see: &["daemon/desk.md#acknowledge"],
        flags: &[("--person NAME", "who saw it, me by default")],
    },
    Command {
        verb: "quiet",
        summary: "Silences every notification for a time",
        usage: &["priory quiet --for DURATION", "priory quiet --off"],
        about: r#"Sends no notification and no repeat for `DURATION`, such as `1h`, at most 7 days, and
acknowledges nothing. Each unacknowledged alarm notifies again once when it ends. A second quiet
replaces the end. `priory quiet --off` ends it now. Only a
person runs it: it refuses inside a run. It refuses any other argument."#,
        see: &["daemon/desk.md#quiet"],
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
        about: r#"Adds a to-do of your own to the desk, marks it done, or lists them."#,
        see: &["daemon/desk.md#to-dos"],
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
        about: r#"Finds tasks by what they are about."#,
        see: &["daemon/search.md"],
        flags: &[
            (
                "--state STATE",
                "only tasks in these states, comma separated",
            ),
            ("--limit N", "at most N tasks"),
        ],
    },
];
