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
        let output = calibrate(&setup);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{output:?}");
        assert!(
            stdout.contains("10/10 labeled cases, 100%, needs 90%: calibrated"),
            "{stdout}"
        );
    }
    fs::write(factory.join("answers.tsv"), answers).unwrap();
    change(&factory);
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), env);
    setup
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

/// Polls until the inbox holds `request`, and returns its type, its band or reason, and its task.
fn routed(setup: &Setup, request: &Message) -> (String, Option<String>, Option<i64>) {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let row = db.query_row(
            "SELECT inbox.type, coalesce(tasks.band, json_extract(inbox.data, '$.reason')), inbox.task
             FROM inbox LEFT JOIN tasks ON tasks.id = inbox.task WHERE inbox.id = ?1",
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

#[test]
fn a_band_a_calibrated_model_is_sure_of_starts_the_task_in_it() {
    let setup = deciding("intake-band", Some(ANSWERS), ANSWERS, |_| {}, &[KEY]);
    let request = titled(42, "Crash in /divide");

    setup.publish(&request);

    let (kind, band, task) = routed(&setup, &request);
    assert_eq!(
        (kind.as_str(), band.as_deref()),
        ("factory.task.requested", Some("now"))
    );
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

    let (kind, reason, task) = routed(&setup, &request);
    assert_eq!(kind, "factory.intake.dropped");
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

        let (kind, band, _) = routed(&setup, &request);
        assert_eq!(
            (kind.as_str(), band.as_deref()),
            ("factory.task.requested", Some("today")),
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
    assert_eq!(decided[1]["why"], "the day's 1 calls are spent");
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
    assert_eq!(routed(&setup, &asked).0, "factory.task.requested");
    let decided = setup.until_decided(2);
    let whys: Vec<&str> = decided
        .iter()
        .map(|record| record["why"].as_str().unwrap())
        .collect();
    assert_eq!(
        whys,
        ["scripts/pre set the band", "scripts/pre asked a person"]
    );
    // The ten calls of the calibration, and none since.
    let calls = fs::read_to_string(setup.dir.join("factory/calls.log")).unwrap();
    assert_eq!(calls.lines().count(), 10);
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
