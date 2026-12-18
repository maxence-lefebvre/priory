use super::*;

const SECRETARY: &str = "+++\ndescription = \"Speaks for Bonjour.\"\nharness = \"claude-code\"\nsession = \"shared\"\n+++\nYou keep the person's day.\n";

const STANDUP: &str = "source = \"schedule\"\nrepo = \"owner/repo\"\nat = \"07:00\"\nworkflow = \"implement\"\nkey = \"standup\"\n";

const ABBOT: &str = "name = \"Bonjour\"\navatar = \"abbots/bonjour.svg\"\ndescription = \"Runs the morning standup.\"\nagent = \"secretary\"\nlane = \"me/standup\"\ntriggers = [\"standup\"]\n";

const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"><rect width=\"1\" height=\"1\"/></svg>\n";

/// A case: its folder name, its changes over the valid factory, and the error it expects.
type Case<'a> = (&'a str, Vec<(&'a str, String)>, &'a str);

/// The valid factory with the abbot Bonjour, and `changes` over its files.
fn abbot(name: &str, changes: &[(&str, String)]) -> Outcome {
    let mut files: Vec<(&str, String)> = valid()
        .into_iter()
        .map(|(path, content)| (path, content.to_owned()))
        .collect();
    files.push(("agents/secretary/agent.md", SECRETARY.to_owned()));
    files.push(("triggers/standup.toml", STANDUP.to_owned()));
    files.push(("abbots/bonjour.toml", ABBOT.to_owned()));
    files.push(("abbots/bonjour.svg", SVG.to_owned()));
    for (path, content) in changes {
        files.retain(|(file, _)| file != path);
        files.push((path, content.clone()));
    }
    let files: Vec<(&str, &str)> = files.iter().map(|(p, c)| (*p, c.as_str())).collect();
    check(&factory(name, &files))
}

#[test]
fn an_abbot_with_a_shared_agent_and_its_triggers_passes() {
    let outcome = abbot("abbot", &[]);

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
}

#[test]
fn each_abbot_rule_fails_with_its_file_and_line() {
    let abbot_file = |from: &str, to: &str| ("abbots/bonjour.toml", ABBOT.replace(from, to));
    let second =
        "name = \"Wren\"\nagent = \"secretary\"\nlane = \"me/standup\"\ntriggers = [\"standup\"]\n";
    let cases: Vec<Case> = vec![
        (
            "abbot-unknown-agent",
            vec![abbot_file("\"secretary\"", "\"nobody\"")],
            "abbots/bonjour.toml:4: `agent` names `nobody`, which does not exist",
        ),
        (
            "abbot-per-task-agent",
            vec![(
                "agents/secretary/agent.md",
                SECRETARY.replace("shared", "per-task"),
            )],
            "abbots/bonjour.toml:4: `agent` names `secretary`, whose session is per-task: an abbot's agent needs `session = \"shared\"`",
        ),
        (
            "abbot-codex-agent",
            vec![(
                "agents/secretary/agent.md",
                SECRETARY.replace("claude-code", "codex"),
            )],
            "abbots/bonjour.toml:4: `agent` names `secretary`, a codex agent: an abbot's agent runs Claude Code",
        ),
        (
            "abbot-unknown-trigger",
            vec![abbot_file("[\"standup\"]", "[\"standup\", \"wrap-up\"]")],
            "abbots/bonjour.toml:6: `triggers` names `wrap-up`, which does not exist",
        ),
        (
            "abbot-shared-trigger",
            vec![("abbots/wren.toml", second.to_owned())],
            "abbots/wren.toml:4: the trigger `standup` belongs to the abbot `bonjour` too",
        ),
        (
            "abbot-other-lane",
            vec![(
                "triggers/standup.toml",
                format!("{STANDUP}lane = \"me/other\"\n"),
            )],
            "abbots/bonjour.toml:6: the trigger `standup` names lane `me/other`, but its abbot works `me/standup`",
        ),
        (
            "abbot-big-avatar",
            vec![(
                "abbots/bonjour.svg",
                format!("<svg>{}</svg>", " ".repeat(65 * 1024)),
            )],
            "abbots/bonjour.toml:2: `avatar` is abbots/bonjour.svg, 66 KB, over the 64 KB limit",
        ),
        (
            "abbot-outside-avatar",
            vec![abbot_file(
                "abbots/bonjour.svg",
                "../abbot-valid/abbots/bonjour.svg",
            )],
            "abbots/bonjour.toml:2: `avatar` is ../abbot-valid/abbots/bonjour.svg, which is outside the factory folder",
        ),
        (
            "abbot-gif-avatar",
            vec![("abbots/bonjour.svg", "GIF89a".to_owned())],
            "abbots/bonjour.toml:2: `avatar` is abbots/bonjour.svg, which is neither a PNG nor an SVG",
        ),
    ];
    // The outside avatar points at the valid factory's own, so that file exists.
    assert_eq!(abbot("abbot-valid", &[]).code, 0);
    for (name, changes, expected) in cases {
        let outcome = abbot(name, &changes);

        assert_ne!(outcome.code, 0, "{name} passed");
        assert!(
            outcome.stderr.contains(expected),
            "{name}: expected {expected:?} in\n{}",
            outcome.stderr
        );
    }
}
