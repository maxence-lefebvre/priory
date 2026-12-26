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
        about: r#"Prints the commands grouped by job, one line each. With `COMMAND`, prints its usage lines, what
it does and its flags, and ignores any words after it, so `priory help report put` prints
`report`'s page. `--help` or `-h` after any command, before a `--`, does the same. Each exits 0,
on stdout.

`priory help --json` prints every command, group by group, with its summary and each part of its
page: usage lines, description paragraphs, flags and the docs pages it names. The docs build the
command reference from it."#,
        see: &[],
        flags: &[("--json", "prints every command's page as JSON")],
    },
    Command {
        verb: "check",
        summary: "Checks the factory's files, or a repository's readiness",
        usage: &[
            "priory check [DIR] [--kit KIT] [--verbose] [--explain [--json]]",
            "priory check [DIR] --tokens",
            "priory check [DIR] --repo PATH [--json]",
        ],
        about: r#"Checks the factory's files and prints each problem with its file and line. `--kit KIT` also loads the kit checked out in
the folder `KIT`, a path from the current folder, as `[kit]` places its files, and fails when
`KIT` is not a folder: a skill name neither holds is then an error, the kit's files count toward
a Codex agent's limit, and each factory skill or memory that hides the kit's prints a warning.
It needs `[kit]`. A warning with a code prints as `warning[CODE]:`, such as `warning[green-trusts-any]:`, and prints
nothing once the file it is about acknowledges it. `--verbose` also prints each acknowledged warning with its
reason, and each acknowledgement whose warning no longer fires, as stale. It refuses `--tokens`.
`--explain` lists each irreversible step with what approves it, and the outcomes the daemon
verifies. A factory with a debate step gets a last table, each debate's worst case. A factory
with `[sandboxes]` gets a table of each workflow with its sandbox, its kind and its `read`,
`write` and `env`, or `-` for none. On a machine without `bwrap`, it refuses each workflow that
turns a sandbox on. A factory with `[secrets]` gets a table of each agent with its secrets and
the variables it gets, or `the person's own credentials` for an agent with no `secrets`, and
`credentials` in the JSON.

`priory check [DIR] --repo PATH [--json]`: scores what an unattended agent needs from the
repository at `PATH`, and prints each criterion missing with its fix. It only reads. `DIR` adds
the factory's `gate`.

`priory check [DIR] --tokens`: asks GitHub, with each declared secret, what it may do in each
repository it serves, and prints one line per pair: its verdict, scopes and expiry, never its
value. It reads each value from the variable the secret's `env` names. It exits 1 when a value
is unset or GitHub gives no answer within 15 seconds. Only a person runs it."#,
        see: &[
            "daemon/skills.md#checking-against-a-kit",
            "reference/keep-busy.md#zone-keys",
            "reference/workflows.md#irreversible-steps-and-their-gates",
            "reference/workflows.md#debate-steps",
            "daemon/sandboxes.md",
            "daemon/secrets.md",
            "reference/readiness.md",
            "daemon/secrets.md#what-a-token-may-do",
        ],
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
        about: r#"Prints the workflow `WORKFLOW` of the factory in `DIR` as a Mermaid flowchart."#,
        see: &[],
        flags: &[],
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
        about: r#"Prints each abbot of the factory in `DIR`: its id, name, lane, state, spend today (`$1.20 of
$4.00` with a `day` cap), how many of its items need you, how many it closed in the last 7 days,
and the triggers it owns, a schedule's with its next firing. When no rate prices a percent cap,
it ends with `caps: no rate, percent caps hold nothing`. With `--json`, each abbot carries its
`state` and `spend`, with `spend.unpriced` true in that case."#,
        see: &["reference/abbots.md", "reference/serve.md#abbots"],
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
        about: r#"`priory abbot [DIR] say ID TEXT`: publishes TEXT as a person's message to the abbot ID. A wake
of its messages that is active hears it; else it starts a wake through the abbot's triage.

`priory abbot [DIR] retire ID` and `priory abbot [DIR] resume ID`: turn off every trigger of the
abbot but its messages, its schedules included, and keep its journal, or turn them back on. Every
runner applies it as it reads the log."#,
        see: &[
            "reference/abbots.md#messages",
            "reference/abbots.md#retiring",
        ],
        flags: &[],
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
        about: r#"Prints every workflow as the Flows panels draw it, with the skills each step's runs get. `--kit
KIT` adds the skills of the kit checked out in the folder `KIT`, a path from the current folder,
and fails when it is not a folder."#,
        see: &["reference/serve.md#flows"],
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
        about: r#"Prints the resolved views."#,
        see: &["reference/views.md"],
        flags: &[("--json", "prints JSON, the only form")],
    },
    Command {
        verb: "cloud",
        summary: "Prints a setup script for a cloud environment",
        usage: &["priory cloud setup-script [DIR] [--agent NAME]"],
        about: r#"Prints a bash script for a Claude cloud environment's setup script. It writes the factory's
instructions and skills, the kit's first, under `~/.claude`, then runs each `[repos]`
`cloud_setup` script. With `[cloud] gateway = true`, it also merges the gateway's `priory`
server into `~/.claude.json` and `mcp__priory` into `permissions.allow` of
`~/.claude/settings.json`, with `python3`. `--agent` keeps the skills that agent gets. It
refuses a script over 64 KB."#,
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
        about: r#"`priory log intake-role ROLE`: prints the SQL that creates the intake's Postgres role, `ROLE`,
on a Postgres log. Pipe it into `psql` as the tables' owner, connected to the log's database
with its `search_path` on the log's schema. Running it again brings a role an older version made
to the current rights, and otherwise changes nothing. Run it again after an upgrade that adds a
type the intake publishes, such as `factory.intake.polled`: until then, the log refuses that
type and the intake prints the error and keeps polling. It sets no password: set one with `ALTER
ROLE ROLE PASSWORD`. The role holds at most 3 connections. `ROLE` is lowercase letters, digits
and underscores, at most 49 bytes, so the policy names stay under Postgres's 63.

`priory log gateway-role ROLE`: prints the SQL that creates the diocese gateway's Postgres role,
`ROLE`, as `priory log intake-role` does. The role reads every message, publishes only
`priory.run.called`, moves only the `priory.gateway` cursor, never sets a message's `seq`, and
holds at most 10 connections: one per write worker, its read of the log, and one spare. Set
`PRIORY_LOG_RESTRICTED=1` for the gateway that connects as it.

`priory log copy [DIR] --from herdr-bus PATH [--dry-run]`: copies the herdr-bus file at `PATH`
into the Postgres log the factory's `[log]` names, from its `url_env`, in one transaction. Each
message keeps its seq, id, body and published time, and each consumer keeps its cursor, so the
intake fires no schedule slot again and polls no baseline again. Later publishes get seqs past
the last copied one. It refuses a Postgres log that holds any message or cursor, and a failed
copy writes nothing. It prints the messages per output and the cursor per consumer. It refuses a
cursor past the last copied message, which a reader that acked during the copy leaves. It skips
taps, the bus's id, its outputs' descriptions and its requests' replies, which Postgres has no
place for. `--dry-run` prints the same counts and writes no message or cursor. Stop the intake
and every daemon on the factory first.

`priory log compact-role ROLE`: prints the SQL that creates the Postgres role that runs `priory
log compact`, as `priory log intake-role` does. The role reads every message and cursor, deletes
only `priory.journal.appended`, `priory.journal.put` and `priory.journal.pruned` messages, and
publishes nothing. Set `PRIORY_LOG_RESTRICTED=1` for the compaction that connects as it. The
intake's and the gateway's roles cannot delete.

`priory log compact [DIR] [--dry-run]`: deletes the journal messages that every reader's cursor
has passed and that no runner's journal keeps: entries that applied and that their trigger's
`keep` dropped since, and every put of a document but its latest. It deletes no other message:
never a refused write, a prune, or a trigger's last message that carried a keep. It replays the
log through the daemon's routing with and without them, and deletes only those whose removal
leaves the same journal tables, carried keeps and journal clock, so a runner that reads the log
from the start folds the same journals. It refuses to run while a runner of the factory has no
cursor on the log yet, and deletes nothing of a trigger whose task's Linear issue moved team. It
deletes the longest run of candidates, in log order, that passes the check, so one early message
whose removal would move the journal clock keeps every later candidate too. It prints the
messages and bytes per trigger and type, and how many it kept because removing them would change
the journal clock: a large `kept` count in a `--dry-run` shows that case. Each backend deletes
in one transaction. `--dry-run` prints the same and deletes nothing. When one reader's cursor
alone is the lowest and holds back messages it would delete, it names that reader and how many
messages. A run's shell cannot run it.

`priory log retire [DIR] CONSUMER [--output NAME]`: removes `CONSUMER`'s cursor on the log, so
`priory log compact` no longer waits for a reader that will never return. `--output` names the
output, `factory.intake` by default. It refuses a consumer the factory still configures (each
runner's `priory.RUNNER`, or `priory` in a factory of one runner), `priory.intake` and
`priory.gateway`, the consumer of a daemon running with this `PRIORY_HOME` (`priory.view.HOST`
for `priory daemon --view-only`), a consumer with no cursor there, and a herdr-bus tap. A daemon
with another `PRIORY_HOME` is not seen. While it runs, a daemon that starts with this
`PRIORY_HOME` waits for it. It prints the cursor it removed and the lowest cursor left. A reader
that comes back reads the log from its start, as a new runner does. On Postgres it needs the
log's owner role: the compaction role cannot delete a cursor. A run's shell cannot run it."#,
        see: &[
            "reference/factory.md#the-intakes-role",
            "design/diocese.md#database-roles",
            "journals.md#compact-the-log",
            "journals.md#retire-a-reader-that-holds-compaction-back",
        ],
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
