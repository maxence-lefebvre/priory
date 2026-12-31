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
        about: r#"Runs the factory's `gate` in the run's worktree, and records its result for the branch's head.

It copies the gate's output to the pane, and records its exit code and first error line. A second
failure in a row with the same exit code and line asks a person."#,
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
        usage: &["priory ask ID JSON [--link TITLE=URL]... [--plan FILE]..."],
        about: r#"Stores an ask from a session Priory did not start.

It checks the links only against the secrets of the factory its own `PRIORY_FACTORY` names, and
warns on stderr when that names no factory that loads. When the ask names a local Markdown file and
attaches none, stderr says so and names `--plan`. When a picture the ask names will not show because
of its own file, it stores nothing, prints each such picture and why on stderr, and exits 1."#,
        see: &[
            "reference/tools.md#asks-from-outside-priory",
            "reference/tools.md#links",
            "daemon/asks.md#plans-an-asker-attaches",
        ],
        flags: &[
            (
                "--link TITLE=URL",
                "adds a link after the ones links in JSON lists, split at the first =, its kind inferred",
            ),
            (
                "--plan FILE",
                "attaches a Markdown file beneath the command's folder, after the ones plans lists, at most 2, shown in the ask's Plan section",
            ),
        ],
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
        about: r#"Reads and writes a trigger's journal: its entries and its named documents.

From a run's pane, where `PRIORY_SESSION` is set, each verb works on the journal of the run's
task's trigger, as the journal tools do. `append` reads the body from stdin when `BODY` is absent,
and a body that is not JSON is Markdown text. `put` replaces a document with stdin. `read` prints
one line per entry with its time, kind and body, and `get` prints a document, or each document's
name, size and time.

A person reaches any trigger's journal with `--trigger` from their own shell, which loads the
factory from `PRIORY_FACTORY` or the current folder. `import`, `prune` and `export` are a person's
too. A run's shell refuses each of them.

