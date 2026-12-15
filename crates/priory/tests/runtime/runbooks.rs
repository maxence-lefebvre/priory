//! A batch's runbook on the log: a person's writes on one runner reach every other runner
//! (docs/design/cockpit-patterns.md#where-a-runbook-is-stored).

use super::*;
use serde_json::Value;

const BATCH: &str = "batch:2026-11-21-1";

impl Setup {
    /// `priory runbook VERB` on this test's factory and `BATCH`, with `args` after them, by ana.
    fn runbook(&self, verb: &str, args: &[&str]) {
        let factory = self.dir.join("factory");
        let mut all = vec!["runbook", verb, factory.to_str().unwrap(), BATCH];
        all.extend_from_slice(args);
        all.extend(["--by", "ana"]);
        let sent = self.priory(&all);
        assert!(sent.status.success(), "{sent:?}");
    }

    /// Polls `priory runbook show --json` until `done` holds for its steps, and returns them.
    #[track_caller]
    fn until_steps(&self, done: impl Fn(&[Value]) -> bool) -> Vec<Value> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let shown = self.priory(&["runbook", "show", BATCH, "--json"]);
            let steps = serde_json::from_slice::<Value>(&shown.stdout)
                .map(|shown| shown["steps"].as_array().cloned().unwrap_or_default())
                .unwrap_or_default();
            if shown.status.success() && done(&steps) {
                return steps;
            }
            assert!(
                Instant::now() < deadline,
                "timed out on the runbook: {shown:?}\ndaemon: {}",
                fs::read_to_string(self.dir.join("daemon.log")).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Each step's id, status and gates, as `after moment met`.
fn summary(steps: &[Value]) -> Vec<(String, String, Vec<String>)> {
    steps
        .iter()
        .map(|step| {
            let gates = step["gates"]
                .as_array()
                .unwrap()
                .iter()
                .map(|gate| format!("{} {} {}", gate["after"], gate["moment"], gate["met"]))
                .collect();
            let text = |field: &str| step[field].as_str().unwrap().to_owned();
            (text("id"), text("status"), gates)
        })
        .collect()
}

#[test]
fn a_step_and_a_gate_added_on_one_runner_reach_the_other_which_reads_their_move_and_done() {
    let mut a = runner("runbook", "a", None);
    let mut b = runner("runbook", "b", Some(&a));
    a.start();
    b.start();
    listening(&a);
    listening(&b);

    a.runbook(
        "add",
        &[
            "--title",
            "Apply the quota table",
            "--kind",
            "apply",
            "--env",
            "infra",
            "--command",
            "terraform apply",
        ],
    );
    a.until_steps(|steps| steps.len() == 1);
    a.runbook(
        "add",
        &["--title", "Turn the quota flag on", "--kind", "flag"],
    );
    a.until_steps(|steps| steps.len() == 2);
    a.runbook("gate", &["s2", "--after", "s1"]);

    let steps = b.until_steps(|steps| summary(steps).iter().any(|step| !step.2.is_empty()));
    assert_eq!(
        summary(&steps),
        [
            ("s1".into(), "to do".into(), vec![]),
            (
                "s2".into(),
                "to do".into(),
                vec![r#""s1" "start" false"#.to_owned()]
            ),
        ]
    );
    assert_eq!(
        [
            &steps[0]["operation"],
            &steps[0]["environment"],
            &steps[0]["command"],
            &steps[0]["by"]
        ],
        [
            &json!("apply"),
            &json!("infra"),
            &json!("terraform apply"),
            &json!("ana")
        ]
    );

    a.runbook("move", &["s2", "--top"]);
    a.runbook("done", &["s1", "--version", "v2026.11.21"]);

    let steps = b.until_steps(|steps| {
        steps.len() == 2 && steps[0]["id"] == "s2" && steps[1]["status"] == "done"
    });
    assert_eq!(
        summary(&steps),
        [
            (
                "s2".into(),
                "to do".into(),
                vec![r#""s1" "start" true"#.to_owned()]
            ),
            ("s1".into(), "done".into(), vec![]),
        ]
    );
    assert_eq!(
        (&steps[1]["done_by"], &steps[1]["version"]),
        (&json!("ana"), &json!("v2026.11.21"))
    );
}

#[test]
fn a_runbook_message_from_a_runner_without_a_runner_file_is_refused() {
    let mut b = runner("runbook-unknown", "b", None);
    for (runner, step) in [("c", "s1"), ("a", "s2")] {
        b.publish(&Message::new(
            "priory.runbook.step",
            json!({ "batch": BATCH, "by": "ana", "runner": runner, "step": step,
                    "kind": "command", "title": "Run the backfill" }),
        ));
    }
    b.start();

    let inbox = b.until("inbox", |rows| {
        rows.iter()
            .filter(|row| row[1] == "priory.runbook.step")
            .count()
            == 2
    });

    let outcomes: Vec<&str> = inbox
        .iter()
        .filter(|row| row[1] == "priory.runbook.step")
        .map(|row| row[4].as_str())
        .collect();
    assert_eq!(outcomes, ["refused", "noted"], "{inbox:?}");
    let steps = b.until_steps(|steps| !steps.is_empty());
    assert_eq!(summary(&steps), [("s2".into(), "to do".into(), vec![])]);
}
