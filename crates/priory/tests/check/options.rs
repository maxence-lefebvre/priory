use super::*;

#[test]
fn a_low_auto_answer_level_fails_with_its_line() {
    let trigger = format!("{TRIGGER}auto_answer = \"low\"\n");

    let outcome = check(&factory(
        "auto-answer-low",
        &with("triggers/agent-label.toml", &trigger),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/agent-label.toml:8: `auto_answer = \"low\"` would answer every ask an agent makes: use `high` or `medium`, or leave it unset\n"
    );
}

#[test]
fn an_unknown_auto_answer_level_fails_with_its_line() {
    let trigger = format!("{TRIGGER}auto_answer = \"always\"\n");

    let outcome = check(&factory(
        "auto-answer-unknown",
        &with("triggers/agent-label.toml", &trigger),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "triggers/agent-label.toml:8:15: unknown variant `always`, expected one of `low`, `medium`, `high`\n"
    );
}

#[test]
fn a_high_or_medium_auto_answer_level_passes() {
    for level in ["high", "medium"] {
        let trigger = format!("{TRIGGER}auto_answer = \"{level}\"\n");

        let outcome = check(&factory(
            &format!("auto-answer-{level}"),
            &with("triggers/agent-label.toml", &trigger),
        ));

        assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
    }
}

#[test]
fn telemetry_headers_env_names_a_variable_and_never_holds_the_headers() {
    let telemetry = "name = \"demo\"\n\n[telemetry]\notlp = \"http://127.0.0.1:4318\"\n";
    let named = format!("{telemetry}headers_env = \"OTEL_EXPORTER_OTLP_HEADERS\"\n");
    let pasted = format!("{telemetry}headers_env = \"x-honeycomb-team=s3cret\"\n");

    let ok = check(&factory("headers-env-ok", &with("factory.toml", &named)));
    let refused = check(&factory(
        "headers-env-pasted",
        &with("factory.toml", &pasted),
    ));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(refused.code, 1);
    assert_eq!(
        refused.stderr,
        "factory.toml:3: `headers_env` names the environment variable that holds the headers, \
         such as OTEL_EXPORTER_OTLP_HEADERS, never the headers themselves\n"
    );
}

#[test]
fn check_refuses_an_unknown_metrics_group_a_short_interval_and_a_zero_cap_naming_each_value() {
    let telemetry = "name = \"demo\"\n\n[telemetry]\notlp = \"http://127.0.0.1:4318\"\n";
    let ok = format!(
        "{telemetry}metrics = [\"process\", \"log\", \"runs\", \"intake\", \"work\", \"room\"]\nmetrics_every = \"10s\"\nmetrics_cap = 1\n"
    );
    let refused = format!(
        "{telemetry}metrics = [\"process\", \"nope\"]\nmetrics_every = \"9s\"\nmetrics_cap = 0\n"
    );

    let ok = check(&factory("metrics-ok", &with("factory.toml", &ok)));
    let refused = check(&factory("metrics-refused", &with("factory.toml", &refused)));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(refused.code, 1);
    assert_eq!(
        refused.stderr,
        "factory.toml:3: `metrics` names `nope`, which is not a metrics group: the groups are \
         process, log, runs, intake, work, room\n\
         factory.toml:3: `metrics_every` is 9s: it needs to be 10s or more\n\
         factory.toml:3: `metrics_cap` is 0: it needs to be 1 or more\n"
    );
}

#[test]
fn a_postgres_log_needs_a_build_with_the_postgres_feature() {
    let herdr = "name = \"demo\"\n[log]\nbackend = \"herdr-bus\"\n";
    let postgres = "name = \"demo\"\n[log]\nbackend = \"postgres\"\nurl_env = \"PRIORY_LOG_URL\"\n";
    let herdr = check(&factory("log-herdr", &with("factory.toml", herdr)));
    let postgres = check(&factory("log-postgres", &with("factory.toml", postgres)));

    assert_eq!((herdr.code, herdr.stderr.as_str()), (0, ""));
    let refused = "factory.toml:2: [log] backend = \"postgres\" needs a priory built with `--features postgres`\n";
    let expected = if cfg!(feature = "postgres") {
        (0, "")
    } else {
        (1, refused)
    };
    assert_eq!((postgres.code, postgres.stderr.as_str()), expected);
}

#[test]
fn a_log_url_env_names_a_variable_never_the_url() {
    let toml = "name = \"demo\"\n[log]\nurl_env = \"postgresql://user:secret@host/db\"\n";

    let outcome = check(&factory("log-url", &with("factory.toml", toml)));

    assert_eq!(
        (outcome.code, outcome.stderr.as_str()),
        (
            1,
            "factory.toml:2: `[log] url_env` names the environment variable that holds the \
             connection string, such as PRIORY_LOG_URL, never the string itself\n"
        )
    );
}

#[test]
fn the_deliver_command_is_an_executable_file_in_the_factory() {
    use std::os::unix::fs::PermissionsExt;
    let toml = "name = \"demo\"\n\n[asks]\ndeliver = \"bin/deliver\"\n";
    let missing = check(&factory("deliver-missing", &with("factory.toml", toml)));
    let mut files = with("factory.toml", toml);
    files.push(("bin/deliver", "#!/bin/sh\nexit 0\n"));
    let dir = factory("deliver-plain", &files);
    let plain = check(&dir);
    fs::set_permissions(dir.join("bin/deliver"), fs::Permissions::from_mode(0o755)).unwrap();

    let runnable = check(&dir);

    assert_eq!(
        (missing.code, missing.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[asks] deliver`: bin/deliver is not a file in the factory folder\n"
        )
    );
    assert_eq!(
        (plain.code, plain.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[asks] deliver`: bin/deliver is not executable: chmod +x it\n"
        )
    );
    assert_eq!((runnable.code, runnable.stderr.as_str()), (0, ""));
}

#[test]
fn attach_runs_on_model_steps_only_and_needs_an_executable_runs_attach_command() {
    use std::os::unix::fs::PermissionsExt;
    let workflow = WORKFLOW
        .replace(
            "prompt = \"Implement the issue.\"\n",
            "prompt = \"Implement the issue.\"\nattach = true\n",
        )
        .replace(
            "approves = [\"open-pr\"]\n",
            "approves = [\"open-pr\"]\nattach = true\n",
        );
    let mut files = valid();
    files[3] = ("workflows/implement.toml", &workflow);
    let without = check(&factory("attach-without", &files));
    let toml = "name = \"demo\"\n\n[runs]\nattach = \"bin/attach\"\n";
    files[0] = ("factory.toml", toml);
    files[3] = ("workflows/implement.toml", WORKFLOW);
    let missing = check(&factory("attach-missing", &files));
    files.push(("bin/attach", "#!/bin/sh\nexit 0\n"));
    let dir = factory("attach-runnable", &files);
    fs::set_permissions(dir.join("bin/attach"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        dir.join("workflows/implement.toml"),
        WORKFLOW.replace(
            "prompt = \"Implement the issue.\"\n",
            "prompt = \"Implement the issue.\"\nattach = true\n",
        ),
    )
    .unwrap();

    let runnable = check(&dir);

    assert_eq!(
        (without.code, without.stderr.as_str()),
        (
            1,
            "workflows/implement.toml:4: step `implement`: `attach = true` needs `[runs] attach` \
             in the factory's settings\n\
             workflows/implement.toml:13: step `approve-pr`: only a model step has `attach = true`\n"
        )
    );
    assert_eq!(
        (missing.code, missing.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[runs] attach`: bin/attach is not a file in the factory folder\n"
        )
    );
    assert_eq!((runnable.code, runnable.stderr.as_str()), (0, ""));
}

#[test]
fn a_detached_checkout_is_for_model_steps_only() {
    let workflow = WORKFLOW
        .replace(
            "prompt = \"Implement the issue.\"\n",
            "prompt = \"Implement the issue.\"\ncheckout = \"detached\"\n",
        )
        .replace(
            "approves = [\"open-pr\"]\n",
            "approves = [\"open-pr\"]\ncheckout = \"detached\"\n",
        );
    let mut files = valid();
    files[3] = ("workflows/implement.toml", &workflow);

    let outcome = check(&factory("checkout-detached", &files));

    assert_eq!(
        (outcome.code, outcome.stderr.as_str()),
        (
            1,
            "workflows/implement.toml:13: step `approve-pr`: only a model step has `checkout = \"detached\"`\n"
        )
    );
}

fn with_writing(name: &str, guide: Option<&str>) -> PathBuf {
    let mut files = valid();
    files[0] = ("factory.toml", "name = \"demo\"\nwriting = \"WRITING.md\"");
    if let Some(guide) = guide {
        files.push(("WRITING.md", guide));
    }
    factory(name, &files)
}

#[test]
fn a_writing_guide_that_does_not_exist_fails_the_check() {
    let outcome = check(&with_writing("writing-missing", None));

    assert_eq!(outcome.code, 1, "{}", outcome.stderr);
    assert!(
        outcome
            .stderr
            .starts_with("factory.toml:2: `writing` names WRITING.md, which does not exist"),
        "{}",
        outcome.stderr
    );
}

#[test]
fn a_writing_guide_past_the_size_limit_warns_and_still_passes() {
    let at_limit = "a".repeat(4095) + "\n";
    let past = "a".repeat(4096) + "\n";

    let quiet = check(&with_writing("writing-at-limit", Some(&at_limit)));
    let warned = check(&with_writing("writing-past-limit", Some(&past)));

    assert_eq!((quiet.code, quiet.stderr.as_str()), (0, ""));
    assert_eq!(warned.code, 0, "{}", warned.stderr);
    assert_eq!(
        warned.stderr,
        "warning: WRITING.md is 4097 bytes: every agent's prompt carries it, so keep it under 4096\n"
    );
}

#[test]
fn a_writing_guide_within_the_limit_passes_quietly() {
    let outcome = check(&with_writing(
        "writing-small",
        Some("Lead with the question.\n"),
    ));

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
}

/// Herdr's folder holding a `priory.json` whose root id is `id`.
fn herdr_with_layout(name: &str, id: &str) -> PathBuf {
    let app = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("herdr")
        .join(name);
    let _ = fs::remove_dir_all(&app);
    fs::create_dir_all(app.join("layouts")).unwrap();
    fs::write(
        app.join("layouts/priory.json"),
        format!(r#"{{"id":"{id}"}}"#),
    )
    .unwrap();
    app
}

/// The hash `adapters/herdr/layout` puts in a layout's root id for this factory's views.
fn views_hash(dir: &Path) -> String {
    let output = harness::priory()
        .args(["views", "--json"])
        .arg(dir)
        .output()
        .unwrap();
    let json = String::from_utf8(output.stdout).unwrap();
    Sha256::digest(json.trim().as_bytes())[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn a_herdr_layout_built_from_other_view_files_warns_and_still_passes() {
    let dir = factory("herdr-stale", &valid());
    let app = herdr_with_layout("stale", "priory-generated-000000000000");

    let outcome = check_with_herdr(&dir, &app);

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_eq!(
        outcome.stderr,
        format!(
            "warning: the Herdr layout {} was built from other view files: run `priory views {} --json | adapters/herdr/install` again, with --copy if you installed copies\n",
            app.join("layouts/priory.json").display(),
            dir.display()
        )
    );
}

#[test]
fn a_herdr_layout_built_from_these_view_files_or_not_by_priory_passes_quietly() {
    let dir = factory("herdr-fresh", &valid());
    let fresh = herdr_with_layout("fresh", &format!("priory-generated-{}", views_hash(&dir)));
    let foreign = herdr_with_layout("foreign", "mine");
    let lookalike = herdr_with_layout("lookalike", "priory-generated-custom");
    let missing = Path::new(env!("CARGO_TARGET_TMPDIR")).join("herdr/missing");

    for app in [fresh, foreign, lookalike, missing] {
        let outcome = check_with_herdr(&dir, &app);
        assert_eq!(
            (outcome.code, outcome.stderr.as_str()),
            (0, ""),
            "{}",
            app.display()
        );
    }
}

#[test]
fn a_herdr_layout_from_before_the_hash_warns() {
    let dir = factory("herdr-legacy", &valid());
    let app = herdr_with_layout("legacy", "priory-generated");

    let outcome = check_with_herdr(&dir, &app);

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert!(
        outcome.stderr.contains("was built from other view files"),
        "{}",
        outcome.stderr
    );
}
