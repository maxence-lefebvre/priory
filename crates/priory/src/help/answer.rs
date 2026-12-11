use super::Command;

pub const COMMANDS: &[Command] = &[
    Command {
        verb: "asks",
        summary: "Prints the open asks",
        usage: &[
            "priory asks [--all] [--band <band>[,<band>...]]... [--risk <risk>[,<risk>...]]... [--json]",
        ],
        about: "Prints the open asks, and with --json the closed ones too.",
        flags: &[
            ("--all", "includes snoozed asks"),
            ("--band <band>", "only asks in these bands; repeatable"),
            ("--risk <risk>", "only asks of these risks; repeatable"),
            ("--json", "prints JSON, with the closed asks"),
        ],
    },
    Command {
        verb: "answer",
        summary: "Answers an ask",
        usage: &[
            "priory answer [--revision N | --expected N] [--run] [--comment FILE:LINES TEXT]... [--] [DIR] [RUNNER:]ASK OPTION-OR-TEXT",
        ],
        about: "Answers an ask with one of its options or free text. RUNNER:ASK answers another runner's ask. Without a revision it exits 2 with the command to run.",
        flags: &[
            ("--revision N", "the ask's revision that priory asks prints"),
            ("--expected N", "the same as --revision"),
            ("--run", "confirms an answer that runs the ask's command"),
            (
                "--comment FILE:LINES TEXT",
                "comments on lines N or N-M of a plan part, such as .priory/plan.md, or summary; repeatable",
            ),
        ],
    },
    Command {
        verb: "dismiss",
        summary: "Closes an ask with no answer",
        usage: &["priory dismiss [--revision N | --expected N] [DIR] [RUNNER:]ASK"],
        about: "Closes an ask with no answer. RUNNER:ASK needs a revision too, as answer does.",
        flags: &[
            ("--revision N", "the ask's revision that priory asks prints"),
            ("--expected N", "the same as --revision"),
        ],
    },
    Command {
        verb: "handover",
        summary: "Hands an ask to its task's lead",
        usage: &["priory handover [--revision N] ASK [--person NAME]"],
        about: "Hands this machine's open ask ASK to the lead its task's trigger names, which answers it in your place as under hands-off. You can still answer first. It refuses an ask that hands-off keeps for a person, and says which rule.",
        flags: &[
            ("--revision N", "the ask's revision that priory asks prints"),
            ("--person NAME", "who handed it over, me by default"),
        ],
    },
    Command {
        verb: "overturn",
        summary: "Says an auto answer was wrong",
        usage: &["priory overturn ASK TEXT"],
        about: "Says the auto answer to this machine's ask ASK was wrong, and sends TEXT to the ask's task as priory say does. The stored answer stays.",
        flags: &[],
    },
    Command {
        verb: "deliver",
        summary: "Retries or clears a failed answer delivery",
        usage: &["priory deliver ASK (--retry | --clear)"],
        about: "Sends a failed answer delivery again, or clears it from the desk.",
        flags: &[
            ("--retry", "sends it again"),
            ("--clear", "clears it from the desk"),
        ],
    },
    Command {
        verb: "consult",
        summary: "Asks an investigator one question",
        usage: &["priory consult [DIR] [--repo OWNER/NAME] AGENT QUESTION"],
        about: "Asks the investigator AGENT one question, waits for its report and prints it. It exits 1 with the reason when no report came, and 2 in a run's shell.",
        flags: &[(
            "--repo OWNER/NAME",
            "the repository whose secrets the investigator gets; triggers/cli.toml's repo when unset",
        )],
    },
    Command {
        verb: "memories",
        summary: "Lists, accepts or drops saved memories",
        usage: &[
            "priory memories [DIR] [--all] [--json]",
            "priory memories (accept | drop) [DIR] CANDIDATE",
        ],
        about: "Lists the memories agents saved that wait for a person, and accepts or drops one. drop of an accepted one retires it.",
        flags: &[
            ("--all", "includes accepted and dropped memories"),
            ("--json", "prints JSON"),
        ],
    },
    Command {
        verb: "patterns",
        summary: "Finds and handles failure patterns",
        usage: &[
            "priory patterns [--all] [--json]",
            "priory patterns find [DIR] [--since <instant-or-duration>]",
            "priory patterns show ID [--json]",
            "priory patterns (close | dismiss) [DIR] ID",
            "priory patterns capture [DIR] ID --into FOLDER",
        ],
        about: "Lists the failure patterns on the desk. find groups the window's failed, blocked, repaired and marked-wrong tasks into patterns. show prints one with its tasks. close and dismiss end one, and capture turns each of its tasks into a benchmark case.",
        flags: &[
            ("--all", "includes closed and dismissed patterns"),
            ("--json", "prints JSON"),
            ("--since <instant-or-duration>", "the window to search"),
            ("--into FOLDER", "where to write the cases"),
        ],
    },
    Command {
        verb: "label",
        summary: "Marks a task's work wrong",
        usage: &["priory label [DIR] TASK wrong (--evidence URL [--happened DATE] | --clear)"],
        about: "Marks a task's work wrong for the risk report, or withdraws the mark.",
        flags: &[
            ("--evidence URL", "what shows it was wrong"),
            ("--happened DATE", "when it went wrong"),
            ("--clear", "withdraws the mark"),
        ],
    },
];
