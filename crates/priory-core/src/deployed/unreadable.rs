//! An environment the intake cannot read: why, whether a new hold may wait on it, and the one ask
//! that every hold on it shares.

use super::{ASK_UNREADABLE_MINUTES, NOW, READ, UNREADABLE, UNREADABLE_HOURS, UNSEEN};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::Value;

/// The start of the name of the ask an unreadable environment raises.
const NAME: &str = "deploy-unreadable-";
/// The environment names a message lists.
const NAMED: usize = 20;
/// The `wait on <environment>` options an ask offers.
const OFFERED: usize = 5;
/// The holds an ask's question names.
const LISTED: usize = 10;

/// What the intake last said of an environment it cannot read.
pub(super) struct Outage {
    pub(super) error: String,
    cause: Option<String>,
    permission: Option<String>,
    since: String,
    environments: Option<Environments>,
}

/// A repository's environments, as an intake event lists them.
struct Environments {
    names: Vec<String>,
    total: u64,
}

impl Environments {
    fn of(data: &Value) -> Option<Environments> {
        let names = data["environments"].as_array()?;
        Some(Environments {
            names: names
                .iter()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect(),
            total: data["environment_count"].as_u64()?,
        })
    }

    /// Whether the list names every environment, so a name it lacks does not exist.
    fn complete(&self) -> bool {
        !self.names.is_empty() && self.total <= self.names.len() as u64
    }

    fn has(&self, environment: &str) -> bool {
        self.names
            .iter()
            .any(|name| name.eq_ignore_ascii_case(environment))
    }

    /// `a, b and 3 more`.
    fn listed(&self) -> String {
        let shown = self.names[..self.names.len().min(NAMED)].join(", ");
        match self
            .total
            .saturating_sub(self.names.len().min(NAMED) as u64)
        {
            0 => shown,
            more => format!("{shown} and {more} more"),
        }
    }
}

/// What the intake last said of `environment` of `repo`, when it said it could not read it less
/// than `UNREADABLE_HOURS` ago and no `read` event since says it read it again. A status event does
/// not: it may be an old one, published after the outage.
pub(super) fn outage(
    tx: &Transaction,
    repo: &str,
    environment: &str,
) -> rusqlite::Result<Option<Outage>> {
    let data: Option<String> = tx
        .query_row(
            &format!(
                "SELECT data FROM inbox AS failed
                 WHERE type = ?1 AND json_extract(data, '$.repo') = ?3
                 AND json_extract(data, '$.environment') = ?4
                 AND julianday('now') - julianday(json_extract(data, '$.time')) < {UNREADABLE_HOURS} / 24.0
                 AND NOT EXISTS (SELECT 1 FROM inbox AS read WHERE read.seq > failed.seq
                   AND read.type = ?2 AND json_extract(read.data, '$.repo') = ?3
                   AND json_extract(read.data, '$.environment') = ?4)
                 ORDER BY seq DESC LIMIT 1"
            ),
            params![UNREADABLE, READ, repo, environment],
            |row| row.get(0),
        )
        .optional()?;
    let Some(data) = data.and_then(|data| serde_json::from_str::<Value>(&data).ok()) else {
        return Ok(None);
    };
    let text = |field: &str| data[field].as_str().map(str::to_owned);
    let Some(error) = text("error") else {
        return Ok(None);
    };
    Ok(Some(Outage {
        error,
        cause: text("cause"),
        permission: text("permission"),
        since: text("since").or_else(|| text("time")).unwrap_or_default(),
        environments: Environments::of(&data),
    }))
}

