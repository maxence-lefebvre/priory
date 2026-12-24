use super::kept::{Notes, Origin};
use super::readings::{ask, keep, newest, stored};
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
        let st = self.status(s);
        let pending = st
            .shown
            .as_ref()
            .map(|x| x.pending.clone())
            .unwrap_or_default();
        if !pending.is_empty() {
            ask(&self.home, "a", W, &pending);
        }
        let Verdict::Holds { stale, .. } = st.verdict else {
            return false;
        };
        if (stale || !pending.is_empty()) && s - self.last >= 600 {
            self.last = s;
            self.probes += 1;
            if let Some(truth) = truth {
                keep(&self.home, "a", &read(s, truth), Origin::Probe, at(s)).unwrap();
            }
        }
        matches!(self.status(s).verdict, Verdict::Holds { .. })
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
        assert!(sim.probes <= 144, "{} probes", sim.probes);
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
        assert!(held <= 11, "held to minute {held}");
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
/// whether a probe would fail.
#[derive(Debug, Clone)]
enum Step {
    /// True use grows by this many points, and a run, or else session `n` of the person, shows it.
    Grow(u8, Option<usize>),
    /// A free reset: true use goes to 0, and nothing shows it.
    Reset,
    /// Idle session `n` redraws its last number.
    Idle(usize),
    /// Nothing new shows.
    Quiet,
}

fn steps() -> impl proptest::strategy::Strategy<Value = Vec<(Step, bool)>> {
    use proptest::prelude::*;
    let step = prop_oneof![
        3 => (0u8..4, proptest::option::of(0usize..3)).prop_map(|(points, by)| Step::Grow(points, by)),
        1 => Just(Step::Reset),
        4 => (0usize..3).prop_map(Step::Idle),
        12 => Just(Step::Quiet),
    ];
    proptest::collection::vec((step, proptest::bool::weighted(0.1)), 60..400)
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(96))]

    /// Over random true use, idle sessions, resets and failed probes, with a task always waiting:
    /// once a probe or a run has shown a number at or past the ceiling, no run starts until a
    /// probe reads lower; and while probes answer, the cap never disagrees with the true number
    /// for longer than one probe interval and the tick that runs it.
    #[test]
    fn rev_property_readings_never_start_past_a_known_ceiling_nor_lose_a_true_reading(
        steps in steps()
    ) {
        let ceiling = 40.0;
        let mut sim = Sim::new(40);
        let mut truth = 30.0;
        let mut sessions = [truth; 3];
        let mut known_high = false;
        let mut wrong_since: Option<i64> = None;
        let mut longest = 0;
        sim.run(T0, read(T0, truth)).unwrap();
        for (minute, (step, fails)) in steps.into_iter().enumerate() {
            let s = T0 + 60 * (minute as i64 + 1);
            match step {
                Step::Grow(points, by) => {
                    truth += f64::from(points);
                    match by {
                        None => {
                            let _ = sim.run(s, read(s, truth));
                            known_high |= truth >= ceiling;
                        }
                        Some(n) => {
                            sessions[n] = truth;
                            sim.file = Some(read(s, truth));
                        }
                    }
                }
                Step::Reset => truth = 0.0,
                Step::Idle(n) => sim.file = Some(read(s, sessions[n])),
                Step::Quiet => {}
            }
            let probes = sim.probes;
            let held = sim.tick_with(s, (!fails).then_some(truth));
            if sim.probes > probes && !fails {
                known_high = truth >= ceiling;
            }
            if known_high {
                proptest::prop_assert!(held, "a run may start at minute {minute} past a known {truth}%");
            }
            let wrong = held != (truth >= ceiling);
            wrong_since = match (wrong, wrong_since, fails) {
                (_, _, true) | (false, _, _) => None,
                (true, None, false) => Some(s),
                (true, since, false) => since,
            };
            if let Some(since) = wrong_since {
                longest = longest.max(s - since);
            }
        }
        proptest::prop_assert!(longest <= 660, "the cap disagreed with true use for {longest} s");
    }
}
