use herdr_bus::{Bus, Message};
use priory_intake::log::Log;
use serde_json::json;

const OUTPUT: &str = "priory.events";

/// Written by herdr-bus a5d7accc, the one Priory 1.3.103 links: `intake` acknowledged seq 2 of
/// messages a, b and c, and `daemon` seq 1.
const FROM_1_3_103: &[u8] = include_bytes!("fixtures/bus-1.3.103.db");

fn unread(log: &dyn Log, consumer: &str) -> Vec<String> {
    log.read(consumer, OUTPUT, 50)
        .unwrap()
        .iter()
        .map(|delivery| delivery.message.data["n"].as_str().unwrap().to_owned())
        .collect()
}

fn user_version(path: &std::path::Path) -> i64 {
    rusqlite::Connection::open(path)
        .unwrap()
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

#[test]
fn a_bus_file_that_priory_1_3_103_wrote_keeps_its_cursors_and_unread_messages() {
    let dir = std::env::temp_dir().join(format!("priory-bus-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("bus.db");
    std::fs::write(&path, FROM_1_3_103).unwrap();

    let bus = Bus::open(&path).unwrap();
    let log: &dyn Log = &bus;
    assert_eq!(unread(log, "intake"), ["c"]);
    assert_eq!(unread(log, "daemon"), ["b", "c"]);

    let delivery = log.read("intake", OUTPUT, 50).unwrap().remove(0);
    log.ack("intake", &delivery).unwrap();
    log.publish(OUTPUT, &Message::new("priory.test", json!({ "n": "d" })))
        .unwrap();
    drop(bus);

    let reopened = Bus::open(&path).unwrap();
    assert_eq!(unread(&reopened, "intake"), ["d"]);
    assert_eq!(unread(&reopened, "daemon"), ["b", "c", "d"]);
    drop(reopened);
    // 1.3.103 refuses a file of a newer schema, so a rollback needs the version unchanged.
    assert_eq!(user_version(&path), 2);
    let _ = std::fs::remove_dir_all(&dir);
}
