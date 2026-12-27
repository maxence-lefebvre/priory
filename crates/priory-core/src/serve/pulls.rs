//! `GET /api/pulls/{owner}/{name}/{number}` and its `files`, `diff` and `description` reads: the
//! review page of a pull request no task holds. The address is checked, and the factory must name
//! the repository, before anything reads GitHub or runs git. The reads share their handlers with a
//! task's (`diffs::answer`, `description::of_pull`), and one read of GitHub, kept 60 s, gives the
//! base, head, state and author they need.

use super::{description, diffs};
use crate::{diff, listing};
use priory_intake::intake::pull_body::{self, PullBody, Unread};
use priory_runtime::http::Reply;
use priory_runtime::runtime;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::Path;

/// The most digits a pull request's number has here: GitHub's numbers fit in far fewer.
const DIGITS: usize = 18;

/// A pull request's address after `/api/pulls/`: its repository, its number and the read, empty
/// for the pull request itself.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Address<'a> {
    pub(super) repo: String,
    pub(super) number: u64,
    pub(super) read: &'a str,
}

/// The address `rest` names, or why it is refused. An owner or name that starts with a dash, a
/// path step, an escape and a number that is not plain digits are all refused.
pub(super) fn address(rest: &str) -> Result<Address<'_>, String> {
    const RULE: &str = "a pull request's address is /api/pulls/<owner>/<name>/<number>";
    if rest.contains('%') {
        return Err(format!("{RULE}, with no escape in it"));
    }
    let parts: Vec<&str> = rest.split('/').collect();
    let (owner, name, number, read) = match parts[..] {
        [owner, name, number] => (owner, name, number, ""),
        [owner, name, number, read] if !read.is_empty() => (owner, name, number, read),
        _ => return Err(RULE.to_owned()),
    };
    let repo = format!("{owner}/{name}");
    runtime::check_repo(&repo)?;
    let digits = !number.is_empty()
        && number.len() <= DIGITS
        && number.bytes().all(|byte| byte.is_ascii_digit())
        && !number.starts_with('0');
    let number = match number.parse() {
        Ok(number) if digits => number,
        _ => return Err(format!("{number:?} is not a pull request's number")),
    };
    Ok(Address { repo, number, read })
}

/// The factory's own spelling of `repo`, if it names it: GitHub's names ignore case.
pub(super) fn named<'a>(repos: &'a [String], repo: &str) -> Option<&'a str> {
    repos
        .iter()
        .find(|named| named.eq_ignore_ascii_case(repo))
        .map(String::as_str)
}

/// The reply to `GET /api/pulls/{rest}?{query}`.
pub(super) fn route(
    db: &Connection,
    home: &Path,
    repos: &[String],
    rest: &str,
    query: &str,
) -> Reply {
    let asked = match address(rest) {
        Ok(asked) => asked,
        Err(why) => return Reply::error(400, &why),
    };
    let Some(repo) = named(repos, &asked.repo) else {
        let why = format!("Priory does not know {}: no factory names it.", asked.repo);
        return Reply::error(404, &why);
    };
    let number = asked.number;
    match asked.read {
        "" if query.is_empty() => head(db, home, repo, number),
        "description" if query.is_empty() => {
            description::of_pull(repo, number, github(repo, number))
        }
        "" | "description" => Reply::error(400, "this read takes no parameter"),
        read => {
            let Some(takes) = diffs::takes(read) else {
                return Reply::error(404, "no such path");
            };
            let asked = match diffs::asked(query, takes) {
                Ok(asked) => asked,
                Err(refused) => return Reply::error(400, &refused),
            };
            match locate(db, home, repo, number) {
                Ok(at) => diffs::answer(at, read, &asked),
                Err(error) => Reply::error(500, &error.to_string()),
            }
        }
    }
}

/// The pull request as GitHub holds it now, read at most once a minute.
fn github(repo: &str, number: u64) -> Result<PullBody, String> {
    description::read_github(repo, number, "")
}

/// Where the pull request's diff is: at the base and head GitHub names, or, while GitHub does not
/// answer, at the base its last fetch pinned.
fn locate(
    db: &Connection,
    home: &Path,
    repo: &str,
    number: u64,
) -> rusqlite::Result<Result<diff::Located, diff::Missing>> {
    let pull = match github(repo, number) {
        Ok(pull) => pull,
        Err(error) => {
            let unread = pull_body::unread(&error);
            let onto = diff::pinned_onto(home, repo, number).filter(|_| unread == Unread::Away);
            let Some(onto) = onto else {
                return Ok(Err(diff::Missing::failed(why_unread(repo, number, &error))));
            };
            let pull = diff::Pull {
                repo,
                number,
                onto: &onto,
                merged: false,
                branch: None,
                head: None,
                base: None,
                away: true,
            };
            return diff::locate_pull_request(db, home, &pull).map(Ok);
        }
    };
    let Some(base) = &pull.base else {
        let why = format!("GitHub names no base branch of {repo}#{number}");
        return Ok(Err(diff::Missing::failed(why)));
    };
    let pull = diff::Pull {
        repo,
        number,
        onto: &base.branch,
        merged: pull.merged,
        branch: pull.head.branch.as_deref(),
        head: Some(&pull.head.sha),
        base: base.sha.as_deref(),
        away: false,
    };
    diff::locate_pull_request(db, home, &pull).map(Ok)
}

/// What a person reads when GitHub did not answer the read of `repo#number` with `error`.
fn why_unread(repo: &str, number: u64, error: &str) -> String {
    match pull_body::unread(error) {
        Unread::Missing => match pull_body::repo_readable(repo) {
            Ok(true) => {
                format!("GitHub has no pull request #{number} in {repo}. Check the number.")
            }
            Ok(false) => format!(
                "GitHub shows Priory's login no repository {repo}: it was deleted or renamed, or that login cannot read it."
            ),
            Err(_) => away(),
        },
        Unread::Refused => format!(
            "GitHub refused Priory's login a read of {repo}#{number}: give that login read access to {repo}."
        ),
        Unread::Away => away(),
    }
}

