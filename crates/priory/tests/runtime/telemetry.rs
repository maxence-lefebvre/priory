use super::*;

fn is_hex(id: &serde_json::Value, digits: usize) -> bool {
    id.as_str()
        .is_some_and(|id| id.len() == digits && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

#[test]
fn a_finished_task_sends_one_trace_with_a_span_per_run_and_a_span_per_step_under_its_run() {
    let mut setup = Setup::with_workflow("otlp", STEPS);
    setup.telemetry("http://127.0.0.1:4318");
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });

    let spans = setup.until_spans(5);

    let posts = setup.posts();
    for post in &posts {
        assert_eq!(post["url"], "http://127.0.0.1:4318/v1/traces");
        assert_eq!(
            post.get("headers"),
            None,
            "no headers_env sends no header file"
        );
        let resource = &post["body"]["resourceSpans"][0]["resource"]["attributes"];
        assert_eq!(attribute(resource, "service.name"), "priory");
        assert_eq!(attribute(resource, "host.name"), "runner");
    }
    assert_eq!(spans.len(), 5, "{spans:?}");
    let trace = &spans[0]["traceId"];
    assert!(is_hex(trace, 32), "{trace}");
    assert!(spans.iter().all(|span| &span["traceId"] == trace));
    let ids: std::collections::HashSet<_> =
        spans.iter().map(|span| span["spanId"].clone()).collect();
    assert_eq!(ids.len(), 5);
    assert!(ids.iter().all(|id| is_hex(id, 16)));
    let records = setup.trace();
    assert_eq!(records.len(), 2);
    for record in &records {
        let data = &record["data"];
        let step = spans
            .iter()
            .find(|span| span["name"] == data["step"])
            .unwrap_or_else(|| panic!("no span for step {}: {spans:?}", data["step"]));
        let run = spans
            .iter()
            .find(|span| {
                span["name"] == "invoke_agent implementer"
                    && attribute(&span["attributes"], "priory.run.id") == data["run"]
            })
            .unwrap_or_else(|| panic!("no span for run {}: {spans:?}", data["run"]));
        assert_eq!(step["parentSpanId"], run["spanId"]);
        let root = spans
            .iter()
            .find(|span| span["name"] == "task github:owner/repo#42")
            .unwrap();
        assert_eq!(run["parentSpanId"], root["spanId"]);
        let attributes = &step["attributes"];
        assert_eq!(attribute(attributes, "priory.task.id"), "1");
        assert_eq!(attribute(attributes, "priory.run.id"), data["run"]);
        assert_eq!(attribute(attributes, "priory.step"), data["step"]);
        assert_eq!(attribute(attributes, "priory.outcome"), data["outcome"]);
        assert_eq!(attribute(attributes, "priory.lane"), "none/misc");
        assert_eq!(attribute(attributes, "gen_ai.request.model"), data["model"]);
        let tokens = &data["tokens"];
        let input = ["input", "cache_read", "cache_write"]
            .map(|kind| tokens[kind].as_i64().unwrap())
            .iter()
            .sum::<i64>();
        assert_eq!(attribute(attributes, "gen_ai.usage.input_tokens"), input);
        assert_eq!(
            attribute(attributes, "gen_ai.usage.cache_read.input_tokens"),
            tokens["cache_read"]
        );
        assert_eq!(
            attribute(attributes, "gen_ai.usage.output_tokens"),
            data["tokens"]["output"]
        );
        assert_eq!(
            attribute(&run["attributes"], "gen_ai.agent.name"),
            "implementer"
        );
        assert_eq!(attribute(&run["attributes"], "priory.task.id"), "1");
        let start: u64 = step["startTimeUnixNano"].as_str().unwrap().parse().unwrap();
        let end: u64 = step["endTimeUnixNano"].as_str().unwrap().parse().unwrap();
        assert_eq!(
            (end - start) / 1_000_000,
            data["duration_ms"].as_u64().unwrap()
        );
    }
}

