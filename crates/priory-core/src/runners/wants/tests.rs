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
        Fixture::with(&[("factory/factory.toml", "name = \"wants\"\n")])
    }

    /// A fixture whose factory also holds `files`, a `factory.toml` among them replacing the plain one.
    fn with(files: &[(&str, &str)]) -> Fixture {
        let dir = std::env::temp_dir().join(format!("priory-wants-{}", uuid::Uuid::new_v4()));
        let plain = [
            ("factory/factory.toml", "name = \"wants\"\n"),
            ("factory/runners/a.toml", "platform = { os = \"linux\" }\n"),
            ("factory/runners/b.toml", "platform = { os = \"linux\" }\n"),
            ("home/repos/owner/name/.git/HEAD", "ref: refs/heads/main\n"),
        ];
        for (path, text) in plain.iter().chain(files) {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let (factory, problems) = priory_factory::factory::load(&dir.join("factory"));
        assert!(problems.is_empty(), "{problems:?}");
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
        self.tick_with(wanting, seconds, waiting, 30 * GB + GB / 2)
    }

    /// Ticks `b`'s want with `free` bytes of its 64 GB of memory free.
    fn tick_with(
        &mut self,
        wanting: &mut Wanting,
        seconds: i64,
        waiting: &[(&'static str, u64)],
        free: u64,
    ) -> bool {
        let waiting: BTreeMap<&'static str, u64> = waiting.iter().copied().collect();
        let room = Ok(Room {
            memory_free: free,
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

    /// `runner`'s row of `priory runners` on `b`, whose daemon runs.
    fn listed(&self, runner: &str) -> Value {
        let here = Here {
            runner: Some("b"),
            daemon: true,
            now: at(0),
        };
        self.listed_on(runner, &here)
    }

    fn listed_on(&self, runner: &str, here: &Here) -> Value {
        let listed = listing(&self.db, &self.factory, here).unwrap();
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
            "lanes": [], "triggers": [], "review_lanes": [], "review_no_lane": false,
            "review_batches": [],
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
fn a_runner_short_of_memory_for_the_default_agent_sends_no_want() {
    let mut fixture = Fixture::new();

    // 5 GB free of 64: the 90 % share keeps 6.4 GB free, so no 4 GB agent fits.
    assert!(!fixture.tick_with(&mut Wanting::default(), 0, &[], 5 * GB));

    assert!(fixture.wants_sent().is_empty());
}

#[test]
fn a_runner_whose_check_failed_checks_again_after_30_seconds_and_not_sooner() {
    let mut fixture = Fixture::new();
    let mut wanting = Wanting::default();

    assert!(!fixture.tick(&mut wanting, 0, &[("memory", 1)]));

    assert!(!wanting.due(&fixture.factory, at(29)));
    assert!(wanting.due(&fixture.factory, at(30)));
    assert!(fixture.tick(&mut wanting, 30, &[]));
}

const PRICES: &str = "[m1]\ninput = 1.0\noutput = 1.0\ncache_read = 0.1\ncache_write = 1.0\n";

/// Records $2 of model spend now for task `task`, and marks `caps` reached.
fn spend(db: &Connection, task: i64, caps: &[&str]) {
    let event = json!({ "data": {
        "decider": "model", "model": "m1", "task": task, "tokens": { "input": 2_000_000 }
    }});
    db.execute(
        "INSERT INTO trace (id, type, time, event)
         VALUES ('t1', 'factory.step.ended', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), ?1)",
        [event.to_string()],
    )
    .unwrap();
    for cap in caps {
        db.execute(
            "INSERT INTO spend_reached (cap, line) VALUES (?1, 'reached')",
            [cap],
        )
        .unwrap();
    }
}

#[test]
fn a_runner_at_its_factory_spend_cap_sends_no_want() {
    let mut fixture = Fixture::with(&[
        (
            "factory/factory.toml",
            "name = \"wants\"\n\n[caps]\nday = 1.0\n",
        ),
        ("factory/prices.toml", PRICES),
    ]);
    spend(&fixture.db, 1, &["factory.day"]);

    assert!(!fixture.tick(&mut Wanting::default(), 0, &[]));

    assert!(fixture.wants_sent().is_empty());
}

#[test]
fn a_want_names_every_lane_trigger_and_batch_it_cannot_start() {
    let mut fixture = Fixture::with(&[
        (
            "factory/factory.toml",
            "name = \"wants\"\n\n[queue]\nreview_limit = 1\n\n\
             [caps]\nlanes = { \"core/spent\" = { day = 1.0 } }\n",
        ),
        ("factory/prices.toml", PRICES),
        (
            "factory/lanes.toml",
            "[lane.\"core/busy\"]\nmax_running = 1\n",
        ),
        (
            "factory/triggers/cli.toml",
            "source = \"cli\"\nworkflow = \"build\"\nmax_running = 1\ncaps = { day = 1.0 }\n",
        ),
        (
            "factory/workflows/build.toml",
            "start = \"go\"\n\n[[steps]]\nid = \"go\"\ndecides = \"human\"\neffect = \"none\"\n\
             options = [\"go\"]\nnext = { go = \"done\" }\n",
        ),
    ]);
    fixture
        .db
        .execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, lane, batch) VALUES
               (1, 'cli:busy', 'build', 'code', 'running', 'cli', 'a', 'core/busy', NULL),
               (2, 'cli:misc', 'build', 'code', 'done', 'cli', 'b', 'team/misc', NULL),
               (3, 'cli:none', 'build', 'code', 'done', 'cli', 'c', NULL, NULL),
               (6, 'batch:plan', 'batch', 'plan', 'done', 'cli', 'd', NULL, NULL),
               (7, 'cli:entry', 'build', 'code', 'queued', 'cli', 'e', 'core/entry', 5),
               (8, 'cli:merged', 'build', 'code', 'done', 'cli', 'f', 'core/entry', 5),
               (9, 'cli:spent', 'build', 'code', 'done', 'cli', 'g', 'core/spent', NULL);
             INSERT INTO runs (task, step, agent, tmux, session, started)
               VALUES (1, 'code', 'implementer', 'priory-1', 's1', '2026-12-22T09:00:00Z');
             INSERT INTO batches (id, key, task, issues, entries_workflow)
               VALUES (5, 'batch:plan', 6, '[]', 'build');
             INSERT INTO pull_requests (task, resource, branch, base) VALUES
               (2, 'github:owner/name#2', 'priory/2', 'main'),
               (3, 'github:owner/name#3', 'priory/3', 'main'),
               (8, 'github:owner/name#8', 'priory/8', 'main');",
        )
        .unwrap();
    spend(&fixture.db, 9, &["lane:core/spent.day", "trigger:cli.day"]);

    assert!(fixture.tick(&mut Wanting::default(), 0, &[]));

    assert_eq!(
        fixture.wants_sent()[0]["data"]["full"],
        json!({
            "lanes": ["core/busy"],
            "triggers": ["cli"],
            "review_lanes": ["core/entry", "team/misc"],
            "review_no_lane": true,
            "review_batches": ["batch:plan"],
            "spend_lanes": ["core/spent"],
            "spend_triggers": ["cli"],
        })
    );
}

#[test]
fn a_runner_back_from_an_8_hour_cut_publishes_its_newest_want_only_and_a_stale_one_not_at_all() {
    use crate::runners::{flush, send, stamped};
    let now = priory_runtime::clock::wall();
    let queue = |db: &mut Connection, ages: &[i64]| {
        let tx = db.transaction().unwrap();
        for (at, age) in ages.iter().enumerate() {
            let time = now - SignedDuration::from_secs(*age);
            let data = json!({ "runner": "b", "want": at.to_string() });
            send(
                &tx,
                &stamped(WANTED, data, &format!("wanted/b/{at}")).time(time),
            )
            .unwrap();
            let alive = json!({ "runner": "b" });
            send(
                &tx,
                &stamped(ALIVE, alive, &format!("alive/b/{at}")).time(time),
            )
            .unwrap();
        }
        tx.commit().unwrap();
    };
    let published = |db: &Connection| {
        let log = crate::runners::tests::Published::default();
        flush(db, &log).unwrap();
        let sent: Vec<(String, Value)> = log
            .0
            .borrow()
            .iter()
            .map(|message| (message.kind.clone(), message.data["want"].clone()))
            .collect();
        let left: i64 = db
            .query_row("SELECT count(*) FROM sends", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
        sent
    };
    // A want every 2 minutes for 8 hours, the newest 10 seconds ago.
    let cut: Vec<i64> = (0..240).rev().map(|step| 10 + step * 120).collect();
    let mut db = crate::state::memory();
    queue(&mut db, &cut);

    assert_eq!(
        published(&db),
        [
            (WANTED.to_owned(), json!("239")),
            (ALIVE.to_owned(), Value::Null)
        ]
    );

    // A want queued 3 minutes ago or more says nothing of the room now.
    queue(&mut db, &[600, 200]);
    assert_eq!(published(&db), [(ALIVE.to_owned(), Value::Null)]);
}

#[test]
fn a_daemon_that_restarts_within_2_minutes_sends_a_want_the_log_keeps() {
    let mut fixture = Fixture::new();

    assert!(fixture.tick(&mut Wanting::default(), 0, &[]));
    assert!(fixture.tick(&mut Wanting::default(), 60, &[]));

    let sent = fixture.wants_sent();
    assert_eq!(sent.len(), 2);
    assert_ne!(sent[0]["id"], sent[1]["id"]);
    assert_ne!(sent[0]["data"]["want"], sent[1]["data"]["want"]);
}

#[test]
fn a_clock_that_steps_back_holds_no_want_back() {
    let mut fixture = Fixture::new();
    let mut wanting = Wanting::default();
    assert!(fixture.tick(&mut wanting, 600, &[]));

    assert!(wanting.due(&fixture.factory, at(0)));

    let mut failing = Wanting::default();
    assert!(!fixture.tick(&mut failing, 600, &[("memory", 1)]));
    assert!(failing.due(&fixture.factory, at(0)));
}

#[test]
fn a_want_dated_ahead_of_now_is_not_published() {
    use crate::runners::{flush, send, stamped};
    let db = crate::state::memory();
    let ahead = priory_runtime::clock::wall() + SignedDuration::from_secs(60);
    let data = json!({ "runner": "b", "want": "ahead" });
    send(&db, &stamped(WANTED, data, "wanted/b/ahead").time(ahead)).unwrap();

    let log = crate::runners::tests::Published::default();
    flush(&db, &log).unwrap();

    assert!(log.0.borrow().is_empty());
    let left: i64 = db
        .query_row("SELECT count(*) FROM sends", [], |row| row.get(0))
        .unwrap();
    assert_eq!(left, 0);
}

mod reads;
