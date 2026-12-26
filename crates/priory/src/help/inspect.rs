use super::Command;

pub const COMMANDS: &[Command] = &[
    Command {
        verb: "runs",
        summary: "Prints every run",
        usage: &["priory runs [--json]"],
        about: r#"Prints every run: id, task, step, tmux session, harness session (a Codex run's thread), started,
ended, how it ended, the hash and kit commit of the factory's skills, instructions and memories
it got, the commit of the memories repository it got, and the sandbox its agent started in, or
`-`.

`priory runs --json` prints every run as `/api/runs?all=1` serves it, with its task, outcome,
model, tokens and `usage`. `usage` holds what the run used: `cpu_usec`, `user_usec` and
`system_usec` (CPU time in microseconds), `memory_peak`, `io_read`, `io_write` and `disk`
(bytes). A value Priory did not measure is `null`, never 0: a run outside a scope has `null` for
all but `disk`. `priory task TASK --json` shows the same `usage` on each of its runs, and the
task's own `usage`: CPU and IO summed over its runs, the highest `memory_peak`, and the `disk` of
its last run that measured one."#,
        see: &[
            "daemon/skills.md#what-a-run-records",
            "daemon/sandboxes.md",
            "daemon/room.md#what-each-run-used",
        ],
        flags: &[("--json", "prints JSON")],
    },
    Command {
        verb: "outbox",
        summary: "Prints every prompt",
        usage: &["priory outbox"],
        about: r#"Prints every prompt the daemon queued for a run: id, task, run, state and text, with newlines
shown as `\n`."#,
        see: &["daemon/outbox.md"],
        flags: &[],
    },
    Command {
        verb: "waits",
        summary: "Prints each open wait",
        usage: &["priory waits"],
        about: r#"Prints each open wait with what it waits on."#,
        see: &["daemon/waits.md#waits"],
        flags: &[],
    },
    Command {
        verb: "actions",
        summary: "Prints each code step's and answer's action",
        usage: &["priory actions"],
        about: r#"Prints each code step's and each answer's action, with its status, error and output, one action
per line. It writes a line break in a field as `\n` and a backslash as `\\`. Read it when a code
step failed, or to read what a `staged` action would have done."#,
        see: &["daemon/tools.md#code-steps"],
        flags: &[],
    },
    Command {
        verb: "trace",
        summary: "Prints every trace record",
        usage: &["priory trace"],
        about: r#"Prints every trace record, one JSON object per line."#,
        see: &["daemon/trace.md"],
        flags: &[],
    },
    Command {
        verb: "recap",
        summary: "Prints what a window's tasks concluded",
        usage: &["priory recap [--since <instant-or-duration>] [--max-bytes N] [--outcome]"],
        about: r#"Prints, oldest first, what the window's tasks concluded and what people answered and said,
redacted and at most `N` bytes, for a nightly dream to read. `--since` is `24h` and
`--max-bytes` is `200000` by default. `--outcome` prints one line instead, `empty` or `day`, for
the code step before a dream."#,
        see: &["reference/memories.md#priory-recap"],
        flags: &[
            (
                "--since <instant-or-duration>",
                "the window, 24h by default",
            ),
            ("--max-bytes N", "at most N bytes, 200000 by default"),
            (
                "--outcome",
                "one line instead: empty when nothing is worth a dream, else day",
            ),
        ],
    },
    Command {
        verb: "report",
        summary: "Stores and reads reports, or measures steps",
        usage: &[
            "priory report put TASK FILE|- [--link TITLE=URL]...",
            "priory report show [TASK] [--json]",
            "priory report list [--json]",
            "priory report pick PICK OPTION --expected REVISION [--task TASK]",
            "priory report comment ROW --expected REVISION TEXT [--task TASK]",
            "priory report (reply COMMENT TEXT | resolve COMMENT | reopen COMMENT) [--task TASK]",
            "priory report [DIR] --workflow <name> [--since <instant-or-duration>] [--cost] [--by lane]",
            "priory report risk [DIR] [--workflow <name>] [--since <instant-or-duration>] [--by lane] [--json]",
            "priory report attention [--since <instant-or-duration>] [--by workflow|lane|kind] [--json]",
            "priory report asks [--since <instant-or-duration>] [--json]",
            "priory report intake [--since <instant-or-duration>] [--json]",
            "priory report consults [--since <instant-or-duration>] [--json]",
            "priory report debates [DIR] [--since <instant-or-duration>] [--json]",
        ],
        about: r#"`priory report put TASK FILE|- [--link TITLE=URL]...`, `priory report show [TASK] [--json]`,
`priory report list [--json]`: stores a report a workflow wrote, prints the last one, or lists
them. They include every runner's reports, and `TASK` is `<runner>:<number>` for another
runner's. Each `--link` adds a link to the report's `links`, checked and warned on as `priory
ask` does.

`priory report pick PICK OPTION --expected REVISION [--task TASK]`, `priory report comment ROW
--expected REVISION TEXT [--task TASK]`, `priory report (reply COMMENT TEXT | resolve COMMENT |
reopen COMMENT) [--task TASK]`: picks an option of a report, comments on a row, or answers,
resolves or reopens a comment. `--task` names the report: a number for this machine's,
`<runner>:<number>` for another runner's. It is needed when reports of more than one machine
hold the pick or row. On another runner's report, `COMMENT` is `<runner>:<id>`, and the write
goes to that runner through the log of the factory that `PRIORY_FACTORY` or the current folder
holds. A run cannot write on another runner's report.

`priory report [DIR] --workflow <name> [--since <instant-or-duration>] [--cost] [--by lane]`:
prints outcome counts and rates per step, then the results the pre-review sent back, or tokens
and cost.

`priory report risk [DIR] [--workflow <name>] [--since <instant-or-duration>] [--by lane]
[--json]`: prints, for each irreversible step, the share of tasks through it that were judged
wrong.

`priory report attention [--since <instant-or-duration>] [--by workflow|lane|kind] [--json]`:
prints the person-minutes per merged pull request, how long asks waited, and the share of ended
tasks per trigger that were no-ops.

`priory report asks [--since <instant-or-duration>] [--json]`: prints, per trigger and
`auto_answer` level, the share of auto answers a person overturned and the share of audit
samples a person answered otherwise.

`priory report intake [--since <instant-or-duration>] [--json]`: prints, per trigger, the events
it matched and how many of their requests its `pre` script dropped, changed or failed on, each
beside its share.

`priory report consults [--since <instant-or-duration>] [--json]`: prints, per investigator, the
consults that ended, the share it could not answer beside its counts, their mean time, their
cost and the reports it reused with no run, then the count per workflow step that asked.

`priory report debates [DIR] [--since <instant-or-duration>] [--json]`: prints, per workflow
step, the debates that ended, the shares that agreed at the opening, agreed later or went to a
person, and their cost."#,
        see: &[
            "reference/tools.md#links",
            "daemon/reports.md",
            "daemon/runners.md#picking-and-commenting-on-another-runners-report",
            "daemon/trace.md#reports",
            "daemon/trace.md#risk",
            "daemon/trace.md#attention",
            "daemon/trace.md#asks",
            "daemon/trace.md#intake",
            "daemon/trace.md#consults",
            "daemon/debates.md#measuring-debates",
        ],
        flags: &[
            ("--json", "prints JSON"),
            ("--link TITLE=URL", "adds a link to the report put stores"),
            (
                "--expected REVISION",
                "refuses it once the report's revision differs",
            ),
            (
                "--task TASK",
                "the report a pick or comment is on: a number here, RUNNER:TASK on another runner",
            ),
            ("--workflow <name>", "the workflow to measure"),
            ("--since <instant-or-duration>", "the window to measure"),
            ("--cost", "prints tokens and cost instead"),
            ("--by", "splits the numbers by lane, workflow or kind"),
        ],
    },
    Command {
        verb: "costs",
        summary: "Prints the cost per day and each spend cap",
        usage: &[
            "priory costs [DIR] [--since <instant-or-duration>] [--by workflow|agent|model|machine|repo|lane] [--json]",
        ],
        about: r#"Prints the cost and the work merged per day, the cost split by one dimension, then each spend
cap with what it spent."#,
        see: &["daemon/trace.md#costs", "daemon/spend.md"],
        flags: &[
            ("--since <instant-or-duration>", "the window"),
            ("--by", "the dimension to split by"),
            ("--json", "prints JSON"),
        ],
    },
    Command {
        verb: "grades",
        summary: "Prints how each grade's tasks turned out",
        usage: &["priory grades [--since <instant-or-duration>] [--by lane] [--json]"],
        about: r#"Prints how each grade's tasks turned out."#,
        see: &["daemon/trace.md#grades"],
        flags: &[
            ("--since <instant-or-duration>", "the window"),
            ("--by lane", "splits the numbers by lane"),
            ("--json", "prints JSON"),
        ],
    },
    Command {
        verb: "score",
        summary: "Grades a task's runs with the factory's scorers",
        usage: &[
            "priory score [DIR] TASK [--scorer NAME] [--budget USD] [--json]",
            "priory score [DIR] --trigger NAME [--scorer NAME] [--budget USD] [--limit N] [--json]",
            "priory score [DIR] --calibrate SCORER [--budget USD] [--json]",
        ],
        about: r#"`priory score [DIR] TASK [--scorer NAME] [--budget USD] [--json]`: grades a task's finished runs
with the factory's scorers.

`priory score [DIR] --trigger NAME [--scorer NAME] [--budget USD] [--limit N] [--json]`: grades
each task of the trigger whose current generation ended, skipping the runs each scorer already
graded. It stops after `N` tasks that call a model, 10 by default, and prints how many tasks are
left. Each row names its `task`.

`priory score [DIR] --calibrate SCORER [--budget USD] [--json]`: measures a judge, an intent
scorer or a decision scorer against a person's labels. A judge needs
`--budget`."#,
        see: &[
            "daemon/score.md",
            "daemon/score.md#every-ended-task-of-a-trigger",
            "daemon/score.md#calibration",
            "daemon/score.md#calibrating-a-decision-scorer",
        ],
        flags: &[
            ("--scorer NAME", "only this scorer"),
            ("--budget USD", "the most a judge may spend"),
            ("--json", "prints JSON"),
            (
                "--trigger NAME",
                "grades each ended task of this trigger that a scorer has not graded",
            ),
            (
                "--limit N",
                "with --trigger, the most tasks that call a model; 10 when unset",
            ),
            (
                "--calibrate SCORER",
                "measures this judge or intent scorer against a person's labels",
            ),
        ],
    },
    Command {
        verb: "calibrate",
        summary: "Measures a decision model against labeled cases",
        usage: &[
            "priory calibrate triage [DIR] [--json]",
            "priory calibrate intake [DIR] [--json]",
            "priory calibrate asks [DIR] [--json]",
        ],
        about: r#"`priory calibrate triage [DIR] [--json]`: measures the triage decision model against a person's
labeled cases.

`priory calibrate intake [DIR] [--json]`: measures the intake decision model against a person's
labeled requests.

`priory calibrate asks [DIR] [--json]`: measures the asks decision model against a person's
labeled asks."#,
        see: &[
            "daemon/decisions.md#calibration",
            "daemon/decisions.md#calibrating-intake",
            "daemon/decisions.md#calibrating-asks",
        ],
        flags: &[("--json", "prints JSON")],
    },
    Command {
        verb: "bench",
        summary: "Captures, replays and compares benchmark cases",
        usage: &[
            "priory bench capture [DIR] TASK --into FOLDER",
            "priory bench replay [DIR] CASE --budget USD [--turn-timeout DURATION]",
            "priory bench FILE --base REF --head REF --budget USD [--runs N] [--case NAME] [--turn-timeout DURATION] [--post OWNER/NAME#N]",
        ],
        about: r#"`priory bench capture [DIR] TASK --into FOLDER`, `priory bench replay [DIR] CASE --budget USD
[--turn-timeout DURATION]`: turns a past task into a benchmark case, or plays one case.

`priory bench FILE --base REF --head REF --budget USD [--runs N] [--case NAME] [--turn-timeout
DURATION] [--post OWNER/NAME#N]`: compares two commits of the factory on a benchmark."#,
        see: &["daemon/bench.md"],
        flags: &[
            ("--into FOLDER", "where to write the case"),
            ("--budget USD", "the most the runs may spend"),
            ("--turn-timeout DURATION", "how long one turn may take"),
            ("--base REF", "the commit to compare against"),
            ("--head REF", "the commit to compare"),
            ("--runs N", "runs per case"),
            ("--case NAME", "only this case"),
            (
                "--post OWNER/NAME#N",
                "posts the result on this pull request",
            ),
        ],
    },
    Command {
        verb: "eval",
        summary: "Runs a prompt evaluation against a real model",
        usage: &["priory eval FILE --budget USD [--case NAME] [--runs N] [--model MODEL]"],
        about: r#"Runs a prompt evaluation file against a real model."#,
        see: &["reference/prompt-evals.md"],
        flags: &[
            ("--budget USD", "the most the runs may spend"),
            ("--case NAME", "only this case"),
            ("--runs N", "runs per case"),
            ("--model MODEL", "the model, instead of the file's"),
        ],
    },
    Command {
        verb: "evidence",
        summary: "Adds or prints a run's evidence",
        usage: &[
            "priory evidence add FILE --caption TEXT [--viewport WxH] [--scheme light|dark] [--replaces ID]",
            "priory evidence TASK [--json]",
        ],
        about: r#"`priory evidence TASK [--json]`: prints the task's evidence items, oldest first: id, run, kind,
caption, commit, bytes, SHA-256, created, and `yes` when the task's latest approval covers it,
else `-`. `--json` prints `{"evidence": [...]}`, each item as the API gives it.

`priory evidence add FILE --caption TEXT [--viewport WxH] [--scheme light|dark] [--replaces
ID]`: adds an asciicast v2 recording inside the run's worktree to the run's result, once it
passes the admission checks. It refuses an image or a video. `--viewport`, `--scheme` and
`--replaces` give the item its shot: the screen it was made on, its colour scheme and the id of
the task's item of the same kind it replaces."#,
        see: &[
            "reference/serve.md#evidence",
            "daemon/evidence.md",
            "daemon/evidence.md#what-an-item-was-made-at",
            "daemon/evidence.md#a-cast-the-agent-adds",
        ],
        flags: &[
            ("--caption TEXT", "what the recording shows"),
            (
                "--viewport WxH",
                "the screen it was made on, such as 390x844",
            ),
            ("--scheme light|dark", "the colour scheme it was made in"),
            (
                "--replaces ID",
                "the task's item it replaces, shown as its before",
            ),
            ("--json", "prints JSON"),
        ],
    },
];
