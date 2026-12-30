//! Another runner's hold, as the `spec` of its held message gives it: the conditions a takeover
//! carries over, and the reason a view shows on that runner's held task.

use super::Condition;
use serde_json::{Value, json};

/// The reason and conditions `spec` names, a person's when it names none it knows.
pub(super) fn conditions(spec: &Value) -> (String, Vec<Condition>) {
    let text = |value: &Value, field: &str| value[field].as_str().map(str::to_owned);
    let reason = text(spec, "reason").unwrap_or_else(|| "given held".to_owned());
    let mut conditions: Vec<Condition> = spec["conditions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|condition| {
            let kind = text(condition, "kind")?;
            let mut read = Condition {
                kind: kind.clone(),
                ..Condition::default()
            };
            match kind.as_str() {
                "person" => {}
                "time" => read.until = Some(text(condition, "until")?),
                "task" => read.resource = Some(text(condition, "key")?),
                "merge" => {
                    read.resource = Some(text(condition, "resource")?);
                    read.if_closed = text(condition, "if_closed")
                        .filter(|known| ["release", "drop", "ask"].contains(&known.as_str()));
                    read.if_closed.get_or_insert_with(|| "ask".to_owned());
                }
                "blockers" | "issue" | "parked" => {
                    read.resource = Some(text(condition, "resource")?)
                }
                _ => return None,
            }
            Some(read)
        })
        .collect();
    if conditions.is_empty() {
        conditions.push(Condition {
            kind: "person".to_owned(),
            ..Condition::default()
        });
    }
    (reason, conditions)
}

/// Sets `reason` and `conditions` on another runner's `task` from `spec`, the hold its held
/// message last said, as a local held task shows them. A task that is not held, or a spec from a
/// build before held specs, sets neither.
pub(crate) fn show(task: &mut Value, spec: Option<&str>) {
    let Some(spec) = spec.and_then(|spec| serde_json::from_str::<Value>(spec).ok()) else {
        return;
    };
    if spec.is_null() || task["state"] != "held" {
        return;
    }
    let (reason, conditions) = conditions(&spec);
    let texts: Vec<String> = conditions.iter().map(Condition::text).collect();
    task["reason"] = json!(format!("held: {reason}, {}", texts.join(" and ")));
    task["conditions"] = conditions
        .iter()
        .map(|condition| {
            json!({ "id": null, "kind": condition.kind, "until": condition.until, "task": null,
                "resource": condition.resource, "met": null, "met_as": null })
        })
        .collect();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(state: &str, spec: Value) -> Value {
        let mut task = json!({ "state": state });
        show(&mut task, Some(&spec.to_string()));
        task
    }

    #[test]
    fn a_held_tasks_spec_reads_as_its_local_reason_and_conditions() {
        let task = shown(
            "held",
            json!({ "reason": "one deploy PR per day", "conditions": [
                { "kind": "time", "until": "2026-12-23T00:00:00Z" },
                { "kind": "task", "key": "github:o/r#2" },
                { "kind": "issue", "resource": "linear:ENG-1" },
                { "kind": "merge", "resource": "o/r#3", "if_closed": "drop" },
                { "kind": "blockers", "resource": "ENG-2" },
                { "kind": "parked", "resource": "o/r#4" },
            ] }),
        );
        assert_eq!(
            task["reason"],
            "held: one deploy PR per day, until 2026-12-23T00:00:00Z and until github:o/r#2 ends \
             and until ENG-1 is Done or Canceled and until o/r#3 merges, and drops it if it \
             closes unmerged and until ENG-2 has no open blocker and until a comment or review \
             trigger fires on o/r#4"
        );
        assert_eq!(task["conditions"].as_array().unwrap().len(), 6);
        assert_eq!(
            task["conditions"][1],
            json!({ "id": null, "kind": "task", "until": null, "task": null, "resource": "github:o/r#2",
                "met": null, "met_as": null })
        );
    }

    #[test]
    fn a_spec_with_no_condition_it_knows_reads_as_a_persons_hold() {
        let task = shown(
            "held",
            json!({ "reason": "later", "conditions": [{ "kind": "unknown" }] }),
        );
        assert_eq!(task["reason"], "held: later, until a person releases it");
        assert_eq!(task["conditions"][0]["kind"], "person");
    }

    #[test]
    fn a_task_not_held_or_with_no_spec_shows_no_reason() {
        let spec = json!({ "reason": "later", "conditions": [] });
        assert!(shown("queued", spec).get("reason").is_none());
        assert!(shown("held", Value::Null).get("reason").is_none());
        let mut task = json!({ "state": "held" });
        show(&mut task, None);
        assert!(task.get("reason").is_none());
    }
}
