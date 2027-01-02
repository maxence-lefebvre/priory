//! What a count script prints, read and checked: a count that does not add up is refused, with its
//! first fault in words.

use serde::{Deserialize, Serialize};

/// The most groups a count holds.
const MOST_GROUPS: usize = 100;
/// The most names a group gives of the units left.
const MOST_NAMES: usize = 500;

/// A count that adds up.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Count {
    pub version: u64,
    pub total: u64,
    pub groups: Vec<Group>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub key: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    pub total: u64,
    pub merged: u64,
    pub in_pull_request: u64,
    pub left: u64,
    #[serde(default)]
    pub set_aside: Vec<SetAside>,
    #[serde(default)]
    pub pull_requests: Vec<Pull>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_names: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SetAside {
    pub name: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pull {
    pub pull_request: String,
    pub count: u64,
}

/// The sums of a count's groups.
#[derive(Debug, Default, PartialEq)]
pub struct Sums {
    pub merged: u64,
    pub in_pull_request: u64,
    pub left: u64,
    pub set_aside: u64,
}

impl Count {
    /// Its groups' numbers, added up. A count that adds up never overflows them, since each
    /// group's parts make its total and the totals make `total`.
    pub fn sums(&self) -> Sums {
        self.groups
            .iter()
            .fold(Sums::default(), |sums, group| Sums {
                merged: sums.merged + group.merged,
                in_pull_request: sums.in_pull_request + group.in_pull_request,
                left: sums.left + group.left,
                set_aside: sums.set_aside + group.set_aside.len() as u64,
            })
    }
}

/// Reads `printed` as a count of `repo`, or names its first fault in a sentence. Each pull
/// request comes back as `github:owner/name#N`.
pub fn read(printed: &[u8], repo: &str) -> Result<Count, String> {
    let mut count: Count = serde_json::from_slice(printed)
        .map_err(|error| format!("It printed no count Priory reads: {error}."))?;
    if count.version != 1 {
        return Err(format!(
            "It gives version {}, and Priory reads version 1.",
            count.version
        ));
    }
    if count.groups.len() > MOST_GROUPS {
        return fault(format!(
            "it has {} groups, over {MOST_GROUPS}",
            count.groups.len()
        ));
    }
    let mut keys = std::collections::BTreeSet::new();
    let mut totals: u64 = 0;
    for group in &mut count.groups {
        named(group)?;
        if !keys.insert(group.key.clone()) {
            return fault(format!("two groups have the key {}", group.key));
        }
        let title = group.title.clone();
        let parts = [group.merged, group.in_pull_request, group.left]
            .into_iter()
            .try_fold(group.set_aside.len() as u64, u64::checked_add);
        if parts != Some(group.total) {
            let parts = parts.map_or("more than Priory counts".to_owned(), |parts| {
                parts.to_string()
            });
            return fault(format!(
                "{title}'s parts make {parts}, and its total is {}",
                group.total
            ));
        }
        totals = totals.checked_add(group.total).ok_or_else(|| {
            "It does not add up: its groups make more than Priory counts.".to_owned()
        })?;
        for pull in &mut group.pull_requests {
            pull.pull_request = within(&pull.pull_request, repo)
                .ok_or_else(|| outside(&title, &pull.pull_request, repo))?;
        }
        for aside in &mut group.set_aside {
            if aside.name.is_empty() || aside.name.len() > 200 || aside.reason.len() > 500 {
                return fault(format!(
                    "{title} sets aside a unit with no name or too long a text"
                ));
            }
            if aside
                .until
                .as_deref()
                .is_some_and(|until| until.parse::<jiff::civil::Date>().is_err())
            {
                return fault(format!("{title} sets aside {} until no date", aside.name));
            }
            if let Some(pull) = &aside.pull_request {
                let inside = within(pull, repo).ok_or_else(|| outside(&title, pull, repo))?;
                aside.pull_request = Some(inside);
            }
        }
        let names = group.left_names.as_deref().unwrap_or_default();
        if names.len() > MOST_NAMES || names.iter().any(|name| name.len() > 200) {
            return fault(format!(
                "{title} names over {MOST_NAMES} units left, or too long a name"
            ));
        }
    }
    if totals != count.total {
        return fault(format!(
            "the groups make {totals}, and the total is {}",
            count.total
        ));
    }
    Ok(count)
}

fn fault(what: String) -> Result<Count, String> {
    Err(format!("It does not add up: {what}."))
}

fn outside(title: &str, pull: &str, repo: &str) -> String {
    format!("It does not add up: {title} names {pull}, which is no pull request of {repo}.")
}

/// A group needs a key and a title, and an issue unless it is `unknown`.
fn named(group: &Group) -> Result<(), String> {
    let visible = |text: &str, longest: usize| {
        !text.trim().is_empty() && text.len() <= longest && !text.chars().any(char::is_control)
    };
    if !visible(&group.key, 64) || !visible(&group.title, 100) {
        return Err(format!(
            "It does not add up: a group has no key or title, or one over 64 or 100 bytes: {:?}.",
            group.key.chars().take(64).collect::<String>()
        ));
    }
    match &group.issue {
        Some(issue) if issue_key(issue) => Ok(()),
        Some(issue) => Err(format!(
            "It does not add up: {}'s issue {:?} is neither github:owner/name#N nor linear:KEY-N.",
            group.title,
            issue.chars().take(200).collect::<String>()
        )),
        None if group.key == "unknown" => Ok(()),
        None => Err(format!("It does not add up: {} has no issue.", group.title)),
    }
}

/// Whether `issue` names a GitHub issue, `github:owner/name#N`, or a Linear one, `linear:ENG-412`.
pub fn issue_key(issue: &str) -> bool {
    if let Some(rest) = issue.strip_prefix("github:") {
        return rest.rsplit_once('#').is_some_and(|(repo, number)| {
            priory_runtime::runtime::check_repo(repo).is_ok() && number_of(number)
        });
    }
    issue.strip_prefix("linear:").is_some_and(|key| {
        key.split_once('-').is_some_and(|(team, number)| {
            !team.is_empty()
                && team.len() <= 10
                && team.bytes().all(|byte| byte.is_ascii_alphanumeric())
                && number_of(number)
        })
    })
}

fn number_of(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 10
        && !text.starts_with('0')
        && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// `pull`, `owner/name#N` or `github:owner/name#N`, as `github:owner/name#N` when it is in `repo`.
fn within(pull: &str, repo: &str) -> Option<String> {
    let (named, number) = pull
        .strip_prefix("github:")
        .unwrap_or(pull)
        .rsplit_once('#')?;
    (named.eq_ignore_ascii_case(repo) && number_of(number))
        .then(|| format!("github:{repo}#{number}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::{Value, json};

    fn counted() -> Value {
        json!({
            "version": 1,
            "total": 50,
            "groups": [
                {
                    "key": "billing", "title": "Billing", "issue": "github:acme/api#401",
                    "total": 40, "merged": 22, "in_pull_request": 12, "left": 6, "set_aside": [],
                    "pull_requests": [{ "pull_request": "acme/api#531", "count": 12 }],
                },
                {
                    "key": "orders", "title": "Orders", "issue": "linear:ENG-412",
                    "total": 10, "merged": 8, "in_pull_request": 0, "left": 1,
                    "set_aside": [{ "name": "LegacyExport", "reason": "Deleted, never ported.",
                                    "until": "2027-02-01", "pull_request": "acme/api#540" }],
                },
                { "key": "unknown", "title": "No group", "total": 0, "merged": 0,
                  "in_pull_request": 0, "left": 0, "set_aside": [] },
            ],
        })
    }

    fn read_value(value: &Value) -> Result<Count, String> {
        read(value.to_string().as_bytes(), "acme/api")
    }

    #[test]
    fn a_count_that_adds_up_reads_with_github_and_linear_issues_and_its_pull_requests_named_in_full()
     {
        let count = read_value(&counted()).unwrap();

        assert_eq!(
            count.groups[0].pull_requests[0].pull_request,
            "github:acme/api#531"
        );
        assert_eq!(count.groups[1].issue.as_deref(), Some("linear:ENG-412"));
        assert_eq!(
            count.sums(),
            Sums {
                merged: 30,
                in_pull_request: 12,
                left: 7,
                set_aside: 1
            }
        );
    }

    #[test]
    fn each_fault_is_named_in_words() {
        let mut cases: Vec<(Value, &str)> = Vec::new();
        let mut change = |edit: &dyn Fn(&mut Value), said: &'static str| {
            let mut value = counted();
            edit(&mut value);
            cases.push((value, said));
        };
        change(
            &|value| value["groups"][0]["merged"] = json!(23),
            "It does not add up: Billing's parts make 41, and its total is 40.",
        );
        change(
            &|value| value["total"] = json!(51),
            "It does not add up: the groups make 50, and the total is 51.",
        );
        change(
            &|value| value["groups"][1]["issue"] = Value::Null,
            "It does not add up: Orders has no issue.",
        );
        change(
            &|value| value["groups"][1]["issue"] = json!("ENG-412"),
            "It does not add up: Orders's issue \"ENG-412\" is neither github:owner/name#N nor linear:KEY-N.",
        );
        change(
            &|value| value["groups"][0]["pull_requests"][0]["pull_request"] = json!("other/repo#5"),
            "It does not add up: Billing names other/repo#5, which is no pull request of acme/api.",
        );
        change(
            &|value| value["groups"][1]["key"] = json!("billing"),
            "It does not add up: two groups have the key billing.",
        );
        change(
            &|value| value["version"] = json!(2),
            "It gives version 2, and Priory reads version 1.",
        );

        for (value, said) in cases {
            assert_eq!(read_value(&value).unwrap_err(), said, "{value}");
        }
        let fraction = counted()
            .to_string()
            .replace("\"merged\":22", "\"merged\":21.5");
        assert!(
            read(fraction.as_bytes(), "acme/api")
                .unwrap_err()
                .starts_with("It printed no count")
        );
    }

    proptest! {
        #[test]
        fn any_output_reads_or_is_refused_without_a_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            let _ = read(&bytes, "acme/api");
        }

        #[test]
        fn a_mutated_count_reads_or_is_refused_without_a_panic(
            at in 0usize..2000,
            with in prop::sample::select(vec!["", "-1", "18446744073709551615", "\"x\"", "null", "{", "]", "1e3"]),
        ) {
            let text = counted().to_string();
            let at = at % (text.len() + 1);
            let at = (0..=at).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
            let mutated = format!("{}{with}{}", &text[..at], &text[at..]);
            let _ = read(mutated.as_bytes(), "acme/api");
        }
    }
}
