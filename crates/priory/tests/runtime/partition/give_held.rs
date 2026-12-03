use super::*;

#[test]
fn give_held_on_postgres_a_held_task_moves_held_and_its_old_runner_never_makes_it_again() {
    let Some(database) = Database::new("give_held") else {
        return;
    };
    let (mut a, _a_link) = runner_on(&database, "give-held", "a");
    let (mut b, _b_link) = runner_on(&database, "give-held", "b");
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    database.publish(&work(1));
    a.memory(0);
    b.memory(0);
    a.start_as(exe);
    a.until_own_tasks(|rows| rows.len() == 1);
    let held = a.priory(&["hold", "1", "--reason", "later"]);
    assert!(held.status.success(), "{}", stderr(&held));
    let spec = json!({ "reason": "later", "conditions": [{ "kind": "person" }] });
    let kept = json!({ "key": KEY, "runner": "a", "hold": "kept", "spec": spec });
    database.logged(&a, "priory.task.held", kept);
    b.start_as(exe);
    b.until("tasks", |rows| {
        rows.iter().any(|row| row[1] == KEY && row[13] == "a")
    });

    let factory = b.dir.join("factory");
    let given = b.priory(&["give", factory.to_str().unwrap(), KEY, "b", "--force"]);
    assert!(given.status.success(), "{}", stderr(&given));

    let reason = "held: later, until a person releases it";
    let tasks = b.until_own_tasks(|rows| rows.iter().any(|row| row[4] == "held"));
    assert_eq!([&tasks[0][4], &tasks[0][7]], ["held", reason]);
    a.until_own_tasks(|rows| rows[0][4] == "dropped");
    std::thread::sleep(Duration::from_secs(5));
    let mine: Vec<[String; 2]> = a
        .own_tasks()
        .into_iter()
        .map(|row| [row[4].clone(), row[7].clone()])
        .collect();
    assert_eq!(
        mine,
        [["dropped", "given to runner b"]],
        "a never makes it again"
    );
    let theirs: Vec<[String; 2]> = b
        .own_tasks()
        .into_iter()
        .map(|row| [row[4].clone(), row[7].clone()])
        .collect();
    assert_eq!(theirs, [["held", reason]], "b keeps it held");
}
