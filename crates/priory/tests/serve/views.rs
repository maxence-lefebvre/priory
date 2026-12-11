use super::*;

/// Copies the factory in `from` into `setup`, serving it with the test's token on any port.
fn use_factory(setup: &Setup, from: &Path) {
    let to = setup.dir.join("factory");
    fs::remove_dir_all(&to).unwrap();
    let mut pending = vec![from.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let target = to.join(path.strip_prefix(from).unwrap());
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::copy(path, target).unwrap();
        }
    }
    let file = to.join("factory.toml");
    let mut text = fs::read_to_string(&file)
        .unwrap()
        .replace("PRIORY_TOKEN", "TEST_TOKEN")
        .replace(
            "[webhooks.github]\nsecret_env = \"PRIORY_GITHUB_WEBHOOK_SECRET\"",
            "",
        )
        .replace(
            "[webhooks.linear]\nsecret_env = \"PRIORY_LINEAR_WEBHOOK_SECRET\"",
            "",
        )
        .replace("SENTRY_CLIENT_SECRET", "TEST_SECRET")
        .replace("HONEYCOMB_WEBHOOK_SECRET", "TEST_SECRET")
        .replace("INTERCOM_CLIENT_SECRET", "TEST_SECRET")
        .replace("CLOUDWATCH_WEBHOOK_SECRET", "TEST_SECRET")
        .replace("FIGMA_WEBHOOK_PASSCODE", "TEST_SECRET");
    if !text.contains("[serve]") {
        text.push_str("\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n");
    }
    fs::write(file, text).unwrap();
    // The reference example names `deliver` and `attach` scripts that its pages do not show.
    for script in ["bin/deliver", "bin/attach"] {
        let script = to.join(script);
        if !script.exists() {
            use std::os::unix::fs::PermissionsExt;
            fs::create_dir_all(script.parent().unwrap()).unwrap();
            fs::write(&script, "#!/bin/sh\n").unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}

#[test]
fn priory_views_prints_what_the_views_endpoint_serves() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let factories = [
        root.join("examples/groom"),
        root.join("docs/reference/examples/factory"),
    ];
    for (index, from) in factories.iter().enumerate() {
        let mut setup = Setup::new(&format!("views-{index}"), SERVE);
        use_factory(&setup, from);
        let address = setup.start(&["serve", &setup.factory(), "--listen", "127.0.0.1:0"]);

        let views = api(&address, "/api/views");

        let twin = setup.priory(&["views", &setup.factory(), "--json"]);
        succeeded(&twin);
        let twin: Value = serde_json::from_slice(&twin.stdout).unwrap();
        assert_eq!(twin, views, "{from:?}: priory views --json");
    }
}

#[test]
fn the_flows_endpoint_serves_check_explains_json_and_each_graph_as_priory_flows_prints_them() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let factories = [
        root.join("examples/groom"),
        root.join("docs/reference/examples/factory"),
    ];
    for (index, from) in factories.iter().enumerate() {
        let mut setup = Setup::new(&format!("flows-{index}"), SERVE);
        use_factory(&setup, from);
        let address = setup.start(&["serve", &setup.factory(), "--listen", "127.0.0.1:0"]);

        let flows = api(&address, "/api/flows");

        let twin = setup.priory(&["flows", &setup.factory(), "--json"]);
        succeeded(&twin);
        let twin: Value = serde_json::from_slice(&twin.stdout).unwrap();
        assert_eq!(twin, flows, "{from:?}: priory flows --json");
        let explain = setup.priory(&["check", &setup.factory(), "--explain", "--json"]);
        succeeded(&explain);
        let explain: Value = serde_json::from_slice(&explain.stdout).unwrap();
        for part in ["irreversible", "paths", "tools"] {
            assert_eq!(flows[part], explain[part], "{from:?}: {part}");
        }
        let workflows = flows["workflows"].as_array().unwrap();
        assert!(!workflows.is_empty(), "{from:?}");
        let step_ids = |workflow: &Value| -> Vec<Value> {
            workflow["steps"]
                .as_array()
                .unwrap()
                .iter()
                .map(|step| step["id"].clone())
                .collect()
        };
        for workflow in workflows {
            assert!(
                step_ids(workflow).contains(&workflow["start"]),
                "{workflow}"
            );
        }
    }

    let mut setup = Setup::new("flows-graph", SERVE);
    let address = setup.start(&["serve", &setup.factory()]);
    let flows = api(&address, "/api/flows");
    let implement = &flows["workflows"][0];
    assert_eq!(implement["name"], "implement");
    assert_eq!(
        implement["steps"][0],
        json!({
            "id": "implement", "decides": "model", "effect": "reversible", "agent": "implementer",
            "kind": "reversible", "skills": [], "edges": [
                { "outcome": "failed", "to": "stop", "by": "model" },
                { "outcome": "passed", "to": "done", "by": "model" },
            ],
        })
    );
}
