use super::Command;

pub const COMMANDS: &[Command] = &[
    Command {
        verb: "runs",
        summary: "Prints every run",
        usage: &["priory runs [--json]"],
        about: "Prints every run with its task, step, session and end.",
        flags: &[("--json", "prints JSON")],
    },
    Command {
        verb: "outbox",
        summary: "Prints every prompt",
        usage: &["priory outbox"],
        about: "Prints every prompt the daemon queued for a run.",
        flags: &[],
    },
    Command {
        verb: "waits",
        summary: "Prints each open wait",
        usage: &["priory waits"],
        about: "Prints each open wait with what it waits on.",
        flags: &[],
    },
    Command {
        verb: "actions",
        summary: "Prints each code step's and answer's action",
        usage: &["priory actions"],
        about: "Prints each code step's and each answer's action, with its status, error and output. Read it when a code step failed, or to read what a staged action would have done.",
        flags: &[],
    },
    Command {
        verb: "trace",
        summary: "Prints every trace record",
        usage: &["priory trace"],
        about: "Prints every trace record, one JSON object per line.",
        flags: &[],
    },
    Command {
        verb: "recap",
        summary: "Prints what a window's tasks concluded",
        usage: &["priory recap [--since <instant-or-duration>] [--max-bytes N] [--outcome]"],
        about: "Prints, oldest first, what the window's tasks concluded and what people answered and said, redacted, for a nightly dream to read.",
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
        about: "put, show and list store a report a workflow wrote, print the last one, or list them. pick, comment, reply, resolve and reopen act on a report. With --workflow, prints outcome counts and rates per step. risk prints the share of tasks judged wrong per irreversible step. attention prints the person-minutes per merged pull request and how long asks waited. asks prints, per trigger and auto_answer level, the share of auto answers overturned and of audit samples answered otherwise. intake prints, per trigger, the events matched and how many requests its pre script dropped, changed or failed on, each with its share. consults prints, per investigator, the consults that ended, the share it could not answer, their mean time, their cost and the reports it reused with no run, then the count per workflow step that asked. debates prints, per debate step, the debates that ended, the shares that agreed at the opening, agreed later or went to a person, and their cost.",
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
        about: "Prints the cost and the work merged per day, the cost split by one dimension, then each spend cap with what it spent.",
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
        about: "Prints how each grade's tasks turned out.",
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
        about: "Grades a task's finished runs with the factory's scorers. --trigger grades each ended task of a trigger that is left to grade, up to --limit tasks that call a model. --calibrate measures a judge or intent scorer against a person's labels.",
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
        about: "Measures the triage, intake or asks decision model against a person's labeled cases.",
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
        about: "capture turns a past task into a benchmark case, and replay plays one case. With FILE, compares two commits of the factory on a benchmark.",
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
        about: "Runs a prompt evaluation file against a real model.",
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
        about: "add adds an asciicast v2 recording inside the run's worktree to the run's result, once it passes the admission checks. With TASK, prints the task's evidence items, oldest first.",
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
