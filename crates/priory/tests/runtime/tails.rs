use super::*;

/// Adds `count` live runs beside run 1, each of its own task, in tmux session `priory-t{n}` whose
/// pane runs `sleep` and shows `line {n}`. Returns their sessions.
fn more_runs(setup: &Setup, count: usize) -> Vec<String> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    (2..count + 2)
        .map(|n| {
            let name = format!("priory-t{n}");
            setup.tmux_out(&[
                "new-session",
                "-d",
                "-s",
                &name,
                "-x",
                "80",
                "-y",
                "10",
                "sleep 600",
            ]);
            let pane = format!("={name}:");
            setup.tmux_out(&["set-option", "-p", "-t", &pane, "@priory", &format!("s{n}")]);
            db.execute(
                "INSERT INTO tasks (key, workflow, step, state, trigger, source)
                 VALUES (?1, 'w', 'build', 'running', 't', 'e')",
                [format!("extra-{n}")],
            )
            .unwrap();
            db.execute(
                "INSERT INTO runs (task, step, tmux, session) VALUES (?1, 'build', ?2, ?3)",
                rusqlite::params![db.last_insert_rowid(), name, format!("s{n}")],
            )
            .unwrap();
            setup.shows(&pane, &format!("line {n}"));
            name
        })
        .collect()
}

/// The live runs that `/api/runs?live=1` lists.
fn live(address: &str) -> Vec<serde_json::Value> {
    let (status, body) = http(address, "GET", "/api/runs?live=1", "", "");
    assert_eq!(status, 200, "{body}");
    let listed: serde_json::Value = serde_json::from_str(&body).unwrap();
    listed["runs"].as_array().unwrap().clone()
}

/// The tail line of the run in tmux session `name`, as the server listed it.
fn tail_of(setup: &Setup, runs: &[serde_json::Value], name: &str) -> Option<String> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let id: i64 = db
        .query_row(
            "SELECT id FROM runs WHERE tmux = ?1 AND ended IS NULL",
            [name],
            |row| row.get(0),
        )
        .unwrap();
    let run = runs.iter().find(|run| run["run"] == id).unwrap();
    run["tail"]["line"].as_str().map(str::to_owned)
}

