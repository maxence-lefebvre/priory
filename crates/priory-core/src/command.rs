//! The command an agent's ask carries, which a person's answer runs at most once (R6.8).

use priory_factory::factory::{EVENT_FIELDS, Factory, placeholders};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A command as the `ask` tool stores it: its target resolved to a folder when it was asked, so a
/// later factory change never moves it.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Command {
    pub argv: Vec<String>,
    pub target: String,
    pub dir: PathBuf,
    pub runs: Vec<String>,
    /// How long it may run, in seconds, when its step sets a `timeout`; else `command_timeout`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u64>,
}

/// The `command` field as an agent sends it.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    argv: Vec<String>,
    target: Option<String>,
    runs: Option<Vec<String>>,
}

pub(crate) const WORKTREE: &str = "worktree";

/// The command of an ask with `options` and `recommendation`, from a task with `worktree`, or why
/// the tool refuses it.
pub(crate) fn parse(
    value: &Value,
    options: &[&str],
    recommendation: &str,
    worktree: Option<&str>,
    factory: &Factory,
) -> Result<Command, String> {
    let asked: Asked = serde_json::from_value(value.clone()).map_err(|error| {
        format!("command must be an object with argv, and optionally target and runs: {error}")
    })?;
    if asked.argv.first().is_none_or(String::is_empty) {
        return Err("command argv must start with a program".to_owned());
    }
    let target = asked.target.unwrap_or_else(|| WORKTREE.to_owned());
    let dir = match (target.as_str(), worktree) {
        (WORKTREE, Some(worktree)) => PathBuf::from(worktree),
        (WORKTREE, None) => return Err("command target worktree: this task has no worktree".into()),
        (name, _) => factory.target(name).ok_or_else(|| {
            format!(
                "command target {name:?} is not allowed: use {WORKTREE} or a name in [asks.targets]: {}",
                factory.targets().join(", ")
            )
        })?,
    };
    let runs = match asked.runs {
        Some(runs) => runs,
        None if options.contains(&recommendation) => vec![recommendation.to_owned()],
        None => {
            return Err(format!(
                "command needs runs: the recommendation {recommendation:?} is not one of the options"
            ));
        }
    };
    if let Some(run) = runs.iter().find(|run| !options.contains(&run.as_str())) {
        return Err(format!(
            "command runs {run:?}, which is not one of the options"
        ));
    }
    let dir = std::path::absolute(dir).map_err(|error| format!("command target: {error}"))?;
    Ok(Command {
        argv: asked.argv,
        target,
        dir,
        runs,
        timeout: None,
    })
}

/// The value of each event field that `texts` name, from the task's source event `data`, or why
/// the task cannot take them. A command runs with the person's sign-in, so `{head_sha}` takes only
/// a head the event says is in the event's own repository: never a fork's, nor an unknown one's.
pub(crate) fn event_values(
    texts: &[&str],
    data: Option<&Value>,
) -> Result<BTreeMap<&'static str, String>, String> {
    let mut values = BTreeMap::new();
    let named: Vec<&'static str> = EVENT_FIELDS
        .into_iter()
        .filter(|field| texts.iter().any(|text| placeholders(text).contains(field)))
        .collect();
    if named.is_empty() {
        return Ok(values);
    }
    let Some(data) = data else {
        return Err(format!(
            "the task has no source event, so nothing fills {{{}}}",
            named[0]
        ));
    };
    if named.contains(&"head_sha") {
        let number = data["pull_request"].as_u64().map_or_else(
            || "the pull request".to_owned(),
            |n| format!("pull request {n}"),
        );
        match (
            data.get("head_repo").and_then(Value::as_str),
            data["repo"].as_str(),
        ) {
            (Some(head), Some(repo)) if head == repo => {}
            (Some(head), _) => {
                return Err(format!(
                    "{number}'s head is in {head}, a fork: a command never runs a fork's commit"
                ));
            }
            (None, _) => {
                return Err(format!(
                    "the event names no head repository for {number}, so its head may be a fork's: a command never runs it"
                ));
            }
        }
    }
    for field in named {
        let value = match &data[field] {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            _ => return Err(format!("the task's event names no {field}")),
        };
        if !fits(field, &value) {
            return Err(format!(
                "the task's event has {field} {value:?}, which a command cannot take"
            ));
        }
        values.insert(field, value);
    }
    Ok(values)
}

