//! A pool that several runners share through picks on the log, and a pool's `share` of the picks.

use super::walk::ERRORS_TRIGGER;
use super::*;

/// The namespace of the picker's ids, so a test can publish the pick a runner would.
const PICKS: uuid::Uuid = uuid::Uuid::from_u128(0x5e0d_8a1c_37f2_4b9e_a6c4_19d2_7f30_b8e5);

/// Gives runner `setup` the backlog trigger and a pool that names no runner.
pub(super) fn shared_pool(setup: &Setup) {
    for (path, content) in [
        ("factory/triggers/backlog.toml", POOL_TRIGGER),
        ("factory/keep-busy.toml", KEEP_BUSY),
    ] {
        fs::write(setup.dir.join(path), content).unwrap();
    }
}

/// The picked requests in the log, as their keys and runners, in log order.
fn picks(setup: &Setup) -> Vec<(String, String)> {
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
        .filter(|stored| stored.message.data["picked"] == true)
        .map(|stored| {
            let data = &stored.message.data;
            (
                data["key"].as_str().unwrap().to_owned(),
                data["runner"].as_str().unwrap_or("-").to_owned(),
            )
        })
        .collect()
}

/// The pick of the backlog item that `request` filled, as `runner` publishes it, with the id every
/// runner gives it.
pub(crate) fn pick_of(request: &Message, runner: &str) -> Message {
    let name = format!("keep-busy:backlog:{}", request.id);
    let mut data = request.data.clone();
    data["picked"] = json!(true);
    data["runner"] = json!(runner);
    data["pool_item"] = json!(request.id.to_string());
    data["band"] = json!("later");
    data["intervention"] = json!("plan");
    data["lane"] = json!("ENG");
    data["labels"] = json!({ "pool": "backlog", "zone": "yellow" });
    let key = data["key"].as_str().unwrap().to_owned();
    Message::new("factory.task.requested", data)
        .id(uuid::Uuid::new_v5(&PICKS, name.as_bytes()))
        .subject(key)
}

