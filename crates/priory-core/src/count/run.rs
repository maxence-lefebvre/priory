//! `priory count run`: the holder of a standalone runbook runs its count script once, in the
//! checkout it keeps, and publishes what came of it.

use super::check;
use herdr_bus::Message;
use priory_factory::factory::{Count, Factory};
use priory_intake::intake::{COUNT_FAILED, COUNT_SAME, COUNT_TAKEN};
use priory_runtime::script::{self, Ended};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The most a script may print on stdout or stderr.
const CAP: usize = 64 * 1024;

/// What one count came to.
pub struct Ran {
    /// What it published, in one line.
    pub said: String,
    /// Why it failed, with what stays on this machine, such as the script's stderr, when it did.
    pub failed: Option<String>,
}

/// Runs the count of runbook `runbook`, a key or a slug, once on this machine, in the checkout it
/// keeps under `home`, and publishes `priory.count.taken`, `same` or `failed`. Refuses, publishing
/// nothing, when the factory names no script for it, or this machine does not hold it open.
pub fn run(factory: &Factory, db: &Connection, home: &Path, runbook: &str) -> Result<Ran, String> {
    let key = match runbook.starts_with("runbook:") {
        true => runbook.to_owned(),
        false => format!("runbook:{runbook}"),
    };
    if !crate::runbook::fold::runbook_key(&key) {
        return Err(format!("{runbook} is no standalone runbook's key"));
    }
    let slug = &key["runbook:".len()..];
    let Some(count) = factory.counts.get(slug) else {
        return Err(format!(
            "the factory has no counts/{slug}.toml, so no script counts {key}"
        ));
    };
    let runner = held(factory, db, &key)?;
    let _running = running(home, slug, &key)?;
    let started = priory_runtime::clock::now()?.to_string();
    let publish = |kind: &str, mut data: Value| -> Result<(), String> {
        data["runbook"] = json!(key);
        data["started"] = json!(started);
        data["runner"] = json!(runner);
        let message = Message::new(kind, data).subject(key.clone());
        crate::link::refuse_while_unreachable(db)?;
        crate::runners::publish(factory.log(), &message).map_err(|unsent| match unsent {
            crate::runners::Unsent::Nothing(why) => why,
            unconfirmed => unconfirmed.said("count"),
        })
    };
    let count = &count.value;
    let fail = |commit: Option<&str>, branch: Option<&str>, reason: String, detail: String| {
        let reason = super::reason(&reason);
        publish(
            COUNT_FAILED,
            json!({ "commit": commit, "branch": branch, "reason": reason }),
        )?;
        Ok(Ran {
            said: format!("{key}: the count failed: {reason} Published {COUNT_FAILED}."),
            failed: Some(detail),
        })
    };
    let (checkout, commit, branch) =
        match priory_runtime::runtime::count_checkout(home, &count.repo, slug) {
            Ok(checked) => checked,
            Err(error) => {
                let reason = format!("Its checkout of {} failed.", count.repo);
                return fail(None, None, reason, error);
            }
        };
    let (commit, branch) = (Some(commit.as_str()), Some(branch.as_str()));
    let named = count.argv.first().cloned().unwrap_or_default();
    let Some(program) = inside(&factory.dir, &named) else {
        let reason = "Its script is no file inside the factory folder.".to_owned();
        return fail(commit, branch, reason, named);
    };
    let argv: Vec<String> = std::iter::once(program.to_string_lossy().into_owned())
        .chain(count.argv.iter().skip(1).cloned())
        .collect();
    let input = json!({
        "repo": count.repo,
        "commit": commit,
        "pull_requests": open_pulls(db, &count.repo).map_err(|error| error.to_string())?,
    });
    let ran = script::run_bounded(
        &argv,
        &environment(factory, &key, count),
        &checkout,
        input.to_string().as_bytes(),
        count.timeout(),
        CAP,
        &script::Cancel::default(),
    );
    let errors = home.join("counts").join(format!("{slug}.stderr"));
    let _ = owners_only(&errors, ran.stderr.as_bytes());
    let detail = format!("its stderr is in {}", errors.display());
    let refused = match ran.ended {
        Ended::Exit(0) => check::read(&ran.stdout, &count.repo),
        Ended::Exit(code) => Err(format!("It exited with code {code}.")),
        Ended::Signal => Err("A signal killed it.".to_owned()),
        Ended::TimedOut => Err(format!(
            "It timed out after {} s.",
            count.timeout().as_secs()
        )),
        Ended::TooMuch("stdout") => Err("It printed over 64 KiB.".to_owned()),
        Ended::TooMuch(_) => Err("It printed over 64 KiB on stderr.".to_owned()),
        Ended::CannotStart(_) => Err("It could not start.".to_owned()),
    };
    let counted = match refused {
        Ok(counted) => counted,
        Err(reason) => return fail(commit, branch, reason, detail),
    };
    let printed = serde_json::to_value(&counted).expect("a count serializes");
    let last = super::last_taken(db, &key).map_err(|error| error.to_string())?;
    let same = last.is_some_and(|last| {
        last["count"] == printed
            && last["repo"] == count.repo
            && last["unit"] == count.unit
            && last["units"] == count.units
    });
    let sums = counted.sums();
    let shown = counted.total - sums.set_aside;
    let unit = if shown == 1 {
        &count.unit
    } else {
        &count.units
    };
    let answer = format!("{} of {shown} {unit} merged", sums.merged);
    let short = commit
        .and_then(|commit| commit.get(..7))
        .unwrap_or_default();
    let kind = match same {
        true => {
            publish(COUNT_SAME, json!({ "commit": commit, "branch": branch }))?;
            COUNT_SAME
        }
        false => {
            publish(
                COUNT_TAKEN,
                json!({ "commit": commit, "branch": branch, "repo": count.repo,
                        "unit": count.unit, "units": count.units, "count": printed }),
            )?;
            COUNT_TAKEN
        }
    };
    Ok(Ran {
        said: format!(
            "{key}: {answer}, on {} {short}. Published {kind}.",
            branch.unwrap_or_default()
        ),
        failed: None,
    })
}

