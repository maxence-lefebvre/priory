//! The named links a result, a report or an ask carries to what an agent made for a person to
//! read, such as a Claude artifact (docs/reference/tools.md#links).

use crate::evidence::Secret;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most links one result, report or ask carries.
pub const MOST: usize = 10;
/// The longest title, in characters.
pub const TITLE: usize = 120;
/// The longest URL, in bytes.
pub const URL: usize = 2048;

/// A titled `https:` link to something a person reads outside Priory.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Link {
    /// One line, 1 to 120 characters, shown as text.
    pub title: String,
    /// An `https:` URL of at most 2,048 bytes, with no user name or password.
    pub url: String,
    /// artifact, image, doc or page. Without it, a claude.ai artifact address is artifact, and
    /// anything else is page.
    #[serde(default)]
    pub kind: Option<String>,
}

const KINDS: [&str; 4] = ["artifact", "image", "doc", "page"];

/// The links in `value`, a list of `{title, url, kind}` or null, each checked and given its kind,
/// or why one is refused, naming it by its place from 1.
pub fn check(value: &Value, secrets: &[Secret]) -> Result<Vec<Link>, String> {
    let items = match value {
        Value::Null => return Ok(Vec::new()),
        Value::Array(items) => items,
        _ => return Err("links must be a list of {title, url, kind}".to_owned()),
    };
    if items.len() > MOST {
        return Err(format!(
            "a list holds at most {MOST} links, not {}",
            items.len()
        ));
    }
    items
        .iter()
        .enumerate()
        .map(|(at, item)| {
            let link: Link = serde_json::from_value(item.clone())
                .map_err(|error| format!("link {}: {error}", at + 1))?;
            checked(link, secrets).map_err(|error| format!("link {}: {error}", at + 1))
        })
        .collect()
}

/// `link` with its kind, or why it is refused.
fn checked(mut link: Link, secrets: &[Secret]) -> Result<Link, String> {
    let count = link.title.chars().count();
    if link.title.trim().is_empty() {
        return Err("a title is needed".to_owned());
    }
    if link.title.chars().any(char::is_control) {
        return Err("a title is one line, with no control characters".to_owned());
    }
    if count > TITLE {
        return Err(format!(
            "a title is at most {TITLE} characters, not {count}"
        ));
    }
    if link.url.len() > URL {
        return Err(format!(
            "a URL is at most {URL} bytes, not {}",
            link.url.len()
        ));
    }
    host(&link.url)?;
    if let Some(kind) = &link.kind
        && !KINDS.contains(&kind.as_str())
    {
        return Err(format!("kind {kind:?} is not one of {}", KINDS.join(", ")));
    }
    if let Some(name) =
        crate::evidence::holds(&[link.title.as_bytes(), link.url.as_bytes()], secrets)
    {
        return Err(format!("it holds the value of the secret variable {name}"));
    }
    link.kind
        .get_or_insert_with(|| inferred(&link.url).to_owned());
    Ok(link)
}

/// The host of `url`, an absolute `https:` URL with a host and no user name or password, or why
/// it is refused.
pub fn host(url: &str) -> Result<&str, String> {
    let Some((scheme, rest)) = url.split_once(':') else {
        return Err("a URL needs a scheme, and only https: is allowed".to_owned());
    };
    if !scheme.eq_ignore_ascii_case("https") {
        let shown: String = scheme.chars().take(20).collect();
        return Err(format!(
            "only https: URLs are allowed, not {}:",
            shown.to_ascii_lowercase()
        ));
    }
    if url
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || "<>\"\\^`{|}".contains(c))
    {
        return Err("a URL has no spaces, control characters or <>\"\\^`{|}".to_owned());
    }
    let Some(rest) = rest.strip_prefix("//") else {
        return Err("an https: URL starts with https://".to_owned());
    };
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    if authority.contains('@') {
        return Err("a URL has no user name or password".to_owned());
    }
    let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
    if !port.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("a URL's port is a number".to_owned());
    }
    let named = !host.is_empty()
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte));
    if !named {
        return Err("a URL needs a host of letters, digits, dots and dashes".to_owned());
    }
    Ok(host)
}

/// Whether `url` is a Claude artifact's address: host claude.ai and a path under `/artifact/` or
/// `/code/artifact/`.
pub fn claude_artifact(url: &str) -> bool {
    let Ok(host) = host(url) else {
        return false;
    };
    let path = url
        .split_once("//")
        .map(|(_, rest)| &rest[rest.find('/').unwrap_or(rest.len())..])
        .unwrap_or_default();
    host.eq_ignore_ascii_case("claude.ai")
        && (path.starts_with("/artifact/") || path.starts_with("/code/artifact/"))
}

fn inferred(url: &str) -> &'static str {
    if claude_artifact(url) {
        "artifact"
    } else {
        "page"
    }
}

/// The link to the pull request `resource`, `github:owner/name#58`, or None for another resource.
pub(crate) fn pull_request(resource: &str) -> Option<Link> {
    let title = resource.strip_prefix("github:")?;
    let (repo, number) = title.rsplit_once('#')?;
    Some(Link {
        title: title.to_owned(),
        url: format!("https://github.com/{repo}/pull/{number}"),
        kind: Some("page".to_owned()),
    })
}

/// `links` as JSON to store, or None for none.
pub fn stored(links: &[Link]) -> Option<String> {
    (!links.is_empty()).then(|| serde_json::to_string(links).expect("links serialize"))
}

/// The links a stored column holds, or an empty list.
pub fn listed(stored: Option<String>) -> Value {
    stored
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| Value::Array(Vec::new()))
}

