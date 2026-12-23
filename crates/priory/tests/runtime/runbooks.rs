//! A batch's runbook on the log: a person's writes on one runner reach every other runner
//! (docs/reference/events.md#runbooks).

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

/// Each step's id, in runbook order.
fn ids(steps: &[Value]) -> Vec<String> {
    steps
        .iter()
        .map(|step| step["id"].as_str().unwrap().to_owned())
        .collect()
}

/// Each step's title, in runbook order.
fn titles(steps: &[Value]) -> Vec<&str> {
    steps
        .iter()
        .map(|step| step["title"].as_str().unwrap())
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
    let first = ids(&a.until_steps(|steps| steps.len() == 1)).remove(0);
    a.runbook(
        "add",
        &["--title", "Turn the quota flag on", "--kind", "flag"],
    );
    let second = ids(&a.until_steps(|steps| steps.len() == 2)).remove(1);
    a.runbook("gate", &[&second, "--after", &first]);

    let steps = b.until_steps(|steps| summary(steps).iter().any(|step| !step.2.is_empty()));
    assert_eq!(
        summary(&steps),
        [
            (first.clone(), "to do".into(), vec![]),
            (
                second.clone(),
                "to do".into(),
                vec![format!(r#""{first}" "start" false"#)]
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

    a.runbook("move", &[&second, "--top"]);
    a.runbook("done", &[&first, "--version", "v2026.11.21"]);

    let steps = b.until_steps(|steps| {
        steps.len() == 2 && steps[0]["id"] == second && steps[1]["status"] == "done"
    });
    assert_eq!(
        summary(&steps),
        [
            (
                second.clone(),
                "to do".into(),
                vec![format!(r#""{first}" "start" true"#)]
            ),
            (first.clone(), "done".into(), vec![]),
        ]
    );
    assert_eq!(
        (&steps[1]["done_by"], &steps[1]["version"]),
        (&json!("ana"), &json!("v2026.11.21"))
    );
}

#[test]
fn two_adds_published_back_to_back_keep_both_steps() {
    let mut a = runner("runbook-burst", "a", None);
    // Both go on the log before the daemon folds either.
    a.runbook("add", &["--title", "Apply the quota table"]);
    a.runbook("add", &["--title", "Turn the quota flag on"]);
    a.start();

    let steps = a.until_steps(|steps| steps.len() == 2);
    assert_eq!(
        titles(&steps),
        ["Apply the quota table", "Turn the quota flag on"]
    );
    assert_ne!(steps[0]["id"], steps[1]["id"]);
}

#[test]
fn two_runners_adding_at_once_both_keep_their_steps_and_end_with_equal_runbooks() {
    let mut a = runner("runbook-both", "a", None);
    let mut b = runner("runbook-both", "b", Some(&a));
    a.start();
    b.start();
    listening(&a);
    listening(&b);

    a.runbook("add", &["--title", "Apply the quota table"]);
    b.runbook("add", &["--title", "Turn the quota flag on"]);

    let on_a = a.until_steps(|steps| steps.len() == 2);
    let on_b = b.until_steps(|steps| steps.len() == 2);
    assert_eq!(on_a, on_b);
    let mut both = titles(&on_a);
    both.sort_unstable();
    assert_eq!(both, ["Apply the quota table", "Turn the quota flag on"]);
}

#[test]
fn a_runbook_message_from_a_runner_without_a_runner_file_is_refused() {
    let mut b = runner("runbook-unknown", "b", None);
    let mut kept = String::new();
    for runner in ["c", "a"] {
        let message = Message::new(
            "priory.runbook.step",
            json!({ "batch": BATCH, "by": "ana", "runner": runner, "kind": "command",
                    "title": "Run the backfill" }),
        );
        let hex = message.id.simple().to_string();
        kept = format!("s{}", &hex[hex.len() - 6..]);
        b.publish(&message);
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
    assert_eq!(summary(&steps), [(kept, "to do".into(), vec![])]);
}

#[test]
fn a_runbook_opened_on_a_runner_shows_on_a_view_only_machine_with_the_same_step_ids() {
    const KEY: &str = "runbook:review-the-invoice-api";
    let mut a = runner("runbook-standalone", "a", None);
    let mut laptop = runner("runbook-standalone", "laptop", Some(&a));
    with_serve(&laptop);
    a.start();
    listening(&a);
    laptop.start_viewing(T0);
    let factory = a.dir.join("factory");
    let factory = factory.to_str().unwrap();
    let opened = a.priory(&[
        "runbook",
        "new",
        factory,
        "--title",
        "Review the invoice API",
        "--issue",
        "linear:ENG-412",
        "--by",
        "ana",
    ]);
    assert!(opened.status.success(), "{opened:?}");
    assert_eq!(String::from_utf8_lossy(&opened.stdout).trim(), KEY);
    let shown = |setup: &Setup, done: &dyn Fn(&Value) -> bool| -> Value {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let read = setup.priory(&["runbook", "show", KEY, "--json"]);
            if let Ok(shown) = serde_json::from_slice::<Value>(&read.stdout)
                && read.status.success()
                && done(&shown)
            {
                return shown;
            }
            assert!(Instant::now() < deadline, "timed out on {KEY}: {read:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    shown(&a, &|_| true);
    for title in ["Run the backfill", "Turn the flag on"] {
        let added = a.priory(&[
            "runbook", "add", factory, KEY, "--title", title, "--by", "ana",
        ]);
        assert!(added.status.success(), "{added:?}");
    }

    let on_a = shown(&a, &|shown| shown["total"] == 2);
    let on_laptop = shown(&laptop, &|shown| shown["total"] == 2);
    assert_eq!(
        ids(on_laptop["steps"].as_array().unwrap()),
        ids(on_a["steps"].as_array().unwrap())
    );
    assert_eq!(
        (&on_laptop["runbook"]["issue"], &on_laptop["runbook"]["by"]),
        (&json!("linear:ENG-412"), &json!("ana"))
    );

    let closed = a.priory(&[
        "runbook",
        "close",
        factory,
        KEY,
        "--reason",
        "done\u{1b}[2J",
        "--by",
        "ana",
    ]);
    assert!(closed.status.success(), "{closed:?}");
    for setup in [&a, &laptop] {
        shown(setup, &|shown| !shown["runbook"]["closed"].is_null());
    }
    let table = a.priory(&["runbook", "show", KEY]);
    assert!(
        table.status.success()
            && String::from_utf8_lossy(&table.stderr).contains(&format!("{KEY} was closed at "))
            && !String::from_utf8_lossy(&table.stderr).contains('\u{1b}'),
        "{table:?}"
    );
    let refused = a.priory(&[
        "runbook", "add", factory, KEY, "--title", "Too late", "--by", "ana",
    ]);
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(
        !refused.status.success() && said.contains("is closed"),
        "{refused:?}"
    );
}
