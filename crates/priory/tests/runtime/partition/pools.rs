//! Two runners that share a pool on a Postgres log, where the log keeps the first pick of an item.

use super::*;
use crate::keep_busy::{KEEP_BUSY, POOL_TRIGGER};

/// The keys of the tasks in `setup`'s state file.
fn keys(setup: &Setup) -> BTreeSet<String> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.prepare("SELECT key FROM tasks")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn two_runners_of_a_shared_pool_on_postgres_each_pick_distinct_items() {
    let Some(database) = Database::new("pools") else {
        return;
    };
    let (mut a, _a_link) = runner_on(&database, "pools", "a");
    let (mut b, _b_link) = runner_on(&database, "pools", "b");
    for setup in [&a, &b] {
        for (path, content) in [
            ("factory/triggers/backlog.toml", POOL_TRIGGER),
            ("factory/keep-busy.toml", KEEP_BUSY),
        ] {
            fs::write(setup.dir.join(path), content).unwrap();
        }
    }
    a.calls(&vec![result("passed"); 4]);
    b.calls(&vec![result("passed"); 4]);
    for issue in ["ENG-1", "ENG-2", "ENG-3", "ENG-4"] {
        let source = linear_event(
            "linear.issue.entered",
            issue,
            json!({ "labels": ["zone:yellow"], "view": "Backlog" }),
        );
        let key = format!("linear:{issue}");
        let request = json!({
            "workflow": "implement", "key": key, "band": null, "lane": null,
            "trigger": "backlog", "source": source.id.to_string(),
        });
        database.publish(&source);
        database.publish(&Message::new("factory.task.requested", request).subject(key));
    }
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_as(exe);
    b.start_as(exe);

    let deadline = Instant::now() + Duration::from_secs(90);
    let (on_a, on_b) = loop {
        let (on_a, on_b) = (keys(&a), keys(&b));
        if on_a.len() + on_b.len() >= 4 {
            break (on_a, on_b);
        }
        assert!(Instant::now() < deadline, "a: {on_a:?}, b: {on_b:?}");
        std::thread::sleep(Duration::from_millis(100));
    };

    assert!(on_a.is_disjoint(&on_b), "a: {on_a:?}, b: {on_b:?}");
    assert_eq!(on_a.union(&on_b).count(), 4);
    let picks: Vec<String> = database
        .log()
        .messages(OUTPUT, None, 1000)
        .unwrap()
        .into_iter()
        .filter(|stored| stored.message.data["picked"] == true)
        .map(|stored| stored.message.data["key"].as_str().unwrap().to_owned())
        .collect();
    let distinct: BTreeSet<&String> = picks.iter().collect();
    assert_eq!((picks.len(), distinct.len()), (4, 4), "{picks:?}");
}