/// Whether `value` has the shape of the event field `field`, so it can never pass for an option.
fn fits(field: &str, value: &str) -> bool {
    let word = |part: &str| {
        !part.is_empty()
            && !part.starts_with(['-', '.'])
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    match field {
        "repo" => value
            .split_once('/')
            .is_some_and(|(owner, name)| word(owner) && word(name)),
        "pull_request" => value.parse::<u64>().is_ok(),
        "head_sha" => {
            [40, 64].contains(&value.len()) && value.bytes().all(|b| b.is_ascii_hexdigit())
        }
        _ => {
            !value.starts_with('-')
                && !value.is_empty()
                && value.bytes().all(|b| b.is_ascii_graphic())
        }
    }
}

/// `text` with each `{field}` that `values` holds replaced by its value.
pub(crate) fn filled(text: &str, values: &BTreeMap<&'static str, String>) -> String {
    values.iter().fold(text.to_owned(), |text, (field, value)| {
        text.replace(&format!("{{{field}}}"), value)
    })
}

impl Command {
    /// The argv as a JSON array, which shows every word, space and quote as it is.
    pub fn shown(&self) -> String {
        serde_json::to_string(&self.argv).expect("argv serializes")
    }

    /// The program to exec: a path with a slash resolved against the target folder, a bare name
    /// left for `PATH`.
    pub fn program(&self) -> String {
        let program = &self.argv[0];
        match program.contains('/') {
            true => self.dir.join(program).to_string_lossy().into_owned(),
            false => program.clone(),
        }
    }

    /// The `priory` this command runs, as an absolute path, when its target is the worktree, its
    /// program is a bare `priory` that the daemon's own `PATH` finds outside the worktree, its
    /// verb is a person's verb that [`rights`] keeps, and none of its arguments names a path that
    /// exists from the target folder. It then keeps the person's rights, since it acts on Priory's
    /// own state as the person approved.
    pub fn persons_priory(&self) -> Option<PathBuf> {
        let (program, words) = self.argv.split_first()?;
        if self.target != WORKTREE || program != "priory" {
            return None;
        }
        if rights(words) != Some(true)
            || names_a_path(&self.dir, &words[1..])
            || !priory_factory::guard::person_verb(words)
        {
            return None;
        }
        on_path(&std::env::var_os("PATH")?, "priory").filter(|found| !inside(found, &self.dir))
    }
}

/// The person's verbs that keep the person's rights in an answer's command in the worktree, each
/// with the flags that lose them: they act on Priory's own state and read or start no file the
/// caller names.
pub const KEEPS_RIGHTS: &[(&[&str], &[&str])] = &[
    (&["ack"], &[]),
    // `--run` starts another ask's command.
    (&["answer"], &["--run"]),
    (&["autopilot"], &[]),
    (&["batch", "edit"], &[]),
    (&["cancel"], &[]),
    (&["dismiss"], &[]),
    (&["fresh"], &[]),
    (&["give"], &[]),
    (&["handover"], &[]),
    (&["hold"], &[]),
    (&["label"], &[]),
    (&["memories", "accept"], &[]),
    (&["memories", "drop"], &[]),
    (&["move"], &[]),
    (&["overturn"], &[]),
    (&["patterns", "close"], &[]),
    (&["patterns", "dismiss"], &[]),
    (&["pause"], &[]),
    (&["quiet"], &[]),
    (&["release"], &[]),
    (&["report", "pick"], &[]),
    (&["report", "reopen"], &[]),
    (&["report", "resolve"], &[]),
    (&["resume"], &[]),
    (&["revive"], &[]),
    (&["runbook", "close"], &[]),
    (&["runbook", "new"], &[]),
    (&["say"], &[]),
    (&["seen"], &[]),
    (&["snooze"], &[]),
    (&["subscribe"], &[]),
    (&["todo", "add"], &[]),
    (&["todo", "done"], &[]),
    (&["unpause"], &[]),
    (&["unsay"], &[]),
    (&["unsubscribe"], &[]),
];

/// The person's verbs that lose the person's rights in an answer's command in the worktree, as
/// every verb in neither list does: they read, write or start a file or folder, or start a
/// program, or they serve or decide for a person's own session.
pub const LOSES_RIGHTS: &[&[&str]] = &[
    &["accounts", "add"],
    &["attach"],
    &["bench"],
    &["check"],
    &["claim"],
    &["count"],
    &["deliver"],
    &["eval"],
    &["hook"],
    &["improve"],
    &["journal"],
    &["log"],
    &["mcp"],
    &["patterns", "capture"],
    &["preview"],
    &["score"],
    &["upgrade"],
];

/// Whether `words`, the arguments after `priory`, keep the person's rights in an answer's
/// command: `None` for a verb in neither [`KEEPS_RIGHTS`] nor [`LOSES_RIGHTS`].
pub fn rights(words: &[String]) -> Option<bool> {
    let starts = |verb: &[&str]| {
        words.len() >= verb.len() && verb.iter().zip(words).all(|(verb, word)| verb == word)
    };
    let flagged = |flags: &[&str]| {
        words.iter().any(|word| {
            flags.iter().any(|flag| {
                word == flag
                    || word
                        .strip_prefix(flag)
                        .is_some_and(|rest| rest.starts_with('='))
            })
        })
    };
    if let Some((_, loses)) = KEEPS_RIGHTS.iter().find(|(verb, _)| starts(verb)) {
        return Some(!flagged(loses));
    }
    LOSES_RIGHTS
        .iter()
        .any(|verb| starts(verb))
        .then_some(false)
}

/// Whether an argument of `args`, or the value of a `--flag=value`, names a path that exists from
/// `dir`, such as a factory folder the agent wrote.
fn names_a_path(dir: &std::path::Path, args: &[String]) -> bool {
    args.iter()
        .flat_map(|arg| {
            let value = arg.strip_prefix("--").and_then(|flag| flag.split_once('='));
            std::iter::once(arg.as_str()).chain(value.map(|(_, value)| value))
        })
        .any(|arg| dir.join(arg).symlink_metadata().is_ok())
}

/// The first file `name` in an absolute folder of `path` that may run.
fn on_path(path: &std::ffi::OsStr, name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|file| {
            std::fs::metadata(file)
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
}

/// Whether `file`, through any link, lies in `dir`.
fn inside(file: &std::path::Path, dir: &std::path::Path) -> bool {
    let real = |path: &std::path::Path| std::fs::canonicalize(path).unwrap_or(path.to_path_buf());
    file.starts_with(dir) || real(file).starts_with(real(dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    const TEXTS: [&str; 2] = [
        "Compare {pull_request} at {head_sha}?",
        "--base={base_branch} --post {repo}#{pull_request}",
    ];

    #[test]
    fn a_head_in_the_events_own_repository_fills_every_field() {
        let head = "4c1e2b7f0a9b8c7d6e5f4a3b2c1d0e9f8a7b6c5d";
        let data = json!({ "repo": "owner/factory", "head_repo": "owner/factory",
            "pull_request": 12, "head_sha": head, "base_branch": "main" });

        let values = event_values(&TEXTS, Some(&data)).unwrap();

        assert_eq!(filled(TEXTS[0], &values), format!("Compare 12 at {head}?"));
        assert_eq!(
            filled(TEXTS[1], &values),
            "--base=main --post owner/factory#12"
        );
    }

    #[test]
    fn a_value_that_could_pass_for_an_option_is_refused() {
        let data = json!({ "repo": "owner/factory", "pull_request": 12,
            "base_branch": "--upload-pack=touch" });

        assert_eq!(
            event_values(&TEXTS[1..], Some(&data)),
            Err("the task's event has base_branch \"--upload-pack=touch\", which a command cannot take".to_owned())
        );
    }

    fn words(line: &str) -> Vec<String> {
        line.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn a_persons_verb_keeps_its_rights_only_from_the_kept_list_and_without_a_losing_flag() {
        for (line, kept) in [
            ("cancel 7", Some(true)),
            ("report pick 3 a --expected 1", Some(true)),
            ("answer 4 yes --revision 2", Some(true)),
            ("answer --run 4 yes", Some(false)),
            ("answer --run=yes 4 yes", Some(false)),
            ("patterns capture 3 --into out", Some(false)),
            ("score --calibrate judge", Some(false)),
            ("report", None),
            ("--version", None),
        ] {
            assert_eq!(rights(&words(line)), kept, "{line}");
        }
    }

    #[test]
    fn an_argument_naming_a_path_from_the_folder_loses_the_persons_rights() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));

        for (args, named) in [
            ("src KEY", true),
            ("--at=src KEY", true),
            ("7 hello", false),
        ] {
            assert_eq!(names_a_path(dir, &words(args)), named, "{args}");
        }
    }

    proptest! {
        #[test]
        fn event_values_never_panic_on_any_event(
            fields in prop::collection::vec(
                (prop::sample::select(vec!["repo", "head_repo", "pull_request", "head_sha", "base_branch"]),
                 prop_oneof![".{0,48}".prop_map(Value::from), any::<i64>().prop_map(Value::from), Just(Value::Null)]),
                0..6),
            text in ".{0,40}",
        ) {
            let data: serde_json::Map<String, Value> =
                fields.into_iter().map(|(name, value)| (name.to_owned(), value)).collect();
            let data = Value::Object(data);
            let texts = [text.as_str(), TEXTS[0], TEXTS[1]];
            if let Ok(values) = event_values(&texts, Some(&data)) {
                for value in values.values() {
                    prop_assert!(!value.starts_with('-'));
                }
            }
        }
    }
}