#[test]
fn without_telemetry_nothing_is_sent_and_runs_get_no_otel_resource_attributes() {
    let mut setup = Setup::with_workflow("otlp-off", STEPS);
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    std::thread::sleep(Duration::from_secs(2));

    assert!(setup.posts().is_empty(), "{:?}", setup.posts());
    assert_eq!(
        fs::read_to_string(setup.dir.join("fake/otel.log")).unwrap(),
        ""
    );
}

#[test]
fn a_run_gets_its_task_and_run_ids_in_otel_resource_attributes_after_the_daemons_own() {
    let mut setup = Setup::new("otlp-resource");
    setup.telemetry("http://127.0.0.1:4318");
    setup.publish(&requested(42));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    setup.start_with(exe, &[("OTEL_RESOURCE_ATTRIBUTES", "team=core")]);

    setup.written("fake/otel.log");

    assert_eq!(
        fs::read_to_string(setup.dir.join("fake/otel.log")).unwrap(),
        "OTEL_RESOURCE_ATTRIBUTES=team=core,priory.task.id=1,priory.run.id=1\n"
    );
}

#[test]
fn the_exporter_hands_curl_its_headers_in_a_file_and_never_shows_a_value() {
    let mut setup = Setup::with_workflow("otlp-headers", STEPS);
    let factory = "name = \"demo\"\n\n[telemetry]\notlp = \"http://127.0.0.1:4318\"\n\
                   headers_env = \"TEST_OTLP_HEADERS\"\n";
    fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(42));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    let headers = "x-honeycomb-team=s3cret%2Ckey , authorization=Basic%20dXNlcjpz3cret";
    setup.start_with(exe, &[("TEST_OTLP_HEADERS", headers)]);
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });

    setup.until_spans(5);

    for post in setup.posts() {
        assert_eq!(
            post["headers"],
            "x-honeycomb-team: s3cret,key\nauthorization: Basic dXNlcjpz3cret\n"
        );
        assert!(!post["args"].as_str().unwrap().contains("s3cret"), "{post}");
    }
    let file = fs::metadata(setup.dir.join("home/otlp-headers")).unwrap();
    assert_eq!(file.permissions().mode() & 0o777, 0o600);
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert!(!log.contains("s3cret"), "{log}");
    let trace = String::from_utf8(setup.priory(&["trace"]).stdout).unwrap();
    assert!(!trace.contains("s3cret"), "{trace}");
}

#[test]
fn the_daemon_refuses_to_start_without_its_otlp_headers() {
    let setup = Setup::new("otlp-no-headers");
    let factory = "name = \"demo\"\n\n[telemetry]\notlp = \"http://127.0.0.1:4318\"\n\
                   headers_env = \"TEST_OTLP_HEADERS\"\n";
    fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();

    for value in [None, Some("")] {
        let mut command = setup.command(env!("CARGO_BIN_EXE_priory"));
        command.args(["daemon", setup.dir.join("factory").to_str().unwrap()]);
        match value {
            None => command.env_remove("TEST_OTLP_HEADERS"),
            Some(value) => command.env("TEST_OTLP_HEADERS", value),
        };
        let output = command.output().unwrap();

        assert!(!output.status.success());
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            "priory daemon: TEST_OTLP_HEADERS is unset or empty: set it to the OTLP headers, \
             as key1=value1,key2=value2\n"
        );
    }
    let mut command = setup.command(env!("CARGO_BIN_EXE_priory"));
    command.args(["daemon", setup.dir.join("factory").to_str().unwrap()]);
    let output = command
        .env("TEST_OTLP_HEADERS", "authorization=s3cret%0Ax-evil: 1")
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "priory daemon: TEST_OTLP_HEADERS: OTLP headers need the form key1=value1,key2=value2 \
         with URL-encoded values\n"
    );
    assert!(setup.posts().is_empty());
}

