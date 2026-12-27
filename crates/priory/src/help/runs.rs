use super::Command;

pub const COMMANDS: &[Command] = &[
    Command {
        verb: "memory",
        summary: "Runs a heavy command once there is memory for it",
        usage: &["priory memory [(acquire | lease) [--gb N] [--timeout D] -- COMMAND...]"],
        about: "Runs a heavy command once the machine has the memory for it, or prints the grants. acquire exits 75 when its wait passes the factory's [memory] give_up_after.",
        flags: &[
            ("--gb N", "the command's peak memory in GB"),
            ("--timeout D", "how long to wait for room"),
        ],
    },
    Command {
        verb: "gate",
        summary: "Runs the factory's gate in the run's worktree",
        usage: &["priory gate"],
        about: "Runs the factory's gate in the run's worktree and records its exit code for the branch's head.",
        flags: &[],
    },
    Command {
        verb: "tldr",
        summary: "Sets a task's summary",
        usage: &["priory tldr TASK TEXT"],
        about: "Sets a task's summary by hand.",
        flags: &[],
    },
    Command {
        verb: "progress",
        summary: "Sets a task's progress fields",
        usage: &["priory progress TASK JSON"],
        about: "Sets a task's progress fields, as the progress tool does.",
        flags: &[],
    },
    Command {
        verb: "ask",
        summary: "Stores an ask from a session Priory did not start",
        usage: &["priory ask ID JSON [--link TITLE=URL]... [--plan FILE]..."],
        about: "Stores an ask from a session Priory did not start.",
        flags: &[
            (
                "--link TITLE=URL",
                "adds a link to the ask, its kind inferred",
            ),
            (
                "--plan FILE",
                "attaches a Markdown file beneath this folder, at most 2, shown in the ask's Plan section",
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
        about: "append, read, put and get work on the journal of the run's task's trigger, as the journal tools do. A person passes --trigger to reach any trigger's journal. prune applies a trigger's keep on every runner. import moves an automation's files onto a journal, and export writes one in the shape import reads.",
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
        about: "The MCP server of one run, of a person's own session, or the fake server of priory eval, on stdio.",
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
        about: "Sends one of the harness's hook signals to the daemon. StatusLine, a Claude run's status line command, sends the plan's usage instead and prints nothing. With --outside, the PreToolUse hook of a person's own session denies a shell call that runs a verb only a person runs, and its SessionEnd hook releases the keys the session claimed.",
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
        about: "PATH stages your own build, and --release stages a verified release: the daemon installs either at its next quiet moment, as an automatic upgrade. --rollback says what it would put back, and with --yes puts back the binary and backups the last upgrade kept. retry forgets that an upgrade to VERSION was refused or put off, so the daemon tries again. resume takes the upgrade in progress to its end. probe and startable are the checks of an upgrade's rehearsal.",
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
