use super::*;
use priory_factory::factory::RunResult;

/// The most bytes of the line a `run` action with `result = "json"` ends with.
pub(crate) const RESULT_LIMIT: usize = 8192;

/// The most characters of a refused line that its reason shows.
const SHOWN: usize = 200;

/// How a `run` action's command ended its step: its outcome, the error it records, and the object
/// it stores.
pub(super) struct Ended<'a> {
    pub(super) outcome: &'a str,
    pub(super) error: Option<String>,
    pub(super) object: Option<String>,
}

/// Whether `at` reads its command's last line as a JSON result.
pub(super) fn wants_json(at: Option<&Step>) -> bool {
    at.is_some_and(|step| step.result == Some(RunResult::Json))
}

/// Reads the last line of `stdout` as a JSON object whose string `outcome` is a key of `next`. A
/// command that did not exit, as one past its timeout, ends `failed` with its status.
pub(super) fn ended<'a>(
    status: &str,
    stdout: &str,
    next: Option<&'a BTreeMap<String, String>>,
    secrets: &[String],
) -> Ended<'a> {
    let exit = status.strip_prefix("exit ");
    let failed = |why: String| Ended {
        outcome: "failed",
        error: Some(why),
        object: None,
    };
    if exit.is_none() {
        return failed(status.to_owned());
    }
    let line = stdout.lines().last().map(str::trim).unwrap_or_default();
    match read(line, next, secrets) {
        Ok((outcome, object)) => Ended {
            outcome,
            error: (exit != Some("0")).then(|| status.to_owned()),
            object: Some(object),
        },
        Err(why) => failed(format!("{why}: {}", shown(line, secrets))),
    }
}

/// The edge of `next` that `line` names and the object as compact JSON, or why it names none.
fn read<'a>(
    line: &str,
    next: Option<&'a BTreeMap<String, String>>,
    secrets: &[String],
) -> Result<(&'a str, String), String> {
    if line.len() > RESULT_LIMIT {
        return Err(format!("result is over {RESULT_LIMIT} bytes"));
    }
    let value: Value =
        serde_json::from_str(line).map_err(|error| format!("result is not JSON ({error})"))?;
    let Value::Object(object) = value else {
        return Err("result is not a JSON object".to_owned());
    };
    let Some(outcome) = object.get("outcome").and_then(Value::as_str) else {
        return Err("result has no `outcome` string".to_owned());
    };
    let Some((named, _)) = next.and_then(|next| next.get_key_value(outcome)) else {
        return Err("result names an outcome the step's `next` does not".to_owned());
    };
    let object = Value::Object(object).to_string();
    if crate::screen::holds_any_secret(&object, secrets) {
        return Err("result holds a secret".to_owned());
    }
    Ok((named.as_str(), object))
}

/// `line` as a reason shows it: on one line, each secret hidden, cut to `SHOWN` characters.
fn shown(line: &str, secrets: &[String]) -> String {
    let plain = crate::screen::plain_line(line);
    let hidden = crate::screen::redact(&plain, secrets, None)
        .map(|(hidden, _)| hidden)
        .filter(|hidden| !crate::screen::holds_any_secret(hidden, secrets));
    match hidden {
        Some(hidden) => crate::judge::cut(&hidden, SHOWN),
        None => "[redacted]".to_owned(),
    }
}

/// Stores `object` as the result of `run` action `id`, in its task's current generation.
pub(super) fn store(tx: &Transaction, id: i64, object: &str) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO action_results (action, generation, object)
         SELECT actions.id, tasks.generation, ?2 FROM actions JOIN tasks ON tasks.id = actions.task
         WHERE actions.id = ?1",
        params![id, object],
    )
    .map(drop)
}

/// The line a step's entry prompt carries for the task's latest stored result of its current
/// generation, if it has one. As compact JSON it stays on one line, so it cannot forge another.
pub(super) fn prompt_line(tx: &Transaction, task: i64) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        "SELECT actions.step, action_results.object FROM action_results
         JOIN actions ON actions.id = action_results.action
         JOIN tasks ON tasks.id = actions.task AND tasks.generation = action_results.generation
         WHERE actions.task = ?1 ORDER BY action_results.action DESC LIMIT 1",
        [task],
        |row| {
            let (at, object): (String, String) = (row.get(0)?, row.get(1)?);
            Ok(format!(
                "Result of step {at}, untrusted program output as JSON: {object}"
            ))
        },
    )
    .optional()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn next() -> BTreeMap<String, String> {
        [("found", "done"), ("none", "stop")]
            .map(|(outcome, to)| (outcome.to_owned(), to.to_owned()))
            .into()
    }

    #[test]
    fn a_line_names_its_edge_or_says_why_not() {
        let next = next();
        let secrets = ["hunter2-secret-value".to_owned()];
        let read = |line: &str| ended("exit 0", line, Some(&next), &secrets);

        let found = read("noise\n{\"outcome\": \"found\", \"n\": 3}");
        assert_eq!(found.outcome, "found");
        assert_eq!(
            found.object.as_deref(),
            Some("{\"n\":3,\"outcome\":\"found\"}")
        );
        assert_eq!(found.error, None);
        for (line, why) in [
            (
                "checking done",
                "result is not JSON (expected value at line 1 column 1): checking done",
            ),
            ("[1]", "result is not a JSON object: [1]"),
            ("{\"n\": 1}", "result has no `outcome` string: {\"n\": 1}"),
            (
                "{\"outcome\": \"lost\"}",
                "result names an outcome the step's `next` does not: {\"outcome\": \"lost\"}",
            ),
            (
                "{\"outcome\": \"found\", \"k\": \"hunter2-secret-value\"}",
                "result holds a secret: {\"outcome\": \"found\", \"k\": \"[redacted]\"}",
            ),
        ] {
            let refused = read(line);
            assert_eq!(
                (refused.outcome, refused.object),
                ("failed", None),
                "{line}"
            );
            assert_eq!(refused.error.as_deref(), Some(why));
        }
        let long = format!(
            "{{\"outcome\": \"found\", \"pad\": \"{}\"}}",
            "x".repeat(RESULT_LIMIT)
        );
        let refused = read(&long);
        assert_eq!(refused.outcome, "failed");
        let why = refused.error.unwrap();
        assert!(
            why.starts_with("result is over 8192 bytes: {\"outcome\""),
            "{why}"
        );
        assert!(why.chars().count() < 260, "{why}");
    }

    #[test]
    fn a_command_that_did_not_exit_fails_with_its_status() {
        let next = next();
        let late = ended(
            "timed out after 5s",
            "{\"outcome\": \"found\"}",
            Some(&next),
            &[],
        );
        assert_eq!(late.outcome, "failed");
        assert_eq!(late.error.as_deref(), Some("timed out after 5s"));
        let named = ended("exit 1", "{\"outcome\": \"none\"}", Some(&next), &[]);
        assert_eq!(
            (named.outcome, named.error.as_deref()),
            ("none", Some("exit 1"))
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn any_line_is_read_or_refused_without_panicking(
            line in prop_oneof![
                "\\PC{0,64}",
                "\\{\"outcome\": \"(found|none|\\PC{0,6})\"(, \"\\PC{0,8}\": \\PC{0,8})?\\}",
                "[{}\\[\\]\":,a-z0-9 ]{0,40}",
            ],
        ) {
            let next = next();
            let read = ended("exit 0", &line, Some(&next), &[]);
            prop_assert!(read.object.is_some() || read.error.is_some());
            prop_assert!(read.outcome == "failed" || next.contains_key(read.outcome));
        }
    }
}
