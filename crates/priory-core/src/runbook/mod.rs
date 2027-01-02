//! Runbooks: what is left to ship each going batch, and the runbooks that belong to no batch. Stack
//! steps are read on each request from its entries and their pull requests; operational steps,
//! gates and notes come from the log (docs/design/cockpit-patterns.md,
//! docs/daemon/runbooks.md).

pub mod fold;
pub mod held;
pub mod lines;
#[cfg(test)]
mod states;
pub(crate) mod tool;
pub mod write;

use crate::{batch, listing, stack};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

/// Every going batch's runbook and every open standalone runbook, in the order they started, as
/// `GET /api/runbooks` serves them.
pub fn list(db: &Connection) -> rusqlite::Result<Value> {
    let ids: Vec<i64> = db
        .prepare("SELECT id FROM batches WHERE went IS NOT NULL ORDER BY id")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut runbooks = Vec::new();
    for id in ids {
        let shown = batch::one(db, id, true)?;
        if shown["state"] == "going" {
            let went = shown["went"].as_str().unwrap_or_default().to_owned();
            runbooks.push((went, runbook(db, &shown)?));
        }
    }
    let keys: Vec<(String, String)> = db
        .prepare("SELECT opened, key FROM runbooks WHERE closed IS NULL ORDER BY opened, key")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (opened, key) in keys {
        runbooks.extend(standalone(db, &key)?.map(|shown| (opened, shown)));
    }
    runbooks.sort_by(|(one, _), (other, _)| one.cmp(other));
    let runbooks: Vec<Value> = runbooks.into_iter().map(|(_, shown)| shown).collect();
    Ok(json!({ "runbooks": runbooks }))
}

/// Standalone runbook `key`, open or closed, or none when this machine never read it opened.
fn standalone(db: &Connection, key: &str) -> rusqlite::Result<Option<Value>> {
    let Some(head) = db
        .query_row(
            "SELECT json_object('key', key, 'title', title, 'issue', issue, 'task', task, 'by', by,
               'opened', opened, 'closed', closed, 'closed_by', closed_by, 'reason', reason)
             FROM runbooks WHERE key = ?1",
            [key],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    else {
        return Ok(None);
    };
    let mut head: Value = serde_json::from_str(&head).expect("SQLite writes JSON");
    head["talk"] = talk(db, head["task"].as_str())?;
    let steps = ordered(db, key, Vec::new())?;
    let updated: Option<String> = db.query_row(
        "SELECT max(time) FROM (
           SELECT written AS time FROM runbook_steps WHERE batch = ?1
           UNION ALL SELECT done_at FROM runbook_steps WHERE batch = ?1
           UNION ALL SELECT written FROM runbook_notes WHERE batch = ?1)",
        [key],
        |row| row.get(0),
    )?;
    let mut shown = json!({
        "runbook": head,
        "done": done(&steps),
        "total": counted(&steps),
        "updated": updated.or_else(|| head["opened"].as_str().map(str::to_owned)),
        "steps": steps,
        "notes": notes(db, key)?,
    });
    let count = crate::count::shown(db, key)?;
    if !count.is_null() {
        shown["count"] = count;
    }
    Ok(Some(shown))
}

/// The newest task here with key `task`, the one that opened a runbook, as `{id, active}` for its
/// Talk; none when no task opened it or this machine holds none with that key.
fn talk(db: &Connection, task: Option<&str>) -> rusqlite::Result<Value> {
    let Some(task) = task else {
        return Ok(Value::Null);
    };
    let found = db
        .query_row(
            "SELECT id, state NOT IN ('done', 'failed', 'dropped') FROM tasks WHERE key = ?1
             ORDER BY id DESC LIMIT 1",
            [task],
            |row| Ok(json!({ "id": row.get::<_, i64>(0)?, "active": row.get::<_, bool>(1)? })),
        )
        .optional()?;
    Ok(found.unwrap_or(Value::Null))
}

/// The runbook of batch `shown`, as `batch::one` shows it with its entries.
fn runbook(db: &Connection, shown: &Value) -> rusqlite::Result<Value> {
    let entries = shown["entries"].as_array().cloned().unwrap_or_default();
    let stacks = chains(&entries)
        .iter()
        .map(|chain| step(db, chain))
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let key = shown["key"].as_str().unwrap_or_default();
    let steps = ordered(db, key, stacks)?;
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
        "done": done(&steps),
        "total": counted(&steps),
        "updated": updated,
        "steps": steps,
        "notes": notes(db, key)?,
    }))
}