/// The runner that publishes for this machine, once it holds runbook `key` open; null in a
/// factory of one runner.
fn held(factory: &Factory, db: &Connection, key: &str) -> Result<Option<String>, String> {
    let sql = |error: rusqlite::Error| error.to_string();
    let viewing = db
        .query_row("SELECT 1 FROM view_only", [], |_| Ok(()))
        .optional()
        .map_err(sql)?
        .is_some();
    if viewing {
        return Err("a view-only machine runs no count: run it on the runbook's holder".to_owned());
    }
    let recorded: Option<Option<String>> = db
        .query_row(
            "SELECT runner_of.runner FROM runbooks
             LEFT JOIN runbook_holders AS runner_of ON runner_of.key = runbooks.key
             WHERE runbooks.key = ?1 AND runbooks.closed IS NULL",
            [key],
            |row| row.get(0),
        )
        .optional()
        .map_err(sql)?;
    let Some(recorded) = recorded else {
        return Err(format!(
            "{key} is not open here: `priory runbook new` opens it"
        ));
    };
    let me = crate::runners::me(db).map_err(sql)?;
    let runners: BTreeSet<String> = factory.runners.keys().cloned().collect();
    let mine = me.as_deref().unwrap_or_default();
    let holder = crate::runbook::held::holder(recorded.as_deref(), &runners, mine);
    if holder != mine {
        return Err(format!("runner {holder} holds {key}: run the count there"));
    }
    Ok(me)
}

/// The lock of runbook `key`'s count, held by its open file, so a run that crashes frees it. A
/// second run while one holds it is refused: they would share one checkout.
fn running(home: &Path, slug: &str, key: &str) -> Result<std::fs::File, String> {
    let counts = home.join("counts");
    std::fs::create_dir_all(&counts).map_err(|error| error.to_string())?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(counts.join(format!("{slug}.lock")))
        .map_err(|error| error.to_string())?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => {
            Err(format!("a count of {key} is running: wait for it to end"))
        }
        Err(std::fs::TryLockError::Error(error)) => Err(error.to_string()),
    }
}

/// Writes `bytes` to `path`, readable by its owner only: a script's stderr may hold what it read.
fn owners_only(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(path)?;
    file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    file.write_all(bytes)
}

/// `program` resolved inside the factory folder `dir`, which a link may not leave.
fn inside(dir: &Path, program: &str) -> Option<PathBuf> {
    let folder = dir.canonicalize().ok()?;
    let resolved = dir.join(program).canonicalize().ok()?;
    (resolved.starts_with(&folder) && resolved.is_file()).then_some(resolved)
}

/// The short list a count script gets: `PATH`, `LANG`, `HOME` and the names in `env`, each copied
/// when this process has it, with `PRIORY_FACTORY` and `PRIORY_RUNBOOK`.
fn environment(factory: &Factory, key: &str, count: &Count) -> Vec<(String, OsString)> {
    ["PATH", "LANG", "HOME"]
        .into_iter()
        .map(str::to_owned)
        .chain(count.env.iter().cloned())
        .filter_map(|name| std::env::var_os(&name).map(|value| (name, value)))
        .chain([
            (
                "PRIORY_FACTORY".to_owned(),
                factory.dir.clone().into_os_string(),
            ),
            ("PRIORY_RUNBOOK".to_owned(), OsString::from(key)),
        ])
        .collect()
}

/// The open pull requests of `repo` the inbox holds, each with its number, base and head branch,
/// and its newest head commit. No title or body.
pub(crate) fn open_pulls(db: &Connection, repo: &str) -> rusqlite::Result<Vec<Value>> {
    db.prepare(
        "SELECT json_extract(opened.data, '$.pull_request'), json_extract(opened.data, '$.base_branch'),
           json_extract(opened.data, '$.head_branch'),
           (SELECT json_extract(seen.data, '$.head_sha') FROM inbox AS seen
            WHERE seen.subject = opened.subject AND json_extract(seen.data, '$.head_sha') IS NOT NULL
            ORDER BY seen.seq DESC LIMIT 1)
         FROM inbox AS opened
         WHERE opened.type = 'github.pull_request.opened'
           AND json_extract(opened.data, '$.repo') = ?1
           AND NOT EXISTS (SELECT 1 FROM inbox AS closed WHERE closed.subject = opened.subject
             AND closed.type = 'github.pull_request.closed' AND closed.seq > opened.seq)
         GROUP BY json_extract(opened.data, '$.pull_request')
         ORDER BY json_extract(opened.data, '$.pull_request')",
    )?
    .query_map([repo], |row| {
        Ok(json!({
            "number": row.get::<_, Option<i64>>(0)?,
            "base_branch": row.get::<_, Option<String>>(1)?,
            "head_branch": row.get::<_, Option<String>>(2)?,
            "head_commit": row.get::<_, Option<String>>(3)?,
        }))
    })?
    .collect()
}