/// Why a new hold may not wait on `environment` of `repo`: the intake said the repository has no
/// environment of that name, or its newest full list of them lacks it. Any other cause lets the
/// hold wait, and its reason says why.
pub(super) fn refused(
    tx: &Transaction,
    repo: &str,
    environment: &str,
) -> rusqlite::Result<Option<String>> {
    let missing = |environments: Option<&Environments>| {
        let named = match environments.filter(|known| !known.names.is_empty()) {
            Some(known) => format!(": wait on one of {}", known.listed()),
            None => String::new(),
        };
        format!("{repo} has no environment {environment}{named}")
    };
    if let Some(outage) = outage(tx, repo, environment)?
        && outage.cause.as_deref() == Some("environment")
    {
        return Ok(Some(missing(outage.environments.as_ref())));
    }
    let newest: Option<String> = tx
        .query_row(
            &format!(
                "SELECT data FROM inbox WHERE type IN (?1, ?2) AND json_extract(data, '$.repo') = ?3
                 AND json_type(data, '$.environments') = 'array'
                 AND julianday('now') - julianday(json_extract(data, '$.time')) < {UNREADABLE_HOURS} / 24.0
                 ORDER BY seq DESC LIMIT 1"
            ),
            params![UNREADABLE, READ, repo],
            |row| row.get(0),
        )
        .optional()?;
    let known = newest
        .and_then(|data| serde_json::from_str::<Value>(&data).ok())
        .and_then(|data| Environments::of(&data))
        .filter(|known| known.complete() && !known.has(environment));
    Ok(known.map(|known| missing(Some(&known))))
}

/// Asks a person once about each environment that stayed unreadable for `ASK_UNREADABLE_MINUTES`
/// since its outage began, whether or not its commits were ever seen live. Every open hold on it
/// shares the one ask. A hold that joins or leaves rewrites its question and raises its revision,
/// so an answer to the old text is refused. A hold whose ask closed without an answer for it, as
/// when the ask's task ended, is asked about again.
pub(super) fn ask(tx: &Transaction) -> rusqlite::Result<()> {
    let causes: Vec<(String, String)> = tx
        .prepare(
            "SELECT DISTINCT d.repo, d.environment FROM holds JOIN deploy_holds AS d ON d.hold = holds.id
             JOIN tasks ON tasks.id = holds.task
             WHERE holds.released IS NULL AND holds.met IS NULL
             AND tasks.state = 'held' AND d.unreadable IS NOT NULL
             ORDER BY d.repo, d.environment",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (repo, environment) in causes {
        tx.execute(
            "UPDATE holds SET ask = NULL WHERE id IN (SELECT holds.id FROM deploy_holds AS d
               JOIN holds ON holds.id = d.hold JOIN asks ON asks.id = holds.ask
               WHERE d.repo = ?1 AND d.environment = ?2 AND holds.released IS NULL
               AND holds.met IS NULL AND substr(asks.name, 1, length(?3)) = ?3
               AND (asks.answer IS NOT NULL OR asks.withdrawn IS NOT NULL))",
            params![repo, environment, NAME],
        )?;
        let Some(outage) = outage(tx, &repo, &environment)? else {
            continue;
        };
        let long: bool = tx.query_row(
            &format!(
                "SELECT coalesce(julianday('now') - julianday(?1) >= {ASK_UNREADABLE_MINUTES} / 1440.0, 0)"
            ),
            [&outage.since],
            |row| row.get(0),
        )?;
        if !long {
            continue;
        }
        let open: Option<(i64, String, String, i64)> = tx
            .query_row(
                "SELECT asks.id, asks.question, asks.options, asks.task FROM asks
                 JOIN holds ON holds.ask = asks.id JOIN deploy_holds AS d ON d.hold = holds.id
                 WHERE d.repo = ?1 AND d.environment = ?2 AND substr(asks.name, 1, length(?3)) = ?3
                 AND asks.answer IS NULL AND asks.withdrawn IS NULL AND holds.released IS NULL
                 LIMIT 1",
                params![repo, environment, NAME],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let waiting = waiting(tx, &repo, &environment, open.as_ref().map(|open| open.0))?;
        let Some(first) = waiting.first() else {
            continue;
        };
        let question = question(&repo, &environment, &outage, &waiting);
        let options =
            serde_json::to_string(&options(&environment, &outage)).expect("options serialize");
        let ask = match open {
            None => {
                tx.execute(
                    "INSERT INTO asks (task, step, kind, question, options, name, rationale)
                     SELECT id, step, 'agent', ?2, ?3, ?4, ?5 FROM tasks WHERE id = ?1",
                    params![
                        first.task,
                        question,
                        options,
                        format!("{NAME}{}-{}", first.task, first.hold),
                        "Priory cannot read whether the change is live, so it cannot tell which option is safe"
                    ],
                )?;
                tx.last_insert_rowid()
            }
            Some((ask, asked, offered, owner)) => {
                if asked != question || offered != options {
                    tx.execute(
                        "UPDATE asks SET revision = revision + 1, question = ?2, options = ?3
                         WHERE id = ?1",
                        params![ask, question, options],
                    )?;
                }
                if !waiting.iter().any(|one| one.task == owner) {
                    tx.execute(
                        "UPDATE asks SET task = ?2, step = (SELECT step FROM tasks WHERE id = ?2)
                         WHERE id = ?1",
                        params![ask, first.task],
                    )?;
                }
                ask
            }
        };
        for one in &waiting {
            tx.execute(
                "UPDATE holds SET ask = ?2 WHERE id = ?1 AND ask IS NULL",
                params![one.hold, ask],
            )?;
        }
    }
    Ok(())
}

