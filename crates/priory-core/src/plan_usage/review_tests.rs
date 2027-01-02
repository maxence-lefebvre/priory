use super::kept::{Notes, Origin};
use super::readings::{self, ask, keep, newest, stored};
use super::*;

const R: i64 = 1_798_520_400;
const T0: i64 = 1_798_150_000;
const W: PlanWindow = PlanWindow::SevenDay;

fn at(s: i64) -> Timestamp {
    Timestamp::from_second(s).unwrap()
}
fn read(s: i64, used: f64) -> Snapshot {
    parse(&format!(
        r#"{{"at": {s}, "seven_day": {{"used_percentage": {used}, "resets_at": {R}}}}}"#
    ))
    .unwrap()
}
fn both(s: i64, used: f64, five: f64) -> Snapshot {
    parse(&format!(r#"{{"at": {s}, "seven_day": {{"used_percentage": {used}, "resets_at": {R}}}, "five_hour": {{"used_percentage": {five}, "resets_at": {}}}}}"#, T0 + 14000)).unwrap()
}
struct Sim {
    home: PathBuf,
    file: Option<Snapshot>,
    cap: UsageCap,
    last: i64,
    probes: usize,
    resets: i64,
}
impl Drop for Sim {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}
impl Sim {
    fn new(ceiling: u32) -> Sim {
        let home = std::env::temp_dir().join(format!("rev-{}", uuid::Uuid::new_v4()));
        Sim {
            home,
            file: None,
            cap: serde_json::from_str(&format!(r#"{{"ceiling": {ceiling}}}"#)).unwrap(),
            last: 0,
            probes: 0,
            resets: R,
        }
    }
    fn run(&self, s: i64, snap: Snapshot) -> Result<(), String> {
        keep(&self.home, "a", &snap, Origin::Run, at(s))
    }
    fn status(&self, s: i64) -> Status {
        let (st, notes) = match stored(&self.home, "a") {
            Some((x, n)) => (Some(Ok(x)), n),
            None => (None, Notes::new()),
        };
        let file = self.file.clone().ok_or("missing".to_owned());
        let p = newest(W, st.as_ref(), &notes, &file, at(s));
        let t = today(W, &self.cap, &Overrides::new(), at(s), &TimeZone::UTC);
        Status {
            shown: p.shown,
            ..status(W, &self.cap, t, &p.source, at(s), &TimeZone::UTC)
        }
    }
    /// The logic of probe::tick with a task queued and a probe that answers `truth` at once.
    fn tick(&mut self, s: i64, truth: f64) -> bool {
        self.tick_with(s, Some(truth))
    }
    /// `tick`, with a probe that fails when `truth` is none.
    fn tick_with(&mut self, s: i64, truth: Option<f64>) -> bool {
        let file = self.file.clone().ok_or("missing".to_owned());
        let recent = self.probes > 0 && s - self.last < 600;
        probe::date(
            &self.home,
            "a",
            &[(W, file, self.cap.max_age())],
            recent,
            at(s),
        );
        let st = self.status(s);
        if let Some(shown) = st.shown.as_ref().filter(|shown| !shown.pending.is_empty()) {
            ask(&self.home, "a", W, &shown.pending);
        }
        let due = probe::due(std::slice::from_ref(&st), None, || Ok(true)).unwrap();
        if let Some(every) = due
            && s - self.last >= every.as_secs() as i64
        {
            self.last = s;
            self.probes += 1;
            match truth {
                Some(truth) => {
                    keep(&self.home, "a", &self.truth(s, truth), Origin::Probe, at(s)).unwrap()
                }
                None => readings::failed(&self.home, "a", "it gave no rate_limit_event", at(s)),
            }
        }
        matches!(self.status(s).verdict, Verdict::Holds { .. })
    }
    /// What the probe reads at `s`: true use `used` of the window that resets at `resets`.
    fn truth(&self, s: i64, used: f64) -> Snapshot {
        parse(&format!(
            r#"{{"at": {s}, "seven_day": {{"used_percentage": {used}, "resets_at": {}}}}}"#,
            self.resets
        ))
        .unwrap()
    }
}

/// Ceiling 40: runs stopped at 41, the person went on to 64, reset to 0, file 0 then an idle 60.
#[test]
fn rev_a_hold_forever_when_the_snapshot_led_the_kept_reading() {
    let mut sim = Sim::new(40);
    sim.run(T0, read(T0, 41.0)).unwrap();
    sim.file = Some(read(T0 + 60, 64.0));
    assert!(sim.tick(T0 + 60, 64.0));
    sim.file = Some(read(T0 + 120, 0.0));
    let held = sim.tick(T0 + 120, 0.0);
    println!("after probe 0: held {held} probes {}", sim.probes);
    sim.file = Some(read(T0 + 180, 60.0)); // last writer, then nobody draws again
    let mut last_held = 0;
    let mut mins = 0;
    for m in 3..(24 * 60) {
        if sim.tick(T0 + 60 * m, 0.0) {
            last_held = m;
            mins += 1;
        }
    }
    println!(
        "A: {mins} held minutes of 1437; last held minute {last_held}, probes {}, {:?}",
        sim.probes,
        sim.status(T0 + 3600 * 23).verdict
    );
    assert!(last_held < 23);
}

/// Real use climbs through refuted numbers: idle sessions at 57..=64 shown after the reset.
#[test]
fn rev_b_runs_start_past_the_ceiling_through_refuted_numbers() {
    let mut sim = Sim::new(60);
    sim.run(T0, read(T0, 64.0)).unwrap();
    sim.file = Some(read(T0 + 10, 0.0));
    sim.tick(T0 + 10, 0.0);
    for (i, old) in [60.0, 61.0, 62.0, 63.0].into_iter().enumerate() {
        let s = T0 + 20 + i as i64 * 60;
        sim.file = Some(read(s, old));
        sim.tick(s, 0.0);
    }
    let s = T0 + 700;
    sim.tick(s, 1.0);
    println!("notes {:?}", stored(&sim.home, "a").unwrap().1);
    let mut open = vec![];
    for (i, u) in (2..=66).enumerate() {
        let s = T0 + 1000 + i as i64 * 1200;
        let _ = sim.run(s, both(s, u as f64, 1.0 + i as f64));
        sim.file = Some(read(s, u as f64));
        if !sim.tick(s, u as f64) && u >= 60 {
            open.push((u, sim.status(s).reading.unwrap().1.used));
        }
    }
    println!("B: open at (true, counted) {open:?}");
    assert!(open.is_empty());
}

/// More than 8 distinct idle numbers, cap truly held at 64.
#[test]
fn rev_c_probes_with_many_idle_sessions() {
    for n in [1, 8, 9] {
        let mut sim = Sim::new(50);
        sim.run(T0, read(T0, 64.0)).unwrap();
        for m in 0..(24 * 60) {
            let s = T0 + 60 * m;
            sim.file = Some(read(s, 5.0 + 5.0 * (m % n) as f64));
            sim.tick(s, 64.0);
        }
        println!("C: {n} idle numbers: {} probes a day", sim.probes);
        // At or past the ceiling with nothing doubted, the probe waits 30 minutes.
        assert!(sim.probes <= 50, "{} probes", sim.probes);
    }
}

/// 0 refuted at 64, then the real reset, snapshot only, and with a live run.
#[test]
fn rev_d_refuted_zero_becomes_true() {
    for live in [false, true] {
        let mut sim = Sim::new(40);
        sim.run(T0, read(T0, 64.0)).unwrap();
        sim.file = Some(read(T0 + 60, 0.0));
        sim.tick(T0 + 60, 64.0);
        let mut held = 0;
        for m in 2..600 {
            let s = T0 + 60 * m;
            sim.file = Some(read(s, 0.0));
            if live {
                let _ = sim.run(s, both(s, 0.0, 1.0));
            }
            if sim.tick(s, 0.0) {
                held = m;
            }
        }
        println!(
            "D: live {live}: held to minute {held}, probes {}",
            sim.probes
        );
        assert!(held <= 31, "held to minute {held}");
    }
}

/// `taken` of a window whose reading was refused.
#[test]
fn rev_e_taken_time() {
    let sim = Sim::new(40);
    sim.run(T0, both(T0, 64.0, 1.0)).unwrap();
    let _ = sim.run(T0 + 7200, both(T0 + 7200, 60.0, 2.0));
    let shown = sim.status(T0 + 7200).shown.unwrap();
    println!(
        "E: 64% read at T0, shown as taken T0+{}",
        shown.taken.as_second() - T0
    );
    assert_eq!(shown.taken.as_second(), T0);
}

/// kept low from a run, nobody saw a reset; idle file is high.
#[test]
fn rev_f_old_number_over_a_newer_probe() {
    let mut sim = Sim::new(40);
    sim.run(T0, read(T0, 5.0)).unwrap();
    sim.file = Some(read(T0 + 60, 60.0));
    let mut held = 0;
    for m in 1..600 {
        if sim.tick(T0 + 60 * m, 2.0) {
            held = m;
        }
    }
    println!("F: held to minute {held}, probes {}", sim.probes);
    assert!(held <= 1, "held to minute {held}");
}

/// One minute of the property test: what true use does, what the sessions and runs show, and
/// whether the probe is out.
#[derive(Debug, Clone)]
enum Step {
    /// True use grows by this many points, and a run, or else session `n` of the person, shows it.
    Grow(u8, Option<usize>),
    /// A free reset: true use goes to 0, and nothing shows it.
    Reset,
    /// Session `n` redraws its last number.
    Idle(usize),
    /// A live run redraws the last number of session `n`.
    OldRun(usize),
    /// The probe fails for this many minutes.
    Outage(u16),
    /// Nothing new shows.
    Quiet,
}

fn steps() -> impl proptest::strategy::Strategy<Value = Vec<Step>> {
    use proptest::prelude::*;
    let step = prop_oneof![
        2 => (0u8..13, proptest::option::of(0usize..3)).prop_map(|(points, by)| Step::Grow(points, by)),
        3 => Just(Step::Grow(1, None)),
        1 => Just(Step::Reset),
        2 => (0usize..3).prop_map(Step::Idle),
        1 => (0usize..3).prop_map(Step::OldRun),
        1 => (10u16..240).prop_map(Step::Outage),
        40 => Just(Step::Quiet),
    ];
    proptest::collection::vec(step, 60..600)
}

/// 48 cases from a fixed seed, so a random case never blocks another pull request.
/// `PROPTEST_CASES` and `PROPTEST_RNG_SEED` override each when set. To run fresh cases by hand:
/// `PROPTEST_CASES=5000 PROPTEST_RNG_SEED=$RANDOM$RANDOM cargo test -p priory-core --lib rev_property`.
fn config() -> proptest::prelude::ProptestConfig {
    let set = |name| std::env::var_os(name).is_some();
    let env = proptest::prelude::ProptestConfig::default();
    proptest::prelude::ProptestConfig {
        cases: if set("PROPTEST_CASES") { env.cases } else { 48 },
        rng_seed: if set("PROPTEST_RNG_SEED") {
            env.rng_seed
        } else {
            proptest::test_runner::RngSeed::Fixed(1050)
        },
        ..env
    }
}

proptest::proptest! {
    #![proptest_config(config())]

    /// Over random true use, idle sessions, live runs with old numbers, free resets, a new week,
    /// long probe outages, no kept file at first, three `max_age`, two ceilings and both `stale`,
    /// with a task always waiting: once a probe or a run has landed a number at or past the
    /// ceiling in a window, no run starts until a probe reads lower or the window ends; and while
    /// probes answer, neither the cap nor, once a run or a session showed true use, the number it
    /// shows disagrees with true use for longer than the slow probe's 30 minutes and the tick that
    /// runs it, whether or not a cap holds.
    #[test]
    fn rev_property_readings_never_start_past_a_known_ceiling_nor_lose_a_true_reading(
        steps in steps(),
        kept in proptest::bool::ANY,
        age in proptest::sample::select(vec!["5m", "10m", "20m"]),
        ceiling in proptest::sample::select(vec![40u32, 100]),
        stale in proptest::sample::select(vec!["wait", "start"]),
    ) {
        let mut sim = Sim::new(ceiling);
        sim.cap = serde_json::from_str(&format!(
            r#"{{"ceiling": {ceiling}, "max_age": "{age}", "stale": "{stale}"}}"#
        )).unwrap();
        let ceiling = f64::from(ceiling);
        let start = R - 60 * 200;
        let mut truth = 30.0;
        let mut sessions = [(truth, R); 3];
        let mut known_high = false;
        let mut known = kept;
        let mut out_until = 0;
        let mut wrong_since: Option<i64> = None;
        let mut longest = 0;
        let mut reported = false;
        let mut off_since: Option<i64> = None;
        let mut furthest = 0;
        if kept {
            sim.run(start, read(start, truth)).unwrap();
        }
        for (minute, step) in steps.into_iter().enumerate() {
            let s = start + 60 * (minute as i64 + 1);
            if s >= R && sim.resets == R {
                sim.resets = R + 604_800;
                truth = 0.0;
                known_high = false;
                reported = false;
            }
            let shown = |used: f64, resets: i64| parse(&format!(
                r#"{{"at": {s}, "seven_day": {{"used_percentage": {used}, "resets_at": {resets}}}}}"#
            )).unwrap();
            let mut ran = None;
            let mut by_session = false;
            let old_run = matches!(step, Step::OldRun(_));
            match step {
                Step::Grow(points, by) => {
                    truth += f64::from(points);
                    match by {
                        None => ran = Some(truth),
                        Some(n) => {
                            sessions[n] = (truth, sim.resets);
                            sim.file = Some(shown(truth, sim.resets));
                            by_session = true;
                        }
                    }
                }
                Step::Reset => {
                    truth = 0.0;
                    reported = false;
                }
                Step::Idle(n) => sim.file = Some(shown(sessions[n].0, sessions[n].1)),
                Step::OldRun(n) if sessions[n].1 == sim.resets => ran = Some(sessions[n].0),
                Step::OldRun(_) => {}
                Step::Outage(minutes) => out_until = s + 60 * i64::from(minutes),
                Step::Quiet => {}
            }
            // The kept number and its note before this minute: a true run number near the kept
            // one is never refused as refuted, and the note's refutations excuse a fresh session
            // number that the cap ignores.
            let before = stored(&sim.home, "a");
            let kept_now = before.as_ref().and_then(|(kept, _)| match kept {
                Snapshot::Plan { windows, .. } => windows.get(&W).copied(),
                _ => None,
            });
            if let Some(used) = ran {
                let landed = keep(&sim.home, "a", &shown(used, sim.resets), Origin::Run, at(s));
                if let (Err(why), Some(kept), false) = (&landed, kept_now, old_run) {
                    proptest::prop_assert!(
                        !(why.contains("refuted") && (used - kept.used).abs() < 10.0),
                        "a true {used}% near the kept {}% was refused: {why}", kept.used
                    );
                }
                if landed.is_ok() {
                    known = true;
                    known_high |= used >= ceiling;
                }
                if !old_run {
                    reported = landed.as_ref().err().is_none_or(|why| !why.contains("refuted"));
                }
            }
            let fails = s < out_until;
            let probes = sim.probes;
            let held = sim.tick_with(s, (!fails).then_some(truth));
            if sim.probes > probes && !fails {
                known = true;
                known_high = truth >= ceiling;
                proptest::prop_assert_eq!(held, truth >= ceiling, "right after a probe of {}%", truth);
            }
            let excused = before.as_ref().zip(kept_now).is_some_and(|((_, notes), kept)| {
                notes.get(&W).is_some_and(|note| note.refutes(kept.used, truth, at(s)))
            });
            if by_session {
                reported = !excused;
            }
            if by_session && truth >= ceiling && !excused {
                proptest::prop_assert!(held, "a run may start at minute {minute} on a fresh {truth}%");
            }
            if known_high {
                proptest::prop_assert!(held, "a run may start at minute {minute} past a known {truth}%");
            }
            let wrong = known && !fails && held != (truth >= ceiling);
            wrong_since = match (wrong, wrong_since) {
                (false, _) => None,
                (true, None) => Some(s),
                (true, since) => since,
            };
            if let Some(since) = wrong_since {
                longest = longest.max(s - since);
            }
            let shown = sim.status(s).shown.map(|shown| shown.used);
            let off = reported && !fails && shown.is_some_and(|used| (used - truth).abs() >= 10.0);
            off_since = match (off, off_since) {
                (false, _) => None,
                (true, None) => Some(s),
                (true, since) => since,
            };
            if let Some(since) = off_since {
                furthest = furthest.max(s - since);
            }
        }
        proptest::prop_assert!(longest <= 1860, "the cap disagreed with true use for {longest} s");
        proptest::prop_assert!(furthest <= 1860, "the shown number was off true use for {furthest} s");
    }
}

/// A refutation lasts an hour: a stale cap that starts runs on its last reading must hold once
/// real use reaches a number a probe refuted, even while the probe is out and the number stays
/// far from the kept one.
#[test]
fn rev_a_refutation_ends_after_an_hour_during_an_outage() {
    let mut sim = Sim::new(40);
    sim.cap = serde_json::from_str(r#"{"ceiling": 40, "stale": "start"}"#).unwrap();
    sim.run(T0, read(T0, 64.0)).unwrap();
    sim.file = Some(read(T0 + 60, 1.0));
    assert!(!sim.tick(T0 + 60, 1.0), "the probe reads the reset");
    sim.file = Some(read(T0 + 120, 60.0));
    sim.tick(T0 + 120, 1.0);
    sim.tick(T0 + 720, 1.0);
    let mut held = Vec::new();
    for m in 13..(13 + 120) {
        let s = T0 + 60 * m;
        let _ = sim.run(s, read(s, 60.0));
        sim.file = Some(read(s, 60.0));
        if sim.tick_with(s, None) {
            held.push(m);
        }
    }
    assert!(held.first().is_some_and(|m| *m <= 12 + 61), "{held:?}");
}

/// A live run waits on an ask with an old number and redraws every `every` minutes; true use 1.
#[test]
fn two_g_idle_live_run() {
    for every in [1, 5, 9, 15, 30] {
        let mut sim = Sim::new(40);
        sim.run(T0, read(T0, 64.0)).unwrap();
        sim.file = Some(read(T0 + 60, 0.0));
        let mut held = 0;
        for m in 1..600 {
            let s = T0 + 60 * m;
            if m % every == 0 {
                let _ = sim.run(s, read(s, 64.0));
            }
            sim.file = Some(read(s + 1, 1.0));
            if sim.tick(s, 1.0) {
                held += 1;
            }
        }
        println!(
            "G: idle live run every {every} min: held {held} of 599, probes {}",
            sim.probes
        );
        assert!(held <= 1, "held {held} minutes");
    }
}
/// n idle sessions of the person with distinct high numbers, redrawn in turn each minute.
#[test]
fn two_h_many_idle_high() {
    for n in [1, 4, 8, 9, 12] {
        let mut sim = Sim::new(40);
        sim.run(T0, read(T0, 64.0)).unwrap();
        let mut held = 0;
        for m in 1..600 {
            let s = T0 + 60 * m;
            sim.file = Some(read(s, 45.0 + (m % n) as f64));
            if sim.tick(s, 1.0) {
                held += 1;
            }
        }
        println!(
            "H: {n} idle high: held {held} of 599, probes {}",
            sim.probes
        );
        assert!(held <= 11, "held {held} minutes");
    }
}
/// Only the person's sessions; the probe works, fails always; max_age 10m and 2m.
#[test]
fn two_i_snapshot_only() {
    for (age, ok) in [("10m", true), ("2m", true), ("10m", false)] {
        let mut sim = Sim::new(40);
        sim.cap =
            serde_json::from_str(&format!(r#"{{"ceiling": 40, "max_age": "{age}"}}"#)).unwrap();
        sim.run(T0, read(T0, 5.0)).unwrap();
        let mut held = 0;
        for m in 1..1440 {
            let s = T0 + 60 * m;
            sim.file = Some(read(s, 6.0));
            if sim.tick_with(s, ok.then_some(6.0)) {
                held += 1;
            }
        }
        println!(
            "I: max_age {age} probe ok {ok}: held {held} of 1439, probes {}",
            sim.probes
        );
        assert!(held <= 1, "held {held} minutes");
    }
}
/// A new week: an idle session of last week redraws every minute.
#[test]
fn two_j_new_week() {
    let new = |s: i64, used: f64| {
        parse(&format!(
            r#"{{"at": {s}, "seven_day": {{"used_percentage": {used}, "resets_at": {}}}}}"#,
            R + 604800
        ))
        .unwrap()
    };
    for every in [1, 5] {
        let mut sim = Sim::new(40);
        sim.run(R - 60, read(R - 60, 30.0)).unwrap();
        let mut held = 0;
        for m in 1..600 {
            let s = R + 60 * m;
            if m % every == 0 {
                sim.file = Some(read(s, 30.0));
            }
            if !matches!(sim.status(s).verdict, Verdict::Holds { .. }) {
                continue;
            }
            if s - sim.last >= 600 {
                sim.last = s;
                sim.probes += 1;
                keep(&sim.home, "a", &new(s, 1.0), Origin::Probe, at(s)).unwrap();
            }
            if matches!(sim.status(s).verdict, Verdict::Holds { .. }) {
                held += 1;
            }
        }
        println!(
            "J: last week's idle session every {every} min: held {held} of 599, probes {}",
            sim.probes
        );
        assert_eq!(held, 0);
    }
}

/// K1: kept 64, then a free reset while the probe is out for good; the snapshot shows the truth.
#[test]
fn three_k1_reset_in_an_outage() {
    let mut sim = Sim::new(40);
    sim.run(T0, read(T0, 64.0)).unwrap();
    let mut held = 0;
    for m in 1..1440 {
        let s = T0 + 60 * m;
        sim.file = Some(read(s, 1.0 + (m / 200) as f64));
        if sim.tick_with(s, None) {
            held += 1;
        }
    }
    println!("K1: held {held} of 1439, probes {}", sim.probes);
    // No low number the probe has not read opens a cap.
    assert_eq!(held, 1439);
    assert!(sim.probes <= 144, "{} probes", sim.probes);
}
/// K2: the probe reads the reset, then is out for good; one redraw of the old 64 after `gap` minutes.
#[test]
fn three_k2_one_old_redraw_in_an_outage() {
    for gap in [30, 90] {
        let mut sim = Sim::new(40);
        sim.run(T0, read(T0, 64.0)).unwrap();
        sim.file = Some(read(T0 + 60, 1.0));
        sim.tick(T0 + 60, 1.0);
        let mut held = 0;
        for m in 2..1440 {
            let s = T0 + 60 * m;
            sim.file = Some(read(
                s,
                if m == gap {
                    64.0
                } else {
                    1.0 + (m / 200) as f64
                },
            ));
            if sim.tick_with(s, None) {
                held += 1;
            }
        }
        println!(
            "K2: old 64 redrawn once at minute {gap}: held {held} of 1438, probes {}",
            sim.probes
        );
        // The doubted 64 counts while it shows, and no longer.
        assert!(held <= 2, "held {held} minutes");
    }
}
/// K3: outage, kept 5, the person reaches 64, then an idle session redraws 8 or 60.
#[test]
fn three_k3_old_low_in_an_outage() {
    for old in [8.0, 60.0] {
        let mut sim = Sim::new(40);
        sim.run(T0, read(T0, 5.0)).unwrap();
        let mut open = 0;
        for m in 1..1440 {
            let s = T0 + 60 * m;
            sim.file = Some(read(
                s,
                if m <= 20 {
                    5.0
                } else if m == 21 {
                    64.0
                } else {
                    old
                },
            ));
            if !sim.tick_with(s, None) && m >= 21 {
                open += 1;
            }
        }
        println!("K3: true 64, idle {old} redraws: open {open} of 1419 minutes");
        // An idle number at the ceiling holds; one far below the unconfirmed 64 opens it, a
        // known limit of a probe outage.
        if old >= 40.0 {
            assert_eq!(open, 0);
        }
    }
}

/// A cap that holds nothing: ceiling 80, and `stale = "start"` counts an old reading.
fn open_sim() -> Sim {
    let mut sim = Sim::new(80);
    sim.cap = serde_json::from_str(r#"{"ceiling": 80, "stale": "start"}"#).unwrap();
    sim
}

/// The number the cap shows at `s`.
fn shown(sim: &Sim, s: i64) -> f64 {
    sim.status(s).shown.expect("a reading is kept").used
}

/// A kept 64% gone stale, then a run's true 3%: no cap holds, and one probe settles it.
#[test]
fn open_cap_probes_a_run_s_number_once() {
    let mut sim = open_sim();
    sim.run(T0, read(T0, 64.0)).unwrap();
    let late = T0 + 5 * 3600;
    assert!(sim.run(late, read(late, 3.0)).is_err());
    for m in 0..(24 * 60) {
        let s = late + 60 * m;
        assert!(!sim.tick(s, 3.0), "held at minute {m}");
    }
    assert_eq!(sim.probes, 1);
    assert_eq!(shown(&sim, late + 86400), 3.0);
}

/// After a probe read 3, an idle session redraws the old 64 every minute: no cap holds, and the
/// probe refutes it once an hour.
#[test]
fn open_cap_probes_an_idle_redraw_once_an_hour() {
    let mut sim = open_sim();
    sim.run(T0, read(T0, 64.0)).unwrap();
    keep(
        &sim.home,
        "a",
        &sim.truth(T0 + 60, 3.0),
        Origin::Probe,
        at(T0 + 60),
    )
    .unwrap();
    for m in 2..(24 * 60 + 2) {
        let s = T0 + 60 * m;
        sim.file = Some(read(s, 64.0));
        assert!(!sim.tick(s, 3.0), "held at minute {m}");
    }
    assert_eq!(sim.probes, 24);
}

/// The reset day from 64% to 0% with a snapshot showing 0, 60, 42 and 0, under a ceiling that
/// holds none of them: two probes, 30 minutes apart.
#[test]
fn open_cap_probes_the_day_of_a_reset_twice() {
    let mut sim = open_sim();
    sim.run(T0, read(T0, 64.0)).unwrap();
    for m in 1..(24 * 60) {
        let s = T0 + 60 * m;
        let used = match m {
            2 => 60.0,
            3 => 42.0,
            _ => 0.0,
        };
        sim.file = Some(read(s, used));
        assert!(!sim.tick(s, 0.0), "held at minute {m}");
    }
    assert_eq!(sim.probes, 2);
    assert_eq!(shown(&sim, T0 + 86400), 0.0);
}

/// Several open sessions redraw nine numbers in turn over a true 3, under a cap that holds
/// nothing, while the last probe, which read 64, is too recent to run again: all nine wait, the
/// next probe settles them all, and none waits again for the hour its refutations last.
#[test]
fn open_cap_settles_nine_idle_numbers_with_one_probe() {
    let mut sim = open_sim();
    keep(&sim.home, "a", &sim.truth(T0, 64.0), Origin::Probe, at(T0)).unwrap();
    sim.last = T0;
    let numbers = [3.0, 5.0, 42.0, 43.0, 52.0, 53.0, 50.0, 35.0, 48.0];
    let mut most = 0;
    for m in 1..90 {
        let s = T0 + 60 * m;
        sim.file = Some(read(s, numbers[m as usize % numbers.len()]));
        let waiting = sim.status(s).shown.map_or(0, |shown| shown.pending.len());
        most = most.max(waiting);
        assert!(!sim.tick(s, 3.0), "held at minute {m}");
        if m >= 30 {
            let waiting = sim.status(s).shown.map_or(0, |shown| shown.pending.len());
            assert_eq!((sim.probes, waiting), (1, 0), "at minute {m}");
        }
    }
    assert_eq!(most, 9);
    assert_eq!(shown(&sim, T0 + 89 * 60), 3.0);
}