`import` moves an automation's files onto a journal, and `export` writes one in the shape `import`
reads. `prune` applies the trigger's `keep` from the factory on every runner at once, such as after
shortening it."#,
        see: &[
            "journals.md",
            "journals.md#2-import-the-files",
            "reference/tools.md#journal_appendkind-body-journal_readlast-since-kind-trigger-journal_putname-body-and-journal_getname-trigger",
            "reference/triggers.md#journal",
        ],
        flags: &[
            (
                "--kind KIND",
                "the entry's kind; for read, only entries of this kind; for import, the kind of each line of --entries",
            ),
            (
                "--trigger NAME",
                "trigger NAME's journal, as a person; a run's pane refuses it",
            ),
            ("--last N", "only the last N entries"),
            ("--since TIME", "only entries since TIME"),
            ("--json", "prints the reply as JSON"),
            (
                "--from NAME",
                "reads trigger NAME's journal through the daemon, if the run's trigger lists it in [journal] reads",
            ),
            (
                "--entries FILE",
                "the entries to import, one JSON line each",
            ),
            ("--skip N", "leaves out the file's first N entries"),
            (
                "--document NAME FILE",
                "imports FILE as document NAME; repeatable",
            ),
            (
                "--again",
                "imports into a journal that already holds entries or a named document",
            ),
            ("--into FOLDER", "where export writes the journal"),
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
        about: r#"Serves the MCP tools of one run, of a person's own session, or of `priory eval`, on stdio.

`--outside` serves `desk`, `asks`, `task`, `ask`, `add`, `claim`, `answer` and `dismiss` to a
session Priory did not start. `answer` and `dismiss` decide only an ask a lead could answer,
recorded as the session's decision.

With `--outside`, it exits 2 when `PRIORY_SESSION` is set, or when `PRIORY_HOME` or `PRIORY_DB` is
unset or empty. The daemon refuses `claim`, `answer` and `dismiss` from a run's process, even one
that writes the line to the socket itself."#,
        see: &[
            "daemon/tools.md#the-mcp-server",
            "daemon/tools.md#the-outside-server",
            "daemon/tools.md#who-calls-a-persons-tool",
            "reference/prompt-evals.md#priory-mcp---eval",
        ],
        flags: &[
            ("--session ID", "serves this run's tools"),
            (
                "--debate",
                "adds the position tool, for a debate turn's run",
            ),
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
        about: r#"Sends one of the harness's hook signals to the daemon.

`StatusLine` is the status line command of a Claude run. It sends the `rate_limits` of its input to
the daemon as a usage cap's reading of the run in `PRIORY_SESSION`, and sends nothing without one.
It prints nothing and always exits 0.

`StopFailure` is the hook Claude Code fires in place of `Stop` when an API error ends a turn. It
sends the error, such as `server_error`, and sends nothing for a subagent's error.

`PreToolUse --outside` is the `PreToolUse` hook of a person's own session. It denies a shell call
that runs a verb only a person runs, and asks no daemon.

`SessionEnd --outside` is the `SessionEnd` hook of a person's own session. It asks the daemon to
release the keys the session claimed with the `claim` tool, prints nothing and always exits 0.
Without a daemon, the claims lapse at their time.

In a run, where `PRIORY_SESSION` is set, `SessionEnd --outside` does nothing, and the
`priory-person` guard refuses it in a run's shell. The daemon refuses the release from a run's
process too."#,
        see: &[
            "daemon/signals.md",
            "daemon/health.md#api-errors",
            "daemon/spend.md#where-the-reading-comes-from",
            "daemon/tools.md#the-outside-hook",
        ],
        flags: &[("--outside", "the hook of a person's own session")],
    },
    Command {
        verb: "sandbox",
        summary: "Runs the proxy or the relay of a jailed run's network",
        usage: &[
            "priory sandbox proxy SOCKET [--allow HOST]... -- COMMAND...",
            "priory sandbox relay SOCKET -- COMMAND...",
        ],
        about: r#"Runs one end of the network of a jailed run whose sandbox sets `network`. The daemon starts both
in the run's pane command; a person does not run them.

`proxy` listens on the unix socket `SOCKET` on the host, runs `COMMAND`, the jail, and ends with
it. It opens an HTTPS tunnel to each listed `HOST` only, and sends each host it refuses to the
daemon once.

`relay` runs inside the jail. It listens on the jail's loopback, carries each connection to the
proxy at `SOCKET`, and runs `COMMAND` with `HTTPS_PROXY` and the other proxy variables set to it."#,
        see: &["daemon/sandboxes.md#what-a-jailed-run-reaches"],
        flags: &[(
            "--allow HOST",
            "a host of the sandbox's `network`, once each",
        )],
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
        about: r#"Upgrades or rolls back this machine's `priory`, and runs the steps of an automatic upgrade.

`upgrade PATH` stages the build at `PATH`, which no attestation proves, and returns. The daemon
installs it at its next quiet moment, as an automatic upgrade, even without `[upgrade]`. It
refuses a version older than its own, and exits 1 when no daemon answers.

`retry` forgets that an automatic upgrade to `VERSION` was refused or put off, so the daemon
tries it again. It exits 1 for a version that is neither. Only a person runs `priory upgrade`.

`resume` is the helper of an automatic upgrade, which the daemon starts. It takes the upgrade in
progress to its end, and does nothing without one. `probe` migrates the state and opens the log,
on the copies an upgrade's rehearsal makes.

`startable` exits 1 when a daemon could not start in this environment: the factory does not load,
`PRIORY_DB` is unset, a token or a webhook secret is unset, or the `[serve]` address is taken.
`ADDR` is the address the running daemon holds, which counts as free."#,
        see: &["daemon/upgrades.md#a-persons-upgrade", "daemon/upgrades.md"],
        flags: &[
            (
                "--release VERSION",
                "downloads and verifies the release VERSION of any channel, as the daemon does, then stages it as upgrade PATH does",
            ),
            (
                "--rollback",
                "says which binary and backups the last upgrade to this version kept, and exits 1",
            ),
            (
                "--yes",
                "with --rollback, has the upgrade's helper put them back and refuse this version from then on; the command waits until it ended",
            ),
        ],
    },
];
