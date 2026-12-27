#[allow(dead_code)]
mod harness;

use std::process::Output;

const HINT: &str = "Run 'priory help' for the commands, or 'priory help <command>' for one command's usage and flags.";

fn priory(args: &[&str]) -> Output {
    harness::priory().args(args).output().unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

/// The usage lines bare `priory` prints, without the leading `usage:`.
fn usage_lines() -> Vec<String> {
    let output = priory(&[]);
    assert_eq!(output.status.code(), Some(2));
    stderr(&output)
        .lines()
        .map(|line| line.trim_start_matches("usage:").trim().to_owned())
        .collect()
}

/// The verbs a usage line is for: its first word, or each word of a leading `(a | b)` group.
fn verbs(line: &str) -> Vec<String> {
    let rest = line.trim_start_matches("priory ");
    let verbs = match rest.strip_prefix('(') {
        Some(group) => group.split(['[', ')']).next().unwrap(),
        None => rest.split(' ').next().unwrap(),
    };
    words(verbs)
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

fn every_verb() -> Vec<String> {
    let mut verbs: Vec<String> = usage_lines().iter().flat_map(|line| verbs(line)).collect();
    verbs.sort();
    verbs.dedup();
    verbs
}

#[test]
fn the_overview_lists_every_verb_under_its_group_and_ends_with_the_hint() {
    for flag in ["help", "--help", "-h"] {
        let output = priory(&[flag]);

        assert_eq!(output.status.code(), Some(0), "{flag}: {output:?}");
        let text = stdout(&output);
        for group in ["Set up:", "Run:", "Watch:", "Answer:", "Inspect:"] {
            assert!(
                text.contains(&format!("\n{group}\n")),
                "{flag} misses {group}"
            );
        }
        assert!(text.ends_with(&format!("\n{HINT}\n")), "{text}");
        let listed: Vec<&str> = text
            .lines()
            .filter_map(|line| line.strip_prefix("  "))
            .filter_map(|line| line.split_whitespace().next())
            .collect();
        for verb in every_verb() {
            assert!(
                listed.contains(&verb.as_str()),
                "the overview misses {verb}"
            );
        }
    }
}

#[test]
fn help_tasks_and_tasks_help_print_the_same_page() {
    let help = priory(&["help", "tasks"]);
    let flag = priory(&["tasks", "--help"]);
    let short = priory(&["tasks", "--all", "-h"]);

    assert_eq!(help.status.code(), Some(0), "{help:?}");
    assert_eq!(flag.status.code(), Some(0), "{flag:?}");
    assert_eq!(stdout(&help), stdout(&flag));
    assert_eq!(stdout(&help), stdout(&short));
    let page = stdout(&help);
    assert!(
        page.starts_with(
            "usage: priory tasks [--all] [--lane <lane>] [--grade red|yellow|green] [--label KEY=VALUE]... [--json]\n       \
             priory tasks --graph [TASK] [--mermaid]\n\n"
        ),
        "{page}"
    );
    assert!(
        page.contains(
            "\nFlags:\n  \
         --all                     includes the tasks priory adopt parked\n  \
         --lane <lane>             only this lane's tasks\n  \
         --grade red|yellow|green  only tasks with this grade\n  \
         --label KEY=VALUE         only tasks that carry this label, another runner's included unless\n                            \
         --lane or --grade is given; repeated, only tasks that carry every one,\n                            \
         so `priory tasks --label focus=2026-12-04` lists the day's focus\n  \
         --json                    prints JSON\n  \
         --graph                   draws the relations, of TASK or of every task, as a tree\n  \
         --mermaid                 draws them as a Mermaid flowchart\n\n"
        ),
        "{page}"
    );
}

#[test]
fn every_verbs_help_shows_its_usage_lines_and_describes_each_of_their_flags() {
    let usage = usage_lines();
    for verb in every_verb() {
        let output = priory(&["help", &verb]);

        assert_eq!(output.status.code(), Some(0), "help {verb}: {output:?}");
        let page = stdout(&output);
        let (lines, rest) = page.split_once("\n\n").unwrap();
        let shown: Vec<&str> = lines
            .lines()
            .map(|line| line.trim_start_matches("usage:").trim())
            .collect();
        let own: Vec<&String> = usage
            .iter()
            .filter(|line| verbs(line).contains(&verb))
            .collect();
        assert_eq!(shown, own, "help {verb} shows other usage lines");
        assert!(
            !rest.trim().is_empty() && !rest.starts_with("Flags:"),
            "help {verb} has no description"
        );
        let described: Vec<String> = rest
            .split_once("\nFlags:\n")
            .map(|(_, flags)| {
                flags
                    .lines()
                    .take_while(|line| !line.is_empty())
                    .map(|line| line.split_whitespace().next().unwrap().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        for flag in own
            .iter()
            .flat_map(|line| words(line))
            .filter(|word| word.starts_with("--") && *word != "--")
        {
            assert!(
                described.contains(&flag),
                "help {verb} does not describe {flag}"
            );
        }
    }
}

#[test]
fn a_mistyped_command_exits_2_and_suggests_the_closest() {
    let output = priory(&["taks"]);

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(stdout(&output), "");
    assert_eq!(
        stderr(&output),
        format!("priory: unknown command 'taks'\nDid you mean 'tasks'?\n{HINT}\n")
    );
}

#[test]
fn a_nonsense_command_exits_2_with_no_suggestion() {
    for args in [vec!["zzzzzz"], vec!["help", "zzzzzz"]] {
        let output = priory(&args);

        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert_eq!(
            stderr(&output),
            format!("priory: unknown command 'zzzzzz'\n{HINT}\n")
        );
    }
}

#[test]
fn a_help_flag_after_the_double_dash_is_not_intercepted() {
    let output = priory(&["memory", "acquire", "--", "true", "--help"]);

    assert!(!stdout(&output).starts_with("usage:"), "{output:?}");
    assert!(!stdout(&output).contains("\nFlags:\n"), "{output:?}");
}

#[test]
fn help_dash_h_and_help_dash_dash_help_print_helps_own_page() {
    let page = priory(&["help", "help"]);
    assert_eq!(page.status.code(), Some(0), "{page:?}");
    assert!(
        stdout(&page).starts_with("usage: priory help [COMMAND]\n"),
        "{page:?}"
    );

    for flag in ["-h", "--help"] {
        let output = priory(&["help", flag]);

        assert_eq!(output.status.code(), Some(0), "{flag}: {output:?}");
        assert_eq!(stdout(&output), stdout(&page), "{flag}");
        assert_eq!(stderr(&output), "", "{flag}");
    }
}

#[test]
fn help_with_a_verb_and_more_words_prints_that_verbs_page() {
    let page = priory(&["help", "report"]);
    let output = priory(&["help", "report", "put"]);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(stdout(&output), stdout(&page));
    assert!(
        stdout(&output).contains("priory report put TASK FILE|-"),
        "{output:?}"
    );
}

#[test]
fn help_with_an_unknown_verb_and_more_words_exits_2_as_unknown() {
    let output = priory(&["help", "nosuch", "put"]);

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(stdout(&output), "");
    assert_eq!(
        stderr(&output),
        format!("priory: unknown command 'nosuch'\n{HINT}\n")
    );
}

#[test]
fn help_json_holds_each_verbs_usage_text_flags_and_pages_as_its_help_prints_them() {
    let output = priory(&["help", "--json"]);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let table: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let groups = table["groups"].as_array().unwrap();
    let titles: Vec<&str> = groups
        .iter()
        .map(|g| g["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        [
            "Set up",
            "Run",
            "Watch",
            "Answer",
            "Inspect",
            "Called by runs and the daemon"
        ]
    );
    let commands: Vec<&serde_json::Value> = groups
        .iter()
        .flat_map(|g| g["commands"].as_array().unwrap())
        .collect();
    let mut verbs: Vec<String> = commands
        .iter()
        .map(|c| c["verb"].as_str().unwrap().to_owned())
        .collect();
    verbs.sort();
    assert_eq!(verbs, every_verb());
    for command in commands {
        let verb = command["verb"].as_str().unwrap();
        let page = stdout(&priory(&["help", verb]));
        let strings = |key: &str| -> Vec<String> {
            command[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap().to_owned())
                .collect()
        };
        let usage = strings("usage").join("\n       ");
        assert!(
            page.starts_with(&format!("usage: {usage}\n\n")),
            "{verb}: {page}"
        );
        let flat = page.split_whitespace().collect::<Vec<_>>().join(" ");
        for paragraph in strings("about") {
            assert!(
                flat.contains(&paragraph),
                "{verb}'s help lacks: {paragraph}"
            );
        }
        for flag in command["flags"].as_array().unwrap() {
            assert!(page.contains(flag[0].as_str().unwrap()), "{verb}: {flag}");
        }
        for path in strings("see") {
            assert!(
                page.contains(&format!("\n  docs/{path}\n")),
                "{verb}: {path}"
            );
        }
    }
}

#[test]
fn a_verbs_help_ends_with_the_docs_pages_it_names() {
    let output = priory(&["help", "unpause"]);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        stdout(&output),
        "usage: priory unpause\n\n\
         Lets the tasks that `priory pause` stopped start again.\n\n\
         See:\n  docs/daemon/desk.md#pause\n"
    );
}
