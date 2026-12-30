use super::*;

/// The list call alone: its statuses' path starts the same.
const LIST: &str = "repos/acme/shop/deployments -X";

/// A runner's posting of a deploy hold's watch on `sha` in acme/shop's production.
fn posting(runner: &str, sha: &str) -> Message {
    Message::new(
        "priory.watch.posted",
        json!({
            "runner": runner,
            "watches": [{
                "resource": format!("github:acme/shop@deploy:production:{sha}"),
                "since": "2026-12-20T10:00:00Z",
                "rank": 0
            }]
        }),
    )
    .subject(runner)
}

#[test]
fn two_runners_waiting_on_one_environment_share_its_reads_and_its_events() {
    let setup = Setup::new("deployments-two-runners", &[]);
    for runner in ["a", "b"] {
        write(
            &setup.dir.join(format!("factory/runners/{runner}.toml")),
            "platform = { os = \"linux\" }\n",
        );
    }
    let at = "2026-12-24T10:00:00Z";
    setup.answer(&[
        (
            "repos/acme/shop/deployments/9/statuses",
            json!([{ "state": "success", "created_at": at }]),
        ),
        (
            "repos/acme/shop/deployments",
            json!([{ "id": 9, "sha": "cccccccccccccccccccccccccccccccccccccccc", "ref": "v2.0.0",
                "environment": "production", "updated_at": at }]),
        ),
        ("repos/acme/shop/compare/", json!({ "status": "ahead" })),
    ]);
    setup.count(LIST, 0, "");
    let bus = Bus::open(&setup.dir.join("bus.db")).unwrap();
    bus.declare(&herdr_bus::Output::new("factory.intake"))
        .unwrap();
    for (runner, sha) in [("a", "aaaaaaa"), ("b", "bbbbbbb")] {
        bus.publish("factory.intake", &posting(runner, sha))
            .unwrap();
    }

    let output = setup.command().env_remove("PRIORY_DB").output().unwrap();

    succeeded(&output);
    assert_eq!(setup.calls(LIST), 1);
    let published = setup.published();
    let statuses: Vec<&Stored> = published
        .iter()
        .filter(|stored| stored.message.kind == "github.deployment.status")
        .collect();
    assert_eq!(statuses.len(), 1, "{:?}", kinds(&published));
    assert_eq!(
        statuses[0].message.data["contains"],
        json!(["aaaaaaa", "bbbbbbb"])
    );
    assert_eq!(statuses[0].message.data["ref"], "v2.0.0");
    let live: Vec<&str> = published
        .iter()
        .filter(|stored| stored.message.kind == "github.deployment.live")
        .map(|stored| stored.message.data["commit"].as_str().unwrap())
        .collect();
    assert_eq!(live, ["aaaaaaa", "bbbbbbb"]);
}

#[test]
fn a_deploy_watch_polls_only_its_deployments_and_not_its_repository() {
    let setup = Setup::new("deployments-only", &[]);
    write(
        &setup.dir.join("factory/triggers/agent-label.toml"),
        &TRIGGER.replace("owner/repo", "other/app"),
    );
    let log = setup.dir.join("calls.log");
    Setup::fake_gh(
        &setup.dir,
        &format!("#!/bin/sh\necho \"$*\" >> '{}'\necho '[]'\n", log.display()),
    );
    let bus = Bus::open(&setup.dir.join("bus.db")).unwrap();
    bus.declare(&herdr_bus::Output::new("factory.intake"))
        .unwrap();
    bus.publish("factory.intake", &posting("a", "aaaaaaa"))
        .unwrap();

    let output = setup.command().env_remove("PRIORY_DB").output().unwrap();

    succeeded(&output);
    let calls = fs::read_to_string(&log).unwrap();
    let shop: Vec<&str> = calls
        .lines()
        .filter(|line| line.contains("acme/shop"))
        .collect();
    assert_eq!(
        shop.iter()
            .map(|line| line.split(' ').nth(1).unwrap())
            .collect::<Vec<_>>(),
        [
            "repos/acme/shop/deployments",
            "repos/acme/shop/environments/production",
            "repos/acme/shop/environments"
        ],
        "{calls}"
    );
}
