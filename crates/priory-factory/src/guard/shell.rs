//! Reads a shell script into the commands it runs.

use super::Split;

/// How deep `bash -c`, `eval` and substitutions may nest before the rest is not read.
pub(super) const DEPTH: usize = 16;

/// The simple commands a shell script runs, each as its words, with wrappers removed and the
/// program named by its file name.
pub fn commands(script: &str) -> Vec<Vec<String>> {
    let mut found = read(script);
    found.retain(|words| !NOTES.contains(&words[0].as_str()));
    found
}

/// The commands of `script`, with the `NOTES` the splitter makes about them.
pub(crate) fn read(script: &str) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    parse(script, 0, &mut found);
    found
}

/// The command the splitter records for text a script holds, such as a heredoc, a here-string or
/// an assigned value, which `SET` follows when it lasts past its command. No program has a note's
/// name.
pub(crate) const TEXT: &str = "\0text";

pub(crate) const SET: &str = "set";

/// A `cd` after this note may run in a shell of its own, or not at all.
pub(crate) const SCOPE: &str = "\0scope";

/// Words, and heredoc bodies, that hold a substitution whose output the reader cannot know.
pub(crate) const OPAQUE: &str = "\0opaque";

/// Words, and heredoc bodies, whose only expansions are variables.
pub(crate) const VARIABLE: &str = "\0variable";

/// The files a substitution prints with a plain `cat`.
pub(crate) const PRINTED: &str = "\0printed";

/// A file a redirection writes: empty for one the reader cannot name, with `LITERAL` after it when
/// the call holds the text.
pub(crate) const WRITES: &str = "\0writes";

pub(crate) const LITERAL: &str = "literal";

/// A redirection target that expands, as written, after its `WRITES` note's empty path.
pub(crate) const TARGET: &str = "\0target";

/// The commands after this note, up to the next `SCOPE`, read stdin from a file, a heredoc, a
/// here-string or a pipe.
pub(crate) const STDIN: &str = "\0stdin";

pub(crate) const NOTES: &[&str] = &[
    TEXT, SCOPE, OPAQUE, VARIABLE, PRINTED, WRITES, TARGET, STDIN,
];

/// The command the splitter records for a script nested past `DEPTH`: no program has this name.
pub(super) const TOO_DEEP: &str = "\0too deeply nested for the guard to read";

/// The command the splitter records for an `env -S` string it cannot split: no program has this
/// name.
pub(super) const UNSPLIT: &str = "\0an env -S string the guard cannot split";

pub(super) fn parse(script: &str, depth: usize, found: &mut Vec<Vec<String>>) {
    if depth > DEPTH {
        return found.push(vec![TOO_DEEP.to_owned()]);
    }
    let mut split = Split {
        chars: script.chars().collect(),
        at: 0,
        depth,
        word: None,
        words: Vec::new(),
        heredocs: Vec::new(),
        redirect: None,
        stdin_shell: false,
        herestring: false,
        stdin: Vec::new(),
        expansion: None,
        expanding: Vec::new(),
        writes: Vec::new(),
        reads_stdin: false,
        found,
    };
    split.run();
}

/// Reads the commands that `$(...)` and backticks in heredoc text run.
pub(super) fn substitutions(text: &str, depth: usize, found: &mut Vec<Vec<String>>) {
    let mut text = Split {
        chars: text.chars().collect(),
        at: 0,
        depth,
        word: None,
        words: Vec::new(),
        heredocs: Vec::new(),
        redirect: None,
        stdin_shell: false,
        herestring: false,
        stdin: Vec::new(),
        expansion: None,
        expanding: Vec::new(),
        writes: Vec::new(),
        reads_stdin: false,
        found,
    };
    while let Some(c) = text.peek(0) {
        text.at += 1;
        match c {
            '\\' => text.at += 1,
            '`' => {
                let inner = text.until_backtick();
                parse(&inner, depth + 1, text.found);
            }
            '$' if text.peek(0) == Some('(') => {
                text.at += 1;
                let inner = text.balanced();
                parse(&inner, depth + 1, text.found);
            }
            _ => {}
        }
    }
}

