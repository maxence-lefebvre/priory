//! A pasted list read as a runbook's first steps, one step per line that is not blank
//! (docs/daemon/runbooks.md#how-it-starts).

use super::fold::pull_request_key;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The most steps a list holds: the runbook order's limit.
const LONGEST: usize = 500;

/// The steps `lines` describes, in order, each as an `opened` message carries it. `repo`, such as
/// `acme/shop`, is the repository that `#12` means. A pull request link, `owner/name#12` or `#12`
/// makes a `pull_request` step, with the rest of the line as its title. A line that starts with
/// `$ ` makes a `command` step whose command is the rest. Any other line makes a `command` step
/// titled with it. A refusal names the line, counted from 1.
pub fn steps(lines: &[String], repo: Option<&str>) -> Result<Vec<Value>, String> {
    if let Some(repo) = repo
        && !pull_request_key(&format!("github:{repo}#1"))
    {
        return Err(format!("{repo} is no repository: write it as owner/name"));
    }
    let mut steps = Vec::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (at, line) in lines.iter().flat_map(|text| text.lines()).enumerate() {
        let number = at + 1;
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let step = match pull_request(line, repo) {
            Some(Ok((resource, title))) => {
                if let Some(first) = seen.insert(resource.to_lowercase(), number) {
                    let name = resource.trim_start_matches("github:");
                    return Err(format!(
                        "Line {number} names {name} again, after line {first}."
                    ));
                }
                json!({ "kind": "pull_request", "pull_request": resource, "title": title })
            }
            Some(Err(why)) => return Err(format!("Line {number} {why}.")),
            None => match line.strip_prefix("$ ").map(str::trim) {
                Some(command) if !command.is_empty() => {
                    json!({ "kind": "command", "title": command, "command": command })
                }
                _ => json!({ "kind": "command", "title": line }),
            },
        };
        if step["title"]
            .as_str()
            .is_some_and(|title| title.len() > 200)
        {
            return Err(format!("Line {number} is longer than a title's 200 bytes."));
        }
        steps.push(step);
    }
    if steps.len() > LONGEST {
        return Err(format!(
            "The list has {} steps, and a runbook holds at most {LONGEST}.",
            steps.len()
        ));
    }
    Ok(steps)
}

/// The pull request `text` names, a link or `owner/name#12`, as `github:owner/name#12`. A refusal
/// says what `text` names, such as `names #12 with no repository: give one, as owner/name`.
pub fn reference(text: &str) -> Result<String, String> {
    match pull_request(text.trim(), None) {
        Some(Ok((resource, None))) => Ok(resource),
        Some(Err(why)) => Err(why),
        _ => Err(format!(
            "names {}, which is no pull request: give a link or owner/name#12",
            text.trim()
        )),
    }
}

