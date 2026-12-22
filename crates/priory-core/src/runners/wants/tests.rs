use super::*;
use crate::room::Need;
use herdr_bus::Message;
use priory_intake::intake::RUNNER_ALIVE as ALIVE;

const GB: u64 = 1 << 30;

fn at(seconds: i64) -> Timestamp {
    "2026-12-22T10:00:00Z".parse::<Timestamp>().unwrap() + SignedDuration::from_secs(seconds)
}

/// A factory of runners `a` and `b`, read on `b`, and a home with one clone.
struct Fixture {
    db: Connection,
    factory: Factory,
    dir: std::path::PathBuf,
}

impl Fixture {
    fn new() -> Fixture {
        let dir = std::env::temp_dir().join(format!("priory-wants-{}", uuid::Uuid::new_v4()));
        for (path, text) in [
            ("factory/factory.toml", "name = \"wants\"\n"),
            ("factory/runners/a.toml", "platform = { os = \"linux\" }\n"),
            ("factory/runners/b.toml", "platform = { os = \"linux\" }\n"),
            ("home/repos/owner/name/.git/HEAD", "ref: refs/heads/main\n"),
        ] {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let factory = priory_factory::factory::load(&dir.join("factory")).0;
        Fixture {
            db: crate::state::memory(),
            factory,
            dir,
        }
    }

    fn home(&self) -> std::path::PathBuf {
        self.dir.join("home")
    }

    /// Ticks `b`'s want at `seconds` with `waiting` and a machine that has room.
    fn tick(
        &mut self,
        wanting: &mut Wanting,
        seconds: i64,
        waiting: &[(&'static str, u64)],
    ) -> bool {
        let waiting: BTreeMap<&'static str, u64> = waiting.iter().copied().collect();
        let room = Ok(Room {
            memory_free: 30 * GB + GB / 2,
            memory_total: 64 * GB,
            disk_free: 200 * GB,
            disk_total: 500 * GB,
            load: 3.24,
            cpus: 22,
        });
        let share = Share {
            memory: 0.9,
            cpu: 0.9,
        };
        let now = Now {
            waiting: Some(&waiting),
            room: &room,
            share: &share,
            promised: Need::default(),
        };
        let home = self.home();
        wanting
            .tick(&mut self.db, &self.factory, "b", &home, at(seconds), now)
            .unwrap()
    }

    fn wants_sent(&self) -> Vec<Value> {
        self.db
            .prepare("SELECT message FROM sends ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|text| serde_json::from_str::<Value>(&text.unwrap()).unwrap())
            .filter(|message| message["type"] == WANTED)
            .collect()
    }

    /// Reads `message` on `b` as the daemon does, through the inbox's front door.
    fn read(&mut self, message: &Message) {
        let trace = Trace {
            factory: &self.factory,
            revision: None,
            machine: None,
            runner: Some("b".to_owned()),
            usage: |_, _| None,
        };
        let tx = self.db.transaction().unwrap();
        crate::state::handle_in(&tx, message, &trace, None).unwrap();
        tx.commit().unwrap();
    }

    fn count(&self, sql: &str) -> i64 {
        self.db.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    fn listed(&self, runner: &str) -> Value {
        let listed = listing(&self.db, &self.factory).unwrap();
        listed["runners"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["runner"] == runner)
            .unwrap()
            .clone()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn want(runner: &str, seconds: i64) -> Message {
    let data = json!({
        "runner": runner,
        "want": uuid::Uuid::new_v4().to_string(),
        "room": { "memory_gb": 21, "disk_gb": 140, "load": 3.2, "ceiling": 19.8 },
        "full": {
            "lanes": [], "triggers": [], "review_lanes": [], "review_batches": [],
            "spend_lanes": [], "spend_triggers": []
        },
        "clones": ["owner/name"],
    });
    Message::new(WANTED, data).subject(runner).time(at(seconds))
}

fn alive(runner: &str, seconds: i64, data: Value) -> Message {
    let mut data = data;
    data["runner"] = json!(runner);
    Message::new(ALIVE, data).subject(runner).time(at(seconds))
}

#[test]
fn a_runner_with_room_sends_a_want_with_its_room_rounded() {
    let mut fixture = Fixture::new();

    assert!(fixture.tick(&mut Wanting::default(), 0, &[]));

    let sent = fixture.wants_sent();
    assert_eq!(sent.len(), 1);
    let data = &sent[0]["data"];
    assert_eq!(data["runner"], "b");
    assert_eq!(sent[0]["subject"], "b");
    // 30.5 GB free less the 6.4 GB the 90 % share keeps; 200 GB of disk less its 20 GB floor.
    assert_eq!(
        data["room"],
        json!({ "memory_gb": 24, "disk_gb": 180, "load": 3.2, "ceiling": 19.8 })
    );
    assert_eq!(data["clones"], json!(["owner/name"]));
    assert_eq!(data["full"]["lanes"], json!([]));
    assert!(uuid::Uuid::parse_str(data["want"].as_str().unwrap()).is_ok());
}

#[test]
fn a_runner_with_a_task_waiting_for_room_sends_no_want() {
    let mut fixture = Fixture::new();

    assert!(!fixture.tick(&mut Wanting::default(), 0, &[("memory", 1)]));

    assert!(fixture.wants_sent().is_empty());
}

#[test]
fn a_paused_runner_sends_no_want() {
    let mut fixture = Fixture::new();
    crate::state::pause(&fixture.db, Some("upgrade"), None).unwrap();

    assert!(!fixture.tick(&mut Wanting::default(), 0, &[]));

    assert!(fixture.wants_sent().is_empty());
}

#[test]
fn a_want_renews_2_minutes_after_the_last_and_not_sooner() {
    let mut fixture = Fixture::new();
    let mut wanting = Wanting::default();

    assert!(fixture.tick(&mut wanting, 0, &[]));
    assert!(!fixture.tick(&mut wanting, 119, &[]));
    assert!(fixture.tick(&mut wanting, 120, &[]));

    let sent = fixture.wants_sent();
    assert_eq!(sent.len(), 2);
    assert_ne!(sent[0]["data"]["want"], sent[1]["data"]["want"]);
}

#[test]
fn a_factory_of_one_runner_sends_no_want() {
    let mut fixture = Fixture::new();
    std::fs::remove_file(fixture.dir.join("factory/runners/a.toml")).unwrap();
    fixture.factory = priory_factory::factory::load(&fixture.dir.join("factory")).0;

    assert!(!fixture.tick(&mut Wanting::default(), 0, &[]));
}

#[test]
fn a_want_older_than_2_minutes_in_log_time_reads_as_no_room() {
    let mut fixture = Fixture::new();
    fixture.read(&want("a", 0));
    fixture.read(&alive("b", 60, json!({})));

    let row = fixture.listed("a");
    assert_eq!(row["room"], true);
    assert_eq!(row["want"]["age_seconds"], 60);
    assert_eq!(row["want"]["room"]["memory_gb"], 21);

    fixture.read(&alive("b", 120, json!({})));
    let row = fixture.listed("a");
    assert_eq!(row["room"], false);
    assert_eq!(row["want"]["live"], false);
    assert_eq!(fixture.listed("b")["room"], false);
}

#[test]
fn a_want_takes_one_row_per_runner_and_wakes_no_task() {
    let mut fixture = Fixture::new();
    for seconds in [0, 120, 240] {
        fixture.read(&want("a", seconds));
    }
    // A log read again from an earlier place keeps the newest.
    fixture.read(&want("a", 120));

    assert_eq!(fixture.count("SELECT count(*) FROM runner_wants"), 1);
    assert_eq!(
        fixture.count("SELECT count(*) FROM runner_wants WHERE time = '2026-12-22T10:04:00Z'"),
        1
    );
    assert_eq!(fixture.count("SELECT count(*) FROM inbox"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM tasks"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM sends"), 0);
}

#[test]
fn a_want_of_a_runner_the_factory_lacks_writes_nothing() {
    let mut fixture = Fixture::new();

    fixture.read(&want("stranger", 0));

    assert_eq!(fixture.count("SELECT count(*) FROM runner_wants"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM inbox"), 0);
}

#[test]
fn a_view_only_machine_ignores_a_want() {
    let mut fixture = Fixture::new();
    let trace = Trace {
        factory: &fixture.factory,
        revision: None,
        machine: None,
        runner: None,
        usage: |_, _| None,
    };

    crate::runners::view(&mut fixture.db, &want("a", 0), "laptop", &trace).unwrap();

    assert_eq!(fixture.count("SELECT count(*) FROM runner_wants"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM inbox"), 0);
}

#[test]
fn an_older_build_routes_a_want_to_no_task() {
    let mut fixture = Fixture::new();
    let trace = Trace {
        factory: &fixture.factory,
        revision: None,
        machine: None,
        runner: Some("b".to_owned()),
        usage: |_, _| None,
    };
    let tx = fixture.db.transaction().unwrap();
    // A build without the want's handler takes it through routing, as any message it does not know.
    crate::state::route_in(&tx, &want("a", 0), &trace, None).unwrap();
    tx.commit().unwrap();

    assert_eq!(fixture.count("SELECT count(*) FROM tasks"), 0);
    assert_eq!(fixture.count("SELECT count(*) FROM sends"), 0);
}

#[test]
fn an_alive_message_without_features_reads_as_no_features() {
    let mut fixture = Fixture::new();
    fixture.read(&alive("a", 0, json!({ "features": ["wants"] })));
    assert_eq!(fixture.listed("a")["features"], json!(["wants"]));

    fixture.read(&alive("a", 60, json!({ "jam": false })));

    assert_eq!(fixture.listed("a")["features"], json!([]));
    assert_eq!(fixture.count("SELECT count(*) FROM runner_features"), 0);
}
