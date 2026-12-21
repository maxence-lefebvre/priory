use super::*;

const INTAKE: &str = "name = \"demo\"\n\n[decisions.intake]\nrun = \"decision\"\nkey_env = \"TYPESAFE_API_KEY\"\nevaluation = \"intake.eval.toml\"\ntimeout = \"10s\"\n";

/// The fake model's answers by the title a request holds: heartbeats are noise, crashes `now`
/// and typos `later`, each at 0.95 or more.
const ANSWERS: &str = "Heartbeat\tintake\tyes 0.97 later 0.5\tjev-1.14.0\nCrash\tintake\tno 0.95 now 0.95\tjev-1.14.0\nTypo\tintake\tno 0.95 later 0.95\tjev-1.14.0\n";

/// Ten requests a person labeled: four heartbeats are noise, three crashes `now`, three typos `later`.
fn intake_cases() -> String {
    let cases = [
        ("heartbeat", "Heartbeat ok", None, 4),
        ("crash", "Crash in /divide", Some("now"), 3),
        ("typo", "Typo in docs", Some("later"), 3),
    ];
    cases
        .iter()
        .flat_map(|(name, title, band, count)| {
            (1..=*count).map(move |n| {
                let label = match band {
                    Some(band) => format!("noise = false\nband = \"{band}\"\n"),
                    None => "noise = true\n".to_owned(),
                };
                format!("[[cases]]\nname = \"{name}-{n}\"\nkind = \"sentry.issue.created\"\ntitle = \"{title}\"\n{label}\n")
            })
        })
        .collect()
}

/// A factory whose trigger names the intake point, calibrated on `calibration` when given, whose
/// model then answers by `answers`. `change` edits the factory before the daemon starts with `env`.
fn deciding(
    name: &str,
    calibration: Option<&str>,
    answers: &str,
    change: impl Fn(&Path),
    env: &[(&str, &str)],
) -> Setup {
    let mut setup = Setup::new(name);
    deciding_in(&setup, calibration, answers, change);
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), env);
    setup
}

/// Gives `setup`'s factory the intake point, as `deciding` does, without starting its daemon.
fn deciding_in(setup: &Setup, calibration: Option<&str>, answers: &str, change: impl Fn(&Path)) {
    let factory = setup.dir.join("factory");
    fs::write(factory.join("factory.toml"), INTAKE).unwrap();
    fs::write(factory.join("intake.eval.toml"), intake_cases()).unwrap();
    fs::write(
        factory.join("triggers/agent-label.toml"),
        format!("{TRIGGER}decision = \"intake\"\n"),
    )
    .unwrap();
    if let Some(calibration) = calibration {
        fs::write(factory.join("answers.tsv"), calibration).unwrap();
        calibrated(setup);
    }
    fs::write(factory.join("answers.tsv"), answers).unwrap();
    change(&factory);
}

/// Calibrates `setup`'s intake point on the answers in its factory, and checks that it counts.
fn calibrated(setup: &Setup) {
    let output = calibrate(setup);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{output:?}");
    assert!(
        stdout.contains("10/10 labeled cases, 100%, needs 90%: calibrated"),
        "{stdout}"
    );
}

/// The calls the fake model took in `setup`'s factory, calibration included.
fn calls(setup: &Setup) -> usize {
    fs::read_to_string(setup.dir.join("factory/calls.log"))
        .unwrap_or_default()
        .lines()
        .count()
}

fn calibrate(setup: &Setup) -> Exit {
    setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env(KEY.0, KEY.1)
        .args(["calibrate", "intake"])
        .arg(setup.dir.join("factory"))
        .output()
        .unwrap()
}

/// The request for issue `issue`, titled `title`, in the band `today`.
fn titled(issue: u64, title: &str) -> Message {
    let mut request = requested_in(issue, Some("today"));
    request.data["title"] = json!(title);
    request
}

