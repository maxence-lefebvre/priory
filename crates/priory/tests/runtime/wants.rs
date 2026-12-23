//! A runner's daemon says on the log when it has room for one more task, and stops when it has none.

use super::*;
use std::time::{Duration, Instant};

/// The wants `runner` published on `setup`'s log, oldest first.
fn wants(setup: &Setup, runner: &str) -> Vec<serde_json::Value> {
    setup
        .bus()
        .messages(&herdr_bus::MessageQuery {
            output: Some(OUTPUT.into()),
            limit: 1000,
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap()
        .into_iter()
        .rev()
        .filter(|stored| stored.message.kind == "priory.runner.wanted")
        .filter(|stored| stored.message.data["runner"] == runner)
        .map(|stored| stored.message.data)
        .collect()
}

#[test]
fn an_idle_runner_with_room_publishes_a_want_and_one_short_of_memory_none() {
    let plain = "platform = { os = \"linux\" }\n";
    let mut desktop = placed("wants-room", "desktop", plain, plain, None);
    desktop.disk(500);
    desktop.start();
    let deadline = Instant::now() + Duration::from_secs(60);
    while wants(&desktop, "desktop").is_empty() {
        assert!(Instant::now() < deadline, "no want on the log");
        std::thread::sleep(Duration::from_millis(200));
    }
    let want = &wants(&desktop, "desktop")[0];
    // 60 GB free of 64, less the 6.4 GB the 90 % share keeps free.
    assert_eq!(want["room"]["memory_gb"], 53);
    assert_eq!(want["clones"], json!([]));
    desktop.crash();

    let mut server = placed("wants-short", "server", plain, plain, None);
    server.memory(5);
    server.disk(500);
    server.start();
    // A tick queues its alive message before its want, and the next flush publishes both, so the
    // alive message read back means any want of that tick is on the log too.
    until_alive(&server, "server");
    assert!(wants(&server, "server").is_empty());
}