/// The `TITLE=URL` of a `--link` flag as a link, split at the first `=`.
pub fn flag(text: &str) -> Result<Value, String> {
    let (title, url) = text
        .split_once('=')
        .ok_or_else(|| format!("--link takes TITLE=URL, not {text:?}"))?;
    Ok(serde_json::json!({ "title": title, "url": url }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn one(url: &str) -> Result<Vec<Link>, String> {
        check(&json!([{ "title": "Review", "url": url }]), &[])
    }

    #[test]
    fn each_rule_refuses_its_link_and_names_it() {
        let refused = [
            (
                "javascript:alert(1)",
                "link 1: only https: URLs are allowed, not javascript:",
            ),
            (
                "data:text/html,x",
                "link 1: only https: URLs are allowed, not data:",
            ),
            (
                "http://example.com/",
                "link 1: only https: URLs are allowed, not http:",
            ),
            (
                "https://me:pw@example.com/",
                "link 1: a URL has no user name or password",
            ),
            (
                "https:example.com",
                "link 1: an https: URL starts with https://",
            ),
            (
                "https://",
                "link 1: a URL needs a host of letters, digits, dots and dashes",
            ),
            (
                "https://a b.com/",
                "link 1: a URL has no spaces, control characters or <>\"\\^`{|}",
            ),
        ];
        for (url, error) in refused {
            assert_eq!(one(url), Err(error.to_owned()), "{url}");
        }
        let long = format!("https://example.com/{}", "a".repeat(URL));
        assert_eq!(
            one(&long),
            Err(format!(
                "link 1: a URL is at most 2048 bytes, not {}",
                long.len()
            ))
        );
        let titled = |title: &str| check(&json!([{ "title": title, "url": "https://a.com" }]), &[]);
        assert_eq!(titled(" "), Err("link 1: a title is needed".to_owned()));
        assert_eq!(
            titled("a\nb"),
            Err("link 1: a title is one line, with no control characters".to_owned())
        );
        assert_eq!(
            titled(&"é".repeat(121)),
            Err("link 1: a title is at most 120 characters, not 121".to_owned())
        );
        assert!(titled(&"é".repeat(120)).is_ok());
        let kinded = check(
            &json!([{ "title": "a", "url": "https://a.com", "kind": "video" }]),
            &[],
        );
        assert_eq!(
            kinded,
            Err("link 1: kind \"video\" is not one of artifact, image, doc, page".to_owned())
        );
    }

    #[test]
    fn an_eleventh_link_is_refused() {
        let link = json!({ "title": "a", "url": "https://a.com" });
        assert_eq!(
            check(&json!(vec![link.clone(); 10]), &[]).map(|links| links.len()),
            Ok(10)
        );
        assert_eq!(
            check(&json!(vec![link; 11]), &[]),
            Err("a list holds at most 10 links, not 11".to_owned())
        );
    }

    #[test]
    fn a_secret_in_a_title_or_url_is_refused_by_its_variable() {
        let secrets = [Secret {
            name: "API_TOKEN".to_owned(),
            value: "s3cr3t".to_owned(),
        }];
        for link in [
            json!({ "title": "token s3cr3t", "url": "https://a.com" }),
            json!({ "title": "a", "url": "https://a.com/?t=s3cr3t" }),
        ] {
            assert_eq!(
                check(&json!([link]), &secrets),
                Err("link 1: it holds the value of the secret variable API_TOKEN".to_owned())
            );
        }
    }

    #[test]
    fn only_a_claude_artifact_path_is_an_artifact() {
        let kind = |url: &str| one(url).unwrap()[0].kind.clone().unwrap();
        assert_eq!(kind("https://claude.ai/artifact/abc"), "artifact");
        assert_eq!(kind("https://claude.ai/code/artifact/abc"), "artifact");
        assert_eq!(kind("https://claude.ai/chat/abc"), "page");
        assert_eq!(kind("https://claude.ai.example.com/artifact/abc"), "page");
        assert_eq!(kind("https://github.com/o/r/pull/1"), "page");
        let given = check(
            &json!([{ "title": "a", "url": "https://claude.ai/artifact/x", "kind": "doc" }]),
            &[],
        );
        assert_eq!(given.unwrap()[0].kind.as_deref(), Some("doc"));
    }

    #[test]
    fn a_link_flag_splits_at_the_first_equals_sign() {
        assert_eq!(
            flag("Review=https://a.com/?x=1"),
            Ok(json!({ "title": "Review", "url": "https://a.com/?x=1" }))
        );
        assert!(flag("Review").is_err());
    }

    fn mutated() -> impl Strategy<Value = String> {
        prop_oneof![
            any::<String>(),
            "https://[a-z.]{0,12}(:[0-9a-z]{0,5})?(/[^ ]{0,20})?",
            "[a-zA-Z]{0,10}:[\\PC]{0,40}",
            Just("https://claude.ai/artifact/x".to_owned()),
        ]
    }

    proptest! {
        #[test]
        fn random_and_mutated_links_are_kept_or_refused_without_panicking(
            title in any::<String>(),
            url in mutated(),
            kind in proptest::option::of(any::<String>()),
            extra in any::<bool>(),
        ) {
            let mut link = json!({ "title": title, "url": url, "kind": kind });
            if extra {
                link["more"] = json!(1);
            }
            if let Ok(links) = check(&json!([link]), &[]) {
                prop_assert!(host(&links[0].url).is_ok());
            }
            let _ = check(&json!(url), &[]);
        }
    }
}
