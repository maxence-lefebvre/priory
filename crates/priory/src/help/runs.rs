use super::Command;

pub const COMMANDS: &[Command] = &[
    Command {
        verb: "memory",
        summary: "Runs a heavy command once there is memory for it",
        usage: &["priory memory [(acquire | lease) [--gb N] [--timeout D] -- COMMAND...]"],
        about: r#"Runs a heavy command once the machine has the memory for it, or prints the grants. `acquire`
exits 75 when its wait passes the factory's `[memory] give_up_after`."#,
        see: &["daemon/room.md#memory-gate"],
        flags: &[
            ("--gb N", "the command's peak memory in GB"),
            ("--timeout D", "how long to wait for room"),
        ],
    },
    Command {
        verb: "gate",
        summary: "Runs the factory's gate in the run's worktree",
        usage: &["priory gate"],
        about: r#"Runs the factory's `gate` in the run's worktree, copies its output to the pane, and records its
exit code and first error line for the branch's head. A second failure in a row with the same
exit code and line asks a person."#,
        see: &["daemon/tools.md#proofs"],
        flags: &[],
    },
    Command {
        verb: "tldr",
        summary: "Sets a task's summary",
        usage: &["priory tldr TASK TEXT"],
        about: r#"Sets a task's summary by hand."#,
        see: &[],
        flags: &[],
    },
    Command {
        verb: "progress",
        summary: "Sets a task's progress fields",
        usage: &["priory progress TASK JSON"],
        about: r#"Sets a task's progress fields, as the `progress` tool does."#,
        see: &["reference/tools.md#progressgoal-acceptancecriteria-latestchange-nextaction"],
        flags: &[],
    },
    Command {
        verb: "ask",
        summary: "Stores an ask from a session Priory did not start",
        usage: &["priory ask ID JSON [--link TITLE=URL]..."],
        about: r#"Stores an ask from a session Priory did not start. Each `--link` adds a link after the ones
`links` in `JSON` lists, split at the first `=`, its kind inferred. It checks the links only
against the secrets of the factory its own `PRIORY_FACTORY` names, and warns on stderr when that
names no factory that loads."#,
        see: &[
            "reference/tools.md#asks-from-outside-priory",
            "reference/tools.md#links",
        ],
        flags: &[(
            "--link TITLE=URL",
            "adds a link to the ask, its kind inferred",
        )],
    },
    Command {
        verb: "journal",
        summary: "Reads and writes a trigger's journal",
        usage: &[
            "priory journal append --kind KIND [--trigger NAME] [BODY]",
            "priory journal read [--last N] [--since TIME] [--kind KIND] [--json] [--trigger NAME | --from NAME]",
            "priory journal put NAME [--trigger NAME] < BODY",
            "priory journal get [NAME] [--json] [--trigger NAME | --from NAME]",
            "priory journal prune [DIR] --trigger NAME",
            "priory journal import [DIR] TRIGGER [--entries FILE [--kind KIND] [--skip N]] [--document NAME FILE]... [--again]",
            "priory journal export TRIGGER --into FOLDER",
        ],
        about: r#"`priory journal append --kind KIND [--trigger NAME] [BODY]`: appends an entry to the journal of
the run's task's trigger, as `journal_append` does, from the pane where `PRIORY_SESSION` is set.
It reads the body from stdin when `BODY` is absent. A body that does not parse as JSON is
Markdown text. With `--trigger NAME`, a person appends to trigger `NAME`'s journal from their
own shell, as a one-entry `journal import --again` does: the message carries `$USER` and no
task, and the command checks the size limits and the credential screen before it publishes. It
loads the factory from `PRIORY_FACTORY` or the current folder. A run's shell refuses
`--trigger`.

`priory journal read [--last N] [--since TIME] [--kind KIND] [--json] [--trigger NAME | --from
NAME]`: prints the entries, one line each with its time, kind and body, as `journal_read`
returns them. `--json` prints the reply as JSON. `--from NAME` reads trigger `NAME`'s journal
through the daemon, which refuses it unless the run's trigger lists `NAME` in its `[journal] reads`. A person reads any trigger's journal from the state file with
`--trigger`, which a run's pane, where `PRIORY_SESSION` is set, refuses.

`priory journal put NAME [--trigger NAME] < BODY`: replaces the document `NAME` with stdin, as
`journal_put` does. `--trigger` writes trigger `NAME`'s journal as a person, as for `append`.

`priory journal get [NAME] [--json] [--trigger NAME | --from NAME]`: prints the document `NAME`
as it was put, or each document's name, size and time without it, as `journal_get` returns them.
`--from` and `--trigger` read another journal as for `read`. `--from` refuses `append` and
`put`.

`priory journal import [DIR] TRIGGER [--entries FILE [--kind KIND] [--skip N]] [--document NAME
FILE]... [--again]`: a person moves an automation's files onto trigger `TRIGGER`'s journal. With
`--kind`, each non-blank line of `--entries` is one JSON object and becomes an entry of kind
`KIND`; without it, each line is `{"kind": KIND, "body": BODY}`, as `journal export` writes it.
Each `--document` puts file `FILE` as document `NAME`. `--again` writes to a journal that
already holds entries or a named document, and `--skip N` leaves out the file's first `N`
entries. A run's shell, where `PRIORY_SESSION` is set, even to an empty value, refuses it.

`priory journal prune [DIR] --trigger NAME`: a person applies trigger `NAME`'s `keep` from the
factory on every runner at once, such as after shortening it. It publishes
`priory.journal.pruned` with that keep, and for a duration the time now minus it, before which
entries go. A run's shell refuses it.

`priory journal export TRIGGER --into FOLDER`: a person writes trigger `TRIGGER`'s journal in
the shape `journal import` reads. It writes the applied entries, oldest first, to
`FOLDER/entries.jsonl`, one `{"kind", "body"}` line each, and each document to
`FOLDER/documents/N`, numbered by name order. It prints the `priory journal import` command that
puts them back, with each document's name. It reads this runner's tables, refuses a file that
exists, and fails on a journal with no entry and no document. A run's shell refuses it."#,
        see: &[
            "reference/tools.md#journal_appendkind-body-journal_readlast-since-kind-trigger-journal_putname-body-and-journal_getname-trigger",
            "journals.md#2-import-the-files",
            "reference/triggers.md#journal",
        ],
        flags: &[
            (
                "--kind KIND",
                "the entry's kind, or only entries of this kind",
            ),
            ("--trigger NAME", "trigger NAME's journal, as a person"),
            ("--last N", "only the last N entries"),
            ("--since TIME", "only entries since TIME"),
            ("--json", "prints JSON"),
            (
                "--from NAME",
                "reads trigger NAME's journal through the daemon",
            ),
            (
                "--entries FILE",
                "the entries to import, one JSON line each",
            ),
            ("--skip N", "skips the first N entries"),
            (
                "--document NAME FILE",
                "imports FILE as document NAME; repeatable",
            ),
            ("--again", "imports into a journal that already has entries"),
            ("--into FOLDER", "where to write the journal"),
        ],
    },
    Command {
        verb: "mcp",
        summary: "Serves a run's or a person's MCP tools on stdio",
        usage: &[
            "priory mcp --session ID [--debate] [--gives-up] [--consult | --investigator]",
            "priory mcp --outside",
            "priory mcp --eval LOG [--describe TOOL TEXT]",
        ],
        about: r#"`priory mcp --session ID [--debate] [--gives-up] [--consult | --investigator]`: the MCP server
of one run, on stdio. `--gives-up` tells the agent what to do when the memory gate gives up.
`--debate` adds the `position` tool, for a debate turn's run. `--consult` adds the `consult`
tool; `--investigator` serves `result`, `memory` and `search` alone.

`priory mcp --outside`: the MCP server of a person's own session, which Priory did not start, on
stdio. It serves `desk`, `asks`, `task`, `ask`, `add`, `claim`, `answer` and `dismiss`. `answer`
and `dismiss` decide only an ask a lead could answer, recorded as the session's decision. It
exits 2 when `PRIORY_SESSION` is set, or when `PRIORY_HOME` or `PRIORY_DB` is unset or empty.
The daemon refuses `claim`, `answer` and `dismiss` from a run's process, even one that writes
the line to the socket itself.

`priory mcp --eval LOG [--describe TOOL TEXT]`: the fake MCP server of `priory eval`."#,
        see: &[
            "daemon/tools.md#the-mcp-server",
            "daemon/tools.md#the-outside-server",
            "daemon/tools.md#who-calls-a-persons-tool",
            "reference/prompt-evals.md#priory-mcp---eval",
        ],
        flags: &[
            ("--session ID", "serves this run's tools"),
            ("--debate", "adds the position tool, for a debate turn"),
            (
                "--gives-up",
                "tells the agent what to do when the memory gate gives up",
            ),
            ("--consult", "adds the consult tool"),
            ("--investigator", "serves result, memory and search alone"),
            ("--outside", "serves a person's own session"),
            (
                "--eval LOG",
                "the fake server of priory eval, logging to LOG",
            ),
            (
                "--describe TOOL TEXT",
                "replaces TOOL's description with TEXT",
            ),
        ],
    },
    Command {
        verb: "hook",
        summary: "Sends a harness hook signal to the daemon",
        usage: &[
            "priory hook EVENT",
            "priory hook StatusLine",
            "priory hook PreToolUse --outside",
            "priory hook SessionEnd --outside",
        ],
        about: r#"`priory hook EVENT`: sends one of the harness's hook signals to the daemon.

`priory hook StatusLine`: the status line command of a Claude run. It sends the `rate_limits` of
its input to the daemon as a usage cap's reading of the run in `PRIORY_SESSION`, and sends
nothing without one. It prints nothing and always exits 0.

`priory hook PreToolUse --outside`: the `PreToolUse` hook of a person's own session. It denies a
shell call that runs a verb only a person runs, and asks no daemon.

`priory hook SessionEnd --outside`: the `SessionEnd` hook of a person's own session. It asks the
daemon to release the keys the session claimed with the `claim` tool, prints nothing and always
exits 0. Without a daemon, the claims lapse at their time. In a run, where `PRIORY_SESSION` is
set, it does nothing, and the `priory-person` guard refuses it in a run's shell. The daemon
refuses the release from a run's process too."#,
        see: &[
            "daemon/signals.md",
            "daemon/spend.md#where-the-reading-comes-from",
            "daemon/tools.md#the-outside-hook",
        ],
        flags: &[("--outside", "the hook of a person's own session")],
    },
    Command {
        verb: "upgrade",
        summary: "Upgrades or rolls back priory, and helps an automatic upgrade",
        usage: &[
            "priory upgrade PATH",
            "priory upgrade --release VERSION",
            "priory upgrade --rollback [--yes]",
            "priory upgrade retry VERSION",
            "priory upgrade resume",
            "priory upgrade probe DIR",
            "priory upgrade startable DIR [ADDR]",
        ],
        about: r#"`priory upgrade PATH`: stages the build at `PATH`, which no attestation proves, and returns. The
daemon installs it at its next quiet moment, as an automatic upgrade, even without `[upgrade]`.
It refuses a version older than its own, and exits 1 when no daemon answers.

`priory upgrade --release VERSION`: downloads and verifies the release `VERSION` of any channel,
as the daemon does, then stages it as `priory upgrade PATH` does.

`priory upgrade --rollback [--yes]`: says which binary and backups the last upgrade to this
version kept, and exits 1. With `--yes`, the upgrade's helper puts them back, refuses this
version from then on, and the command waits until it ended.

`priory upgrade retry VERSION`: forgets that an automatic upgrade to the version was refused or
put off, so the daemon tries it again. It exits 1 for a version that is neither. Only a person
runs `priory upgrade`.

`priory upgrade resume`: the helper of an automatic upgrade, which the daemon starts. It takes
the upgrade in progress to its end, and does nothing without one.

`priory upgrade probe DIR`: migrates the state and opens the log, on the copies an upgrade's
rehearsal makes.

`priory upgrade startable DIR [ADDR]`: exits 1 when a daemon could not start in this
environment: the factory does not load, `PRIORY_DB` is unset, a token or a webhook secret is
unset, or the `[serve]` address is taken. `ADDR` is the address the running daemon holds, which
counts as free."#,
        see: &["daemon/upgrades.md#a-persons-upgrade", "daemon/upgrades.md"],
        flags: &[
            (
                "--release VERSION",
                "downloads and verifies the release VERSION",
            ),
            ("--rollback", "says what a rollback would put back"),
            ("--yes", "with --rollback, rolls back"),
        ],
    },
];
