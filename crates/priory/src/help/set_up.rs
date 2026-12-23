use super::Command;

pub const COMMANDS: &[Command] = &[
    Command {
        verb: "--version",
        summary: "Prints the version",
        usage: &["priory --version"],
        about: "Prints the version of this binary. -V is the same.",
        flags: &[("--version", "prints the version")],
    },
    Command {
        verb: "help",
        summary: "Prints the commands, or one command's usage and flags",
        usage: &["priory help [COMMAND]"],
        about: "Without COMMAND, prints the commands grouped by job. With one, prints its usage lines, what it does and its flags, and ignores any words after it. --help or -h after any command, before a --, does the same. Both exit 0.",
        flags: &[],
    },
    Command {
        verb: "check",
        summary: "Checks the factory's files, or a repository's readiness",
        usage: &[
            "priory check [DIR] [--kit KIT] [--verbose] [--explain [--json]]",
            "priory check [DIR] --tokens",
            "priory check [DIR] --repo PATH [--json]",
        ],
        about: "Checks the factory's files and prints each problem with its file and line. A warning with a code, such as warning[green-trusts-any], prints nothing once the file it is about acknowledges it. With --repo, scores what an unattended agent needs from the repository at PATH and prints each missing criterion with its fix; it only reads. With --tokens, asks GitHub with each declared secret what it may do in each repository it serves, and prints its verdict, scopes and expiry, never its value.",
        flags: &[
            (
                "--explain",
                "lists each irreversible step with what approves it, and the outcomes the daemon verifies",
            ),
            ("--json", "prints the explanation or the score as JSON"),
            (
                "--kit KIT",
                "also checks the kit checked out in KIT: a skill name nobody holds fails, and its files count toward a Codex agent's limit",
            ),
            ("--repo PATH", "scores the repository at PATH instead"),
            (
                "--verbose",
                "also prints each warning the factory acknowledged, with its reason, and each stale acknowledgement",
            ),
            (
                "--tokens",
                "asks GitHub what each declared secret may do; only a person runs it",
            ),
        ],
    },
    Command {
        verb: "draw",
        summary: "Prints a workflow as a Mermaid flowchart",
        usage: &["priory draw [DIR] WORKFLOW"],
        about: "Prints the workflow WORKFLOW of the factory in DIR as a Mermaid flowchart.",
        flags: &[],
    },
    Command {
        verb: "links",
        summary: "Prints the factory's link rules",
        usage: &["priory links [DIR] [--json]"],
        about: "Prints the factory's link rules.",
        flags: &[("--json", "prints them as JSON")],
    },
    Command {
        verb: "abbots",
        summary: "Prints each abbot with what needs you, what it closed and its automations",
        usage: &["priory abbots [DIR] [--json]"],
        about: "Prints each abbot of the factory in DIR: its lane, state, spend today, how many of its items need you, how many it closed in the last 7 days, and each trigger it owns with its next firing.",
        flags: &[("--json", "prints them as JSON, with every item")],
    },
    Command {
        verb: "abbot",
        summary: "Says a message to an abbot, or retires or resumes it",
        usage: &[
            "priory abbot [DIR] say ID TEXT",
            "priory abbot [DIR] retire ID",
            "priory abbot [DIR] resume ID",
        ],
        about: "say publishes TEXT as a message to the abbot ID: a wake of its message already running hears it, else it starts a wake, through the abbot's triage. retire turns off every trigger of the abbot but its messages, and keeps its journal. resume turns them back on. Every runner applies a retire or resume as it reads the log.",
        flags: &[],
    },
    Command {
        verb: "schedules",
        summary: "Prints each schedule trigger with its next and last firing",
        usage: &["priory schedules [DIR] [--json]"],
        about: "Prints each schedule trigger with its next firing and its last one, with what decided it.",
        flags: &[("--json", "prints them as JSON")],
    },
    Command {
        verb: "flows",
        summary: "Prints every workflow as the Flows panels draw it",
        usage: &["priory flows [DIR] --json [--kit KIT]"],
        about: "Prints every workflow as the web view's Flows panels draw it, with the skills each step's runs get.",
        flags: &[
            ("--json", "prints JSON, the only form"),
            (
                "--kit KIT",
                "also lists the skills of the kit checked out in KIT",
            ),
        ],
    },
    Command {
        verb: "views",
        summary: "Prints the resolved views",
        usage: &["priory views [DIR] --json"],
        about: "Prints the factory's views, resolved.",
        flags: &[("--json", "prints JSON, the only form")],
    },
    Command {
        verb: "cloud",
        summary: "Prints a setup script for a cloud environment",
        usage: &["priory cloud setup-script [DIR] [--agent NAME]"],
        about: "Prints a bash script for a Claude cloud environment's setup script. It writes the factory's instructions and skills under ~/.claude. With [cloud] gateway = true, it also merges the gateway's priory server into ~/.claude.json and mcp__priory into permissions.allow of ~/.claude/settings.json, with python3. Then it runs each [repos] cloud_setup script. It refuses a script over 64 KB.",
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
        about: "intake-role, gateway-role and compact-role print the SQL that creates that Postgres role on the log; pipe it into psql as the tables' owner. copy moves a herdr-bus file into the factory's Postgres log in one transaction, keeping each message's seq and each cursor. compact deletes the journal messages every reader passed and no journal keeps. retire removes the cursor of a consumer no daemon reads as any more, so compact no longer waits for it.",
        flags: &[
            ("--from herdr-bus PATH", "the herdr-bus file to copy"),
            (
                "--output NAME",
                "the output whose cursor retire removes, the factory's by default",
            ),
            (
                "--dry-run",
                "prints what it would copy or delete, and changes nothing",
            ),
        ],
    },
];
