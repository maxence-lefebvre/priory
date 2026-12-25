//! The `curl` requests that post to a chat or write to an issue tracker.

/// `curl` or `wget` that posts to Slack's chat or a webhook, or sends Linear a mutation. A body read from a
/// file or stdin counts as a mutation, since the guard cannot read it.
pub(super) fn curl(words: &[String]) -> Option<&'static str> {
    let args = &words[1..];
    if args
        .iter()
        .any(|arg| arg.contains("hooks.slack.com") || arg.contains("slack.com/api/chat."))
    {
        return Some("slack-write");
    }
    if !args.iter().any(|arg| arg.contains("api.linear.app")) {
        return None;
    }
    const DATA: &[&str] = &[
        "-d",
        "--data",
        "--data-raw",
        "--data-binary",
        "--data-ascii",
        "--data-urlencode",
        "--json",
        "-F",
        "--form",
        "--post-data",
        "--body-data",
    ];
    let mut bodies: Vec<&str> = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if DATA.contains(&arg.as_str()) {
            bodies.extend(args.next().map(String::as_str));
        } else if let Some((option, body)) = arg.split_once('=')
            && DATA.contains(&option)
        {
            bodies.push(body);
        } else if (arg.starts_with("-d") || arg.starts_with("-F")) && arg.len() > 2 {
            bodies.push(&arg[2..]);
        }
    }
    bodies
        .iter()
        .any(|body| body.starts_with('@') || body.contains("mutation"))
        .then_some("linear-write")
}

#[cfg(test)]
mod tests {

    use crate::guard::tests::hit;

    #[test]
    fn curl_to_slack_chat_or_a_linear_mutation_writes() {
        assert_eq!(
            hit("curl -X POST https://slack.com/api/chat.postMessage -d text=hi").as_deref(),
            Some("slack-write")
        );
        assert_eq!(
            hit("curl https://slack.com/api/conversations.history"),
            None
        );
        assert_eq!(
            hit(r#"curl https://api.linear.app/graphql --json '{"query":"mutation { x }"}'"#)
                .as_deref(),
            Some("linear-write")
        );
        assert_eq!(
            hit(r#"curl https://api.linear.app/graphql -d '{"query":"{ viewer { id } }"}'"#),
            None
        );
        assert_eq!(
            hit("curl https://api.linear.app/graphql -d @body.json").as_deref(),
            Some("linear-write")
        );
    }
}
