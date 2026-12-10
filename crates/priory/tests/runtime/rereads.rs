//! An open pull request wait whose close event never arrived is read again once it is 30 minutes
//! stale (docs/daemon/waits.md#waits).

use super::*;

impl Setup {
    /// How many times the fake `gh` printed a pull request's state.
    fn views(&self) -> usize {
        fs::read_to_string(self.dir.join("fake/gh.log"))
            .unwrap_or_default()
            .lines()
            .filter(|line| line.starts_with(r#"["pr","view""#))
            .count()
    }

    /// Waits up to `seconds` until the fake `gh` printed `count` states.
    #[track_caller]
    fn until_views(&self, count: usize, seconds: u64) {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        while self.views() < count {
            assert!(
                Instant::now() < deadline,
                "{} views, not {count}",
                self.views()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        // Lets each read print its state before the test changes it.
        std::thread::sleep(Duration::from_secs(1));
    }

    /// Stores every wait as if its last read was 31 minutes ago.
    fn age_waits(&self) {
        self.edit(
            "UPDATE waits SET created = strftime('%Y-%m-%dT%H:%M:%SZ', created, '-31 minutes')",
        );
    }
}

#[test]
fn a_stale_wait_on_a_pull_request_whose_close_was_lost_wakes_the_task() {
    let setup = asleep_on("reread-lost-close", on_pull_7("checks"));
    setup.until_views(1, 60);

    fs::write(setup.dir.join("fake/pr-state"), "MERGED\n").unwrap();
    setup.age_waits();

    setup.within(120, "outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        setup.typed()[1].starts_with("wait 1 fired: github:owner/repo#7 is already merged\n"),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn a_stale_wait_on_an_open_pull_request_is_read_again_and_stays_open() {
    let setup = asleep_on("reread-open", on_pull_7("review"));
    setup.until_views(1, 60);

    setup.age_waits();

    setup.until_views(2, 120);
    stays_asleep(&setup);
    assert_eq!(setup.rows("waits").len(), 1);
}

#[test]
fn one_sweep_reads_at_most_five_stale_waits() {
    let pulls: Vec<_> = (7..=12)
        .map(|number| json!({ "type": "checks", "repo": "owner/repo", "pull_request": number }))
        .collect();
    let mut setup = Setup::new("reread-bound");
    setup.calls(&[json!({ "name": "wait", "arguments": { "any": pulls } })]);
    setup.publish(&requested(42));
    setup.start();
    setup.until_views(6, 60);

    setup.age_waits();

    setup.until_views(11, 120);
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(setup.views(), 11, "one sweep read more than five");
    setup.until_views(12, 120);
    assert_eq!(setup.rows("waits").len(), 6);
}