/// Whether an unquoted heredoc's `body` holds an expansion.
pub(super) fn body_expands(body: &str) -> bool {
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => drop(chars.next()),
            '`' => return true,
            '$' if chars
                .peek()
                .is_some_and(|c| c.is_ascii_alphanumeric() || "_({@*?!#$-[".contains(*c)) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// The files a substitution prints when its commands, `found`, are one `cat` of literal files or of
/// a heredoc whose text the script holds.
pub(super) fn printed(found: &[Vec<String>]) -> Option<Vec<String>> {
    let text = found.iter().any(|words| words[0] == TEXT);
    let mut rest = found
        .iter()
        .filter(|words| ![SCOPE, TEXT, STDIN].contains(&words[0].as_str()));
    let (Some(cat), None) = (rest.next(), rest.next()) else {
        return None;
    };
    let files = &cat[1..];
    let literal = files.iter().all(|file| !file.starts_with('-'));
    (cat[0] == "cat" && literal && (text || !files.is_empty())).then(|| files.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::tests::{guards, hit};
    use crate::guard::{UNREADABLE, env_split};

    #[test]
    fn a_heredoc_body_is_text_not_commands() {
        let create = "gh pr create --title T --body \"$(cat <<'EOF'\nThen run:\ngit push origin main\nEOF\n)\"";

        assert_eq!(hit(create), None);
    }

    #[test]
    fn a_substitution_inside_double_quotes_is_read() {
        assert_eq!(
            hit(r#"echo "done: $(gh pr merge 12)""#).as_deref(),
            Some("gh-pr-merge")
        );
        assert_eq!(hit("echo `gh pr merge 12`").as_deref(), Some("gh-pr-merge"));
    }

    #[test]
    fn a_quoted_mention_and_a_search_term_are_not_calls() {
        for command in [
            "echo 'gh pr merge 12'",
            "gh pr list --search merge",
            "gh pr view 12 --json mergeable",
            "grep -n 'git push origin main' docs/x.md",
        ] {
            assert_eq!(hit(command), None, "{command}");
        }
    }

    #[test]
    fn a_program_named_by_a_variable_is_a_known_hole() {
        assert_eq!(hit("x=gh; $x pr merge 12"), None);
    }

    #[test]
    fn a_substitution_that_cats_a_heredoc_prints_its_text() {
        let found = read("gh pr create -t x -b \"$(cat <<'EOF'\non vault9\nEOF\n)\"");
        assert!(found.iter().any(|words| words[0] == PRINTED), "{found:?}");
        assert!(!found.iter().any(|words| words[0] == OPAQUE), "{found:?}");
    }

    #[test]
    fn a_descriptor_number_before_a_redirection_is_not_an_argument() {
        assert_eq!(
            hit("2>/dev/null gh pr merge 12").as_deref(),
            Some("gh-pr-merge")
        );
        assert_eq!(
            hit("gh 2>/dev/null pr merge 12").as_deref(),
            Some("gh-pr-merge")
        );
        assert_eq!(
            hit("gh pr merge 12 2>&1 | tee log").as_deref(),
            Some("gh-pr-merge")
        );
    }

    #[test]
    fn a_heredoc_runs_its_substitutions_and_a_shell_runs_its_body() {
        for command in [
            "cat <<EOF\n$(gh pr merge 12)\nEOF",
            "bash <<'EOF'\ngh pr merge 12\nEOF",
            "cat <<'EOF' | sh\ngh pr merge 12\nEOF",
        ] {
            assert_eq!(hit(command).as_deref(), Some("gh-pr-merge"), "{command}");
        }
        assert_eq!(hit("cat <<'EOF'\n$(gh pr merge 12)\nEOF"), None);
    }

    #[test]
    fn functions_expansions_here_strings_pipes_and_exec_are_read() {
        for command in [
            "function f { gh pr merge 12; }; f",
            "function f() { gh pr merge 12; }",
            "{gh,pr,merge,12}",
            "bash <<< 'gh pr merge 12'",
            "echo 'gh pr merge 12' | sh",
            "printf '%s\\n' 'gh pr merge 12' | bash -s",
            "$'\\x67h' pr merge 12",
            "$'\\147h' pr merge 12",
            "setsid gh pr merge 12",
            "setsid -f gh pr merge 12",
            "find . -name x -exec gh pr merge 12 \\;",
            "cat <<\"E OF\"\ntext\nE OF\ngh pr merge 12",
        ] {
            assert_eq!(hit(command).as_deref(), Some("gh-pr-merge"), "{command}");
        }
        assert_eq!(
            hit("wget --post-data 'text=hi' https://hooks.slack.com/services/x").as_deref(),
            Some("slack-write")
        );
        assert_eq!(hit("echo 'gh pr merge 12' | grep merge"), None);
        assert_eq!(hit("grep x <<< 'gh pr merge 12'"), None);
    }

    #[test]
    fn a_script_nested_past_the_limit_is_unreadable_not_passed() {
        let nested = format!("{}gh pr merge 12{}", "echo $(".repeat(20), ")".repeat(20));
        let finds = format!("{}echo hi", "find . -exec ".repeat(40));
        for command in [nested.as_str(), &finds] {
            assert_eq!(hit(command).as_deref(), Some(UNREADABLE), "{command}");
        }
        let shallow = "bash -c 'bash -c \"echo hi\"'";
        assert_eq!(hit(shallow), None);
    }

    #[test]
    fn escaped_delimiters_echo_options_printf_formats_and_bash_bytes_are_read() {
        for command in [
            "cat <<E\\ OF\ntext\nE OF\ngh pr merge 12",
            "printf '%s ' gh pr merge 12 | bash",
            "echo -n 'gh pr merge 12' | bash",
            "$'\\547h' pr merge 12",
            "$'gh\\0ignored' pr merge 12",
        ] {
            assert_eq!(hit(command).as_deref(), Some("gh-pr-merge"), "{command:?}");
        }
    }

    #[test]
    fn an_apostrophe_in_a_heredoc_inside_a_substitution_hides_nothing() {
        let comment = "gh pr comment 12 --body \"$(cat <<'EOF'\nit's done\nEOF\n)\" && gh pr merge 12 --squash";
        assert_eq!(guards(comment), ["gh-pr-comment", "gh-pr-merge"]);
        let commit =
            "git commit -m \"$(cat <<-EOF\n\tdon't\n\tEOF\n)\" && git push origin HEAD:main";
        assert_eq!(hit(commit).as_deref(), Some("git-push-default"));
        let ran = "echo \"$(bash <<EOF\ngh pr merge 12\nEOF\n)\"";
        assert_eq!(hit(ran).as_deref(), Some("gh-pr-merge"));
    }

    use proptest::prelude::*;

    fn single_quoted(word: &str) -> String {
        format!("'{}'", word.replace('\'', "'\\''"))
    }

    fn double_quoted(script: &str) -> String {
        let escaped: String = script
            .chars()
            .flat_map(|c| match c {
                '\\' | '"' | '$' | '`' => vec!['\\', c],
                _ => vec![c],
            })
            .collect();
        format!("\"{escaped}\"")
    }

    /// One way to run `script` through something that must not hide it.
    fn wrap(how: u8, script: String) -> String {
        match how % 10 {
            0 => format!("sudo -u me {script}"),
            1 => format!("timeout -s KILL 30 {script}"),
            2 => format!("FOO=bar {script}"),
            3 => format!("bash -c {}", single_quoted(&script)),
            4 => format!("sh -ec {}", double_quoted(&script)),
            5 => format!("eval {}", single_quoted(&script)),
            6 => format!("true && {script}"),
            7 => format!("echo hi; {script}"),
            8 => format!("echo \"$({script})\""),
            _ => format!("( {script} ) | cat"),
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn a_script_of_any_shape_is_split_without_panicking(
            script in proptest::string::string_regex("[a-z '\"`$(){}<>|&;\\\\\\n=#-]{0,200}").unwrap(),
            deep in 0..40usize,
        ) {
            commands(&script);
            commands(&format!("{}{script}{}", "$(".repeat(deep), ")".repeat(deep)));
            commands(&"bash -c '".repeat(deep));
            commands(&"eval ".repeat(deep));
        }

        #[test]
        fn a_mutated_guarded_command_is_matched_or_missed_without_panicking(
            command in proptest::sample::select(vec![
                "git push --force origin main", "git push origin :main", "gh api -X POST repos/o/r/pulls/1/merge",
                "gh api repos/o/r/pulls/1/reviews -f event=APPROVE", "curl -d '{}' https://slack.com/api/chat.postMessage",
                "gh pr merge 12 --admin", "git -C repo push -fu origin HEAD",
            ]),
            at in 0..60usize,
            junk in "\\PC{0,12}",
            cut in 0..60usize,
        ) {
            let chars: Vec<char> = command.chars().collect();
            let at = at.min(chars.len());
            let mut mutated: String = chars[..at].iter().collect();
            mutated.push_str(&junk);
            mutated.extend(&chars[at..chars.len().min(cut.max(at))]);
            guards(&mutated);
            guards(&format!("{mutated} {command}"));
        }

        #[test]
        fn any_text_is_split_without_panicking(script in "\\PC{0,300}") {
            commands(&script);
        }

        #[test]
        fn any_env_split_string_is_split_or_refused_without_panicking(
            text in "[a-z '\"$#{}_\\\\cntq\t-]{0,200}",
        ) {
            env_split(&text);
            commands(&format!("env -S {}", single_quoted(&text)));
        }

        #[test]
        fn a_merge_stays_matched_under_wrapping_and_quoting(
            hows in proptest::collection::vec(any::<u8>(), 0..5),
        ) {
            let command = hows
                .into_iter()
                .fold("gh pr merge 12".to_owned(), |script, how| wrap(how, script));
            prop_assert!(guards(&command).contains(&"gh-pr-merge".to_owned()), "{command}");
        }
    }
}