#[test]
fn a_finished_task_sends_one_root_span_that_every_run_span_is_a_child_of() {
    let mut setup = Setup::with_workflow("otlp-root", STEPS);
    setup.telemetry("http://127.0.0.1:4318");
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });

    let spans = setup.until_spans(5);

    let roots: Vec<_> = spans
        .iter()
        .filter(|span| span.get("parentSpanId").is_none_or(|parent| parent == ""))
        .collect();
    assert_eq!(roots.len(), 1, "{spans:?}");
    let root = roots[0];
    assert_eq!(root["name"], "task github:owner/repo#42");
    let attributes = &root["attributes"];
    assert_eq!(attribute(attributes, "priory.task.id"), "1");
    assert_eq!(attribute(attributes, "priory.key"), "github:owner/repo#42");
    assert_eq!(attribute(attributes, "priory.workflow"), "implement");
    assert_eq!(attribute(attributes, "priory.lane"), "none/misc");
    assert_eq!(attribute(attributes, "priory.state"), "done");
    let runs: Vec<_> = spans
        .iter()
        .filter(|span| span["name"] == "invoke_agent implementer")
        .collect();
    assert_eq!(runs.len(), 2, "{spans:?}");
    assert!(runs.iter().all(|run| run["parentSpanId"] == root["spanId"]));
    let nanos = |span: &serde_json::Value, key: &str| -> u64 {
        span[key].as_str().unwrap().parse().unwrap()
    };
    let (start, end) = (
        nanos(root, "startTimeUnixNano"),
        nanos(root, "endTimeUnixNano"),
    );
    for run in runs {
        assert!(start <= nanos(run, "startTimeUnixNano") && nanos(run, "endTimeUnixNano") <= end);
    }
}

#[test]
fn a_run_cancelled_before_any_step_sends_a_span_with_its_end_reason_under_the_root() {
    let mut setup = Setup::with_workflow("otlp-cancelled", STEPS);
    setup.telemetry("http://127.0.0.1:4318");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    assert!(setup.priory(&["cancel", "1"]).status.success());

    let spans = setup.until_spans(2);

    assert_eq!(spans.len(), 2, "{spans:?}");
    let root = spans
        .iter()
        .find(|span| span["name"] == "task github:owner/repo#42")
        .unwrap_or_else(|| panic!("no root: {spans:?}"));
    assert_eq!(attribute(&root["attributes"], "priory.state"), "dropped");
    let run = spans
        .iter()
        .find(|span| span["name"] == "invoke_agent implementer")
        .unwrap_or_else(|| panic!("no run: {spans:?}"));
    assert_eq!(run["parentSpanId"], root["spanId"]);
    assert_eq!(
        attribute(&run["attributes"], "priory.run.ended_as"),
        "cancelled"
    );
}

