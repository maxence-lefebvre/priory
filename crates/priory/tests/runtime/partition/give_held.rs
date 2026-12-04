use super::*;

#[test]
fn give_held_on_postgres_a_held_task_given_to_a_runner_never_alive_stays_given_and_held() {
    let Some(database) = Database::new("give_held") else {
        return;
    };
    let (mut a, _a_link) = runner_on(&database, "give-held", "a");
    let (mut b, _b_link) = runner_on(&database, "give-held", "b");
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    let mut request = work(1);
    request.data["hold"] = json!({ "reason": "later" });
    database.publish(&request);
    a.memory(0);
    b.memory(0);
    a.start_as(exe);
    a.until_own_tasks(|rows| rows.len() == 1 && rows[0][4] == "held");
    let kept = json!({ "key": KEY, "runner": "a", "hold": "kept" });
    database.logged(&a, "priory.task.held", kept);

    // b has never been alive, as a machine that joins the factory later.
    let factory = a.dir.join("factory");
    let given = a.priory(&["give", factory.to_str().unwrap(), KEY, "b", "--force"]);
    assert!(given.status.success(), "{}", stderr(&given));
    a.until_own_tasks(|rows| rows[0][4] == "dropped");
    let alive = |database: &Database| {
        let messages = database.log().messages(OUTPUT, None, 1000).unwrap();
        messages
            .iter()
            .filter(|stored| {
                stored.message.kind == "priory.runner.alive" && stored.message.data["runner"] == "a"
            })
            .count()
    };
    let before = alive(&database);
    a.crash();
    a.start_as(exe);
    // Its next alive message, in the next minute, is where a takes back a key b holds no lease on.
    let deadline = Instant::now() + Duration::from_secs(90);
    while alive(&database) == before {
        assert!(Instant::now() < deadline, "a sent no alive message");
        std::thread::sleep(Duration::from_millis(200));
    }
    std::thread::sleep(Duration::from_secs(3));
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

    b.start_as(exe);
    let reason = "held: later, until a person releases it";
    let tasks = b.until_own_tasks(|rows| rows.iter().any(|row| row[4] == "held"));
    let theirs: Vec<[&str; 2]> = tasks
        .iter()
        .map(|row| [row[4].as_str(), row[7].as_str()])
        .collect();
    assert_eq!(theirs, [["held", reason]], "b holds it");
}
