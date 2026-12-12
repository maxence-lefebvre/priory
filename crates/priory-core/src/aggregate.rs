//! Aggregates on the desk: two or more open asks at one human step of one workflow show as one row
//! (docs/design/desk-alerts.md#aggregation-many-similar-asks-as-one-row).

use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

/// The workflow, the human step and the ask's order among the warnings that its members share.
type Key = (String, String, String);

/// The desk's `aggregates`, oldest first: one per human step of a workflow where two or more of
/// `items`' open asks of one order wait, each with its `members`' ids oldest first. A snoozed ask,
/// another runner's ask, an agent's ask and a batch entry's ask join none.
pub(crate) fn aggregates(db: &Connection, items: &[Value]) -> rusqlite::Result<Vec<Value>> {
    let mut step = db.prepare(
        "SELECT tasks.workflow, asks.step FROM asks JOIN tasks ON tasks.id = asks.task
         WHERE asks.id = ?1 AND asks.name IS NULL AND asks.kind = 'step'
           AND tasks.batch_entry IS NULL",
    )?;
    let mut groups: Vec<(Key, Vec<&Value>)> = Vec::new();
    for item in items {
        let Some(ask) = item["id"].as_i64().filter(|_| {
            item["kind"] == "ask" && item["task"].is_i64() && item["snoozed_until"].is_null()
        }) else {
            continue;
        };
        let Some((workflow, at)) = step
            .query_row([ask], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?
        else {
            continue;
        };
        let key = (
            workflow,
            at,
            item["ask_order"].as_str().unwrap_or("ask").to_owned(),
        );
        match groups.iter_mut().find(|(group, _)| *group == key) {
            Some((_, members)) => members.push(item),
            None => groups.push((key, vec![item])),
        }
    }
    let mut aggregates: Vec<Value> = groups
        .into_iter()
        .filter(|(_, members)| members.len() >= 2)
        .map(|((workflow, step, order), mut members)| {
            members.sort_by(|a, b| a["since"].as_str().cmp(&b["since"].as_str()));
            let count = members.len();
            let noun = match order.as_str() {
                "plan" => "plans",
                "review" => "reviews",
                _ => "asks",
            };
            json!({
                "kind": "aggregate", "priority": "warning", "workflow": workflow, "step": step,
                "count": count, "title": format!("{count} {noun} wait at {step}"),
                "since": members[0]["since"],
                "members": members.iter().map(|member| member["id"].clone()).collect::<Vec<_>>(),
            })
        })
        .collect();
    aggregates.sort_by(|a, b| a["since"].as_str().cmp(&b["since"].as_str()));
    Ok(aggregates)
}

/// The title of the aggregate open ask `ask` belongs to now, with its count, for that ask's push.
pub(crate) fn title(db: &Connection, ask: i64) -> rusqlite::Result<Option<String>> {
    let items = crate::listing::rows(db, &crate::listing::desk_items(), [])?;
    let items = items.as_array().map_or(&[][..], Vec::as_slice);
    Ok(aggregates(db, items)?
        .into_iter()
        .find(|aggregate| {
            aggregate["members"]
                .as_array()
                .is_some_and(|members| members.contains(&json!(ask)))
        })
        .and_then(|aggregate| aggregate["title"].as_str().map(str::to_owned)))
}

/// The rows `priory desk` prints: `desk`'s `items`, with each aggregate's row in place of its
/// members, at its oldest member's place.
pub fn desk_rows(desk: &Value) -> Value {
    let aggregates = desk["aggregates"].as_array().map_or(&[][..], Vec::as_slice);
    let of = |item: &Value| {
        aggregates.iter().find(|aggregate| {
            item["kind"] == "ask"
                && aggregate["members"]
                    .as_array()
                    .is_some_and(|members| members.contains(&item["id"]))
        })
    };
    let rows = desk["items"].as_array().map_or(&[][..], Vec::as_slice);
    let mut shown = Vec::new();
    let mut printed = Vec::new();
    for item in rows {
        let Some(aggregate) = of(item) else {
            printed.push(item.clone());
            continue;
        };
        if shown.contains(&aggregate) {
            continue;
        }
        shown.push(aggregate);
        let members: Vec<String> = aggregate["members"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|member| member.to_string().trim_matches('"').to_owned())
            .collect();
        printed.push(json!({
            "since": aggregate["since"], "priority": aggregate["priority"], "kind": "aggregate",
            "id": format!("{}/{}", aggregate["workflow"].as_str().unwrap_or_default(),
                aggregate["step"].as_str().unwrap_or_default()),
            "what": format!("{}: asks {}; answer each with `priory answer`",
                aggregate["title"].as_str().unwrap_or_default(), members.join(", ")),
        }));
    }
    Value::Array(printed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listing::{desk_items, rows};

    /// Tasks 1 to 4 of workflow `build`, task 5 of workflow `fix`, each open in its own step.
    fn setup() -> Connection {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source) VALUES
               ('cli:1', 'build', 'approve-plan', 'waiting', 'cli', 'a'),
               ('cli:2', 'build', 'approve-plan', 'waiting', 'cli', 'a'),
               ('cli:3', 'build', 'approve-plan', 'waiting', 'cli', 'a'),
               ('cli:4', 'build', 'approve-merge', 'waiting', 'cli', 'a'),
               ('cli:5', 'fix', 'approve-plan', 'waiting', 'cli', 'a');",
        )
        .unwrap();
        db
    }

    fn ask(db: &Connection, task: i64, step: &str, created: &str) {
        db.execute(
            "INSERT INTO asks (task, step, kind, question, options, created)
             VALUES (?1, ?2, 'step', 'Approve?', '[\"yes\",\"no\"]', ?3)",
            rusqlite::params![task, step, created],
        )
        .unwrap();
    }

    fn desk(db: &Connection) -> Vec<Value> {
        let items = rows(db, &desk_items(), []).unwrap();
        aggregates(db, items.as_array().unwrap()).unwrap()
    }

    #[test]
    fn two_plans_at_one_step_make_one_aggregate_with_both_members() {
        let db = setup();
        ask(&db, 2, "approve-plan", "2026-12-01T10:05:00Z");
        ask(&db, 1, "approve-plan", "2026-12-01T10:00:00Z");

        let aggregates = desk(&db);

        assert_eq!(
            aggregates,
            vec![json!({
                "kind": "aggregate", "priority": "warning", "workflow": "build",
                "step": "approve-plan", "count": 2, "title": "2 plans wait at approve-plan",
                "since": "2026-12-01T10:00:00Z", "members": [2, 1],
            })]
        );
    }

    #[test]
    fn one_plan_stays_a_plain_row() {
        let db = setup();
        ask(&db, 1, "approve-plan", "2026-12-01T10:00:00Z");

        assert_eq!(desk(&db), Vec::<Value>::new());
    }

    #[test]
    fn asks_at_different_steps_or_workflows_never_aggregate() {
        let db = setup();
        ask(&db, 1, "approve-plan", "2026-12-01T10:00:00Z");
        ask(&db, 4, "approve-merge", "2026-12-01T10:01:00Z");
        ask(&db, 5, "approve-plan", "2026-12-01T10:02:00Z");

        assert_eq!(desk(&db), Vec::<Value>::new());
    }

    #[test]
    fn an_irreversible_ask_and_a_plan_at_one_step_stay_apart() {
        let db = setup();
        ask(&db, 1, "approve-plan", "2026-12-01T10:00:00Z");
        ask(&db, 2, "approve-plan", "2026-12-01T10:01:00Z");
        db.execute(
            "UPDATE asks SET command = json_object('argv', json_array('deploy'), 'runs', json_array('deploy'))
             WHERE task = 2",
            [],
        )
        .unwrap();

        assert_eq!(desk(&db), Vec::<Value>::new());
    }
}