#[test]
fn each_reload_and_each_refused_reload_sends_a_span_of_its_own() {
    let mut setup = Setup::with_workflow("otlp-reload", STEPS);
    setup.telemetry("http://127.0.0.1:4318");
    setup.calls(&[result("unsure")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    let workflow = setup.dir.join("factory/workflows/implement.toml");
    write_atomic(&workflow, &format!("{STEPS}\n# edited\n"));
    until_record(&setup, "factory.config.reloaded");
    write_atomic(&workflow, "start = \"nowhere\"\n");
    until_record(&setup, "factory.config.refused");

    // Selected by name: the plan step's run and step spans may arrive before or between them.
    let named = |name: &str| {
        spans(&setup.complete_posts())
            .into_iter()
            .find(|span| span["name"] == name)
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while named("factory.config.reloaded").is_none() || named("factory.config.refused").is_none() {
        assert!(
            Instant::now() < deadline,
            "no reload spans: {:?}",
            setup.posts()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let reloaded = named("factory.config.reloaded").unwrap();
    let refused = named("factory.config.refused").unwrap();

    assert_ne!(reloaded["traceId"], refused["traceId"]);
    assert_eq!(refused["startTimeUnixNano"], refused["endTimeUnixNano"]);
    let problems = attribute(&refused["attributes"], "priory.reload.problems");
    assert!(
        problems.as_str().unwrap().contains("implement.toml"),
        "{problems}"
    );
    assert_eq!(
        attribute(&reloaded["attributes"], "priory.reload.problems"),
        serde_json::Value::Null
    );
}

#[test]
fn a_restarted_daemon_resends_no_span() {
    let (mut setup, _) = exported("otlp-restart", "http://127.0.0.1:4318");
    // The cursor moves on the tick after curl ends; a crash before it resends, with the same ids.
    until_exported(&setup, "http://127.0.0.1:4318");
    let posts = setup.posts().len();

    setup.crash();
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);
    std::thread::sleep(Duration::from_secs(3));

    assert_eq!(setup.posts().len(), posts, "{:?}", setup.posts());
    assert_eq!(spans(&setup.posts()).len(), 5);
}

/// Waits until `endpoint`'s cursor is past every trace record and task end, with no send in flight.
fn until_exported(setup: &Setup, endpoint: &str) {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let state: (bool, bool) = db
            .query_row(
                "SELECT
                   coalesce((SELECT seq >= (SELECT coalesce(max(seq), 0) FROM trace)
                     AND ended >= (SELECT coalesce(max(seq), 0) FROM task_ends)
                     FROM exports WHERE endpoint = ?1), 0),
                   EXISTS (SELECT 1 FROM export_sends WHERE endpoint = ?1)",
                [endpoint],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        if state == (true, false) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the cursor never passed every record: {state:?}\ndaemon: {}",
            fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Waits until the fake `curl` holds `count` sends it never ended, and returns them.
fn until_hung(setup: &Setup, count: usize) -> Vec<serde_json::Value> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let hung: Vec<serde_json::Value> =
            fs::read_to_string(setup.dir.join("fake/otlp-hung.jsonl"))
                .unwrap_or_default()
                .split_inclusive('\n')
                .filter(|line| line.ends_with('\n'))
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
        if hung.len() >= count {
            return hung;
        }
        assert!(
            Instant::now() < deadline,
            "only {} hung sends\ndaemon: {}",
            hung.len(),
            fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Edits the workflow until the trace holds `count` reloads. An edit loads once it held for a poll,
/// and one made before the daemon's watch started is never seen, so each try waits 5 s for it.
fn reloaded(setup: &Setup, count: usize) {
    let workflow = setup.dir.join("factory/workflows/implement.toml");
    for edit in 0..12 {
        write_atomic(&workflow, &format!("{STEPS}\n# edit {count}.{edit}\n"));
        let tried = Instant::now() + Duration::from_secs(5);
        while Instant::now() < tried {
            if trace_records(setup, "factory.config.reloaded").len() >= count {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    panic!("no reload {count}");
}

#[test]
fn a_batch_whose_sends_never_end_is_sent_three_times_across_five_restarts_then_skipped() {
    let mut setup = Setup::with_workflow("otlp-unseen", STEPS);
    setup.telemetry("http://127.0.0.1:4318");
    setup.hold("curl-hang");
    setup.start();
    reloaded(&setup, 1);
    until_hung(&setup, 1);
    for sends in 2..=3 {
        setup.crash();
        setup.start();
        until_hung(&setup, sends);
    }
    setup.crash();
    setup.release("curl-hang");
    setup.start();
    let gave_up = "gave up on spans to http://127.0.0.1:4318 after 3 sends with no end seen";
    let deadline = Instant::now() + Duration::from_secs(60);
    while !fs::read_to_string(setup.dir.join("daemon.log"))
        .unwrap()
        .contains(gave_up)
    {
        assert!(Instant::now() < deadline, "the daemon never gave up");
        std::thread::sleep(Duration::from_millis(50));
    }
    reloaded(&setup, 2);
    setup.until_spans(1);
    // The cursor moves on the tick after curl ends.
    std::thread::sleep(Duration::from_millis(1500));
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    setup.crash();
    setup.start();
    std::thread::sleep(Duration::from_secs(3));

    let hung = until_hung(&setup, 3);
    assert_eq!(hung.len(), 3, "{hung:?}");
    assert!(hung.iter().all(|send| send == &hung[0]), "{hung:?}");
    assert_eq!(log.matches(gave_up).count(), 1, "{log}");
    let restarted = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert!(!restarted.contains(gave_up), "{restarted}");
    let skipped = spans(&hung[..1]);
    let later = spans(&setup.posts());
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert_eq!(later.len(), 1, "{later:?}");
    assert_ne!(later[0]["spanId"], skipped[0]["spanId"]);
    assert_eq!(later[0]["name"], "factory.config.reloaded");
}

#[test]
fn a_new_endpoint_gets_every_record_with_the_same_trace_and_span_ids() {
    let (mut setup, first) = exported("otlp-ids", "http://127.0.0.1:4318");
    setup.crash();
    setup.telemetry("http://127.0.0.1:4319/");
    setup.start();

    let all = setup.until_spans(10);

    let ids = |spans: &[serde_json::Value]| {
        let mut ids: Vec<_> = spans
            .iter()
            .map(|span| {
                [&span["traceId"], &span["spanId"], &span["parentSpanId"]].map(|id| id.to_string())
            })
            .collect();
        ids.sort();
        ids
    };
    let resent: Vec<_> = setup
        .posts()
        .into_iter()
        .filter(|post| post["url"] == "http://127.0.0.1:4319/v1/traces")
        .collect();
    assert_eq!(ids(&spans(&resent)), ids(&first));
    assert_eq!(all.len(), 10);
}

#[test]
fn a_failed_send_is_retried_and_its_spans_arrive_once() {
    let mut setup = Setup::with_workflow("otlp-retry", STEPS);
    setup.telemetry("http://127.0.0.1:4318");
    setup.hold("curl-fail");
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });

    setup.until_spans(5);

    assert!(!setup.dir.join("fake/curl-fail").exists());
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert!(
        log.contains("sending spans to http://127.0.0.1:4318 failed"),
        "{log}"
    );
    assert!(log.contains("curl: (7)"), "{log}");
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(spans(&setup.posts()).len(), 5);
}

#[test]
fn more_failed_sends_than_the_unseen_limit_still_deliver_every_span_once() {
    let mut setup = Setup::with_workflow("otlp-failures", STEPS);
    setup.telemetry("http://127.0.0.1:4318");
    fs::write(setup.dir.join("fake/curl-fail"), "4").unwrap();
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });

    setup.until_spans(5);

    assert!(!setup.dir.join("fake/curl-fail").exists());
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert_eq!(log.matches("curl: (7)").count(), 4, "{log}");
    assert!(!log.contains("gave up"), "{log}");
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(spans(&setup.posts()).len(), 5);
}

#[test]
fn a_batch_the_endpoint_rejects_as_malformed_is_skipped_rather_than_retried() {
    let mut setup = Setup::with_workflow("otlp-rejected", STEPS);
    setup.telemetry("http://127.0.0.1:4318");
    fs::write(setup.dir.join("fake/curl-status"), "400").unwrap();
    setup.calls(&[result("ready"), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    std::thread::sleep(Duration::from_secs(7));

    let calls = fs::read_to_string(setup.dir.join("fake/curl.log")).unwrap();
    assert_eq!(calls.lines().count(), setup.posts().len() + 1, "{calls}");
    // A retry would deliver the rejected spans, making all five arrive.
    assert!(spans(&setup.posts()).len() < 5, "{:?}", setup.posts());
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert_eq!(
        log.matches("rejected spans with HTTP 400").count(),
        1,
        "{log}"
    );
}
