//! Aggregates on the desk: two or more open asks at one human step of one workflow show as one row
//! (docs/daemon/desk.md#aggregates).

use rusqlite::Connection;
use serde_json::{Value, json};

/// The workflow, the human step and the ask's order among the warnings that its members share.
type Key = (String, String, String);

/// The longest a member's question runs in a desk row before it is cut.
const SHORT: usize = 60;

/// The desk's `aggregates`, oldest first: one per human step of a workflow where two or more of
/// `items`' open asks of one order wait, each with its `members`' ids and their `questions`, short,
/// oldest first. A snoozed ask, another runner's ask, an agent's ask and a batch entry's ask join
/// none. Nor does an ask only a person answers, so its row keeps its own command and step: an ask
/// whose answer lets an irreversible step run, an ask that runs a command, and an ask at a step
/// `explain::undelegable` refuses, as the daemon recorded in `undelegable_asks`.
pub(crate) fn aggregates(db: &Connection, items: &[Value]) -> rusqlite::Result<Vec<Value>> {
    let joins = |item: &&Value| {
        item["kind"] == "ask"
            && item["id"].is_i64()
            && item["task"].is_i64()
            && item["snoozed_until"].is_null()
            && item["ask_order"] != "irreversible"
    };
    let ids: Vec<Value> = items
        .iter()
        .filter(joins)
        .map(|item| item["id"].clone())
        .collect();
    let steps = crate::listing::by_id(
        db,
        "SELECT asks.id, tasks.workflow, asks.step, asks.question FROM asks
         JOIN tasks ON tasks.id = asks.task
         WHERE asks.id IN (SELECT value FROM json_each(?1)) AND asks.name IS NULL
           AND asks.kind = 'step' AND tasks.batch_entry IS NULL AND asks.command IS NULL
           AND NOT EXISTS (SELECT 1 FROM undelegable_asks AS person
             WHERE person.workflow = tasks.workflow AND person.step = asks.step)",
        &ids,
    )?;
    let mut groups: Vec<(Key, Vec<(&Value, String)>)> = Vec::new();
    for item in items.iter().filter(joins) {
        let Some(step) = steps.get(&item["id"].to_string()) else {
            continue;
        };
        let text = |name: &str| step[name].as_str().unwrap_or_default().to_owned();
        let key = (
            text("workflow"),
            text("step"),
            item["ask_order"].as_str().unwrap_or("ask").to_owned(),
        );
        let member = (item, short(&text("question")));
        match groups.iter_mut().find(|(group, _)| *group == key) {
            Some((_, members)) => members.push(member),
            None => groups.push((key, vec![member])),
        }
    }
    let mut aggregates: Vec<Value> = groups
        .into_iter()
        .filter(|(_, members)| members.len() >= 2)
        .map(|((workflow, step, order), mut members)| {
            members.sort_by(|(a, _), (b, _)| a["since"].as_str().cmp(&b["since"].as_str()));
            let count = members.len();
            let noun = match order.as_str() {
                "plan" => "plans",
                "review" => "reviews",
                _ => "asks",
            };
            json!({
                "kind": "aggregate", "priority": "warning", "workflow": workflow, "step": step,
                "count": count, "title": format!("{count} {noun} wait at {step}"),
                "since": members[0].0["since"],
                "members": members.iter().map(|(member, _)| member["id"].clone()).collect::<Vec<_>>(),
                "questions": members.iter().map(|(_, question)| question.as_str()).collect::<Vec<_>>(),
            })
        })
        .collect();
    aggregates.sort_by(|a, b| a["since"].as_str().cmp(&b["since"].as_str()));
    Ok(aggregates)
}

/// `question`'s first line, cut to `SHORT` characters.
fn short(question: &str) -> String {
    let line = question.lines().next().unwrap_or_default().trim();
    match line.char_indices().nth(SHORT) {
        Some((at, _)) => format!("{}...", line[..at].trim_end()),
        None => line.to_owned(),
    }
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
/// members, and each chain of planned holds in place of its `held` rows, at its oldest one's place.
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
        let questions = aggregate["questions"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        let members: Vec<String> = aggregate["members"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(at, member)| {
                let id = member.to_string().trim_matches('"').to_owned();
                match questions.get(at).and_then(Value::as_str) {
                    Some(question) => format!("{id} {question}"),
                    None => id,
                }
            })
            .collect();
        printed.push(json!({
            "since": aggregate["since"], "priority": aggregate["priority"], "kind": "aggregate",
            "id": format!("{}/{}", aggregate["workflow"].as_str().unwrap_or_default(),
                aggregate["step"].as_str().unwrap_or_default()),
            "what": format!("{}: {}; answer each with `priory answer`",
                aggregate["title"].as_str().unwrap_or_default(), members.join("; ")),
        }));
    }
    Value::Array(crate::planned::desk_rows(desk, printed))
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
                "questions": ["Approve?", "Approve?"],
            })]
        );
    }

    #[test]
    fn two_irreversible_asks_at_one_step_stay_two_rows() {
        let db = setup();
        db.execute(
            "INSERT INTO irreversible_asks (workflow, step) VALUES ('build', 'approve-plan')",
            [],
        )
        .unwrap();
        ask(&db, 1, "approve-plan", "2026-12-01T10:00:00Z");
        ask(&db, 2, "approve-plan", "2026-12-01T10:01:00Z");

        assert_eq!(desk(&db), Vec::<Value>::new());
    }

    #[test]
    fn asks_at_a_step_that_approves_an_irreversible_step_never_aggregate() {
        let db = setup();
        db.execute(
            "INSERT INTO undelegable_asks (workflow, step, why) VALUES
               ('build', 'approve-plan', 'step approve-plan approves irreversible step open-pr')",
            [],
        )
        .unwrap();
        ask(&db, 1, "approve-plan", "2026-12-01T10:00:00Z");
        ask(&db, 2, "approve-plan", "2026-12-01T10:01:00Z");

        assert_eq!(desk(&db), Vec::<Value>::new());
    }

    #[test]
    fn asks_inside_an_irreversible_step_a_person_approved_never_aggregate() {
        let db = setup();
        db.execute_batch(
            "UPDATE tasks SET step = 'open-pr' WHERE id IN (1, 2);
             INSERT INTO undelegable_asks (workflow, step, why) VALUES ('build', 'open-pr',
               'it was asked inside irreversible step open-pr, which runs on a person''s approval');",
        )
        .unwrap();
        ask(&db, 1, "open-pr", "2026-12-01T10:00:00Z");
        ask(&db, 2, "open-pr", "2026-12-01T10:01:00Z");

        assert_eq!(desk(&db), Vec::<Value>::new());
    }

    #[test]
    fn a_desk_row_lists_each_member_with_its_question_cut_short() {
        let db = setup();
        ask(&db, 1, "approve-plan", "2026-12-01T10:00:00Z");
        ask(&db, 2, "approve-plan", "2026-12-01T10:01:00Z");
        db.execute(
            "UPDATE asks SET question = ?1 WHERE task = 2",
            [format!(
                "Approve {}?\nThe plan follows.",
                "the long plan ".repeat(6)
            )],
        )
        .unwrap();
        let items = rows(&db, &desk_items(), []).unwrap();
        let aggregates = aggregates(&db, items.as_array().unwrap()).unwrap();

        let rows = desk_rows(&json!({ "items": items, "aggregates": aggregates }));

        assert_eq!(
            rows[0]["what"],
            "2 plans wait at approve-plan: 1 Approve?; \
             2 Approve the long plan the long plan the long plan the long p...; \
             answer each with `priory answer`"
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
