use super::*;

const SECRETARY: &str = "+++\ndescription = \"Speaks for Bonjour.\"\nharness = \"claude-code\"\nsession = \"per-task\"\n+++\nYou keep the person's day.\n";

const TRIAGER: &str = "+++\ndescription = \"Sorts Bonjour's wakes.\"\nharness = \"claude-code\"\nmodel = \"haiku\"\n+++\nSort the wake.\n";

const WAKE: &str = "start = \"triage\"\n\n[[steps]]\nid = \"triage\"\ndecides = \"model\"\nagent = \"triager\"\nprompt = \"Sort it.\"\neffect = \"read\"\nnext = { ignore = \"done\", note = \"done\", act = \"act\", ask = \"act\" }\n\n[[steps]]\nid = \"act\"\ndecides = \"model\"\nagent = \"secretary\"\nprompt = \"Act.\"\neffect = \"reversible\"\nnext = { acted = \"done\" }\n";

const STANDUP: &str = "source = \"schedule\"\nrepo = \"owner/repo\"\nat = \"07:00\"\nworkflow = \"wake\"\nkey = \"standup\"\n";

const ABBOT: &str = "name = \"Bonjour\"\navatar = \"abbots/bonjour.svg\"\ndescription = \"Runs the morning standup.\"\nagent = \"secretary\"\nlane = \"me/standup\"\ntriggers = [\"standup\"]\nworkflows = [\"implement\"]\n";

const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"><rect width=\"1\" height=\"1\"/></svg>\n";

const PRICES: &str = "[haiku]\ninput = 1.0\noutput = 1.0\ncache_read = 0.1\ncache_write = 1.25\n";

/// A case: its folder name, its changes over the valid factory, and the error it expects.
type Case<'a> = (&'a str, Vec<(&'a str, String)>, &'a str);

/// The valid factory with the abbot Bonjour, and `changes` over its files.
fn abbot(name: &str, changes: &[(&str, String)]) -> Outcome {
    check(&abbot_dir(name, changes))
}

/// The folder of the valid factory with the abbot Bonjour, and `changes` over its files.
fn abbot_dir(name: &str, changes: &[(&str, String)]) -> PathBuf {
    let mut files: Vec<(&str, String)> = valid()
        .into_iter()
        .map(|(path, content)| (path, content.to_owned()))
        .collect();
    files.push(("agents/secretary/agent.md", SECRETARY.to_owned()));
    files.push(("agents/triager/agent.md", TRIAGER.to_owned()));
    files.push(("workflows/wake.toml", WAKE.to_owned()));
    files.push(("triggers/standup.toml", STANDUP.to_owned()));
    files.push(("abbots/bonjour.toml", ABBOT.to_owned()));
    files.push(("abbots/bonjour.svg", SVG.to_owned()));
    for (path, content) in changes {
        files.retain(|(file, _)| file != path);
        files.push((path, content.clone()));
    }
    let files: Vec<(&str, &str)> = files.iter().map(|(p, c)| (*p, c.as_str())).collect();
    factory(name, &files)
}

#[test]
fn an_abbot_with_a_per_task_agent_its_triggers_and_workflows_passes() {
    let outcome = abbot("abbot", &[]);

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
}

