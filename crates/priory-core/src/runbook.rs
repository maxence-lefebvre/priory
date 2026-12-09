//! Runbooks: what is left to ship each going batch, read on each request from its entries and
//! their pull requests. Nothing here is stored (docs/design/cockpit-patterns.md).

use crate::{batch, listing, stack};
use rusqlite::Connection;
use serde_json::{Value, json};

/// Every going batch's runbook, oldest batch first, as `GET /api/runbooks` serves it.
pub fn list(db: &Connection) -> rusqlite::Result<Value> {
    let ids: Vec<i64> = db
        .prepare("SELECT id FROM batches WHERE went IS NOT NULL ORDER BY id")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut runbooks = Vec::new();
    for id in ids {
        let shown = batch::one(db, id, true)?;
        if shown["state"] == "going" {
            runbooks.push(runbook(db, &shown)?);
        }
    }
    Ok(json!({ "runbooks": runbooks }))
}

/// The runbook of batch `shown`, as `batch::one` shows it with its entries.
fn runbook(db: &Connection, shown: &Value) -> rusqlite::Result<Value> {
    let entries = shown["entries"].as_array().cloned().unwrap_or_default();
    let mut steps = Vec::new();
    for chain in chains(&entries) {
        steps.push(step(db, steps.len() + 1, &chain)?);
    }
    let done = steps
        .iter()
        .filter(|step| step["status"] == "merged")
        .count();
    let updated: Option<String> = db.query_row(
        "SELECT max(changed) FROM tasks WHERE batch = ?1 AND id != ?2",
        rusqlite::params![shown["id"].as_i64(), shown["task"].as_i64()],
        |row| row.get(0),
    )?;
    Ok(json!({
        "batch": {
            "id": shown["id"],
            "key": shown["key"],
            "title": shown["title"],
            "repo": shown["repo"],
            "lane": shown["lane"],
            "went": shown["went"],
        },
        "done": done,
        "total": steps.len(),
        "updated": updated,
        "steps": steps,
    }))
}

/// The entries joined by `waiting` edges, one chain per stack, each bottom first. An entry waits
/// on at most one other, so each stack is a tree, walked from its root in plan order. Stacks go in
/// the plan order of their roots.
fn chains(entries: &[Value]) -> Vec<Vec<&Value>> {
    let parent = |entry: &Value| -> Option<String> {
        entry["after"]
            .as_array()?
            .iter()
            .find(|edge| edge["moment"] == "waiting")
            .and_then(|edge| edge["entry"].as_str().map(str::to_owned))
    };
    let known = |id: &str| entries.iter().any(|entry| entry["entry"] == id);
    let mut chains = Vec::new();
    for root in entries
        .iter()
        .filter(|entry| parent(entry).is_none_or(|id| !known(&id)))
    {
        let mut chain = vec![root];
        let mut at = 0;
        while at < chain.len() {
            let id = chain[at]["entry"].as_str().unwrap_or_default();
            let children = entries
                .iter()
                .filter(|entry| parent(entry).as_deref() == Some(id));
            for (offset, child) in children.enumerate() {
                chain.insert(at + 1 + offset, child);
            }
            at += 1;
        }
        chains.push(chain);
    }
    chains
}

/// Step `position`: one stack of entries, with every pull request of their tasks, bottom first.
fn step(db: &Connection, position: usize, chain: &[&Value]) -> rusqlite::Result<Value> {
    let mut shown = Vec::new();
    let mut status = None;
    for entry in chain {
        let pulls = match entry["task"].as_i64() {
            Some(task) => stack::of(db, task)?,
            None => Vec::new(),
        };
        let mut open = None;
        for pull in &pulls {
            let subject = pull.resource.trim_start_matches("github:");
            let read = listing::pull_request_at(db, subject)?.unwrap_or(Value::Null);
            let checks = read["checks"].as_array().cloned().unwrap_or_default();
            let review = read["review"].as_str().map(str::to_owned);
            if pull.state == "open" && open.is_none() {
                open = Some(pull_status(review.as_deref(), &checks));
            }
            let (repo, number) = subject.rsplit_once('#').unwrap_or((subject, ""));
            shown.push(json!({
                "entry": entry["entry"],
                "pull_request": pull.resource,
                "number": number.parse::<u64>().ok(),
                "url": format!("https://github.com/{repo}/pull/{number}"),
                "title": read["title"],
                "state": pull.state,
                "review": review,
                "checks": checks,
            }));
        }
        if status.is_none() {
            let stage = entry["stage"].as_str().unwrap_or("planned");
            status = open.or_else(|| entry_status(stage));
        }
    }
    let entries: Vec<Value> = chain
        .iter()
        .map(|entry| {
            json!({
                "entry": entry["entry"],
                "issue": entry["issue"],
                "title": entry["title"],
                "task": entry["task"],
                "key": entry["key"],
                "stage": entry["stage"],
            })
        })
        .collect();
    Ok(json!({
        "position": position,
        "kind": "stack",
        "title": chain[0]["title"],
        "status": status.unwrap_or_else(|| ended(chain).to_owned()),
        "entries": entries,
        "pull_requests": shown,
    }))
}

