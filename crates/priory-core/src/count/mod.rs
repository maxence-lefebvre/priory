//! A standalone runbook's count: the script `counts/<slug>.toml` names, run by the runbook's holder,
//! and the `priory.count.*` messages it publishes, which every machine shows
//! (docs/design/migration-progress.md, docs/daemon/counts.md).

pub mod check;
pub mod run;

use herdr_bus::Message;
use priory_factory::factory::Factory;
use priory_intake::intake::{COUNT_FAILED, COUNT_SAME, COUNT_TAKEN};
use rusqlite::{Connection, Transaction};
use serde_json::{Value, json};

const TYPES: [&str; 3] = [COUNT_TAKEN, COUNT_SAME, COUNT_FAILED];
/// The longest reason a failed count gives.
pub const LONGEST_REASON: usize = 500;

/// Records a count message read from the log as `noted`, or `refused` when it is malformed, names
/// a runner with no runner file, or a runbook the factory has no count file for, or carries a count
/// that does not add up. `None` for any other message.
pub(crate) fn handle(
    tx: &Transaction,
    factory: &Factory,
    message: &Message,
) -> rusqlite::Result<Option<()>> {
    if !TYPES.contains(&message.kind.as_str()) {
        return Ok(None);
    }
    let outcome = match accepted(factory, &message.kind, &message.data) {
        true => "noted",
        false => "refused",
    };
    crate::state::record(tx, message, None, outcome, None)?;
    Ok(Some(()))
}

fn accepted(factory: &Factory, kind: &str, data: &Value) -> bool {
    let Some(key) = data["runbook"].as_str() else {
        return false;
    };
    let Some(count) = key
        .strip_prefix("runbook:")
        .and_then(|slug| factory.counts.get(slug))
    else {
        return false;
    };
    let runner = match &data["runner"] {
        Value::Null => true,
        Value::String(runner) => factory.runners.contains_key(runner),
        _ => false,
    };
    let text = |field: &str, longest: usize| {
        data[field]
            .as_str()
            .is_some_and(|text| !text.is_empty() && text.len() <= longest)
    };
    let commit = |field: &str| {
        data[field].as_str().is_some_and(|commit| {
            commit.len() == 40 && commit.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
    };
    let started = data["started"]
        .as_str()
        .is_some_and(|time| time.parse::<jiff::Timestamp>().is_ok());
    let said = match kind {
        COUNT_TAKEN => {
            commit("commit")
                && text("branch", 255)
                && text("unit", 32)
                && text("units", 32)
                && check::read(data["count"].to_string().as_bytes(), &count.value.repo).is_ok()
        }
        COUNT_SAME => commit("commit") && text("branch", 255),
        _ => {
            (data["commit"].is_null() || commit("commit"))
                && (data["branch"].is_null() || text("branch", 255))
                && text("reason", LONGEST_REASON)
        }
    };
    runner && started && said
}

/// The count of runbook `key` as `GET /api/runbooks` shows it: the newest count taken, the time and
/// commit of the last run that confirmed it, and the newest run when it failed. Null when no count
/// ran.
pub fn shown(db: &Connection, key: &str) -> rusqlite::Result<Value> {
    let mut read = db.prepare(
        "SELECT type, data FROM inbox WHERE subject = ?1 AND type IN (?2, ?3, ?4)
         AND outcome = 'noted' ORDER BY seq DESC",
    )?;
    let mut rows = read.query(rusqlite::params![
        key,
        COUNT_TAKEN,
        COUNT_SAME,
        COUNT_FAILED
    ])?;
    let (mut failed, mut confirmed, mut first) = (Value::Null, None, true);
    while let Some(row) = rows.next()? {
        let (kind, data): (String, String) = (row.get(0)?, row.get(1)?);
        let data: Value = serde_json::from_str(&data).unwrap_or_default();
        if first && kind == COUNT_FAILED {
            failed = json!({ "started": data["started"], "commit": data["commit"],
                             "branch": data["branch"], "reason": data["reason"] });
        }
        first = false;
        if kind == COUNT_FAILED {
            continue;
        }
        let confirmed = confirmed.get_or_insert_with(|| data.clone());
        if kind != COUNT_TAKEN {
            continue;
        }
        let Ok(count) = serde_json::from_value::<check::Count>(data["count"].clone()) else {
            break;
        };
        let sums = count.sums();
        return Ok(json!({
            "unit": data["unit"],
            "units": data["units"],
            "started": confirmed["started"],
            "commit": confirmed["commit"],
            "branch": confirmed["branch"],
            "changed": data["started"],
            "total": count.total,
            "merged": sums.merged,
            "in_pull_request": sums.in_pull_request,
            "left": sums.left,
            "set_aside": sums.set_aside,
            "groups": count.groups,
            "failed": failed,
        }));
    }
    Ok(match failed.is_null() {
        true => Value::Null,
        false => json!({ "unit": null, "units": null, "failed": failed }),
    })
}

/// The count runbook `key` last took, as its message carries it, with its unit.
fn last_taken(db: &Connection, key: &str) -> rusqlite::Result<Option<Value>> {
    use rusqlite::OptionalExtension;
    let data: Option<String> = db
        .query_row(
            "SELECT data FROM inbox WHERE subject = ?1 AND type = ?2 AND outcome = 'noted'
             ORDER BY seq DESC LIMIT 1",
            [key, COUNT_TAKEN],
            |row| row.get(0),
        )
        .optional()?;
    Ok(data.and_then(|data| serde_json::from_str(&data).ok()))
}
