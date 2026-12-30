//! What a finished `record` job leaves: the items it made at the head, and with `record_before`,
//! the items it made at the merge-base, each the before of the head's item of the same file name.

use super::{Door, Item, Made, Recorded, Secret, check, ended, git, secrets, shots, store};
use priory_factory::factory::Factory;
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use std::collections::HashMap;
use std::path::Path;

/// The run of a `record` command before the change: the merge-base it checked out, or none when
/// it could not find one, and how it went.
pub(super) struct Before {
    pub(super) commit: Option<String>,
    pub(super) recorded: Recorded,
}

/// What a `record` job made: at the head, and before the change when the step asks for it.
pub(super) struct Done {
    pub(super) before: Option<Before>,
    pub(super) head: Recorded,
}

/// The merge-base of `commit` and the default branch in Priory's clone `clone`.
pub(super) fn merge_base(clone: &Path, commit: &str) -> Result<String, String> {
    let output = git(clone)
        .args(["merge-base", commit, "origin/HEAD"])
        .output()
        .map_err(|why| format!("cannot run git: {why}"))?;
    if !output.status.success() {
        return Err(format!(
            "no merge-base of {commit} and origin/HEAD: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Stores what the job of `run` made, and records how it went.
pub(super) fn keep(
    db: &mut Connection,
    factory: &Factory,
    home: &Path,
    run: i64,
    done: Done,
) -> rusqlite::Result<()> {
    let (files, mut left) = match done.head {
        Recorded::Ended(state, why) => {
            if let Some(before) = done.before {
                let why = "nothing is kept before the change when the head records nothing";
                write_before(db, run, before.commit.as_deref(), "failed", Some(why))?;
            }
            return ended(db, run, state, Some(&why));
        }
        Recorded::Files(files, left) => (files, left),
    };
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (task, commit): (i64, String) = tx.query_row(
        "SELECT task, commit_sha FROM evidence_records WHERE run = ?1",
        [run],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let secrets = secrets(factory);
    let at = At {
        tx: &tx,
        home,
        secrets: &secrets,
        task,
        run,
    };
    let stored = at.store_all(&commit, &files, &mut left)?;
    let befores = match done.before {
        None => HashMap::new(),
        Some(Before {
            commit: before,
            recorded,
        }) => {
            let (befores, state, why) = match (&before, recorded) {
                (_, Recorded::Ended(state, why)) => (HashMap::new(), state, Some(why)),
                (None, Recorded::Files(..)) => (HashMap::new(), "failed", None),
                (Some(base), Recorded::Files(made, mut skipped)) => {
                    let mut paired = Vec::new();
                    for made in made {
                        match unpaired(&made, &files, &stored) {
                            Some(why) => skipped.push(format!("{}: {why}", made.name)),
                            None => paired.push(made),
                        }
                    }
                    let befores = at.store_all(base, &paired, &mut skipped)?;
                    for made in &paired {
                        if let Some(&(id, _)) = befores.get(&made.name) {
                            let shot = shots::Shot {
                                viewport: made.shot.viewport,
                                scheme: made.shot.scheme.as_deref(),
                                replaces: None,
                            };
                            shots::store(&tx, id, &shot)?;
                        }
                    }
                    let why = (!skipped.is_empty()).then(|| skipped.join("; "));
                    (befores, "recorded", why)
                }
            };
            write_before(&tx, run, before.as_deref(), state, why.as_deref())?;
            befores
        }
    };
    at.store_shots(&files, &stored, &befores, &mut left)?;
    tx.commit()?;
    let why = (!left.is_empty()).then(|| left.join("; "));
    ended(db, run, "recorded", why.as_deref())
}

/// Why the item `before` made before the change is no before of the head's item of its name, if
/// it is not: the head made none, or one of another kind, or one whose `.shot` names its own.
fn unpaired(before: &Made, files: &[Made], stored: &Stored) -> Option<&'static str> {
    let Some(&(_, kind)) = stored.get(&before.name) else {
        return Some("no item of that name at the head");
    };
    if super::sniff(&before.bytes).map(|sniffed| sniffed.kind) != Ok(kind) {
        return Some("the head's item of that name is of another kind");
    }
    let head = files.iter().find(|made| made.name == before.name);
    if head.is_some_and(|made| made.shot.replaces.is_some()) {
        return Some("the head's item of that name names its own before in its .shot file");
    }
    None
}

fn write_before(
    db: &Connection,
    run: i64,
    commit: Option<&str>,
    state: &str,
    why: Option<&str>,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO evidence_befores (run, commit_sha, state, reason)
         VALUES (?1, ?2, ?3, ?4)",
        params![run, commit, state, why],
    )
    .map(drop)
}

/// Where one job's items go.
struct At<'a> {
    tx: &'a Transaction<'a>,
    home: &'a Path,
    secrets: &'a [Secret],
    task: i64,
    run: i64,
}

type Stored = HashMap<String, (i64, &'static str)>;

impl At<'_> {
    /// Checks and stores each of `files` at `commit`, and returns the stored ones by file name.
    fn store_all(
        &self,
        commit: &str,
        files: &[Made],
        left: &mut Vec<String>,
    ) -> rusqlite::Result<Stored> {
        let mut stored_ids = HashMap::new();
        for made in files {
            let stored = match check(&made.bytes, &made.caption, self.secrets, Door::Record) {
                Ok(sniffed) => store(
                    self.tx,
                    self.home,
                    &Item {
                        task: self.task,
                        run: self.run,
                        commit,
                        caption: &made.caption,
                        bytes: &made.bytes,
                        sniffed,
                    },
                )?
                .map(|id| (id, sniffed.kind)),
                Err(refused) => Err(refused),
            };
            match stored {
                Ok(stored) => {
                    stored_ids.insert(made.name.clone(), stored);
                }
                Err(refused) => left.push(format!("{}: {refused}", made.name)),
            }
        }
        Ok(stored_ids)
    }

    /// Stores the shot of each stored head item. One whose `.shot` names no `replaces` replaces
    /// the item of its name before the change.
    fn store_shots(
        &self,
        files: &[Made],
        stored_ids: &Stored,
        befores: &Stored,
        left: &mut Vec<String>,
    ) -> rusqlite::Result<()> {
        let tx = self.tx;
        for made in files {
            let Some(&(id, kind)) = stored_ids.get(&made.name) else {
                continue;
            };
            let replaces = match &made.shot.replaces {
                None => Ok(befores
                    .get(&made.name)
                    .filter(|(_, other_kind)| *other_kind == kind)
                    .map(|(other, _)| *other)),
                Some(shots::Replaces::File(name)) => match stored_ids.get(name) {
                    Some(&(other, other_kind)) if other != id && other_kind == kind => {
                        Ok(Some(other))
                    }
                    _ => Err(format!(
                        "it replaces {name}, which is no other stored {kind}"
                    )),
                },
                Some(shots::Replaces::Item(other)) => {
                    match shots::not_replaced(tx, self.task, kind, *other)? {
                        Some(refused) => Err(refused),
                        None => Ok(Some(*other)),
                    }
                }
            };
            let replaces = match replaces {
                Ok(Some(other)) => match shots::looped(tx, id, other)? {
                    Some(refused) => Err(refused),
                    None => Ok(Some(other)),
                },
                other => other,
            };
            let replaces = replaces.unwrap_or_else(|refused| {
                left.push(format!("{}{}: {refused}", made.name, shots::SHOT_FILE));
                None
            });
            let shot = shots::Shot {
                viewport: made.shot.viewport,
                scheme: made.shot.scheme.as_deref(),
                replaces,
            };
            shots::store(tx, id, &shot)?;
        }
        Ok(())
    }
}