/// The runner that owns `key` in `setup`'s state file, once one does.
fn until_owner(setup: &Setup, key: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        let owner: Option<String> = db
            .query_row("SELECT runner FROM claims WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .ok();
        if let Some(owner) = owner {
            return owner;
        }
        assert!(Instant::now() < deadline, "no claim of {key}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn two_runners_of_a_shared_pool_each_pick_distinct_items() {
    let mut a = runner("pool-shared", "a", None);
    let mut b = runner("pool-shared", "b", Some(&a));
    shared_pool(&a);
    shared_pool(&b);
    a.calls(&vec![result("passed"); 4]);
    b.calls(&vec![result("passed"); 4]);
    for issue in ["ENG-1", "ENG-2", "ENG-3", "ENG-4"] {
        a.enter(issue, &["zone:yellow"], json!({}));
    }
    a.start();
    b.start();

    let deadline = Instant::now() + Duration::from_secs(60);
    let (on_a, on_b) = loop {
        let keys = |setup: &Setup| -> BTreeSet<String> {
            setup.picked().into_iter().map(|[key, ..]| key).collect()
        };
        let (on_a, on_b) = (keys(&a), keys(&b));
        if on_a.len() + on_b.len() >= 4 {
            break (on_a, on_b);
        }
        assert!(Instant::now() < deadline, "a: {on_a:?}, b: {on_b:?}");
        std::thread::sleep(Duration::from_millis(100));
    };

    assert!(on_a.is_disjoint(&on_b), "a: {on_a:?}, b: {on_b:?}");
    assert_eq!(on_a.union(&on_b).count(), 4);
    let picks = picks(&a);
    let keys: BTreeSet<&String> = picks.iter().map(|(key, _)| key).collect();
    assert_eq!((picks.len(), keys.len()), (4, 4), "{picks:?}");
    for (name, own) in [("a", &on_a), ("b", &on_b)] {
        let picked_here: BTreeSet<String> = picks
            .iter()
            .filter(|(_, runner)| runner == name)
            .map(|(key, _)| key.clone())
            .collect();
        assert_eq!(&picked_here, own, "each runner runs the items it picked");
    }
    a.until_items(|items| items.is_empty());
    b.until_items(|items| items.is_empty());
}

#[test]
fn a_pick_whose_runner_lost_its_lease_before_claiming_it_is_released_and_picked_again() {
    let mut b = runner("pool-released", "b", None);
    shared_pool(&b);
    b.calls(&[result("passed")]);
    let alive =
        Message::new("priory.runner.alive", json!({ "runner": "a" })).time(T0.parse().unwrap());
    b.publish(&alive);
    let item = b.enter("ENG-5", &["zone:yellow"], json!({}));
    // Runner a's pick, with no claim of its key after it.
    let pick = pick_of(&item, "a").time(T0.parse().unwrap());
    b.publish(&pick);

    b.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", AN_HOUR_LATER)],
    );

    logged(
        &b,
        "priory.pool.released",
        json!({ "pick": pick.id.to_string(), "key": "linear:ENG-5", "from": "a", "runner": "b" }),
    );
    b.until_keys(|keys| keys == ["linear:ENG-5"]);
    assert_eq!(
        picks(&b),
        [
            ("linear:ENG-5".to_owned(), "a".to_owned()),
            ("linear:ENG-5".to_owned(), "b".to_owned())
        ]
    );
}

#[test]
fn a_claim_that_lands_after_its_release_takes_the_item_out_and_its_picker_owns_the_task() {
    let mut b = runner("pool-landed-late", "b", None);
    shared_pool(&b);
    let item = b.enter("ENG-5", &["zone:yellow"], json!({}));
    let pick = pick_of(&item, "a");
    let key = "linear:ENG-5";
    b.publish(&pick);
    // Runner a stalled past the release window, b released its pick, then a's claim landed.
    b.publish(
        &Message::new(
            "priory.pool.released",
            json!({ "pick": pick.id.to_string(), "key": key, "from": "a", "runner": "b" }),
        )
        .subject(key),
    );
    b.publish(
        &Message::new(
            "priory.task.claimed",
            json!({ "key": key, "runner": "a", "request": pick.id.to_string() }),
        )
        .subject(key),
    );
    b.start();

    assert_eq!(until_owner(&b, key), "a");
    b.until_items(|items| items.is_empty());
    b.keys_stay(&[]);
}

#[test]
fn a_second_pick_of_one_item_is_dropped_and_only_the_first_picker_runs_it() {
    let mut a = runner("pool-picked-twice", "a", None);
    let mut b = runner("pool-picked-twice", "b", Some(&a));
    shared_pool(&a);
    shared_pool(&b);
    a.calls(&[result("passed")]);
    let item = a.enter("ENG-5", &["zone:yellow"], json!({}));
    a.publish(&pick_of(&item, "a"));
    a.publish(&pick_of(&item, "b"));
    a.start();
    b.start();

    a.until_keys(|keys| keys == ["linear:ENG-5"]);
    assert_eq!(until_owner(&b, "linear:ENG-5"), "a");
    b.keys_stay(&[]);
    assert_eq!(picks(&a), [("linear:ENG-5".to_owned(), "a".to_owned())]);
}

/// A factory `setup` whose `errors` pool comes before `backlog`, `backlog` taking `share` when
/// given, between the pools `above` and `below`. The log holds the picks `seen`, as pool and runner,
/// then two items in each of `errors` and `backlog`. A person turned the pools `off` off.
fn shared_out(
    mut setup: Setup,
    share: &str,
    [above, below]: [&str; 2],
    seen: &[(&str, &str)],
    off: &[&str],
) -> Setup {
    let keep_busy = format!(
        "{above}[[pools]]\nname = \"errors\"\n\n[[pools]]\nname = \"backlog\"\n{share}\n{below}"
    );
    for (path, content) in [
        ("factory/triggers/backlog.toml", POOL_TRIGGER),
        ("factory/triggers/errors.toml", ERRORS_TRIGGER),
        ("factory/keep-busy.toml", keep_busy.as_str()),
    ] {
        fs::write(setup.dir.join(path), content).unwrap();
    }
    for (at, (pool, runner)) in seen.iter().enumerate() {
        let key = format!("linear:ENG-{}", 90 + at);
        let data = json!({
            "workflow": "implement", "key": key, "trigger": "backlog", "picked": true,
            "runner": runner, "labels": { "pool": pool, "zone": "yellow" },
        });
        setup.publish(&Message::new("factory.task.requested", data).subject(key));
    }
    let factory = setup.dir.join("factory");
    for pool in off {
        let output = setup.priory(&["pools", "off", pool, factory.to_str().unwrap()]);
        assert!(output.status.success(), "{output:?}");
    }
    setup.calls(&vec![result("passed"); 4]);
    for issue in ["ENG-1", "ENG-2"] {
        setup.enter(issue, &["zone:yellow"], json!({ "trigger": "errors" }));
    }
    for issue in ["ENG-3", "ENG-4"] {
        setup.enter(issue, &["zone:yellow"], json!({}));
    }
    setup.start();
    setup
}

#[test]
fn a_share_of_half_gives_the_lower_pool_one_of_every_two_picks_and_no_share_none() {
    let none = ["", ""];
    // A fresh start puts no pool ahead: `errors` picks first, then `backlog` is behind.
    let shared = shared_out(
        Setup::pooled("pool-share-half"),
        "share = 50\n",
        none,
        &[],
        &[],
    );
    let keys = shared.until_keys(|keys| keys.len() == 4);
    assert_eq!(
        keys,
        [
            "linear:ENG-1",
            "linear:ENG-3",
            "linear:ENG-2",
            "linear:ENG-4"
        ]
    );

    let strict = shared_out(Setup::pooled("pool-share-none"), "", none, &[], &[]);
    let keys = strict.until_keys(|keys| keys.len() == 4);
    assert_eq!(
        keys,
        [
            "linear:ENG-1",
            "linear:ENG-2",
            "linear:ENG-3",
            "linear:ENG-4"
        ]
    );
}

#[test]
fn a_share_counts_only_the_picks_of_its_pool_and_the_pools_above_it_this_runner_picks() {
    let above = "[[pools]]\nname = \"pinned\"\nrunner = \"b\"\n\n";
    let below = "[[pools]]\nname = \"later\"\n";
    let mut seen = vec![("pinned", "b"); 3];
    seen.push(("errors", "b"));
    seen.extend([("backlog", "b"); 3]);
    seen.extend([("later", "b"); 3]);
    // Backlog took 3 of the 4 picks a can make: 75%, not behind its 50%. Counting the 6 others too,
    // 3 of 10 would put it ahead.
    let a = shared_out(
        runner("pool-share-window", "a", None),
        "share = 50\n",
        [above, below],
        &seen,
        &[],
    );
    let keys = a.until_keys(|keys| keys.len() == 4);
    assert_eq!(
        keys,
        [
            "linear:ENG-1",
            "linear:ENG-2",
            "linear:ENG-3",
            "linear:ENG-4"
        ]
    );
}

#[test]
fn a_share_counts_no_picks_of_a_pool_turned_off_above_it() {
    let above = "[[pools]]\nname = \"paused\"\n\n";
    let mut seen = vec![("paused", "a"); 6];
    seen.extend([("backlog", "a"); 2]);
    // Backlog took 2 of the 2 picks a still walks: 100%, not behind its 50%. Counting the off pool,
    // 2 of 8 would put it ahead.
    let a = shared_out(
        Setup::pooled("pool-share-off"),
        "share = 50\n",
        [above, ""],
        &seen,
        &["paused"],
    );
    let keys = a.until_keys(|keys| keys.len() == 4);
    assert_eq!(
        keys,
        [
            "linear:ENG-1",
            "linear:ENG-2",
            "linear:ENG-3",
            "linear:ENG-4"
        ]
    );
}
