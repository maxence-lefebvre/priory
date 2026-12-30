//! Every command's usage lines, description and flags: the one table the usage, the overview and
//! each command's help print from.

use std::process::ExitCode;

mod answer;
mod inspect;
mod run;
mod runs;
mod set_up;
mod watch;

/// Each group of commands by job, in the order the overview and the usage print them.
const GROUPS: [(&str, &[Command]); 6] = [
    ("Set up", set_up::COMMANDS),
    ("Run", run::COMMANDS),
    ("Watch", watch::COMMANDS),
    ("Answer", answer::COMMANDS),
    ("Inspect", inspect::COMMANDS),
    ("Called by runs and the daemon", runs::COMMANDS),
];

/// Every command, group by group.
fn commands() -> impl Iterator<Item = &'static Command> {
    GROUPS.iter().flat_map(|(_, commands)| commands.iter())
}

struct Command {
    verb: &'static str,
    summary: &'static str,
    usage: &'static [&'static str],
    /// Paragraphs split by a blank line. Code goes in backticks, which the docs page renders.
    about: &'static str,
    /// The docs pages that say more, each a path under `docs/` with its anchor.
    see: &'static [&'static str],
    flags: &'static [(&'static str, &'static str)],
}

/// What `priory help VERB` prints for one command.
struct Page {
    usage: Vec<&'static str>,
    paragraphs: Vec<String>,
    flags: Vec<(&'static str, &'static str)>,
    see: &'static [&'static str],
}

/// The line that ends the overview and an unknown command's error.
pub const HINT: &str = "Run 'priory help' for the commands, or 'priory help <command>' for one command's usage and flags.";

/// Prints every command's usage lines and exits 2.
pub fn usage() -> ExitCode {
    let lines: Vec<&str> = commands()
        .flat_map(|command| command.usage.iter().copied())
        .collect();
    eprintln!("usage: {}", lines.join("\n       "));
    ExitCode::from(2)
}

/// Answers `priory help`, `--help`, `-h` and an unknown command; `None` for the rest. Words after
/// `help VERB`, such as `put` in `help report put`, print VERB's page.
pub fn intercept(words: &[String]) -> Option<ExitCode> {
    let (first, rest) = words.split_first()?;
    if matches!(first.as_str(), "help" | "--help" | "-h") {
        return Some(match rest {
            [] => printed(overview()),
            [json, ..] if json == "--json" => printed(table()),
            [verb, ..] => {
                let verb = if matches!(verb.as_str(), "--help" | "-h") {
                    "help"
                } else {
                    verb
                };
                page(verb).map_or_else(|| unknown(verb), printed)
            }
        });
    }
    if first == "-V" {
        return None;
    }
    if find(first).is_none() {
        return Some(unknown(first));
    }
    rest.iter()
        .take_while(|word| *word != "--")
        .any(|word| word == "--help" || word == "-h")
        .then(|| printed(page(first).expect("a known verb has a page")))
}

fn printed(text: String) -> ExitCode {
    print!("{text}");
    ExitCode::SUCCESS
}

fn find(verb: &str) -> Option<&'static Command> {
    commands().find(|command| command.verb == verb)
}

fn overview() -> String {
    let mut text =
        String::from("priory runs a software factory of coding agents on machines you own.\n");
    for (title, commands) in GROUPS {
        text.push_str(&format!("\n{title}:\n"));
        for command in commands {
            text.push_str(&format!("  {:<13}{}\n", command.verb, command.summary));
        }
    }
    text.push_str(&format!("\n{HINT}\n"));
    text
}

/// Every command's page, group by group, as JSON: the table the docs' command reference is built from.
fn table() -> String {
    let groups: Vec<serde_json::Value> = GROUPS
        .iter()
        .map(|(title, commands)| {
            let commands: Vec<serde_json::Value> = commands
                .iter()
                .map(|command| {
                    let page = sheet(command);
                    serde_json::json!({
                        "verb": command.verb,
                        "summary": command.summary,
                        "usage": page.usage,
                        "about": page.paragraphs,
                        "flags": page.flags,
                        "see": page.see,
                    })
                })
                .collect();
            serde_json::json!({ "title": title, "commands": commands })
        })
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({ "groups": groups })).expect("plain JSON")
        + "\n"
}

/// A command's usage lines, every line other commands share with it, its description, flags and
/// the docs pages it names.
fn page(verb: &str) -> Option<String> {
    let page = sheet(find(verb)?);
    let mut text = format!("usage: {}\n", page.usage.join("\n       "));
    for paragraph in &page.paragraphs {
        text.push('\n');
        for line in wrap(paragraph, 100) {
            text.push_str(&format!("{line}\n"));
        }
    }
    if !page.flags.is_empty() {
        let width = page
            .flags
            .iter()
            .map(|(flag, _)| flag.len())
            .max()
            .unwrap_or(0)
            + 2;
        text.push_str("\nFlags:\n");
        for (flag, about) in &page.flags {
            let mut lines = wrap(about, 100usize.saturating_sub(width + 2).max(40)).into_iter();
            let first = lines.next().unwrap_or_default();
            text.push_str(&format!("  {flag:<width$}{first}\n"));
            for line in lines {
                text.push_str(&format!("  {:width$}{line}\n", ""));
            }
        }
    }
    if !page.see.is_empty() {
        text.push_str("\nSee:\n");
        for path in page.see {
            text.push_str(&format!("  docs/{path}\n"));
        }
    }
    Some(text)
}

