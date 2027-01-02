//! The `priory` verbs only a person runs, and the guard that keeps them from an agent's shell.

use super::{Guards, Hit, PERSON, UNREADABLE, positional};

/// The `priory` verbs only a person runs, as an answer approves a step. `report pick`,
/// `memories accept`, `memories drop`, `batch edit`, `score --calibrate`, `check --tokens`,
/// `mcp --outside`, `attach` without `--read-only`, and the words of the person tools and lines of
/// [`crate::outside`] are too.
pub const PERSON_VERBS: &[&str] = &[
    "handover",
    "deliver",
    "resume",
    "revive",
    "fresh",
    "cancel",
    "release",
    "hold",
    "move",
    "say",
    "unsay",
    "overturn",
    "pause",
    "unpause",
    "quiet",
    "autopilot",
    "snooze",
    "ack",
    "seen",
    "subscribe",
    "unsubscribe",
    "give",
    // A run would choose the `PATH` the count script runs with, and publish what it counts.
    "count",
    "eval",
    "bench",
    "label",
    "upgrade",
];

/// Whether `args`, the arguments after `priory`, run a person verb.
pub fn person_verb(args: &[String]) -> bool {
    let mut words = vec!["priory".to_owned()];
    words.extend_from_slice(args);
    let positional = positional(&words);
    // A person tool's or a person's socket line's words, which the daemon refuses from a run too.
    if crate::outside::person_words(&positional) {
        return true;
    }
    match positional[..] {
        ["report", "pick", ..]
        | ["memories", "accept" | "drop", ..]
        | ["batch", "edit", ..]
        // Until agents get their own runbook tool, a run could close, retitle or reopen a
        // person's runbook in that person's name.
        | ["runbook", "new" | "close", ..]
        // It writes the factory's runner file and makes a config folder that a run may later use.
        | ["accounts", "add", ..]
        | ["patterns", "close" | "dismiss" | "capture", ..] => true,
        ["score", ..] => args
            .iter()
            .any(|arg| arg == "--calibrate" || arg.starts_with("--calibrate=")),
        // It reads every declared secret from the environment and sends each to GitHub.
        ["check", ..] => args.iter().any(|arg| arg == "--tokens"),
        // `--task` holds a step for an improver task, which would keep every other task off it.
        ["improve", ..] => args.iter().any(|arg| arg == "--task"),
        // A run writes its journal with `append` and `put`; an import, a prune or an export reaches
        // any trigger's.
        ["journal", "import" | "prune" | "export", ..] => true,
        // A compaction deletes from the log every runner shares, and a retire moves its bound.
        ["log", "compact" | "retire", ..] => true,
        // A run reads its own trigger's journal, and through the daemon those its trigger lists with
        // `--from`; `--trigger` reads any from the state file.
        ["journal", ..] => args
            .iter()
            .any(|arg| arg == "--trigger" || arg.starts_with("--trigger=")),
        // It records that a person took the pane, or wakes an asleep task; `--read-only` does neither.
        ["attach", ..] => !args.iter().any(|arg| arg == "--read-only"),
        // A person's own session serves it, and its `answer` and `dismiss` decide asks.
        ["mcp", ..] => args.iter().any(|arg| arg == "--outside"),
        [verb, ..] => PERSON_VERBS.contains(&verb),
        [] => false,
    }
}

/// Whether `args`, the arguments after `priory`, run a verb a person's own session runs and a run
/// must not, such as `consult`, which a run makes with its own tool.
pub(super) fn outside_verb(args: &[String]) -> bool {
    let mut words = vec!["priory".to_owned()];
    words.extend_from_slice(args);
    positional(&words).first() == Some(&"consult")
}