/// Detaches the hold `hold`, which is met or whose task ends, from the ask it shares with the open
/// holds of other tasks, so that ask stays open for them. It moves the ask to one of their tasks
/// when it was its task's. The next pass rewrites the question without it.
pub(crate) fn leave(tx: &Transaction, hold: i64) -> rusqlite::Result<()> {
    let shared: Option<(i64, i64, i64)> = tx
        .query_row(
            "SELECT asks.id, asks.task, holds.task FROM holds JOIN asks ON asks.id = holds.ask
             WHERE holds.id = ?1 AND substr(asks.name, 1, length(?2)) = ?2
             AND asks.answer IS NULL AND asks.withdrawn IS NULL",
            params![hold, NAME],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((ask, owner, task)) = shared else {
        return Ok(());
    };
    let other: Option<i64> = tx
        .query_row(
            "SELECT task FROM holds WHERE ask = ?1 AND task != ?2 AND released IS NULL
             AND met IS NULL ORDER BY id LIMIT 1",
            params![ask, task],
            |row| row.get(0),
        )
        .optional()?;
    let Some(other) = other else {
        return Ok(());
    };
    tx.execute("UPDATE holds SET ask = NULL WHERE id = ?1", [hold])?;
    if owner == task {
        tx.execute(
            "UPDATE asks SET task = ?2, step = (SELECT step FROM tasks WHERE id = ?2) WHERE id = ?1",
            params![ask, other],
        )?;
    }
    Ok(())
}

/// An open hold on an unreadable environment, with no ask yet or with the open ask `ask`.
struct Waiting {
    hold: i64,
    task: i64,
    what: String,
    deployed: Option<String>,
}

fn waiting(
    tx: &Transaction,
    repo: &str,
    environment: &str,
    ask: Option<i64>,
) -> rusqlite::Result<Vec<Waiting>> {
    tx.prepare(
        "SELECT holds.id, holds.task, d.sha, d.pull_request, d.deployed
         FROM holds JOIN deploy_holds AS d ON d.hold = holds.id JOIN tasks ON tasks.id = holds.task
         WHERE d.repo = ?1 AND d.environment = ?2 AND d.unreadable IS NOT NULL
         AND holds.released IS NULL AND holds.met IS NULL AND (holds.ask IS NULL OR holds.ask = ?3)
         AND tasks.state = 'held' ORDER BY holds.id",
    )?
    .query_map(params![repo, environment, ask], |row| {
        let what = match row.get::<_, Option<String>>(2)? {
            Some(sha) => format!("commit {repo} {}", super::short(&sha)),
            None => format!(
                "the merge commit of {repo}#{}",
                row.get::<_, Option<i64>>(3)?.unwrap_or_default()
            ),
        };
        Ok(Waiting {
            hold: row.get(0)?,
            task: row.get(1)?,
            what,
            deployed: row.get(4)?,
        })
    })?
    .collect()
}

/// The question: the cause, its fix, the tasks that wait, and what the answer does.
fn question(repo: &str, environment: &str, outage: &Outage, waiting: &[Waiting]) -> String {
    let since = super::seconds(&outage.since);
    let error = &outage.error;
    let cause = match (outage.cause.as_deref(), &outage.environments) {
        (Some("permission"), _) => {
            let permission = outage.permission.as_deref().unwrap_or("Deployments: read");
            format!(
                "its token lacks {permission} ({error}). Grant {permission} to the GitHub App or fine-grained token of {owner}, then make a new installation token: one made before the grant keeps its old permissions",
                owner = repo.split('/').next().unwrap_or(repo)
            )
        }
        (Some("repository"), _) => format!(
            "GitHub does not show the repository to its token ({error}). Check the repository's name, and that the token's repository access includes it"
        ),
        (Some("token"), _) => format!(
            "GitHub refuses its token ({error}). Make a new token, and check the variable or file that [intake] github_tokens names"
        ),
        (Some("environment"), Some(known)) if !known.names.is_empty() => format!(
            "{repo} has no environment {environment}. Its environments are {}: answer wait on one of them to move the holds there",
            known.listed()
        ),
        (Some("environment"), _) => format!(
            "{repo} has no environment {environment}. Check its name in the repository's settings"
        ),
        _ => error.clone(),
    };
    let mut tasks: Vec<String> = waiting
        .iter()
        .take(LISTED)
        .map(|one| match &one.deployed {
            Some(at) => format!(
                "task {} waits on {}, which was deployed to {environment} at {}, {UNSEEN}",
                one.task,
                one.what,
                super::seconds(at)
            ),
            None => format!("task {} waits on {}", one.task, one.what),
        })
        .collect();
    if waiting.len() > LISTED {
        tasks.push(format!(
            "{} more tasks wait on it too, and the answer acts on them as well",
            waiting.len() - LISTED
        ));
    }
    let choice = match waiting.len() {
        1 => "Release the task, or drop it?",
        _ => "Release them, or drop them?",
    };
    format!(
        "The intake cannot read deployments of {environment} in {repo} since {since}: {cause}. {}. They keep waiting and go on by themselves once a read works. {choice}",
        capitalized(&tasks.join("; "))
    )
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// `release`, `drop`, and for a wrong name `wait on` a few of the real environments.
fn options(environment: &str, outage: &Outage) -> Vec<String> {
    let mut options = vec!["release".to_owned(), "drop".to_owned()];
    if outage.cause.as_deref() == Some("environment")
        && let Some(known) = &outage.environments
    {
        options.extend(
            known
                .names
                .iter()
                .filter(|name| !name.eq_ignore_ascii_case(environment))
                .take(OFFERED)
                .map(|name| format!("wait on {name}")),
        );
    }
    options
}

/// Withdraws the ask that `hold` shares with the other holds on its environment once a read
/// works, and frees every hold on it, so each goes on by itself.
pub(super) fn recovered(tx: &Transaction, hold: i64) -> rusqlite::Result<()> {
    let ask: Option<i64> = tx
        .query_row(
            "SELECT asks.id FROM holds JOIN asks ON asks.id = holds.ask
             WHERE holds.id = ?1 AND substr(asks.name, 1, length(?2)) = ?2",
            params![hold, NAME],
            |row| row.get(0),
        )
        .optional()?;
    let Some(ask) = ask else {
        return Ok(());
    };
    tx.execute(
        &format!(
            "UPDATE asks SET withdrawn = 1, withdrawn_reason = 'moved-on', withdrawn_at = {NOW}
             WHERE id = ?1 AND answer IS NULL AND withdrawn IS NULL"
        ),
        [ask],
    )?;
    tx.execute(
        "UPDATE holds SET ask = NULL WHERE ask = ?1 AND released IS NULL",
        [ask],
    )
    .map(drop)
}

/// Applies a person's answer to the ask an unreadable environment raised to every open hold that
/// shares it, and says whether `hold`'s ask was one. `wait on <environment>` moves each hold there.
pub(crate) fn answered(tx: &Transaction, hold: i64, answer: &str) -> rusqlite::Result<bool> {
    let ask: Option<i64> = tx
        .query_row(
            "SELECT asks.id FROM holds JOIN asks ON asks.id = holds.ask
             WHERE holds.id = ?1 AND substr(asks.name, 1, length(?2)) = ?2",
            params![hold, NAME],
            |row| row.get(0),
        )
        .optional()?;
    let Some(ask) = ask else {
        return Ok(false);
    };
    let holds: Vec<(i64, i64)> = tx
        .prepare("SELECT id, task FROM holds WHERE ask = ?1 AND released IS NULL AND met IS NULL ORDER BY id")?
        .query_map([ask], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (hold, task) in holds {
        match answer {
            "release" => crate::hold::meet(tx, hold, "released by a person")?,
            "drop" => crate::hold::drop_task(
                tx,
                task,
                "dropped by a person after its environment could not be read",
            )?,
            _ => {
                if let Some(environment) = answer.strip_prefix("wait on ") {
                    moved(tx, hold, task, environment.trim())?;
                }
            }
        }
    }
    Ok(true)
}

/// Moves the deploy hold `hold` of `task` to `environment`, so the intake watches that one.
fn moved(tx: &Transaction, hold: i64, task: i64, environment: &str) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE deploy_holds SET environment = ?2, unreadable = NULL, deployed = NULL,
           deployment = NULL, rolled_back = NULL WHERE hold = ?1",
        params![hold, environment],
    )?;
    tx.execute(
        "UPDATE holds SET ask = NULL, until = NULL,
           resource = (SELECT 'github:' || repo || '@deploy:' || environment FROM deploy_holds WHERE hold = ?1)
         WHERE id = ?1",
        [hold],
    )?;
    super::judge(tx, hold)?;
    crate::hold::renew(tx, task)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn now() -> String {
        let db = Connection::open_in_memory().unwrap();
        db.query_row(&format!("SELECT {NOW}"), [], |row| row.get(0))
            .unwrap()
    }

    /// Why a hold on `environment` of acme/shop is refused after the intake said `events`.
    fn refusal(events: &[(&str, serde_json::Value)], environment: &str) -> Option<String> {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE inbox (seq INTEGER PRIMARY KEY, type TEXT, data TEXT);")
            .unwrap();
        for (kind, data) in events {
            let mut data = data.clone();
            data["repo"] = "acme/shop".into();
            data["time"] = now().into();
            db.execute(
                "INSERT INTO inbox (type, data) VALUES (?1, ?2)",
                params![kind, data.to_string()],
            )
            .unwrap();
        }
        let tx = db.transaction().unwrap();
        refused(&tx, "acme/shop", environment).unwrap()
    }

    #[test]
    fn a_question_past_ten_holds_says_the_answer_acts_on_the_rest_too() {
        let outage = Outage {
            error: "Bad credentials (HTTP 401)".to_owned(),
            cause: Some("token".to_owned()),
            permission: None,
            since: "2026-12-24T10:00:00Z".to_owned(),
            environments: None,
        };
        let waiting: Vec<Waiting> = (1..=13)
            .map(|task| Waiting {
                hold: task,
                task,
                what: "commit acme/shop 18e5f79".to_owned(),
                deployed: None,
            })
            .collect();
        let asked = question("acme/shop", "production", &outage, &waiting);
        assert!(asked.contains("task 10 waits on"), "{asked}");
        assert!(!asked.contains("task 11 waits on"), "{asked}");
        assert!(
            asked.contains("3 more tasks wait on it too, and the answer acts on them as well"),
            "{asked}"
        );
    }

    #[test]
    fn only_a_name_the_repository_does_not_have_refuses_a_new_hold() {
        let listed = |names: &[&str], count: u64| {
            (
                READ,
                serde_json::json!({ "environment": "staging", "unknown": [],
                    "environments": names, "environment_count": count }),
            )
        };
        assert_eq!(
            refusal(&[listed(&["production-eu", "staging"], 2)], "production").as_deref(),
            Some("acme/shop has no environment production: wait on one of production-eu, staging")
        );
        assert_eq!(refusal(&[listed(&["Production"], 1)], "production"), None);
        assert_eq!(refusal(&[listed(&["staging"], 101)], "production"), None);
        assert_eq!(refusal(&[listed(&[], 0)], "production"), None);
        let missing = (
            UNREADABLE,
            serde_json::json!({ "environment": "production", "cause": "environment",
                "error": "acme/shop has no environment production" }),
        );
        assert_eq!(
            refusal(&[missing], "production").as_deref(),
            Some("acme/shop has no environment production")
        );
        let forbidden = (
            UNREADABLE,
            serde_json::json!({ "environment": "production", "cause": "permission",
                "permission": "Deployments: read", "error": "Resource not accessible by integration (HTTP 403)" }),
        );
        assert_eq!(refusal(&[forbidden], "production"), None);
    }
}
