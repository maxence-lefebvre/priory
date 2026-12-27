//! The abbots' pages are kept between reads: each change they show reaches the next read.

use super::abbots::with_abbot;
use super::*;

/// Bonjour as the listing and its own page serve it.
fn read(address: &str) -> [Value; 2] {
    [
        api(address, "/api/abbots")["abbots"][0].clone(),
        api(address, "/api/abbots/bonjour"),
    ]
}

/// A change: its name, its SQL, and whether a panel shows it.
type Change = (&'static str, &'static str, fn(&Value) -> bool);

fn wakes_from(panel: &Value, source: &str) -> usize {
    let wakes = panel["wakes"].as_array().into_iter().flatten();
    wakes.filter(|wake| wake["source"] == source).count()
}

#[test]
fn each_change_an_abbots_page_shows_reaches_its_next_read() {
    let mut setup = with_abbot("abbots-changes");
    let address = setup.start(&["serve", &setup.factory()]);
    let db = setup.db();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, changed, labels) VALUES
           (1, 'cli:fix-1', 'implement', 'implement', 'running', 'now', 'me/standup', 0, 'cli', 's', '2026-11-17T10:00:00Z', '2026-11-17T10:00:00Z', '{\"abbot\":\"bonjour\"}');",
    )
    .unwrap();
    let changes: [Change; 6] = [
        (
            "a task's state",
            "UPDATE tasks SET state = 'done', changed = '2026-11-17T11:59:00Z' WHERE id = 1",
            |panel| panel["closed"][0]["id"] == 1,
        ),
        (
            "an ask",
            "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, labels)
               VALUES (2, 'cli:fix-2', 'implement', 'implement', 'running', 'now', 'me/standup', 0, 'cli', 's', '2026-11-17T11:00:00Z', '{\"abbot\":\"bonjour\"}');
             INSERT INTO asks (task, step, kind, revision, question, options)
               VALUES (2, 'implement', 'agent', 1, 'Which way?', '[\"left\"]')",
            |panel| panel["needs"].as_array().is_some_and(|needs| needs.len() == 1),
        ),
        (
            "a pause",
            "INSERT INTO pause (id, reason, since) VALUES (1, 'lunch', '2026-11-17T11:58:00Z')",
            |panel| panel["automations"][0]["paused"] == true,
        ),
        (
            "a wake",
            "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, changed, labels)
               VALUES (3, 'abbot:bonjour', 'wake', 'triage', 'done', 'now', 'me/standup', 0, 'abbot-bonjour', 's', '2026-11-17T11:40:00Z', '2026-11-17T11:45:00Z', '{\"abbot\":\"bonjour\"}');
             INSERT INTO runs (task, step, tmux, session, started, ended)
               VALUES (3, 'triage', 'priory-3', 's3', '2026-11-17T11:40:00Z', '2026-11-17T11:45:00Z')",
            |panel| wakes_from(panel, "message") == 1,
        ),
        (
            "a schedule's firing",
            "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, changed, labels)
               VALUES (4, 'schedule:standup@2026-11-17T11:30:00Z', 'wake', 'triage', 'done', 'now', 'me/standup', 0, 'standup', 's', '2026-11-17T11:30:00Z', '2026-11-17T11:36:00Z', '{\"abbot\":\"bonjour\"}');
             INSERT INTO runs (task, step, tmux, session, started, ended)
               VALUES (4, 'triage', 'priory-4', 's4', '2026-11-17T11:30:00Z', '2026-11-17T11:36:00Z')",
            |panel| wakes_from(panel, "schedule") == 1,
        ),
        (
            "a journal note",
            // As the journal's write does, which moves the revision in the same transaction.
            "INSERT INTO journal_entries (id, trigger, kind, body, task, written, at)
               VALUES ('j1', 'abbot-bonjour', 'note', '{}', 'schedule:standup@2026-11-17T11:30:00Z', '2026-11-17T11:50:00Z', 1);
             UPDATE revision SET value = value + 1",
            |panel| panel["automations"][0]["journal"] == true,
        ),
    ];

    for (change, sql, shows) in changes {
        let before = read(&address);
        assert!(!before.iter().any(shows), "{change} before: {before:?}");
        db.execute_batch(sql).unwrap();
        let after = read(&address);
        assert!(after.iter().all(shows), "{change}: {after:?}");
    }
}
