//! Finds the task a person names on the command line, on this runner or another one.

use rusqlite::{Connection, OptionalExtension};

/// Where the task a person names lives.
#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    /// This machine's task, by its id.
    Local(i64),
    /// Runner `runner`'s task of `key`.
    Remote { runner: String, key: String },
}

/// Finds the task `named` names: a task key on any runner, else `RUNNER:KEY` for a runner that
/// `is_runner` knows. A key wins over `RUNNER:KEY`, since a key's source, such as `cli`, can be a
/// runner's name too. Reads the shared claims, ended ones included, then this machine's tasks.
pub fn resolve(
    db: &Connection,
    is_runner: impl Fn(&str) -> bool,
    named: &str,
) -> rusqlite::Result<Result<Target, String>> {
    let me = crate::runners::me(db)?;
    if let Some(found) = keyed(db, me.as_deref(), named)? {
        return Ok(found);
    }
    let Some((runner, key)) = named.split_once(':') else {
        return Ok(Err(format!("no task has key {named} on any runner")));
    };
    if !is_runner(runner) {
        return Ok(Err(format!(
            "no task has key {named} on any runner, and no runner is named {runner}"
        )));
    }
    if me.as_deref() == Some(runner) {
        return Ok(match local(db, key)? {
            Some(task) => Ok(Target::Local(task)),
            None => Err(format!("runner {runner} has no task {key}")),
        });
    }
    Ok(Ok(Target::Remote {
        runner: runner.to_owned(),
        key: key.to_owned(),
    }))
}

/// The task of `key` from its claim, else from this machine's tasks, or none.
fn keyed(
    db: &Connection,
    me: Option<&str>,
    key: &str,
) -> rusqlite::Result<Option<Result<Target, String>>> {
    let owner = db
        .query_row("SELECT runner FROM claims WHERE key = ?1", [key], |row| {
            row.get::<_, String>(0)
        })
        .optional()?;
    match owner {
        Some(owner) if Some(owner.as_str()) != me => Ok(Some(Ok(Target::Remote {
            runner: owner,
            key: key.to_owned(),
        }))),
        Some(owner) => Ok(Some(local(db, key)?.map(Target::Local).ok_or_else(|| {
            format!("runner {owner} holds {key} but has no task of it yet")
        }))),
        None => Ok(local(db, key)?.map(|task| Ok(Target::Local(task)))),
    }
}

/// This machine's task of `key` that its claim stands for: its active one, else its newest.
fn local(db: &Connection, key: &str) -> rusqlite::Result<Option<i64>> {
    crate::runners::holder(db, key)
}

/// Whether this machine's `task` is at generation `sent`, or the refusal that says where it is.
pub fn at_generation(
    db: &Connection,
    task: i64,
    sent: i64,
) -> rusqlite::Result<Result<(), String>> {
    let now: Option<i64> = db
        .query_row(
            "SELECT generation FROM tasks WHERE id = ?1",
            [task],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match now {
        None => Err(format!("no task {task}")),
        Some(now) if now != sent => Err(format!("task {task} is at generation {now}, not {sent}")),
        Some(_) => Ok(()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    /// A state file of runner `me`, with a claim of each `(key, runner)` and a local task of each
    /// key in `tasks`.
    fn state(me: &str, claims: &[(&str, &str)], tasks: &[&str]) -> Connection {
        let db = crate::state::memory();
        db.execute("INSERT INTO runner (id, name) VALUES (1, ?1)", [me])
            .unwrap();
        for (key, runner) in claims {
            db.execute(
                "INSERT INTO claims (key, runner, request, hold) VALUES (?1, ?2, 'r', 'ended')",
                params![key, runner],
            )
            .unwrap();
        }
        for key in tasks {
            db.execute(
                "INSERT INTO tasks (key, workflow, step, state, trigger, source)
                 VALUES (?1, 'implement', 'implement', 'done', 'cli', 'source')",
                [key],
            )
            .unwrap();
        }
        db
    }

    fn runners(name: &str) -> bool {
        ["a", "b", "cli"].contains(&name)
    }

    #[test]
    fn a_key_whose_source_is_named_like_a_runner_is_read_as_the_key() {
        let db = state("a", &[("cli:OSS-1", "b")], &[]);

        let found = resolve(&db, runners, "cli:OSS-1").unwrap();

        assert_eq!(
            found,
            Ok(Target::Remote {
                runner: "b".to_owned(),
                key: "cli:OSS-1".to_owned()
            })
        );
    }

    #[test]
    fn a_key_this_runner_holds_is_its_local_task() {
        let db = state("a", &[("cli:OSS-1", "a")], &["cli:OSS-1"]);

        assert_eq!(
            resolve(&db, runners, "cli:OSS-1").unwrap(),
            Ok(Target::Local(1))
        );
    }

    #[test]
    fn a_key_no_claim_names_is_read_as_runner_and_key() {
        let db = state("a", &[], &[]);

        assert_eq!(
            resolve(&db, runners, "b:cli:OSS-1").unwrap(),
            Ok(Target::Remote {
                runner: "b".to_owned(),
                key: "cli:OSS-1".to_owned()
            })
        );
        assert_eq!(
            resolve(&db, runners, "github:owner/repo#9").unwrap(),
            Err(
                "no task has key github:owner/repo#9 on any runner, and no runner is named github"
                    .to_owned()
            )
        );
    }

    #[test]
    fn a_key_whose_older_task_came_back_names_that_task_not_the_newer_one_that_ended() {
        let db = state("a", &[("cli:OSS-1", "a")], &["cli:OSS-1", "cli:OSS-1"]);
        db.execute(
            "UPDATE tasks SET state = 'ready', generation = 2 WHERE id = 1",
            [],
        )
        .unwrap();

        assert_eq!(
            resolve(&db, runners, "cli:OSS-1").unwrap(),
            Ok(Target::Local(1))
        );
        assert_eq!(
            resolve(&db, runners, "a:cli:OSS-1").unwrap(),
            Ok(Target::Local(1))
        );
    }
}
