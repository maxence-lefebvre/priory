use super::*;

/// A factory whose queue takes turns by `fair`, with `lanes` as its `lanes.toml`.
fn fair_by(name: &str, fair: &str, lanes: &str) -> Setup {
    let setup = Setup::new(name);
    let settings = format!("name = \"demo\"\n\n[queue]\nfair = \"{fair}\"\n");
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    fs::write(setup.dir.join("factory/lanes.toml"), lanes).unwrap();
    setup
}

fn places(setup: &Setup) -> Vec<String> {
    queue(setup)
        .into_iter()
        .map(|[id, _, _, place]| format!("{id} {place}"))
        .collect()
}

#[test]
fn a_lane_of_weight_two_takes_two_turns_for_each_turn_of_another() {
    let mut setup = fair_by("fair-weight", "lane", "[lane.\"a/x\"]\nweight = 2\n");
    for (issue, lane) in [
        (42, "a/x"),
        (43, "a/x"),
        (44, "a/x"),
        (45, "a/x"),
        (46, "b/y"),
        (47, "b/y"),
    ] {
        setup.publish(&requested_lane(issue, lane));
    }
    // Room for one run, so the runs start one after another.
    setup.memory(12);
    route(&setup);
    assert_eq!(
        places(&setup),
        ["1 1", "2 2", "5 3", "3 4", "4 5", "6 6"]
    );
    setup.calls(&vec![result("passed"); 6]);

    setup.start();

    setup.until("tasks", |rows| with(rows, 4, "done") == 6);
    let started: Vec<_> = setup
        .rows("runs")
        .into_iter()
        .map(|row| row[1].clone())
        .collect();
    assert_eq!(started, ["1", "2", "5", "3", "4", "6"]);
}

#[test]
fn a_queue_fair_by_trigger_takes_turns_between_triggers_of_one_lane() {
    let setup = fair_by("fair-trigger", "trigger", "");
    for (issue, trigger) in [
        (42, "agent-label"),
        (43, "agent-label"),
        (44, "agent-label"),
        (45, "nightly"),
        (46, "nightly"),
    ] {
        let mut message = requested_lane(issue, "a/x");
        message.data["trigger"] = json!(trigger);
        setup.publish(&message);
    }

    route(&setup);

    assert_eq!(places(&setup), ["1 1", "4 2", "2 3", "5 4", "3 5"]);
}