fn away() -> String {
    "GitHub did not answer. Read it again in a minute.".to_owned()
}

/// `GET /api/pulls/{owner}/{name}/{number}`: the task that holds the pull request, when an active
/// one does, else its title, state, author, base and head, and its diff's totals.
fn head(db: &Connection, home: &Path, repo: &str, number: u64) -> Reply {
    let held = match listing::holding(db, repo, number) {
        Ok(held) => held,
        Err(error) => return Reply::error(500, &error.to_string()),
    };
    // Only a task whose own branch opened this pull request takes the page over: a task that
    // reviews it, waits on it or subscribes to it, or a stack's task that moved on, shows another
    // pull request or none on its own review page.
    let wanted = format!("{repo}#{number}");
    let mut owner = None;
    for task in held.as_array().into_iter().flatten() {
        let Some(id) = task["id"].as_i64().filter(|_| task["state"] != "done") else {
            continue;
        };
        match listing::own_pull_request(db, id) {
            Ok(Some(own)) if own.eq_ignore_ascii_case(&wanted) => {
                owner = Some(task);
                break;
            }
            Ok(_) => {}
            Err(error) => return Reply::error(500, &error.to_string()),
        }
    }
    if let Some(task) = owner {
        let shown =
            json!({ "repo": repo, "number": number, "task": task["id"], "key": task["key"] });
        return Reply::json(200, shown.to_string());
    }
    let url = format!("https://github.com/{repo}/pull/{number}");
    let mut shown = json!({ "repo": repo, "number": number, "url": url, "task": null });
    let mut unread = None;
    match github(repo, number) {
        Ok(pull) => {
            let state = match (pull.merged, pull.state.as_deref()) {
                (true, _) => "merged",
                (false, Some("closed")) => "closed",
                _ => "open",
            };
            shown["read"] = json!("ready");
            shown["title"] = json!(pull.title);
            shown["author"] = json!(pull.user.map(|user| user.login));
            shown["state"] = json!(state);
            shown["onto"] = json!(pull.base.map(|base| base.branch));
            shown["branch"] = json!(pull.head.branch);
            shown["head"] = json!(pull.head.sha);
            shown["updated_at"] = json!(pull.updated_at);
        }
        Err(error) => {
            let read = match pull_body::unread(&error) {
                Unread::Away => "away",
                Unread::Refused => "refused",
                Unread::Missing => "missing",
            };
            shown["read"] = json!(read);
            shown["reason"] = json!(why_unread(repo, number, &error));
            unread = Some(read);
        }
    }
    // While GitHub is away, the last fetch's diff shows with its age. A pull request GitHub has
    // not, or will not show, has none.
    shown["diff"] = match unread {
        Some("missing" | "refused") => Value::Null,
        _ => match locate(db, home, repo, number) {
            Ok(at) => diff::totals(at),
            Err(error) => return Reply::error(500, &error.to_string()),
        },
    };
    Reply::json(200, shown.to_string())
}

/// What the address checks of `rest` answer, for the tests: the refusal's words.
#[cfg(test)]
fn refused(rest: &str) -> Option<String> {
    address(rest).err()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn an_address_names_a_repository_a_number_and_a_read() {
        let parsed = address("acme/shop.web/12/files").unwrap();
        assert_eq!(
            parsed,
            Address {
                repo: "acme/shop.web".to_owned(),
                number: 12,
                read: "files"
            }
        );
        assert_eq!(address("acme/shop/7").unwrap().read, "");
    }

    #[test]
    fn an_address_with_a_dash_a_path_step_an_escape_or_a_bad_number_is_refused() {
        for rest in [
            "-acme/shop/12",
            "acme/-shop/12",
            "acme/../12",
            "../shop/12",
            "acme/./12",
            "acme/shop/../12",
            "acme%2Fshop/x/12",
            "acme/shop%2F..%2F/12",
            "acme//shop/12",
            "acme/shop",
            "acme/shop/12/",
            "acme/shop/12/files/x",
            "acme/shop/0",
            "acme/shop/012",
            "acme/shop/-12",
            "acme/shop/+12",
            "acme/shop/12a",
            "acme/shop/1234567890123456789",
            "acme/sh op/12",
            "acme/shop;rm/12",
            "ac.me/shop/12",
            "",
        ] {
            assert!(refused(rest).is_some(), "{rest} passed");
        }
    }

    #[test]
    fn the_factorys_spelling_of_a_repository_is_kept_whatever_the_case() {
        let repos = vec!["Acme/Shop".to_owned()];
        assert_eq!(named(&repos, "acme/shop"), Some("Acme/Shop"));
        assert_eq!(named(&repos, "acme/shops"), None);
    }

    proptest! {
        #[test]
        fn any_address_is_parsed_or_refused_without_a_panic(rest in ".{0,80}") {
            let _ = address(&rest);
        }

        #[test]
        fn a_parsed_address_names_only_a_valid_repository(
            owner in "[a-zA-Z0-9._-]{0,12}",
            name in "[a-zA-Z0-9._/%-]{0,12}",
            number in "[0-9a-z+-]{0,6}",
        ) {
            if let Ok(parsed) = address(&format!("{owner}/{name}/{number}")) {
                prop_assert!(runtime::check_repo(&parsed.repo).is_ok());
                prop_assert!(!parsed.repo.contains(".."));
                prop_assert!(parsed.number > 0);
            }
        }
    }
}
