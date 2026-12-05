//! A pool that several runners share through picks on the log, and a pool's `share` of the picks.

use super::walk::ERRORS_TRIGGER;
use super::*;

/// The namespace of the picker's ids, so a test can publish the pick a runner would.
const PICKS: uuid::Uuid = uuid::Uuid::from_u128(0x5e0d_8a1c_37f2_4b9e_a6c4_19d2_7f30_b8e5);

/// Gives runner `setup` the backlog trigger and a pool that names no runner.
fn shared_pool(setup: &Setup) {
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
    // Runner a's pick, with the id every runner gives it, and no claim of its key after it.
    let name = format!("keep-busy:backlog:{}", item.id);
    let mut data = item.data.clone();
    data["picked"] = json!(true);
    data["runner"] = json!("a");
    data["pool_item"] = json!(item.id.to_string());
    data["band"] = json!("later");
    data["intervention"] = json!("plan");
    data["lane"] = json!("ENG");
    data["labels"] = json!({ "pool": "backlog", "zone": "yellow" });
    let pick = Message::new("factory.task.requested", data)
        .id(uuid::Uuid::new_v5(&PICKS, name.as_bytes()))
        .subject("linear:ENG-5")
        .time(T0.parse().unwrap());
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

/// A factory whose `errors` pool comes before `backlog`, `backlog` taking `share` when given, and
/// two items in each pool.
fn shared_out(name: &str, share: &str) -> Setup {
    let mut setup = Setup::pooled(name);
    let keep_busy =
        format!("[[pools]]\nname = \"errors\"\n\n[[pools]]\nname = \"backlog\"\n{share}");
    for (path, content) in [
        ("factory/triggers/errors.toml", ERRORS_TRIGGER),
        ("factory/keep-busy.toml", keep_busy.as_str()),
    ] {
        fs::write(setup.dir.join(path), content).unwrap();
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
    let shared = shared_out("pool-share-half", "share = 50\n");
    let keys = shared.until_keys(|keys| keys.len() == 4);
    assert_eq!(
        keys,
        [
            "linear:ENG-3",
            "linear:ENG-1",
            "linear:ENG-2",
            "linear:ENG-4"
        ]
    );

    let strict = shared_out("pool-share-none", "");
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