/// Runbook `key` as `priory runbook show` prints it. A batch's is whole when this machine holds the
/// batch, else the operational steps, gates and notes the log carried here. A standalone runbook
/// this machine never read opened is null.
pub fn show(db: &Connection, key: &str) -> rusqlite::Result<Value> {
    if fold::runbook_key(key) {
        return Ok(standalone(db, key)?.unwrap_or(Value::Null));
    }
    let id: Option<i64> = db
        .query_row("SELECT id FROM batches WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()?;
    if let Some(id) = id {
        return runbook(db, &batch::one(db, id, true)?);
    }
    let steps = ordered(db, key, Vec::new())?;
    Ok(json!({
        "batch": { "key": key },
        "done": done(&steps),
        "total": counted(&steps),
        "steps": steps,
        "notes": notes(db, key)?,
    }))
}

/// `steps`, as `lines::steps` reads a list, with each untitled pull request's title from the inbox,
/// as `POST /api/runbooks` previews them.
pub fn previewed(db: &Connection, mut steps: Vec<Value>) -> rusqlite::Result<Vec<Value>> {
    for step in &mut steps {
        let Some(resource) = step["pull_request"].as_str() else {
            continue;
        };
        if step["title"].is_null() {
            let read = listing::pull_request_at(db, resource.trim_start_matches("github:"))?;
            step["title"] = read.map_or(Value::Null, |read| read["title"].clone());
        }
    }
    Ok(steps)
}

/// How many batches this machine holds, when it holds some and none has key `key`.
pub fn unmatched(db: &Connection, key: &str) -> rusqlite::Result<Option<i64>> {
    db.query_row(
        "SELECT count(*), count(*) FILTER (WHERE key = ?1) FROM batches",
        [key],
        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
    )
    .map(|(held, matched)| (held > 0 && matched == 0).then_some(held))
}

/// The steps a runbook counts: all but a pull request step whose pull request closed unmerged.
fn counted(steps: &[Value]) -> usize {
    steps
        .iter()
        .filter(|step| step["status"] != "closed")
        .count()
}

fn done(steps: &[Value]) -> usize {
    steps
        .iter()
        .filter(|step| ["merged", "done"].contains(&step["status"].as_str().unwrap_or_default()))
        .count()
}

/// Batch `key`'s steps in runbook order, numbered from 1, each with the gates it waits on: `stacks`
/// in plan order, and the operational steps people wrote.
fn ordered(db: &Connection, key: &str, stacks: Vec<Value>) -> rusqlite::Result<Vec<Value>> {
    let mut all = stacks;
    all.extend(operational(db, key)?);
    let id = |step: &Value| step["id"].as_str().unwrap_or_default().to_owned();
    let (stack_ids, operational_ids): (Vec<String>, Vec<String>) = (
        all.iter()
            .filter(|step| step["kind"] == "stack")
            .map(id)
            .collect(),
        all.iter()
            .filter(|step| step["kind"] != "stack")
            .map(id)
            .collect(),
    );
    let order = arrange(&fold::order(db, key)?, &stack_ids, &operational_ids);
    let mut steps: Vec<Value> = order
        .iter()
        .filter_map(|wanted| all.iter().find(|step| id(step) == *wanted).cloned())
        .collect();
    let gates: Vec<(String, String, String)> = db
        .prepare(
            "SELECT step, after, moment FROM runbook_gates WHERE batch = ?1 ORDER BY step, after",
        )?
        .query_map([key], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let met: Vec<(String, bool)> = steps
        .iter()
        .map(|step| {
            (
                id(step),
                ["merged", "done"].contains(&step["status"].as_str().unwrap_or_default()),
            )
        })
        .collect();
    for (at, step) in steps.iter_mut().enumerate() {
        let waits: Vec<Value> = gates
            .iter()
            .filter(|(waits, _, _)| *waits == id(step))
            .filter_map(|(_, after, moment)| {
                let position = met.iter().position(|(other, _)| other == after)?;
                Some(json!({
                    "after": after,
                    "after_position": position + 1,
                    "moment": moment,
                    "met": met[position].1,
                }))
            })
            .collect();
        let open =
            !["merged", "closed", "done"].contains(&step["status"].as_str().unwrap_or_default());
        if step["pull_request"].is_string()
            && open
            && let Some(held) = waits.iter().find(|gate| gate["met"] == false)
        {
            step["status"] = json!(format!("waits on step {}", held["after_position"]));
        }
        step["position"] = json!(at + 1);
        step["gates"] = json!(waits);
    }
    Ok(steps)
}

/// The ids of every step in runbook order: the `stored` order, then each stack step it leaves out
/// before the next stack step it names, then each operational step it leaves out.
fn arrange(stored: &[String], stacks: &[String], operational: &[String]) -> Vec<String> {
    let mut order: Vec<String> = Vec::new();
    for id in stored {
        if (stacks.contains(id) || operational.contains(id)) && !order.contains(id) {
            order.push(id.clone());
        }
    }
    for (at, id) in stacks.iter().enumerate().rev() {
        if order.contains(id) {
            continue;
        }
        let next = stacks[at + 1..]
            .iter()
            .find_map(|later| order.iter().position(|placed| placed == later));
        order.insert(next.unwrap_or(order.len()), id.clone());
    }
    for id in operational {
        if !order.contains(id) {
            order.push(id.clone());
        }
    }
    order
}

/// Batch `key`'s operational steps, as the runbook lists them.
fn operational(db: &Connection, key: &str) -> rusqlite::Result<Vec<Value>> {
    db.prepare(
        "SELECT json_object('id', id, 'kind', 'operational', 'operation', kind, 'title', title,
           'status', CASE WHEN done_at IS NULL THEN 'to do' ELSE 'done' END,
           'environment', environment, 'command', command, 'by', by, 'written', written,
           'done_by', done_by, 'done_at', done_at, 'version', version,
           'pull_request', (SELECT pull_request FROM runbook_pull_requests AS pull
             WHERE pull.batch = runbook_steps.batch AND pull.id = runbook_steps.id),
           'entries', json_array(), 'pull_requests', json_array())
         FROM runbook_steps WHERE batch = ?1 ORDER BY written, id",
    )?
    .query_map([key], |row| {
        let step: String = row.get(0)?;
        Ok(serde_json::from_str(&step).expect("SQLite writes JSON"))
    })?
    .map(|step| step.and_then(|step| pulled(db, step)))
    .collect()
}

/// Operational step `step` with, when it names a pull request, that pull request as the inbox's
/// events tell it, its status from them, and the pull request's title when it has none.
fn pulled(db: &Connection, mut step: Value) -> rusqlite::Result<Value> {
    let Some(resource) = step["pull_request"].as_str().map(str::to_owned) else {
        return Ok(step);
    };
    let subject = resource.trim_start_matches("github:");
    let read = listing::pull_request_at(db, subject)?.unwrap_or(Value::Null);
    let checks = read["checks"].as_array().cloned().unwrap_or_default();
    let review = read["review"].as_str();
    let (repo, number) = subject.rsplit_once('#').unwrap_or((subject, ""));
    // The newest poll's error of a repository the inbox has no event of, such as a mistyped one.
    let error: Option<String> = match read.is_null() {
        true => db
            .query_row(
                "SELECT error FROM intake_repos WHERE repo = ?1 ORDER BY polled DESC LIMIT 1",
                [repo],
                |row| row.get(0),
            )
            .optional()?
            .flatten(),
        false => None,
    };
    let status = match read["state"].as_str() {
        Some(ended @ ("merged" | "closed")) => ended.to_owned(),
        _ if !step["done_at"].is_null() => "done".to_owned(),
        Some(_) => pull_status(read["draft"] == true, review, &checks),
        None if error.is_some() => "repository read failing".to_owned(),
        None => "not seen yet".to_owned(),
    };
    if step["title"] == "" {
        step["title"] = read["title"]
            .as_str()
            .map_or_else(|| json!(subject), |title| json!(title));
    }
    step["status"] = json!(status);
    if let Some(error) = error {
        step["error"] = json!(error);
    }
    step["pull_requests"] = json!([{
        "pull_request": resource,
        "number": number.parse::<u64>().ok(),
        "url": format!("https://github.com/{repo}/pull/{number}"),
        "title": read["title"],
        "state": read["state"],
        "review": review,
        "draft": read["draft"] == true,
        "checks": checks,
    }]);
    Ok(step)
}

/// Batch `key`'s notes, oldest first.
fn notes(db: &Connection, key: &str) -> rusqlite::Result<Vec<Value>> {
    db.prepare(
        "SELECT json_object('id', id, 'text', text, 'by', by, 'written', written)
         FROM runbook_notes WHERE batch = ?1 ORDER BY written, id",
    )?
    .query_map([key], |row| {
        let note: String = row.get(0)?;
        Ok(serde_json::from_str(&note).expect("SQLite writes JSON"))
    })?
    .collect()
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

/// One stack of entries, with every pull request of their tasks, bottom first. Its id is its
/// bottom entry's.
fn step(db: &Connection, chain: &[&Value]) -> rusqlite::Result<Value> {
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
                open = Some(pull_status(
                    read["draft"] == true,
                    review.as_deref(),
                    &checks,
                ));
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
                "draft": read["draft"] == true,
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
        "id": chain[0]["entry"],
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

/// An open pull request's status, as the pull request summary reads its checks and review. A draft
/// is never ready for a person, whatever its checks say.
pub(crate) fn pull_status(draft: bool, review: Option<&str>, checks: &[Value]) -> String {
    if draft {
        return "draft".to_owned();
    }
    let conclusion = |check: &Value| check["conclusion"].as_str().map(str::to_owned);
    let failing: Vec<&Value> = checks
        .iter()
        .filter(|check| {
            conclusion(check)
                .is_some_and(|it| !["success", "skipped", "neutral", "cancelled"].contains(&&*it))
        })
        .collect();
    // A cancelled check needs a rerun, not a fix.
    let cancelled = checks
        .iter()
        .filter(|check| conclusion(check).as_deref() == Some("cancelled"))
        .count();
    let running = checks.iter().any(|check| conclusion(check).is_none());
    match (failing.as_slice(), review) {
        ([one], _) => format!("{} failing", one["name"].as_str().unwrap_or("a check")),
        ([_, _, ..], _) => format!("{} checks failing", failing.len()),
        _ if cancelled == 1 => "1 check cancelled".to_owned(),
        _ if cancelled > 1 => format!("{cancelled} checks cancelled"),
        (_, Some("changes_requested")) => "changes requested".to_owned(),
        _ if running => "CI running".to_owned(),
        (_, Some("approved")) => "ready to merge".to_owned(),
        _ => "ready to review".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{arrange, chains, pull_status};
    use serde_json::json;

    #[test]
    fn an_open_pull_request_reads_draft_then_failing_then_changes_then_running_then_ready() {
        let check = |name: &str, conclusion: Option<&str>| json!({ "name": name, "conclusion": conclusion });
        let green = [
            check("test", Some("success")),
            check("lint", Some("skipped")),
        ];
        let statuses = [
            pull_status(false, Some("approved"), &[check("lint", Some("failure"))]),
            pull_status(
                false,
                None,
                &[check("a", Some("failure")), check("b", Some("timed_out"))],
            ),
            pull_status(false, Some("changes_requested"), &[check("test", None)]),
            pull_status(false, Some("approved"), &[check("test", None)]),
            pull_status(false, Some("approved"), &green),
            pull_status(false, Some("commented"), &green),
            pull_status(false, None, &[]),
            pull_status(false, Some("approved"), &[check("test", Some("cancelled"))]),
            pull_status(
                false,
                None,
                &[check("a", Some("cancelled")), check("b", Some("failure"))],
            ),
            pull_status(true, Some("approved"), &green),
            pull_status(true, None, &[check("lint", Some("failure"))]),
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
                "1 check cancelled",
                "b failing",
                "draft",
                "draft",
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

    #[test]
    fn stack_steps_the_stored_order_leaves_out_keep_their_place_among_the_ones_it_names() {
        let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();

        let order = arrange(
            &ids(&["s2", "e1", "s1", "gone", "e3"]),
            &ids(&["e1", "e2", "e3", "e4"]),
            &ids(&["s1", "s2", "s3"]),
        );

        assert_eq!(order, ["s2", "e1", "s1", "e2", "e3", "e4", "s3"]);
    }
}