fn sheet(own: &'static Command) -> Page {
    let verb = own.verb;
    let mut lines: Vec<(&str, &Command)> = Vec::new();
    for command in commands() {
        for line in command.usage {
            if command.verb == verb || verbs(line).any(|word| word == verb) {
                lines.push((line, command));
            }
        }
    }
    let mut flags: Vec<(&str, &str)> = own.flags.to_vec();
    for (line, owner) in &lines {
        for word in words(line).filter(|word| word.starts_with("--") && *word != "--") {
            let named = |flag: &&(&str, &str)| flag.0.split(' ').next() == Some(word);
            if !flags.iter().any(|flag| named(&flag)) {
                flags.extend(owner.flags.iter().find(named));
            }
        }
    }
    Page {
        usage: lines.iter().map(|(line, _)| *line).collect(),
        paragraphs: own
            .about
            .split("\n\n")
            .map(|paragraph| paragraph.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect(),
        flags,
        see: own.see,
    }
}

/// The verbs a usage line is for: its first word, or each word of a leading `(a | b)` group.
fn verbs(line: &str) -> impl Iterator<Item = &str> {
    let rest = line.trim_start_matches("priory ");
    let verbs = match rest.strip_prefix('(') {
        Some(group) => group.split(['[', ')']).next().unwrap_or(""),
        None => rest.split(' ').next().unwrap_or(""),
    };
    words(verbs)
}

fn words(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|word| !word.is_empty())
}

fn unknown(word: &str) -> ExitCode {
    eprintln!("priory: unknown command '{word}'");
    if let Some(verb) = suggestion(word) {
        eprintln!("Did you mean '{verb}'?");
    }
    eprintln!("{HINT}");
    ExitCode::from(2)
}

/// The closest verb, when it is at most two edits away and shares more than it changes.
fn suggestion(word: &str) -> Option<&'static str> {
    commands()
        .map(|command| (distance(word, command.verb), command.verb))
        .filter(|(edits, _)| *edits <= 2 && *edits < word.chars().count())
        .min_by_key(|(edits, _)| *edits)
        .map(|(_, verb)| verb)
}

/// The Levenshtein distance between `a` and `b`.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (diagonal + usize::from(x != *y))
                .min(above + 1)
                .min(row[j] + 1);
            diagonal = above;
        }
    }
    row[b.len()]
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("one line at least");
        if !line.is_empty() && line.len() + 1 + word.len() > width {
            lines.push(word.to_owned());
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::commands;

    /// The words a usage line starts with before its first placeholder or flag, once for each
    /// alternative of a group such as `(accept | drop)`.
    fn verbs(line: &str) -> Vec<Vec<String>> {
        let literal = |word: &str| {
            word.starts_with(|c: char| c.is_ascii_alphabetic())
                && word.chars().any(|c| c.is_ascii_lowercase())
                && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        };
        let mut verbs = vec![Vec::new()];
        let mut rest = line.strip_prefix("priory ").unwrap_or_default();
        loop {
            rest = rest.trim_start();
            if let Some(group) = rest.strip_prefix('(') {
                let Some((inside, after)) = group.split_once(')') else {
                    break;
                };
                let firsts: Vec<&str> = inside
                    .split('|')
                    .map(|alternative| alternative.split_whitespace().next().unwrap_or_default())
                    .collect();
                if !firsts.iter().all(|first| literal(first)) {
                    break;
                }
                verbs = verbs
                    .iter()
                    .flat_map(|verb| {
                        firsts
                            .iter()
                            .map(move |first| [verb.clone(), vec![first.to_string()]].concat())
                    })
                    .collect();
                rest = after;
                continue;
            }
            let (word, after) = rest.split_once(' ').unwrap_or((rest, ""));
            if !literal(word) {
                break;
            }
            for verb in &mut verbs {
                verb.push(word.to_owned());
            }
            rest = after;
        }
        verbs
    }

    #[test]
    fn every_persons_verb_of_the_table_keeps_or_loses_its_rights() {
        let mut tries: Vec<(String, Vec<String>)> = Vec::new();
        for line in commands().flat_map(|command| command.usage.iter()) {
            let flags: Vec<&str> = line
                .split_whitespace()
                .map(|token| token.trim_matches(|c| "[]()|".contains(c)))
                .filter(|token| token.starts_with("--"))
                .map(|flag| flag.split('=').next().unwrap_or(flag))
                .collect();
            for verb in verbs(line) {
                for flag in std::iter::once(None).chain(flags.iter().map(Some)) {
                    let mut words = verb.clone();
                    words.extend(flag.map(|flag| flag.to_string()));
                    words.extend(["1".to_owned(), "1".to_owned()]);
                    tries.push((line.to_string(), words));
                }
            }
        }
        for verb in priory_factory::guard::PERSON_VERBS {
            tries.push((verb.to_string(), vec![verb.to_string(), "1".to_owned()]));
        }

        let unlisted: Vec<String> = tries
            .into_iter()
            .filter(|(_, words)| {
                priory_factory::guard::person_verb(words)
                    && priory_core::command::rights(words).is_none()
            })
            .map(|(line, words)| format!("{line}: {words:?}"))
            .collect();

        assert!(
            unlisted.is_empty(),
            "a person's verb in neither KEEPS_RIGHTS nor LOSES_RIGHTS of priory-core's command.rs:\n{}",
            unlisted.join("\n")
        );
    }
}
