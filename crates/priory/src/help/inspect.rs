use super::Command;

pub const COMMANDS: &[Command] = &[
    Command {
        verb: "runs",
        summary: "Prints every run",
        usage: &["priory runs [--json]"],
        about: r#"Prints every run, one row each.

A row holds its id, task, step, tmux session, harness session (a Codex run's thread), started,
ended, how it ended, the hash and kit commit of the factory's skills, instructions and memories it
got, the commit of the memories repository it got, the sandbox its agent started in, or `-`, and
the Claude account it ran on, `main` unless `[accounts] pick = "room"` started it on another.

`priory runs --json` prints every run as `/api/runs?all=1` serves it, with its task, outcome,
model, tokens, `account` and `usage`. `usage` holds `cpu_usec`, `user_usec` and `system_usec` (CPU time in
microseconds), `memory_peak`, `io_read`, `io_write` and `disk` (bytes).

A value Priory did not measure is `null`, never 0: a run outside a scope has `null` for all but
`disk`. `priory task TASK --json` shows the same `usage` on each of its runs, and the task's own
`usage`: CPU and IO summed over its runs, the highest `memory_peak`, and the `disk` of its last run
that measured one."#,
        see: &[
            "daemon/skills.md#what-a-run-records",
            "daemon/sandboxes.md",
            "daemon/room.md#what-each-run-used",
            "daemon/spend.md#picking-an-account-with-room",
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
per line.

It writes a line break in a field as `\n` and a backslash as `\\`. Read it when a code step failed,
or to read what a `staged` action would have done."#,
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
        about: r#"Prints, oldest first, what the window's tasks concluded and what people answered and said, for a
nightly dream to read.

It redacts the text, and prints at most `N` bytes."#,
        see: &["reference/memories.md#priory-recap"],
        flags: &[
            (
                "--since <instant-or-duration>",
                "the window, 24h by default",
            ),
            ("--max-bytes N", "at most N bytes, 200000 by default"),
            (
                "--outcome",
                "one line instead, for the code step before a dream: empty when nothing is worth a dream, else day",
            ),
        ],
    },
    Command {
        verb: "report",
        summary: "Stores and reads reports, or measures steps",
        usage: &[
            "priory report put TASK FILE|- [--link TITLE=URL]...",
            "priory report show [TASK | --series SERIES [--date YYYY-MM-DD]] [--json]",
            "priory report list [--series SERIES] [--abbot ABBOT] [--json]",
            "priory report pick PICK OPTION --expected REVISION [--task TASK]",
            "priory report comment ROW --expected REVISION TEXT [--task TASK]",
            "priory report comment --anchor KIND [--section SECTION] [--label LABEL] [--index N] --expected REVISION TEXT --task TASK",
            "priory report comment --batch FILE",
            "priory report (reply COMMENT TEXT | resolve COMMENT | reopen COMMENT) [--task TASK]",
            "priory report [DIR] --workflow <name> [--since <instant-or-duration>] [--cost] [--by lane]",
            "priory report risk [DIR] [--workflow <name>] [--since <instant-or-duration>] [--by lane] [--json]",
            "priory report attention [--since <instant-or-duration>] [--by workflow|lane|kind] [--json]",
            "priory report asks [--since <instant-or-duration>] [--json]",
            "priory report intake [--since <instant-or-duration>] [--json]",
            "priory report consults [--since <instant-or-duration>] [--json]",
            "priory report debates [DIR] [--since <instant-or-duration>] [--json]",
        ],
        about: r#"Stores and reads the reports workflows write, acts on their picks and comments, or measures
steps.

`put` stores a report a workflow wrote, `show` prints the last one, and `list` lists them by
headline. They include every runner's reports: `TASK` is `<runner>:<number>` for another runner's.
`list --series` and `--abbot` keep the reports of one series or one abbot, and `list --series` also
lists the runs of that series that wrote no report, under `missing`. `show --series` prints the
series' newest report, or with `--date` the last one written of that date, and fails naming the
nearest dates when that date has none. `show` prints a section's block as text: each number or
chart point on a line, a table in aligned columns, and prose line by line.

`pick` picks an option of a report, and `comment` comments on a row, or with `--anchor` on any
part: `headline`, a `stat` or `chart` point by `--label`, a `prose` paragraph, a `table` row or a
`row` without an id by `--index`, each in `--section`. `comment --batch` sends up to 20 comments on
one report from a JSON file, as `POST /api/reports/comments` takes them: it stores all or none and
wakes the report's agent once. `show` prints every thread under Comments.
`reply`, `resolve` and `reopen` act on a comment. On another runner's report, `COMMENT` is `<runner>:<id>`, and the write
goes to that runner through the log. A run cannot write on another runner's report.

The other forms measure: `--workflow` prints outcome counts and rates per step, `risk` the share of
tasks judged wrong per irreversible step, and `attention` the person-minutes per merged pull
request. `asks`, `intake`, `consults` and `debates` print how auto answers, `pre` scripts,
investigators and debate steps did."#,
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
            (
                "--link TITLE=URL",
                "adds a link to the report put stores, checked and warned on as priory ask does",
            ),
            (
                "--anchor KIND",
                "with comment: the kind of part, row, headline, stat, chart, prose or table",
            ),
            (
                "--batch FILE",
                "with comment: sends the comments of a JSON file of report, revision, call and comments together",
            ),
            ("--section SECTION", "with --anchor: the section's id"),
            (
                "--label LABEL",
                "with --anchor stat or chart: the number's or the point's label",
            ),
            (
                "--index N",
                "with --anchor prose, table or row: the paragraph's or row's place, from 0",
            ),
            (
                "--expected REVISION",
                "refuses it once the report's revision differs",
            ),
            (
                "--task TASK",
                "the report a pick or comment is on: a number here, RUNNER:TASK on another runner; needed when reports of more than one machine hold the pick or row",
            ),
            (
                "--series SERIES",
                "lists only the reports of that series, such as trigger/morning, and its runs that wrote none; show prints its newest report",
            ),
            (
                "--abbot ABBOT",
                "lists only the reports that abbot wrote, by its id, and those with no writer whose series is a trigger it owns in PRIORY_FACTORY's factory",
            ),
            (
                "--date YYYY-MM-DD",
                "with show --series, the report of that date, the last written when it has several",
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
            "priory costs [DIR] [--since <instant-or-duration>] [--by workflow|agent|model|machine|repo|lane|task] [--machine RUNNER] [--json]",
        ],
        about: r#"Prints the cost and the work merged per day, the cost split by one dimension, then each spend
cap with what it spent."#,
        see: &["daemon/trace.md#costs", "daemon/spend.md"],
        flags: &[
            ("--since <instant-or-duration>", "the window"),
            ("--by", "the dimension to split by"),
            (
                "--machine RUNNER",
                "counts only that runner's costs and merges",
            ),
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
        about: r#"Grades a task's finished runs with the factory's scorers, or calibrates a scorer."#,
        see: &[
            "daemon/score.md",
            "daemon/score.md#every-ended-task-of-a-trigger",
            "daemon/score.md#calibration",
            "daemon/score.md#calibrating-a-decision-scorer",
        ],
        flags: &[
            ("--scorer NAME", "only this scorer"),
            (
                "--budget USD",
                "the most a judge may spend; a judge needs it",
            ),
            ("--json", "prints JSON"),
            (
                "--trigger NAME",
                "grades each task of the trigger whose current generation ended, skipping the runs each scorer already graded, and prints how many tasks are left; each row names its task",
            ),
            (
                "--limit N",
                "with --trigger, stops after N tasks that call a model; 10 when unset",
            ),
            (
                "--calibrate SCORER",
                "measures a judge, an intent scorer or a decision scorer against a person's labels",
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
        about: r#"Measures the triage, intake or asks decision model against a person's labeled cases, requests or
asks."#,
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
        about: r#"Captures, replays and compares benchmark cases.

`capture` turns a past task into a benchmark case, and `replay` plays one case. With `FILE`, it
compares two commits of the factory on a benchmark."#,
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
        verb: "cases",
        summary: "Mines cases from a repository's past commits, and seals a share of them",
        usage: &[
            "priory cases mine [REPO] --out DIR --state DIR [--commit REV]... [--since REV] [--stop-at N] [--minutes N] [--tries N] [--sealed DIR] [--work DIR] [--target DIR] [--workflow NAME] [--ends-at STEP] [--repo OWNER/NAME]",
            "priory cases seal BANK --sealed DIR --salt FILE [--share FRACTION]",
        ],
        about: r#"Mines cases from a repository's past commits, and seals a share of them.

`mine` tries each commit that is not a merge or a release, newest first. A commit whose added
Rust tests pass 3 times at the commit, and fail or do not compile on its parent with only the
tests applied, becomes a case folder in the `--out` folder, with its tests and the fixtures they
read in `hidden.patch`. No model runs, but the old commits' code runs as you, with no sandbox. It
logs each commit tried in `mined.jsonl` in the `--state` folder, which also holds the worktree it
makes and the cargo target, outside the case bank and every git checkout. It builds and tests in
four phases: the commit, then the parent with the hidden files, each in its own target folder.
Each run works for `--minutes` and resumes the phases an earlier run left. It skips the commits
already logged and the cases in `--sealed`, and prints how many it tried, the valid cases by kind
and the others by reason. It exits 75 when a commit is left to try again: run it again, as with
`priory memory acquire`. A signal stops it, with cargo and the tests cargo runs.

`seal` moves the cases that a salted hash of their key puts in the sealed share, 0.3 by default,
from BANK to DIR. It makes DIR with mode 700 and refuses one inside the bank or a git work tree.
It makes the salt FILE with mode 600 when it is missing, refuses a salt inside the bank or a git
work tree, and makes no new salt once DIR holds a sealed case. Seal a bank before you commit
it."#,
        see: &["reference/cases.md#mined-cases"],
        flags: &[
            ("--out DIR", "the case bank, where the cases go"),
            (
                "--state DIR",
                "where the log, the worktree and the target go, outside the bank",
            ),
            ("--commit REV", "a commit to try, instead of the history"),
            ("--since REV", "try only the commits after REV"),
            (
                "--stop-at N",
                "stop once DIR and the `--sealed` folder hold N cases",
            ),
            (
                "--minutes N",
                "how long one run works, 9 by default, so it ends inside a 10 minute memory grant",
            ),
            (
                "--tries N",
                "the tries a commit gets before a timeout or a fault is its verdict, 3 by default",
            ),
            (
                "--work DIR",
                "a new folder for the worktree to build in, STATE/work by default",
            ),
            (
                "--target DIR",
                "the cargo target folder, STATE/target by default",
            ),
            (
                "--workflow NAME",
                "the workflow a case names, implement by default",
            ),
            (
                "--ends-at STEP",
                "the step a replay ends at, open-pr by default",
            ),
            ("--repo OWNER/NAME", "the repository a case names"),
            (
                "--sealed DIR",
                "where the sealed cases go. `mine` skips the commits whose case is there",
            ),
            ("--salt FILE", "the salt of the hash"),
            (
                "--share FRACTION",
                "the share of cases to seal, 0.3 by default",
            ),
        ],
    },
    Command {
        verb: "improve",
        summary: "Names a workflow's weakest step, with the runs that show it",
        usage: &[
            "priory improve evidence [DIR] --workflow <name> [--since <instant-or-duration>] [--task TASK] [--out FILE]",
        ],
        about: r#"Names the weakest step of a workflow, with the runs that show it.

`evidence` prints a report in the shape `priory report put` stores: the step whose wrong tasks
luck explains least, among the steps it chose from, how sure that is, the runs that show it and what they share. With too few
runs, or no step that stands out, it names no step and says why. `--out` writes the same evidence
as JSON, and `--task` holds the chosen step for that improver task while it is active."#,
        see: &["daemon/verdicts.md#the-evidence-step"],
        flags: &[
            ("--workflow <name>", "the workflow to read"),
            (
                "--since <instant-or-duration>",
                "the window to read, 30 days by default",
            ),
            ("--task TASK", "the improver task the step is held for"),
            ("--out FILE", "where to write the evidence as JSON"),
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
        about: r#"Adds a recording to a run's result, or prints a task's evidence.

`evidence TASK` prints the task's items, oldest first: id, run, kind, caption, commit, bytes,
SHA-256, created, and `yes` when the task's latest approval covers it, else `-`.

`evidence add` adds an asciicast v2 recording inside the run's worktree to the run's result, once
it passes the admission checks. It refuses an image or a video."#,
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
                "the id of the task's item of the same kind it replaces, shown as its before",
            ),
            (
                "--json",
                "prints {\"evidence\": [...]}, each item as the API gives it",
            ),
        ],
    },
];