/// When each read of the pane of tmux session `name` started, in Unix seconds, from the fake's log.
fn reads(setup: &Setup, name: &str) -> Vec<f64> {
    let target = format!(" list-panes -s -t ={name}: ");
    fs::read_to_string(setup.dir.join("fake/tmux-calls.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains(&target))
        .filter_map(|line| line.split(' ').next()?.parse().ok())
        .collect()
}

fn unix_now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
}

#[test]
fn twenty_live_runs_polled_by_three_pages_read_each_pane_at_most_twice_in_twelve_seconds() {
    let setup = Setup::running("tails-bound");
    let mut names = more_runs(&setup, 19);
    names.push("priory-1".to_owned());
    setup.shows("=priory-1:", "\x1b[1mrunning\x1b[0m 14 tests\r\n\r\n");
    // The setup's daemon read run 1's pane before the server started.
    fs::write(setup.dir.join("fake/tmux-calls.log"), "").unwrap();
    let (mut server, address) = serving(&setup, WATCH, &[("TEST_TOKEN", SERVE_TOKEN)]);

    let end = Instant::now() + Duration::from_secs(12);
    let pages: Vec<_> = (0..3)
        .map(|_| {
            let address = address.clone();
            std::thread::spawn(move || {
                let mut last = Vec::new();
                while Instant::now() < end {
                    last = live(&address);
                    std::thread::sleep(Duration::from_millis(100));
                }
                last
            })
        })
        .collect();
    let listed: Vec<_> = pages.into_iter().map(|page| page.join().unwrap()).collect();

    assert_eq!(listed[0].len(), 20);
    for name in &names {
        let count = reads(&setup, name).len();
        assert!((1..=2).contains(&count), "{name} was read {count} times");
    }
    let runs = live(&address);
    assert_eq!(
        tail_of(&setup, &runs, "priory-1").as_deref(),
        Some("running 14 tests")
    );
    assert_eq!(
        tail_of(&setup, &runs, "priory-t7").as_deref(),
        Some("line 7")
    );
    let run = runs.iter().find(|run| run["tail"].is_object()).unwrap();
    assert!(run["tail"]["at"].as_str().unwrap().ends_with('Z'), "{run}");
    server.kill().unwrap();
    server.wait().unwrap();
}

#[test]
fn a_hung_pane_delays_no_other_runs_tail_and_no_other_endpoint() {
    let setup = Setup::running("tails-hung");
    more_runs(&setup, 2);
    fs::write(setup.dir.join("fake/tmux-hang-panes-of"), "priory-t2").unwrap();
    let (mut server, address) = serving(&setup, WATCH, &[("TEST_TOKEN", SERVE_TOKEN)]);

    live(&address);
    let deadline = Instant::now() + Duration::from_secs(10);
    let hung = loop {
        if let Some(&started) = reads(&setup, "priory-t2").first() {
            break started;
        }
        assert!(Instant::now() < deadline, "the hung pane was never read");
        std::thread::sleep(Duration::from_millis(20));
    };
    let runs = live(&address);
    let (status, _) = http(&address, "GET", "/api/desk", "", "");
    let answered = unix_now();

    assert_eq!(status, 200);
    // The read of the hung pane lasts its 2 s deadline, so an answer before then never waited on it.
    assert!(
        answered < hung + 2.0,
        "answered {:.2} s after the hung read began",
        answered - hung
    );
    assert_eq!(tail_of(&setup, &runs, "priory-t2"), None);
    let deadline = Instant::now() + Duration::from_secs(10);
    let other = loop {
        if let Some(&started) = reads(&setup, "priory-t3").first() {
            break started;
        }
        assert!(Instant::now() < deadline, "the other pane was never read");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(
        other < hung + 2.0,
        "the other pane waited {:.2} s",
        other - hung
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while tail_of(&setup, &live(&address), "priory-t3").as_deref() != Some("line 3") {
        assert!(
            Instant::now() < deadline,
            "the other run's tail never showed"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(3));
    live(&address);
    assert_eq!(
        reads(&setup, "priory-t2").len(),
        1,
        "the hung pane was read again before its backoff"
    );
    server.kill().unwrap();
    server.wait().unwrap();
}

#[test]
fn a_tail_hides_the_factorys_secrets_and_terminal_off_reads_no_pane() {
    let setup = Setup::running("tails-secrets");
    let serve = format!("{WATCH}redact_env = [\"TEST_ONE\"]\n");
    let env = [
        ("TEST_TOKEN", SERVE_TOKEN),
        ("TEST_ONE", "overlap-secret-one"),
    ];
    setup.shows(
        "=priory-1:",
        "token overlap-secret-one and ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa done",
    );
    let (mut server, address) = serving(&setup, &serve, &env);

    let deadline = Instant::now() + Duration::from_secs(10);
    let line = loop {
        if let Some(line) = tail_of(&setup, &live(&address), "priory-1") {
            break line;
        }
        assert!(Instant::now() < deadline, "no tail showed");
        std::thread::sleep(Duration::from_millis(100));
    };

    assert_eq!(line, "token [redacted] and [redacted] done");
    server.kill().unwrap();
    server.wait().unwrap();
    let factory = setup.dir.join("factory/factory.toml");
    let settings = fs::read_to_string(&factory).unwrap().replace(&serve, "");
    fs::write(&factory, settings).unwrap();
    let before = reads(&setup, "priory-1").len();
    let (mut server, address) = serving(
        &setup,
        &format!("{WATCH}terminal = \"off\"\n"),
        &[("TEST_TOKEN", SERVE_TOKEN)],
    );
    for _ in 0..5 {
        let runs = live(&address);
        assert_eq!(runs[0]["tail"], serde_json::Value::Null, "{runs:?}");
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(reads(&setup, "priory-1").len(), before);
    server.kill().unwrap();
    server.wait().unwrap();
}