/// The pull request `line` starts with, as `github:owner/name#12`, and the title after it, or none
/// when it starts with no pull request.
fn pull_request(
    line: &str,
    repo: Option<&str>,
) -> Option<Result<(String, Option<String>), String>> {
    let (head, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let title = Some(rest.trim())
        .filter(|rest| !rest.is_empty())
        .map(str::to_owned);
    let link = head
        .strip_prefix("https://github.com/")
        .or_else(|| head.strip_prefix("http://github.com/"));
    let reference = match (link, head.strip_prefix('#')) {
        (Some(path), _) => {
            let mut parts = path.split('/');
            let (owner, name, pull, number) =
                (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
            if pull != "pull" {
                return None;
            }
            let number = number.split(['#', '?']).next().unwrap_or_default();
            format!("{owner}/{name}#{number}")
        }
        (None, Some(number))
            if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) =>
        {
            match repo {
                Some(repo) => format!("{repo}#{number}"),
                None => {
                    return Some(Err(format!(
                        "names #{number} with no repository: give one, as owner/name"
                    )));
                }
            }
        }
        // Only digits after the `#` make a reference, so `docs/runbook.md#rollback` stays a line.
        _ if !head.contains("://")
            && head.rsplit_once('#').is_some_and(|(repo, number)| {
                repo.contains('/')
                    && !number.is_empty()
                    && number.bytes().all(|byte| byte.is_ascii_digit())
            }) =>
        {
            head.trim_start_matches("github:").to_owned()
        }
        _ => return None,
    };
    let resource = format!("github:{reference}");
    Some(match pull_request_key(&resource) {
        true => Ok((resource, title)),
        false => Err(format!("names {reference}, which is no pull request")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn read(text: &str, repo: Option<&str>) -> Result<Vec<Value>, String> {
        steps(&[text.to_owned()], repo)
    }

    #[test]
    fn each_line_makes_a_pull_request_a_command_or_a_plain_step_in_order() {
        let list = "acme/shop#301 Split the invoice model\n\
                    \n\
                    https://github.com/acme/shop/pull/302/files\n\
                    #303   Rename the endpoint  \n\
                    $ make backfill\n\
                    linear:ENG-412 check the totals\n\
                    docs/runbook.md#rollback before the deploy\n\
                    https://example.com/a/b#12\n";

        assert_eq!(
            read(list, Some("acme/shop")).unwrap(),
            [
                json!({ "kind": "pull_request", "pull_request": "github:acme/shop#301", "title": "Split the invoice model" }),
                json!({ "kind": "pull_request", "pull_request": "github:acme/shop#302", "title": null }),
                json!({ "kind": "pull_request", "pull_request": "github:acme/shop#303", "title": "Rename the endpoint" }),
                json!({ "kind": "command", "title": "make backfill", "command": "make backfill" }),
                json!({ "kind": "command", "title": "linear:ENG-412 check the totals" }),
                json!({ "kind": "command", "title": "docs/runbook.md#rollback before the deploy" }),
                json!({ "kind": "command", "title": "https://example.com/a/b#12" }),
            ]
        );
    }

    #[test]
    fn a_list_that_repeats_a_pull_request_or_names_a_bare_number_with_no_repository_is_refused_at_its_line()
     {
        let repeated = "acme/shop#301\nRun the backfill\nhttps://github.com/acme/shop/pull/301";
        assert_eq!(
            read(repeated, None),
            Err("Line 3 names acme/shop#301 again, after line 1.".to_owned())
        );
        assert_eq!(
            read("acme/shop#1\n\n#12", None),
            Err("Line 3 names #12 with no repository: give one, as owner/name.".to_owned())
        );
        assert_eq!(
            read("acme/shop#4\nAcme/Shop#4", None),
            Err("Line 2 names Acme/Shop#4 again, after line 1.".to_owned())
        );
        assert_eq!(
            read("acme/shop#012", None),
            Err("Line 1 names acme/shop#012, which is no pull request.".to_owned())
        );
        assert_eq!(
            read("#1", Some("acme")),
            Err("acme is no repository: write it as owner/name".to_owned())
        );
        assert_eq!(
            read(&"x".repeat(201), None),
            Err("Line 1 is longer than a title's 200 bytes.".to_owned())
        );
    }

    #[test]
    fn a_list_of_more_than_500_steps_is_refused_and_one_of_500_is_not() {
        let lines: Vec<String> = (1..=501).map(|n| format!("acme/shop#{n}")).collect();
        assert_eq!(steps(&lines[..500], None).unwrap().len(), 500);
        assert_eq!(
            steps(&lines, None),
            Err("The list has 501 steps, and a runbook holds at most 500.".to_owned())
        );
        assert_eq!(read(" \n\t\n", None), Ok(Vec::new()));
    }

    fn list() -> impl Strategy<Value = String> {
        let piece = prop_oneof![
            Just("acme/shop#".to_owned()),
            Just("https://github.com/acme/shop/pull/".to_owned()),
            Just("#".to_owned()),
            Just("$ ".to_owned()),
            Just("\n".to_owned()),
            Just("/".to_owned()),
            "[0-9]{0,12}",
            "\\PC{0,30}",
        ];
        prop::collection::vec(piece, 0..40).prop_map(|pieces| pieces.concat())
    }

    proptest! {
        #[test]
        fn any_list_is_read_or_refused_without_panicking(text in list(), repo in proptest::option::of("\\PC{0,20}")) {
            let _ = read(&text, repo.as_deref());
        }
    }
}