#[test]
fn each_abbot_rule_fails_with_its_file_and_line() {
    let abbot_file = |from: &str, to: &str| ("abbots/bonjour.toml", ABBOT.replace(from, to));
    let second =
        "name = \"Wren\"\nagent = \"secretary\"\nlane = \"me/standup\"\ntriggers = [\"standup\"]\n";
    let cases: Vec<Case> = vec![
        (
            "abbot-unknown-agent",
            vec![abbot_file("\"secretary\"", "\"nobody\"")],
            "abbots/bonjour.toml:4: `agent` names `nobody`, which does not exist",
        ),
        (
            "abbot-shared-agent",
            vec![(
                "agents/secretary/agent.md",
                SECRETARY.replace("per-task", "shared"),
            )],
            "abbots/bonjour.toml:4: `agent` names `secretary`, whose session is shared: an abbot's agent needs `session = \"per-task\"`, since each wake starts fresh",
        ),
        (
            "abbot-unknown-workflow",
            vec![abbot_file(
                "[\"implement\"]",
                "[\"implement\", \"nothing\"]",
            )],
            "abbots/bonjour.toml:7: `workflows` names `nothing`, which does not exist",
        ),
        (
            "abbot-no-triage",
            vec![(
                "triggers/standup.toml",
                STANDUP.replace("\"wake\"", "\"implement\""),
            )],
            "abbots/bonjour.toml:6: the trigger `standup` starts workflow `implement`, whose first step is no triage: a model step with exactly the outcomes ignore, note, act, ask",
        ),
        (
            "abbot-triage-by-its-own-agent",
            vec![(
                "workflows/wake.toml",
                WAKE.replacen("\"triager\"", "\"secretary\"", 1),
            )],
            "abbots/bonjour.toml:6: the trigger `standup` starts workflow `wake`, whose triage step runs the abbot's own agent `secretary`: triage runs on a small model's agent",
        ),
        (
            "abbot-triage-without-model",
            vec![(
                "agents/triager/agent.md",
                TRIAGER.replace("model = \"haiku\"\n", ""),
            )],
            "abbots/bonjour.toml:6: the trigger `standup` starts workflow `wake`, whose triage agent `triager` sets no `model`: name the small model triage runs on",
        ),
        (
            "abbot-note-that-acts",
            vec![(
                "workflows/wake.toml",
                WAKE.replace("note = \"done\"", "note = \"act\""),
            )],
            "abbots/bonjour.toml:6: the trigger `standup` starts workflow `wake`, whose triage outcome `note` leads to `act`: it must end the wake with `done`",
        ),
        (
            "abbot-codex-agent",
            vec![(
                "agents/secretary/agent.md",
                SECRETARY.replace("claude-code", "codex"),
            )],
            "abbots/bonjour.toml:4: `agent` names `secretary`, a codex agent: an abbot's agent runs Claude Code",
        ),
        (
            "abbot-unknown-trigger",
            vec![abbot_file("[\"standup\"]", "[\"standup\", \"wrap-up\"]")],
            "abbots/bonjour.toml:6: `triggers` names `wrap-up`, which does not exist",
        ),
        (
            "abbot-repeated-trigger",
            vec![abbot_file("[\"standup\"]", "[\"standup\", \"standup\"]")],
            "abbots/bonjour.toml:6: `triggers` lists `standup` twice",
        ),
        (
            "abbot-label-on-unowned-trigger",
            vec![
                abbot_file("[\"standup\"]", "[]"),
                (
                    "triggers/standup.toml",
                    format!("{STANDUP}labels = {{ abbot = \"bonjour\" }}\n"),
                ),
            ],
            "triggers/standup.toml:6: the trigger sets the label `abbot`, which only an abbot's own triggers carry: list it in the abbot's `triggers` instead",
        ),
        (
            "abbot-shared-trigger",
            vec![("abbots/wren.toml", second.to_owned())],
            "abbots/wren.toml:4: the trigger `standup` belongs to the abbot `bonjour` too",
        ),
        (
            "abbot-other-lane",
            vec![(
                "triggers/standup.toml",
                format!("{STANDUP}lane = \"me/other\"\n"),
            )],
            "abbots/bonjour.toml:6: the trigger `standup` names lane `me/other`, but its abbot works `me/standup`",
        ),
        (
            "abbot-big-avatar",
            vec![(
                "abbots/bonjour.svg",
                format!("<svg>{}</svg>", " ".repeat(65 * 1024)),
            )],
            "abbots/bonjour.toml:2: `avatar` is abbots/bonjour.svg, 66 KB, over the 64 KB limit",
        ),
        (
            "abbot-outside-avatar",
            vec![abbot_file(
                "abbots/bonjour.svg",
                "../abbot-valid/abbots/bonjour.svg",
            )],
            "abbots/bonjour.toml:2: `avatar` is ../abbot-valid/abbots/bonjour.svg, which is outside the factory folder",
        ),
        (
            "abbot-gif-avatar",
            vec![("abbots/bonjour.svg", "GIF89a".to_owned())],
            "abbots/bonjour.toml:2: `avatar` is abbots/bonjour.svg, which is neither a PNG nor an SVG",
        ),
        (
            "abbot-shadowed-compaction",
            vec![("triggers/abbot-bonjour-compact.toml", STANDUP.to_owned())],
            "the trigger `abbot-bonjour-compact` starts with `abbot-`, which Priory keeps for abbots' journals and compactions",
        ),
        (
            "abbot-journal-trigger",
            vec![("triggers/abbot-bonjour.toml", STANDUP.to_owned())],
            "the trigger `abbot-bonjour` starts with `abbot-`",
        ),
        (
            "abbot-reserved-workflow",
            vec![("workflows/abbot-bonjour-compact.toml", WAKE.to_owned())],
            "the workflow `abbot-bonjour-compact` starts with `abbot-`",
        ),
        (
            "abbot-compact-id",
            vec![("abbots/bonjour-compact.toml", second.to_owned())],
            "abbots/bonjour-compact.toml: the abbot `bonjour-compact` ends with `-compact`, which Priory keeps for abbots' compaction triggers: rename the file",
        ),
        (
            "abbot-order-id",
            vec![("abbots/order.toml", second.to_owned())],
            "abbots/order.toml: the abbot id `order` names the endpoint `/api/abbots/order`, so its panel could not load: rename the file",
        ),
        (
            "abbot-no-workers",
            vec![
                ("prices.toml", PRICES.to_owned()),
                abbot_file(
                    "workflows = [\"implement\"]\n",
                    "workflows = [\"implement\"]\n[caps]\nworkers = 0\n",
                ),
            ],
            "`caps.workers` is 0: give at least 1, or leave it out",
        ),
        (
            "abbot-percent-unread",
            vec![
                ("prices.toml", PRICES.to_owned()),
                abbot_file(
                    "workflows = [\"implement\"]\n",
                    "workflows = [\"implement\"]\n[caps]\nburn = \"0.5%/h\"\n",
                ),
            ],
            "`caps.burn` is a percent of the week, which needs a seven-day reading: add `[caps.usage.seven_day]` to factory.toml, or give dollars",
        ),
        (
            "abbot-percent-without-sign",
            vec![
                ("prices.toml", PRICES.to_owned()),
                abbot_file(
                    "workflows = [\"implement\"]\n",
                    "workflows = [\"implement\"]\n[caps]\nday = \"2\"\n",
                ),
            ],
            "\"2\" is not a percent of the week",
        ),
    ];
    // The outside avatar points at the valid factory's own, so that file exists.
    assert_eq!(abbot("abbot-valid", &[]).code, 0);
    for (name, changes, expected) in cases {
        let outcome = abbot(name, &changes);

        assert_ne!(outcome.code, 0, "{name} passed");
        assert!(
            outcome.stderr.contains(expected),
            "{name}: expected {expected:?} in\n{}",
            outcome.stderr
        );
    }
}

