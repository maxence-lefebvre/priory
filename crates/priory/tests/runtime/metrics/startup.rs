//! A daemon starts its metrics after its migration, so no read of the state meets the schema
//! before it (docs/daemon/metrics.md).

use super::*;

#[test]
fn a_daemon_upgraded_from_the_previous_schema_logs_no_metrics_error_for_it() {
    let collector = Collector::start();
    let mut setup = Setup::new("metrics-upgrade");
    setup.metrics(
        &collector,
        "metrics = [\"log\", \"runs\", \"work\"]\nmetrics_every = \"10s\"\n",
    );
    assert!(setup.priory(&["tasks"]).status.success());
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let schema: i64 = db
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    db.pragma_update(None, "user_version", schema - 1).unwrap();
    drop(db);

    setup.start();

    let read = |request: &Value| names(request).contains(&"priory.asks.oldest.age".to_owned());
    collector.until(&setup, |requests| requests.iter().any(read));
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert!(!log.contains("but this priory reads"), "{log}");
    assert!(!log.contains("cannot read"), "{log}");
}
