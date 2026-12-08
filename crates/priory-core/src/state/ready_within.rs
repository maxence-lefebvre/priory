use super::*;

#[test]
fn a_run_is_late_after_its_harnesss_window_or_600s_into_loading_its_envrc() {
    for (waited, direnv, handed, trusted, within) in [
        (59, false, None, false, None),
        (60, false, None, false, Some(60)),
        (179, false, None, true, None),
        (180, false, None, true, Some(180)),
        (120, true, None, false, None),
        (599, true, None, true, None),
        (600, true, None, true, Some(600)),
        (590, true, Some(30), false, None),
        (61, true, Some(60), false, Some(60)),
        (181, true, Some(179), true, None),
        (181, true, Some(180), true, Some(180)),
        (630, true, Some(30), false, None),
        (660, true, Some(0), false, Some(60)),
        (779, true, Some(0), true, None),
        (780, true, Some(0), true, Some(180)),
    ] {
        assert_eq!(
            late(waited, direnv, handed, trusted),
            within,
            "{waited} {direnv} {handed:?} {trusted}"
        );
    }
}

fn task(db: &Connection, base: Option<&str>, base_task: Option<i64>, vouched: bool) -> i64 {
    db.execute(
        "INSERT INTO tasks (key, workflow, step, state, band, lane, lane_derived, trigger,
               source, entered, base_task)
             VALUES ('cli:' || (SELECT count(*) FROM tasks), 'build', 'implement', 'running', 'now',
               'cli', 0, 'cli', 'a', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), ?1)",
        params![base_task],
    )
    .unwrap();
    let task = db.last_insert_rowid();
    set_base(db, task, base, vouched).unwrap();
    task
}

#[test]
fn a_stacks_base_is_the_commit_its_bottom_task_started_from() {
    let db = memory();
    let root = task(&db, Some("trunk"), None, true);
    let middle = task(&db, Some("agents"), Some(root), true);
    let top = task(&db, Some("agents2"), Some(middle), true);
    let orphan = task(&db, Some("agents3"), Some(99), true);
    let new = task(&db, None, None, true);

    let bases = [root, top, orphan, new].map(|task| root_base(&db, task).unwrap());

    assert_eq!(
        bases.each_ref().map(Option::as_deref),
        [Some("trunk"), Some("trunk"), None, None]
    );
}

#[test]
fn a_base_read_while_trust_worktrees_is_off_never_vouches_for_an_envrc() {
    let db = memory();
    let off = task(&db, Some("clone"), None, false);
    let above = task(&db, Some("agents"), Some(off), true);

    set_base(&db, off, Some("later"), true).unwrap();

    assert_eq!(root_base(&db, off).unwrap(), None);
    assert_eq!(root_base(&db, above).unwrap(), None);
    let base: String = db
        .query_row("SELECT base_sha FROM tasks WHERE id = ?1", [off], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(base, "clone");
}