#[test]
fn a_repeated_trigger_is_not_reported_as_another_abbots() {
    let changes = [(
        "abbots/bonjour.toml",
        ABBOT.replace("[\"standup\"]", "[\"standup\", \"standup\"]"),
    )];

    let outcome = abbot("abbot-repeated-only", &changes);

    assert!(!outcome.stderr.contains("belongs to"), "{}", outcome.stderr);
}

#[test]
fn a_fifo_avatar_fails_without_waiting_for_a_writer() {
    let dir = abbot_dir("abbot-fifo-avatar", &[]);
    let avatar = dir.join("abbots/bonjour.svg");
    fs::remove_file(&avatar).unwrap();
    let made = harness::command("mkfifo").arg(&avatar).status().unwrap();
    assert!(made.success());
    let nowhere = Path::new(env!("CARGO_TARGET_TMPDIR")).join("no-herdr");
    let mut child = harness::priory()
        .arg("check")
        .arg(&dir)
        .env("HERDR_APP_HOME", nowhere)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while child.try_wait().unwrap().is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let hung = child.try_wait().unwrap().is_none();
    let _ = child.kill();
    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(!hung, "priory check still waits on the FIFO");
    assert_ne!(output.status.code(), Some(0), "{stderr}");
    assert!(
        stderr.contains("`avatar` is abbots/bonjour.svg, which is not a regular file"),
        "{stderr}"
    );
}

#[test]
fn an_avatar_under_a_symlinked_folder_is_outside_the_factory() {
    let outside = abbot_dir("abbot-linked-valid", &[]);
    let dir = abbot_dir(
        "abbot-linked-folder",
        &[(
            "abbots/bonjour.toml",
            ABBOT.replace("abbots/bonjour.svg", "faces/bonjour.svg"),
        )],
    );
    std::os::unix::fs::symlink(outside.join("abbots"), dir.join("faces")).unwrap();

    let outcome = check(&dir);

    assert_ne!(outcome.code, 0, "{}", outcome.stderr);
    assert!(
        outcome.stderr.contains(
            "abbots/bonjour.toml:2: `avatar` is faces/bonjour.svg, which is outside the factory folder"
        ),
        "{}",
        outcome.stderr
    );
}

/// The abbot Bonjour with `caps.workers = 2` and `project` as its one project's table.
fn with_project(project: &str) -> Vec<(&'static str, String)> {
    let file = format!(
        "{ABBOT}\n[caps]\nworkers = 2\n\n[projects.admin]\nname = \"Admin redesign\"\ngoal = \"The new admin shell.\"\n{project}"
    );
    vec![("abbots/bonjour.toml", file)]
}

#[test]
fn check_refuses_a_project_whose_workers_exceed_the_abbots() {
    let valid = abbot(
        "abbot-project",
        &with_project("source = { label = \"team=admin\" }\nworkers = 2\nwake_at = \"08:30\"\n"),
    );
    assert_eq!(valid.code, 0, "{}", valid.stderr);
    let cases = [
        (
            "abbot-project-workers",
            "source = { label = \"team=admin\" }\nworkers = 3\n",
            "project `admin`: `workers` is 3, above the abbot's `caps.workers` of 2",
        ),
        (
            "abbot-project-source",
            "source = { github = \"owner/repo\" }\n",
            "project `admin`: `source` is neither `{ linear = \"PROJECT-ID\" }` nor `{ label = \"k=v\" }`",
        ),
        (
            "abbot-project-label",
            "source = { label = \"project=admin\" }\n",
            "project `admin`: `source.label` uses the key `project`, which Priory sets itself",
        ),
    ];
    for (name, project, expected) in cases {
        let outcome = abbot(name, &with_project(project));

        assert_ne!(outcome.code, 0, "{name} passed");
        assert!(
            outcome.stderr.contains(expected),
            "{name}: expected {expected:?} in\n{}",
            outcome.stderr
        );
    }
}
