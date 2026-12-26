use super::Command;

pub const COMMANDS: &[Command] = &[
    Command {
        verb: "asks",
        summary: "Prints the open asks",
        usage: &[
            "priory asks [--all] [--band <band>[,<band>...]]... [--risk <risk>[,<risk>...]]... [--json]",
        ],
        about: r#"Prints the open asks, and with `--json` the closed ones too."#,
        see: &["daemon/waits.md#asks-and-answers"],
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
        about: r#"Answers an ask with one of its options or free text. `--run` confirms an answer that runs the ask's command. Each `--comment` stores
a comment on lines `N` or `N-M` of a part of the plan the ask shows, such as `--comment
.priory/plan.md:14-15 'Why a new table?'`, or of the result's summary with `summary:N`. The
comments ride the answer, and a comment on lines the plan lacks refuses the whole answer. An
option matches with case and surrounding spaces ignored. Text that is no option is a written
answer: a human step's ask and a `plan` task's approval send it back to a model step, and a
score gate's ask sends each task it holds back to its gated step. `RUNNER:ASK` answers another
runner's ask. Without a revision (`--revision N` or `--expected N`), it says the ask needs the
one `priory asks` prints, and exits 2. While this machine holds the ask open, the error ends
with the command to run, the current revision filled in: `; run: priory answer --revision 1
smoke.1 ok`. It shows no plan. The daemon refuses it, as every
person's write, from a run's process."#,
        see: &[
            "daemon/asks.md#comments-on-a-plan",
            "daemon/waits.md#asks-and-answers",
            "reference/tools.md#commands-an-answer-runs",
            "daemon/runners.md#answering-another-runners-ask",
            "daemon/asks.md#the-plan-an-ask-approves",
            "daemon/tools.md#who-calls-a-persons-tool",
        ],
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
        about: r#"Closes an ask with no answer. `RUNNER:ASK` needs a revision too, and exits 2 without it, as
`answer` does, with the command to run when this machine's mirror holds the ask open. The daemon
refuses it from a run's process, as it refuses `answer`."#,
        see: &[],
        flags: &[
            ("--revision N", "the ask's revision that priory asks prints"),
            ("--expected N", "the same as --revision"),
        ],
    },
    Command {
        verb: "handover",
        summary: "Hands an ask to its task's lead",
        usage: &["priory handover [--revision N] ASK [--person NAME]"],
        about: r#"Hands this machine's open ask to the lead its task's trigger names, which answers it in the
person's place, as under `hands-off`. You can still answer first. `--person NAME` names who handed it over, `me` by default. It refuses an ask
that the `hands-off` rules keep for a person, naming the rule, such as a review ask or an ask
that recommends `I closed #8`."#,
        see: &["daemon/tools.md#hand-an-ask-to-the-lead"],
        flags: &[
            ("--revision N", "the ask's revision that priory asks prints"),
            ("--person NAME", "who handed it over, me by default"),
        ],
    },
    Command {
        verb: "overturn",
        summary: "Says an auto answer was wrong",
        usage: &["priory overturn ASK TEXT"],
        about: r#"Says the auto answer to this machine's ask `ASK` was wrong. It appends `factory.ask.overturned`
to the trace and sends `TEXT` to the ask's task as `priory say` does. The stored answer stays.
It refuses an open ask, an ask anyone but `auto` answered, and an ask already overturned."#,
        see: &["daemon/waits.md#answered-by-auto"],
        flags: &[],
    },
    Command {
        verb: "deliver",
        summary: "Retries or clears a failed answer delivery",
        usage: &["priory deliver ASK (--retry | --clear)"],
        about: r#"Sends a failed answer delivery again, or clears it from the desk."#,
        see: &["daemon/asks.md"],
        flags: &[
            ("--retry", "sends it again"),
            ("--clear", "clears it from the desk"),
        ],
    },
    Command {
        verb: "consult",
        summary: "Asks an investigator one question",
        usage: &["priory consult [DIR] [--repo OWNER/NAME] AGENT QUESTION"],
        about: r#"Asks the investigator `AGENT` one question, waits for its report, and prints it. It exits 0 with
the report, and 1 with the line that says why no report came. The investigator works in an empty
folder of its own. Its task takes `--repo`, else `triggers/cli.toml`'s `repo`, when one is set,
and gets that repository's secrets. Any agent with `investigator = true` answers a person, and
`[consult] deadline` and `cap` bound it. It exits 2 in a run's shell: where `PRIORY_SESSION` is
set, under a process that sets it, or inside the agents slice, whatever its arguments. It reads
the real `/proc`, so `PRIORY_PROC` or `PRIORY_SLICE` cannot hide a run. `--help` or `-h` prints
its help, as `priory help consult` does, and exits 0 outside a run. A run consults with its
`consult` tool, and the `priory-outside` guard denies the command to it."#,
        see: &["daemon/tools.md#a-consult-from-a-person"],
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
        about: r#"`priory memories [DIR] [--all] [--json]`: lists the memories agents saved that wait for a
person.

`priory memories (accept | drop) [DIR] CANDIDATE`: accepts or drops one. `drop` of an accepted
one retires it."#,
        see: &["daemon/skills.md#memories-agents-write"],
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
        about: r#"`priory patterns [--all] [--json]`: lists the failure patterns on the desk, or every one with
`--all`.

`priory patterns find [DIR] [--since <instant-or-duration>]`: groups the window's failed,
blocked, repaired and marked-wrong tasks into patterns.

`priory patterns show ID [--json]`: shows one pattern with its tasks.

`priory patterns (close | dismiss) [DIR] ID`: closes a pattern as fixed, or dismisses it as no
pattern.

`priory patterns capture [DIR] ID --into FOLDER`: captures each of the pattern's tasks as a
benchmark case."#,
        see: &["daemon/patterns.md"],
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
        about: r#"Marks a task's work wrong for the risk report, or withdraws the mark."#,
        see: &["reference/label.md"],
        flags: &[
            ("--evidence URL", "what shows it was wrong"),
            ("--happened DATE", "when it went wrong"),
            ("--clear", "withdraws the mark"),
        ],
    },
];