/// Polls until the inbox routed `request` past its intake decision, and returns its outcome, its
/// band or the reason of its drop, and its task.
fn routed(setup: &Setup, request: &Message) -> (String, Option<String>, Option<i64>) {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let row = db.query_row(
            "SELECT inbox.outcome, coalesce(tasks.band,
               (SELECT json_extract(drop_.data, '$.reason') FROM inbox AS drop_
                WHERE drop_.type = 'factory.intake.dropped'
                  AND json_extract(drop_.data, '$.request') = inbox.id)), inbox.task
             FROM inbox LEFT JOIN tasks ON tasks.id = inbox.task
             WHERE inbox.id = ?1 AND inbox.outcome NOT IN ('deciding', 'decided')",
            [request.id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        );
        if let Ok(row) = row {
            return row;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{request:?} was never routed"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Polls until the inbox records `request` with `outcome`.
fn until_outcome_of(setup: &Setup, request: &Message, outcome: &str) {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let found: Option<String> = db
            .query_row(
                "SELECT outcome FROM inbox WHERE id = ?1",
                [request.id.to_string()],
                |row| row.get(0),
            )
            .ok();
        if found.as_deref() == Some(outcome) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{request:?} is {found:?}, not {outcome}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// How many requests the inbox holds while the intake model decides them.
fn held(setup: &Setup) -> usize {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.query_row(
        "SELECT count(*) FROM inbox WHERE outcome = 'deciding'",
        [],
        |row| row.get::<_, i64>(0),
    )
    .unwrap_or(0) as usize
}

#[test]
fn a_band_a_calibrated_model_is_sure_of_starts_the_task_in_it() {
    let setup = deciding("intake-band", Some(ANSWERS), ANSWERS, |_| {}, &[KEY]);
    let request = titled(42, "Crash in /divide");

    setup.publish(&request);

    let (_, band, task) = routed(&setup, &request);
    assert_eq!(band.as_deref(), Some("now"));
    assert!(task.is_some());
    let decided = setup.until_decided(1);
    assert_eq!(decided[0]["point"], "intake");
    assert_eq!(decided[0]["action"], "banded");
    assert_eq!(
        decided[0]["band"],
        json!({ "choice": "now", "probability": 0.95 })
    );
}

#[test]
fn noise_a_calibrated_model_is_sure_of_starts_no_task_and_is_listed_as_dropped() {
    let setup = deciding("intake-noise", Some(ANSWERS), ANSWERS, |_| {}, &[KEY]);
    let request = titled(42, "Heartbeat ok");

    setup.publish(&request);

    let (outcome, reason, task) = routed(&setup, &request);
    assert_eq!(outcome, "dropped");
    assert_eq!(reason.as_deref(), Some("noise at 0.97"));
    assert_eq!(task, None);
    let inbox = setup.rows("inbox");
    assert!(
        inbox
            .iter()
            .any(|row| row
                .contains(&"dropped by decision model jev-1.14.0: noise at 0.97".to_owned())),
        "{inbox:?}"
    );
    let decided = setup.until_decided(1);
    assert_eq!(decided[0]["action"], "dropped");
}

/// A case of a request left as it came: its name, the calibration's answers if it has one, the
/// answers after, the daemon's environment and the reason the trace gives.
type Fallback<'a> = (
    &'a str,
    Option<&'a str>,
    &'a str,
    &'a [(&'a str, &'a str)],
    &'a str,
);

#[test]
fn a_model_that_is_unsure_fails_or_is_not_calibrated_leaves_the_request_as_it_came() {
    let timeout = |factory: &Path| {
        let file = factory.join("factory.toml");
        let text = fs::read_to_string(&file).unwrap();
        fs::write(file, text.replace("timeout = \"10s\"", "timeout = \"1s\"")).unwrap();
    };
    let cases: [Fallback; 8] = [
        (
            "intake-under",
            Some(ANSWERS),
            "Crash\tintake\tyes 0.6 now 0.6\tjev-1.14.0\n",
            &[KEY],
            "under the threshold 0.9",
        ),
        (
            "intake-unknown-band",
            Some(ANSWERS),
            "Crash\tintake\tno 0.95 someday 0.95\tjev-1.14.0\n",
            &[KEY],
            "the answer picks \"someday\", not one of the options",
        ),
        (
            "intake-garbage",
            Some(ANSWERS),
            "Crash\tgarbage\t-\t-\n",
            &[KEY],
            "the answer is not JSON",
        ),
        (
            "intake-fails",
            Some(ANSWERS),
            "Typo\tintake\tno 0.95 later 0.95\tjev-1.14.0\n",
            &[KEY],
            "it exited 1: no answer for",
        ),
        (
            "intake-slow",
            Some(ANSWERS),
            "Crash\tsleep\t3\t-\n",
            &[KEY],
            "it ran past 1s",
        ),
        (
            "intake-other-model",
            Some(ANSWERS),
            "Crash\tintake\tyes 0.97 now 0.95\tjev-1.15.0\n",
            &[KEY],
            "answered by jev-1.15.0, calibrated on jev-1.14.0",
        ),
        (
            "intake-uncalibrated",
            None,
            ANSWERS,
            &[KEY],
            "not calibrated: no calibration",
        ),
        (
            "intake-no-key",
            Some(ANSWERS),
            ANSWERS,
            &[],
            "TYPESAFE_API_KEY is unset",
        ),
    ];
    for (name, calibration, answers, env, why) in cases {
        let change = |factory: &Path| {
            if name == "intake-slow" {
                timeout(factory);
            }
        };
        let setup = deciding(name, calibration, answers, change, env);
        let request = titled(42, "Crash in /divide");

        setup.publish(&request);

        let (outcome, band, _) = routed(&setup, &request);
        assert_eq!(
            (outcome.as_str(), band.as_deref()),
            ("created", Some("today")),
            "{name}"
        );
        let decided = setup.until_decided(1);
        assert_eq!(decided.len(), 1, "{name}: {decided:?}");
        assert_eq!(decided[0]["acted"], false, "{name}");
        let given = decided[0]["why"].as_str().unwrap_or_default();
        assert!(
            given.starts_with(why),
            "{name}: {given} does not start with {why}"
        );
    }
}

#[test]
fn past_its_daily_calls_the_model_is_not_called() {
    let once = |factory: &Path| {
        let file = factory.join("factory.toml");
        let text = fs::read_to_string(&file).unwrap();
        fs::write(file, format!("{text}daily_calls = 1\n")).unwrap();
    };
    let setup = deciding("intake-daily", Some(ANSWERS), ANSWERS, once, &[KEY]);
    let (first, second) = (titled(42, "Crash in /divide"), titled(43, "Heartbeat ok"));

    setup.publish(&first);
    setup.publish(&second);

    assert_eq!(routed(&setup, &second).1.as_deref(), Some("today"));
    let decided = setup.until_decided(2);
    let called: Vec<bool> = decided
        .iter()
        .map(|record| record["called"] == true)
        .collect();
    assert_eq!(
        called.iter().filter(|called| **called).count(),
        1,
        "{decided:?}"
    );
    assert!(
        decided
            .iter()
            .any(|record| record["why"] == "the day's 1 calls are spent"),
        "{decided:?}"
    );
}

#[test]
fn a_band_or_an_ask_its_pre_script_set_is_not_sent_to_the_model() {
    let setup = deciding("intake-pre", Some(ANSWERS), ANSWERS, |_| {}, &[KEY]);
    let mut banded = titled(42, "Heartbeat ok");
    banded.data["band"] = json!("later");
    banded.data["pre"] = json!({ "script": "scripts/pre", "changed": ["band"],
        "band": { "from": "today", "to": "later" } });
    let mut asked = titled(43, "Heartbeat ok");
    asked.data["pre"] = json!({ "script": "scripts/pre", "asked": "Start it?" });

    setup.publish(&banded);
    setup.publish(&asked);

    assert_eq!(routed(&setup, &banded).1.as_deref(), Some("later"));
    assert_ne!(routed(&setup, &asked).0, "dropped");
    assert_eq!(setup.decided(), Vec::<serde_json::Value>::new());
    // The ten calls of the calibration, and none since.
    assert_eq!(calls(&setup), 10);
}

#[test]
fn a_request_called_noise_at_the_threshold_fails_the_calibration() {
    let setup = Setup::new("intake-miss");
    let factory = setup.dir.join("factory");
    fs::write(factory.join("factory.toml"), INTAKE).unwrap();
    fs::write(factory.join("intake.eval.toml"), intake_cases()).unwrap();
    let missing = ANSWERS.replace("Typo\tintake\tno 0.95", "Typo\tintake\tyes 0.95");
    fs::write(factory.join("answers.tsv"), missing).unwrap();

    let output = calibrate(&setup);

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{output:?}");
    assert!(
        stdout.contains("not calibrated: it called typo-1, typo-2, typo-3 noise at the threshold"),
        "{stdout}"
    );
    let stored = setup.trace();
    let record = stored
        .iter()
        .find(|record| record["type"] == "factory.decision.calibrated")
        .unwrap();
    assert_eq!(record["data"]["point"], "intake");
    assert_eq!(
        record["data"]["misses"],
        json!(["typo-1", "typo-2", "typo-3"])
    );
}

/// A workflow whose one step asks a person, with no agent.
const APPROVE: &str = "start = \"approve\"\n\n[[steps]]\nid = \"approve\"\ndecides = \"human\"\neffect = \"none\"\noptions = [\"approved\", \"rejected\"]\nnext = { approved = \"done\", rejected = \"stop\" }\n";

/// A request a person typed, for the approve workflow, which never waits for the intake model.
fn typed(issue: u64) -> Message {
    let mut request = titled(issue, "Crash in /divide");
    request.data["trigger"] = json!("cli");
    request.data["workflow"] = json!("approve");
    request
}

#[test]
fn a_slow_intake_model_holds_no_ask_answer_or_hook_line() {
    let approve = |factory: &Path| {
        fs::write(factory.join("workflows/approve.toml"), APPROVE).unwrap();
    };
    let slow = "Crash\tsleep\t8\t-\n";
    let setup = deciding("intake-slow-loop", Some(ANSWERS), slow, approve, &[KEY]);
    setup.publish(&typed(7));
    setup.until("asks", |rows| rows.len() == 1);

    for issue in 100..120 {
        setup.publish(&titled(issue, "Crash in /divide"));
    }
    let started = Instant::now();
    while held(&setup) < 16 || calls(&setup) == 10 {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "no call started"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    let answered = Instant::now();
    let answer = setup.priory(&["answer", "1", "approved", "--revision", "1"]);
    let answer_took = answered.elapsed();
    let hooked = Instant::now();
    let mut hook = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["hook", "Stop"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut hook.stdin.take().unwrap(), br#"{"session_id":"s1"}"#).unwrap();
    assert!(hook.wait().unwrap().success());
    let hook_took = hooked.elapsed();

    assert!(answer.status.success(), "{answer:?}");
    assert!(
        answer_took < Duration::from_secs(3),
        "the answer took {answer_took:?}"
    );
    assert!(
        hook_took < Duration::from_secs(3),
        "the hook line took {hook_took:?}"
    );
    assert!(!setup.dir.join("home/signals.spool").exists());
    assert!(held(&setup) >= 16, "{} held", held(&setup));
    // The model still holds the burst: at most four calls run at once.
    assert!(calls(&setup) <= 10 + 4, "{} calls", calls(&setup));
}

#[test]
fn two_runners_ask_the_intake_model_once_and_fold_the_same_outcome() {
    let mut a = runner("intake-two", "a", None);
    let mut b = runner("intake-two", "b", Some(&a));
    for setup in [&a, &b] {
        deciding_in(setup, Some(ANSWERS), ANSWERS, |_| {});
    }
    let (noise, crash) = (titled(42, "Heartbeat ok"), titled(43, "Crash in /divide"));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_with(exe, &[KEY, ("PRIORY_NOW", T0)]);
    b.start_with(exe, &[KEY, ("PRIORY_NOW", T0)]);

    a.publish(&noise);
    a.publish(&crash);

    for setup in [&a, &b] {
        until_outcome_of(setup, &noise, "dropped");
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    let task = |setup: &Setup| {
        let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
        db.query_row(
            "SELECT task FROM inbox WHERE id = ?1",
            [crash.id.to_string()],
            |row| row.get::<_, Option<i64>>(0),
        )
        .ok()
        .flatten()
    };
    let (owner, other) = loop {
        match (task(&a), task(&b)) {
            (Some(_), None) => break (&a, &b),
            (None, Some(_)) => break (&b, &a),
            owned => assert!(
                Instant::now() < deadline,
                "the crash's task is on {owned:?}"
            ),
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(routed(owner, &crash).1.as_deref(), Some("now"));
    until_outcome_of(other, &crash, "elsewhere");
    // Twenty calls calibrated the two runners; one runner asked about each request once.
    assert_eq!(calls(&a) + calls(&b), 20 + 2);
    assert_eq!(owner.decided().len() + other.decided().len(), 2);
}

#[test]
fn a_rebuilt_state_folds_the_intake_outcomes_and_asks_nothing() {
    let mut setup = deciding("intake-rebuilt", Some(ANSWERS), ANSWERS, |_| {}, &[KEY]);
    let (noise, crash) = (titled(42, "Heartbeat ok"), titled(43, "Crash in /divide"));
    setup.publish(&noise);
    setup.publish(&crash);
    assert_eq!(routed(&setup, &noise).0, "dropped");
    assert_eq!(routed(&setup, &crash).1.as_deref(), Some("now"));
    setup.crash();

    // A new state file reads the whole log again, as a machine rebuilt from it does.
    for file in ["priory.db", "priory.db-wal", "priory.db-shm"] {
        let _ = fs::remove_file(setup.dir.join(file));
    }
    let bus = setup.bus();
    for connection in bus.connections().unwrap() {
        bus.disconnect(connection.id).unwrap();
    }
    calibrated(&setup);
    let before = calls(&setup);
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &[KEY]);

    assert_eq!(
        routed(&setup, &noise),
        ("dropped".to_owned(), Some("noise at 0.97".to_owned()), None)
    );
    assert_eq!(routed(&setup, &crash).1.as_deref(), Some("now"));
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(calls(&setup), before);
    assert_eq!(setup.decided(), Vec::<serde_json::Value>::new());
}

#[test]
fn a_typed_request_and_an_outsiders_request_route_without_the_intake_model() {
    let setup = deciding("intake-skips", Some(ANSWERS), ANSWERS, |_| {}, &[KEY]);
    let mut typed = titled(42, "Heartbeat ok");
    typed.data["trigger"] = json!("cli");
    let outsiders = Message::new(
        "github.issues.labeled",
        json!({ "repo": "owner/repo", "issue": 43, "label": "agent", "association": "NONE",
                "title": "Heartbeat ok" }),
    );
    let mut raised = titled(43, "Heartbeat ok");
    raised.data["source"] = json!(outsiders.id.to_string());

    setup.publish(&typed);
    setup.publish(&outsiders);
    setup.publish(&raised);

    assert_eq!(routed(&setup, &typed).0, "created");
    assert_eq!(routed(&setup, &raised).0, "created");
    assert_eq!(calls(&setup), 10);
    assert_eq!(setup.decided(), Vec::<serde_json::Value>::new());
}

#[test]
fn a_request_of_an_issue_whose_first_request_is_being_decided_joins_its_task_once_created() {
    let mut a = runner("intake-subject-wait", "a", None);
    deciding_in(&a, Some(ANSWERS), "Crash\tsleep\t3\t-\n", |_| {});
    let mut first = titled(43, "Crash in /divide");
    first.data["subjects"] = json!(["linear:ENG-7"]);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_with(exe, &[KEY, ("PRIORY_NOW", T0)]);
    a.publish(&first);
    until_outcome_of(&a, &first, "deciding");

    let later = Message::new(
        "factory.task.requested",
        json!({
            "workflow": "implement",
            "key": "cli:ENG-7",
            "band": null,
            "lane": null,
            "trigger": "cli",
            "source": "source",
            "subjects": ["linear:ENG-7"],
        }),
    )
    .subject("cli:ENG-7");
    a.publish(&later);
    until_outcome_of(&a, &later, "elsewhere");

    until_outcome_of(&a, &later, "kept");
    let db = rusqlite::Connection::open(a.dir.join("priory.db")).unwrap();
    let (task, reason): (Option<i64>, String) = db
        .query_row(
            "SELECT task, reason FROM inbox WHERE id = ?1",
            [later.id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(task, routed(&a, &first).2);
    assert_eq!(
        reason,
        "joined: linear:ENG-7 is active as github:owner/repo#43"
    );
    let tasks: i64 = db
        .query_row("SELECT count(*) FROM tasks", [], |row| row.get(0))
        .unwrap();
    assert_eq!(tasks, 1);
}
