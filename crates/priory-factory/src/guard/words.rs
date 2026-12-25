//! Helpers that read a command's words: help, flags, option values and positionals.

/// Whether `words` asks for the program's help. A help word after an option may be that option's
/// value, as pflag and git take it, so it counts only after a word that is no option.
pub(crate) fn help(words: &[String]) -> bool {
    let short = matches!(words[0].as_str(), "gh" | "git");
    words
        .iter()
        .take_while(|word| *word != "--")
        .collect::<Vec<_>>()
        .windows(2)
        .any(|pair| {
            let is_help = pair[1] == "--help" || (short && pair[1] == "-h");
            is_help && !pair[0].starts_with('-')
        })
}

/// Whether `words` runs `run[0]` with positional words starting with the rest of `run`, and holds
/// one of `flags` if any.
pub(crate) fn starts<S: AsRef<str>>(words: &[String], run: &[S], flags: &[S]) -> bool {
    let Some((program, rest)) = run.split_first() else {
        return false;
    };
    if words[0] != program.as_ref() {
        return false;
    }
    let leads_with = |positional: Vec<&str>| {
        positional.len() >= rest.len()
            && rest
                .iter()
                .zip(&positional)
                .all(|(want, got)| want.as_ref() == *got)
    };
    // A flag before gh's subcommand may take the next word as its value, so read it both ways.
    let leads = leads_with(positional(words)) || words[0] == "gh" && leads_with(gh_command(words));
    let flagged = flags.is_empty()
        || words[1..].iter().any(|word| {
            flags.iter().any(|flag| {
                let flag = flag.as_ref();
                word == flag
                    || word
                        .strip_prefix(flag)
                        .is_some_and(|rest| rest.starts_with('='))
                    || clustered(word, flag)
            })
        });
    leads && flagged
}

/// Whether the short `flag` is a letter in `word`'s cluster, as `-a` in `-ab`. A letter after one
/// that takes a value is that value's, which the guard cannot tell, so it counts too.
fn clustered(word: &str, flag: &str) -> bool {
    let (Some(cluster), Some(letter)) = (word.strip_prefix('-'), flag.strip_prefix('-')) else {
        return false;
    };
    let mut letters = letter.chars();
    let (Some(letter), None) = (letters.next(), letters.next()) else {
        return false;
    };
    !cluster.starts_with('-')
        && cluster
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .any(|c| c == letter)
}

/// Options of a program that take the next word as their value.
pub(crate) fn takes_value(program: &str, option: &str) -> bool {
    let options: &[&str] = match program {
        "gh" => &["-R", "--repo"],
        "git" => &["-C", "-c", "--git-dir", "--work-tree", "--namespace"],
        _ => &[],
    };
    options.contains(&option)
}

/// The arguments after the program that are no option nor an option's value.
pub(crate) fn positional(words: &[String]) -> Vec<&str> {
    let mut positional = Vec::new();
    let mut args = words[1..].iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            positional.extend(args.map(String::as_str));
            break;
        }
        if !arg.starts_with('-') || arg == "-" {
            positional.push(arg.as_str());
        } else if takes_value(&words[0], arg) {
            args.next();
        }
    }
    positional
}

/// The positional words of a `gh` call when every flag before its subcommand takes the next word
/// as its value, as cobra lets an unknown flag do. It differs from `positional` when a flag stands
/// before the subcommand, which leaves the call unsure.
pub(crate) fn gh_command(words: &[String]) -> Vec<&str> {
    let mut positional = Vec::new();
    let mut args = words[1..].iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            positional.extend(args.map(String::as_str));
            break;
        }
        let path = match positional.first() {
            Some(&("api" | "status")) => 1,
            _ => 2,
        };
        if !arg.starts_with('-') || arg == "-" {
            positional.push(arg.as_str());
        } else if takes_value("gh", arg) || positional.len() < path && !arg.contains('=') {
            args.next();
        }
    }
    positional
}

#[cfg(test)]
mod tests {

    use crate::guard::tests::hit;

    #[test]
    fn help_given_as_an_option_value_does_not_exempt_the_command() {
        for (command, guard) in [
            ("gh pr merge 7 --squash --body '--help'", "gh-pr-merge"),
            ("gh pr review 7 --approve --body '--help'", "gh-pr-approve"),
            ("gh pr merge 12 -t -h", "gh-pr-merge"),
            ("gh pr merge 12 -- --help", "gh-pr-merge"),
            ("git push origin HEAD:main -o --help", "git-push-default"),
            ("git push origin HEAD:main -o -h", "git-push-default"),
        ] {
            assert_eq!(hit(command).as_deref(), Some(guard), "{command}");
        }
        for command in [
            "gh pr merge 7 --help",
            "gh pr merge -h",
            "gh pr review --body x --help",
            "git push --help",
        ] {
            assert_eq!(hit(command), None, "{command}");
        }
    }

    #[test]
    fn a_short_flag_inside_a_cluster_is_read() {
        for command in [
            "gh pr review 12 -ab lgtm",
            "gh pr review 12 -ba",
            "gh pr review 12 -ab'looks good'",
        ] {
            assert_eq!(hit(command).as_deref(), Some("gh-pr-approve"), "{command}");
        }
        assert_eq!(hit("gh pr review 12 -c -b 'all good'"), None);
    }
}
