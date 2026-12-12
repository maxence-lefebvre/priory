use super::*;
use serde_json::json;

/// A plan approval, an approval of an irreversible step, and that step, which runs on the approval.
fn workflow() -> Workflow {
    serde_json::from_value(json!({
        "start": "approve-plan",
        "steps": [
            {"id": "approve-plan", "decides": "human", "effect": "none",
             "options": ["approved", "rejected"],
             "next": {"approved": "implement", "rejected": "stop"}},
            {"id": "implement", "decides": "model", "agent": "implementer", "prompt": "Implement.",
             "effect": "reversible", "next": {"passed": "approve-pr", "failed": "stop"}},
            {"id": "approve-pr", "decides": "human", "effect": "none", "approves": ["open-pr"],
             "options": ["open", "stop"], "next": {"open": "open-pr", "stop": "stop"}},
            {"id": "open-pr", "decides": "code", "action": "open-pr", "effect": "irreversible",
             "next": {"opened": "done", "failed": "stop"}},
        ],
    }))
    .unwrap()
}

#[test]
fn the_recorder_keeps_each_step_whose_asks_only_a_person_answers() {
    let mut db = memory();
    db.execute(
        "INSERT INTO undelegable_asks (workflow, step, why) VALUES ('gone', 'old', 'stale')",
        [],
    )
    .unwrap();
    let workflows = BTreeMap::from([(
        "implement".to_owned(),
        Loaded {
            file: Default::default(),
            value: workflow(),
            lines: Default::default(),
        },
    )]);

    undelegable_asks(&mut db, &workflows).unwrap();

    let rows: Vec<(String, String, String)> = db
        .prepare("SELECT workflow, step, why FROM undelegable_asks ORDER BY step")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        vec![
            (
                "implement".to_owned(),
                "approve-pr".to_owned(),
                "step approve-pr approves irreversible step open-pr".to_owned()
            ),
            (
                "implement".to_owned(),
                "open-pr".to_owned(),
                "it was asked inside irreversible step open-pr, which runs on a person's approval"
                    .to_owned()
            ),
        ]
    );
}