/// The status of a step whose entries are all done with: `dropped` when none merged, else `merged`.
fn ended(chain: &[&Value]) -> &'static str {
    if chain.iter().all(|entry| entry["stage"] == "dropped") {
        "dropped"
    } else {
        "merged"
    }
}

/// The status of an entry with no open pull request, or none when it is done with.
fn entry_status(stage: &str) -> Option<String> {
    match stage {
        "merged" | "dropped" => None,
        "failed" => Some("failed".to_owned()),
        "started" | "waiting" => Some("in progress".to_owned()),
        _ => Some("to do".to_owned()),
    }
}

/// An open pull request's status, as the pull request summary reads its checks and review.
fn pull_status(review: Option<&str>, checks: &[Value]) -> String {
    let conclusion = |check: &Value| check["conclusion"].as_str().map(str::to_owned);
    let failing: Vec<&Value> = checks
        .iter()
        .filter(|check| {
            conclusion(check).is_some_and(|it| !["success", "skipped", "neutral"].contains(&&*it))
        })
        .collect();
    let running = checks.iter().any(|check| conclusion(check).is_none());
    match (failing.as_slice(), review) {
        ([one], _) => format!("{} failing", one["name"].as_str().unwrap_or("a check")),
        ([_, _, ..], _) => format!("{} checks failing", failing.len()),
        (_, Some("changes_requested")) => "changes requested".to_owned(),
        _ if running => "CI running".to_owned(),
        (_, Some("approved")) => "ready to merge".to_owned(),
        _ => "ready to review".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{chains, pull_status};
    use serde_json::json;

    #[test]
    fn an_open_pull_request_reads_failing_then_changes_then_running_then_ready() {
        let check = |name: &str, conclusion: Option<&str>| json!({ "name": name, "conclusion": conclusion });
        let green = [
            check("test", Some("success")),
            check("lint", Some("skipped")),
        ];
        let statuses = [
            pull_status(Some("approved"), &[check("lint", Some("failure"))]),
            pull_status(
                None,
                &[check("a", Some("failure")), check("b", Some("timed_out"))],
            ),
            pull_status(Some("changes_requested"), &[check("test", None)]),
            pull_status(Some("approved"), &[check("test", None)]),
            pull_status(Some("approved"), &green),
            pull_status(Some("commented"), &green),
            pull_status(None, &[]),
        ];
        assert_eq!(
            statuses,
            [
                "lint failing",
                "2 checks failing",
                "changes requested",
                "CI running",
                "ready to merge",
                "ready to review",
                "ready to review",
            ]
        );
    }

    #[test]
    fn waiting_edges_join_entries_into_stacks_bottom_first_in_plan_order() {
        let entry = |id: &str, after: &[(&str, &str)]| {
            let after: Vec<_> = after
                .iter()
                .map(|(entry, moment)| json!({ "entry": entry, "moment": moment }))
                .collect();
            json!({ "entry": id, "after": after })
        };
        let entries = [
            entry("e1", &[]),
            entry("e2", &[("e3", "waiting")]),
            entry("e3", &[("e1", "merged")]),
            entry("e4", &[("e3", "waiting")]),
            entry("e5", &[("e2", "waiting")]),
        ];

        let ids: Vec<Vec<&str>> = chains(&entries)
            .iter()
            .map(|chain| {
                chain
                    .iter()
                    .map(|entry| entry["entry"].as_str().unwrap())
                    .collect()
            })
            .collect();

        assert_eq!(ids, [vec!["e1"], vec!["e3", "e2", "e5", "e4"]]);
    }
}
