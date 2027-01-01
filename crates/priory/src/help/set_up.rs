use super::Command;

pub const COMMANDS: &[Command] = &[
    Command {
        verb: "--version",
        summary: "Prints the version",
        usage: &["priory --version"],
        about: r#"Prints the version of this binary. `-V` is the same."#,
        see: &[],
        flags: &[("--version", "prints the version")],
    },
    Command {
        verb: "help",
        summary: "Prints the commands, or one command's usage and flags",
        usage: &["priory help [COMMAND]", "priory help --json"],
        about: r#"Prints the commands grouped by job, one line each.

With `COMMAND`, prints its usage lines, what it does, its flags and the docs pages it names, and
ignores any words after it, so `priory help report put` prints `report`'s page. `--help` or `-h`
after any command, before a `--`, does the same. Each exits 0, on stdout."#,
        see: &[],
        flags: &[(
            "--json",
            "prints every command, group by group, with its summary and each part of its page: usage lines, description paragraphs, flags and docs pages; the docs build the command reference from it",
        )],
    },
    Command {
        verb: "check",
        summary: "Checks the factory's files, or a repository's readiness",
        usage: &[
            "priory check [DIR] [--kit KIT] [--verbose] [--explain [--json]]",
            "priory check [DIR] --tokens",
            "priory check [DIR] --repo PATH [--json]",
        ],
        about: r#"Checks the factory's files and prints each problem with its file and line.

A warning with a code prints as `warning[CODE]:`, such as `warning[green-trusts-any]:`, and prints
nothing once the file it is about acknowledges it.

With `--explain`, a table after the verified outcomes lists each step with its stage and whether
its `stage` key or the rule gave it, `key` or `rule`, and `stages` in the JSON. A factory with a
debate step gets a last table, each debate's worst case. A
factory with `[sandboxes]` gets a table of each workflow with its sandbox, its kind and its `read`,
`write` and `env`, or `-` for none. On a machine without `bwrap`, it refuses each workflow that
turns a sandbox on.

A factory with `[secrets]` gets a table of each agent with its secrets and the variables it gets,
or `the person's own credentials` for an agent with no `secrets`, and `credentials` in the JSON."#,
        see: &[
            "daemon/skills.md#checking-against-a-kit",
            "reference/keep-busy.md#zone-keys",
            "reference/workflows.md#irreversible-steps-and-their-gates",
            "reference/workflows.md#debate-steps",
            "reference/workflows.md#stages",
            "daemon/sandboxes.md",
            "daemon/secrets.md",
            "reference/readiness.md",
            "daemon/secrets.md#what-a-token-may-do",
        ],
        flags: &[
            (
                "--explain",
                "lists each irreversible step with what approves it, the outcomes the daemon verifies and each step's stage",
            ),
            ("--json", "prints the explanation or the score as JSON"),
            (
                "--kit KIT",
                "also checks the kit checked out in the folder KIT, as [kit] places its files: a skill name neither holds fails, and its files count toward a Codex agent's limit",
            ),
            (
                "--repo PATH",
                "scores what an unattended agent needs from the repository at PATH, and prints each missing criterion with its fix; it only reads, and DIR adds the factory's gate",
            ),
            (
                "--verbose",
                "also prints each acknowledged warning with its reason, and each acknowledgement whose warning no longer fires, as stale",
            ),
            (
                "--tokens",
                "asks GitHub what each declared secret may do in each repository it serves, and prints its verdict, scopes and expiry, never its value; it reads each value from the variable the secret's env names, exits 1 when a value is unset or GitHub gives no answer within 15 seconds, and only a person runs it",
            ),
        ],
    },
    Command {
        verb: "draw",
        summary: "Prints a workflow as a Mermaid flowchart",
        usage: &["priory draw [DIR] WORKFLOW [--since <instant-or-duration>]"],
        about: r#"Prints the workflow `WORKFLOW` of the factory in `DIR` as a Mermaid flowchart, with each
stage's steps in a subgraph: Plan, Build, Review and Land, in that order, each only when it has a
step.

With `--since`, each edge also says how many tasks took it in the window, and the share of them
that a later label judged wrong."#,
        see: &[
            "reference/workflows.md#stages",
            "daemon/verdicts.md#edge-rates",
        ],
        flags: &[(
            "--since <instant-or-duration>",
            "labels each edge with its tasks and wrong share since then",
        )],
    },
    Command {
        verb: "links",
        summary: "Prints the factory's link rules",
        usage: &["priory links [DIR] [--json]"],
        about: r#"Prints the factory's link rules."#,
        see: &["reference/factory.md#links"],
        flags: &[("--json", "prints them as JSON")],
    },
    Command {
        verb: "abbots",
        summary: "Prints each abbot with what needs you, what it closed and its automations",
        usage: &["priory abbots [DIR] [--json]"],
        about: r#"Prints each abbot of the factory in `DIR`, one row each.

A row holds its id, name, lane, state, spend today (`$1.20 of $4.00` with a `day` cap), how many of
its items need you, how many it closed in the last 7 days, and the triggers it owns, a schedule's
with its next firing. When no rate prices a percent cap, it ends with
`caps: no rate, percent caps hold nothing`."#,
        see: &["reference/abbots.md", "reference/serve.md#abbots"],
        flags: &[(
            "--json",
            "prints them as JSON, with every item: each abbot carries its state and spend, with spend.unpriced true when no rate prices a percent cap",
        )],
    },
    Command {
        verb: "abbot",
        summary: "Says a message to an abbot, or retires or resumes it",
        usage: &[
            "priory abbot [DIR] say ID TEXT [--about REPORT]",
            "priory abbot [DIR] retire ID",
            "priory abbot [DIR] resume ID",
        ],
        about: r#"Says a message to an abbot, or retires or resumes it.

`say` publishes `TEXT` as a person's message to the abbot `ID`. A wake of its messages that is
active hears it; else it starts a wake through the abbot's triage. `--about` names the report the
message is about, as `priory report show` takes its task: the wake reads its date, series, task and
headline before the message. It refuses a report that no runner holds, and one the abbot neither
wrote nor owns the series of.

`retire` turns off every trigger of the abbot but its messages, its schedules included, and keeps
its journal. `resume` turns them back on. Every runner applies either as it reads the log."#,
        see: &[
            "reference/abbots.md#messages",
            "reference/abbots.md#retiring",
        ],
        flags: &[(
            "--about REPORT",
            "with say: the report the message is about, a task here or RUNNER:TASK",
        )],
    },
    Command {
        verb: "schedules",
        summary: "Prints each schedule trigger with its next and last firing",
        usage: &["priory schedules [DIR] [--json]"],
        about: r#"Prints each schedule trigger: its name, next firing, last firing and its outcome, key, task
and workflow."#,
        see: &["intake/schedule.md#next-firing"],
        flags: &[("--json", "prints them as JSON")],
    },
    Command {
        verb: "flows",
        summary: "Prints every workflow as the Flows panels draw it",
        usage: &["priory flows [DIR] --json [--kit KIT]"],
        about: r#"Prints every workflow as the Flows panels draw it, with the skills each step's runs get."#,
        see: &["reference/serve.md#flows"],
        flags: &[
            ("--json", "prints JSON, the only form"),
            (
                "--kit KIT",
                "also lists the skills of the kit checked out in the folder KIT, a path from the current folder; it fails when KIT is not a folder",
            ),
        ],
    },
    Command {
        verb: "views",
        summary: "Prints the resolved views",
        usage: &["priory views [DIR] --json"],
        about: r#"Prints the resolved views."#,
        see: &["reference/views.md"],
        flags: &[("--json", "prints JSON, the only form")],
    },
    Command {
        verb: "cloud",
        summary: "Prints a setup script for a cloud environment",
        usage: &["priory cloud setup-script [DIR] [--agent NAME]"],
        about: r#"Prints a bash script for a Claude cloud environment's setup script.

The script writes the factory's instructions and skills, the kit's first, under `~/.claude`, then
runs each `[repos]` `cloud_setup` script. With `[cloud] gateway = true`, it also merges the
gateway's `priory` server into `~/.claude.json` and `mcp__priory` into `permissions.allow` of
`~/.claude/settings.json`, with `python3`. It refuses a script over 64 KB."#,
        see: &["daemon/cloud.md#instructions-and-skills"],
        flags: &[("--agent NAME", "keeps the skills that agent gets")],
    },
    Command {
        verb: "log",
        summary: "Sets up, copies or compacts a Postgres log",
        usage: &[
            "priory log intake-role ROLE",
            "priory log gateway-role ROLE",
            "priory log copy [DIR] --from herdr-bus PATH [--dry-run]",
            "priory log compact-role ROLE",
            "priory log compact [DIR] [--dry-run]",
            "priory log retire [DIR] CONSUMER [--output NAME]",
        ],
        about: r#"Sets up, copies, compacts or trims a Postgres log.

`intake-role`, `gateway-role` and `compact-role` print the SQL that creates that role on the log.
Pipe it into `psql` as the tables' owner, connected to the log's database with its `search_path`
on the log's schema. Run it again after an upgrade that adds a type the intake publishes, such as
`factory.intake.polled`: until then, the log refuses that type.

`ROLE` is lowercase letters, digits and underscores, at most 49 bytes. The SQL sets no password:
set one with `ALTER ROLE ROLE PASSWORD`. Set `PRIORY_LOG_RESTRICTED=1` for the gateway or the
compaction that connects as its role.

`copy` copies the herdr-bus file at `PATH` into the Postgres log that `[log]` names, in one
transaction, with each message's seq and each consumer's cursor. It refuses a log that holds any
message or cursor. Stop the intake and every daemon on the factory first.

`compact` deletes the journal messages that every reader passed and that no runner's journal
keeps. `retire` removes a consumer's cursor, so `compact` no longer waits for a reader that will
never return. A run's shell cannot run either."#,
        see: &[
            "reference/factory.md#the-intakes-role",
            "design/diocese.md#database-roles",
            "adding-a-second-machine.md",
            "journals.md#compact-the-log",
            "journals.md#retire-a-reader-that-holds-compaction-back",
        ],
        flags: &[
            ("--from herdr-bus PATH", "the herdr-bus file to copy"),
            (
                "--output NAME",
                "the output whose cursor retire removes, factory.intake by default",
            ),
            (
                "--dry-run",
                "prints the same counts as copy or compact would, and writes or deletes nothing",
            ),
        ],
    },
];