/// The hits of the `priory-person` and `unreadable` guards alone in the shell command `command`,
/// for a person's own session: every other guard is that person's business.
pub fn person(command: &str) -> Vec<Hit> {
    let no_git = |_: Option<&str>, _: &[&str]| None;
    Guards::default()
        .hits("Bash", Some(command), &no_git, &|_| None)
        .into_iter()
        .filter(|hit| hit.guard == PERSON || hit.guard == UNREADABLE)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::tests::hit;
    use crate::guard::{CommandGuard, Guards};

    #[test]
    fn priory_person_verbs_from_an_agent_shell_are_guarded_and_keep_their_name() {
        let guards = Guards {
            commands: vec![CommandGuard {
                name: "priory-any".into(),
                run: vec!["priory".into()],
                flags: Vec::new(),
            }],
            tools: Vec::new(),
            ..Guards::default()
        };
        let git = |_: Option<&str>, _: &[&str]| None;
        for command in [
            "priory answer 12 approve --revision 1",
            "priory answer --run -- 12 approve",
            "env -u PRIORY_SESSION priory dismiss 12",
            "/usr/local/bin/priory release 7",
            "priory resume 7",
            "priory revive 7 --step merge",
            "priory cancel 7",
            "priory hold 7 --reason x",
            "priory move 7 --top",
            "priory preview 7",
            "env -u PRIORY_SESSION priory preview 7 --stop",
            "priory say 7 merge it",
            "priory overturn 14 use postgres",
            "priory report pick 3 skip --expected 2",
            "priory subscribe 7 github:o/r#12",
            "priory snooze ask 12 --for 1h",
            "priory pause",
            "priory quiet --for 1h",
            "priory quiet --off",
            "priory give github:o/r#12 b",
            "priory eval prompts/review.md",
            "priory label 7 wrong --evidence https://example.com/pull/9",
            "priory upgrade resume",
            "priory accounts add second /home/person/.claude-second",
            "priory upgrade retry 1.4.0",
            "priory memories accept 3",
            "priory memories drop ~/factory 3",
            "priory score --budget 5 --calibrate review",
            "priory score . --calibrate=review --budget 5",
            "priory check --tokens",
            "priory check ~/factory --tokens",
            "priory hook SessionEnd --outside",
            "env -u PRIORY_SESSION priory hook SessionEnd --outside",
            "priory batch edit 2 --expected 1 --drop 4",
            "priory runbook new --title Review",
            "priory count run ~/factory framework-move",
            "priory runbook close ~/factory invoice-review --reason done",
            "env -u PRIORY_SESSION priory mcp --outside",
            "env -u PRIORY_SESSION priory journal read --trigger daily",
            "priory journal get history --trigger daily",
            "env -u PRIORY_SESSION priory journal import daily --document history h.json --again",
            "env -u PRIORY_SESSION priory journal import x --entries f",
            "PRIORY_SESSION= priory journal import daily --entries runs.jsonl --kind run",
            "priory journal prune --trigger daily",
            "env -u PRIORY_SESSION priory journal prune ~/factory --trigger=daily",
            "priory journal export daily --into out",
            "env -u PRIORY_SESSION priory journal append --trigger daily --kind upgrade done",
            "priory journal put notes --trigger=daily",
            "PRIORY_SESSION= priory journal append --kind run --trigger daily x",
            "PRIORY_SESSION= priory log compact ~/factory --dry-run",
        ] {
            let hits = guards.hits("Bash", Some(command), &git, &|_| None);
            assert_eq!(hits[0].guard, "priory-person", "{command}");
        }
        for command in [
            "priory report put 7 -",
            "priory tasks",
            "priory report reply 3 ok",
            "priory gate",
            "priory check",
            "priory check --explain --json",
            "priory memories --all",
            "priory memories",
            "priory memories --json",
            "priory score 7 --budget 1",
            "priory batch show 2",
            "priory runbook add invoice-review --title Backfill",
            "priory runbook done invoice-review s3f9a1c",
            "priory runbook show invoice-review",
            "priory batch add 12 13",
            "priory mcp --session 3f2a",
            "priory journal read --last 7 --json",
            "priory journal append --kind run '{}'",
            "priory journal read --from daily --json",
            "priory journal get history --from daily",
        ] {
            assert_eq!(hit(command), None, "{command}");
        }
    }

    #[test]
    fn an_agents_shell_cannot_take_back_a_persons_say_in_either_form() {
        for command in [
            "priory unsay 7 12",
            "priory unsay ~/factory cli:a a:7",
            "env -u PRIORY_SESSION priory unsay b:cli:a a:late/3",
        ] {
            assert_eq!(hit(command).as_deref(), Some("priory-person"), "{command}");
        }
    }

    #[test]
    fn a_persons_consult_is_guarded_in_a_run_and_open_to_a_persons_session() {
        let git = |_: Option<&str>, _: &[&str]| None;
        for command in [
            "priory consult sentry 'Which release?'",
            "env -u PRIORY_SESSION priory consult /factory --repo owner/repo honeycomb Q",
            "PRIORY_SESSION= priory consult honeycomb Q",
            "sh -c 'env -i /usr/local/bin/priory consult --repo o/r sentry Q'",
        ] {
            let hits = Guards::default().hits("Bash", Some(command), &git, &|_| None);
            assert_eq!(hits[0].guard, "priory-outside", "{command}");
            assert!(person(command).is_empty(), "{command}");
        }
        assert_eq!(hit("priory tasks --json"), None);
    }
}
