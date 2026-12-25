//! Which reading of a window counts when the kept reading and a new one disagree: the probe asks
//! Claude itself, so it may lower a window, and a run or the snapshot file may only raise it. See
//! `docs/daemon/spend.md#when-readings-disagree`.

use super::Reading;
use jiff::Timestamp;
use priory_factory::usage::PlanWindow;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How many points apart two readings of one window are before the daemon asks the probe.
pub const FAR: f64 = 10.0;

/// How long a probe's refutation of a number lasts, in seconds.
pub const LIFE: i64 = 3600;

/// How close two percents are to count as the same number.
const SAME: f64 = 0.5;

/// The most numbers a window keeps waiting for a probe, or refuted by one.
const MOST: usize = 32;

/// Where a reading came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Run,
    Probe,
    /// The snapshot file, or a cap's own `source` file.
    Snapshot,
}

impl Origin {
    pub fn name(self) -> &'static str {
        match self {
            Origin::Run => "run",
            Origin::Probe => "probe",
            Origin::Snapshot => "snapshot",
        }
    }

    /// The source as `priory budget` names it.
    pub fn shown(self) -> &'static str {
        match self {
            Origin::Run => "a run",
            Origin::Probe => "the probe",
            Origin::Snapshot => "the snapshot",
        }
    }
}

/// A reset the probe saw: it read `to` at `at`, in Unix seconds, where the kept reading said `from`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Reset {
    pub at: i64,
    pub from: f64,
    pub to: f64,
}

/// A number that waits for a probe to confirm or refute it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub used: f64,
    pub from: Origin,
}

/// A number a probe at `at`, in Unix seconds, read 10 points or more away from.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Refuted {
    pub used: f64,
    pub at: i64,
}

/// What the daemon knows of a kept window beyond its reading, for as long as its `resets_at` holds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Origin>,
    /// When its source read the window, in Unix seconds: the file's `at` is the newest window's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taken: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reset: Option<Reset>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refuted: Vec<Refuted>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<Pending>,
    /// Since when the probe fails, until a probe or a run lands: the snapshot then counts as a run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<Failed>,
}

/// The probe fails `since`, in Unix seconds, and the last one failed for `why`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Failed {
    pub since: i64,
    pub why: String,
}

/// Each kept window's note.
pub type Notes = BTreeMap<PlanWindow, Note>;

/// Whether two readings of a window are far enough apart to ask the probe.
fn far(kept: f64, used: f64) -> bool {
    (kept - used).abs() >= FAR
}

impl Note {
    /// Whether a probe in the last hour refuted `used`, while it is still far from the `kept`
    /// number: once real use comes near it, the number counts again.
    pub fn refutes(&self, kept: f64, used: f64, now: Timestamp) -> bool {
        far(kept, used)
            && self.refuted.iter().any(|refuted| {
                (refuted.used - used).abs() < SAME && now.as_second() - refuted.at < LIFE
            })
    }

    /// Whether `used` is far from the `kept` number and no probe refuted it, so it asks the probe.
    pub fn doubts(&self, kept: f64, used: f64, now: Timestamp) -> bool {
        far(kept, used) && !self.refutes(kept, used, now)
    }

    /// Adds `used` from `from` to the numbers that wait for a probe, once.
    pub fn ask(&mut self, used: f64, from: Origin) -> bool {
        if self
            .pending
            .iter()
            .any(|old| (old.used - used).abs() < SAME)
        {
            return false;
        }
        if self.pending.len() >= MOST {
            self.pending.remove(0);
        }
        self.pending.push(Pending { used, from });
        true
    }

    fn refute(&mut self, used: f64, at: i64) {
        self.refuted
            .retain(|refuted| (refuted.used - used).abs() >= SAME && at - refuted.at < LIFE);
        if self.refuted.len() >= MOST {
            self.refuted.remove(0);
        }
        self.refuted.push(Refuted { used, at });
    }
}

/// What a new reading does to a kept window.
#[derive(Debug, PartialEq)]
pub enum Taken {
    /// The reading replaces the kept one, with this note.
    Kept(Note),
    /// The kept reading stays, with this note, for this reason.
    Refused(Note, String),
}

/// What `new`, read by `origin` at `at`, does to the kept window `old`. A probe reading always
/// lands: it records a reset when it is far below, refutes each waiting number far from it, and
/// renews each refutation still far from it.
/// Any other reading cannot lower a window or bring back a refuted number, and a number far from
/// the kept one waits for a probe.
pub fn take(
    window: PlanWindow,
    old: Option<(&Reading, &Note)>,
    new: &Reading,
    origin: Origin,
    at: Timestamp,
) -> Taken {
    let same = old.filter(|(old, _)| new.resets_at.is_some() && new.resets_at == old.resets_at);
    let Some((old, note)) = same else {
        return Taken::Kept(Note {
            source: Some(origin),
            taken: Some(at.as_second()),
            ..Note::default()
        });
    };
    let mut note = note.clone();
    if origin == Origin::Probe {
        if new.used <= old.used - FAR {
            note.reset = Some(Reset {
                at: at.as_second(),
                from: old.used,
                to: new.used,
            });
            note.refute(old.used, at.as_second());
        }
        let now = at.as_second();
        for refuted in &mut note.refuted {
            if far(new.used, refuted.used) && now - refuted.at < LIFE {
                refuted.at = now;
            }
        }
        for pending in std::mem::take(&mut note.pending) {
            if far(new.used, pending.used) {
                note.refute(pending.used, now);
            }
        }
    } else {
        if note.refutes(old.used, new.used, at) {
            let why = format!(
                "its {window} reading of {}% is one a probe refuted",
                new.used
            );
            return Taken::Refused(note, why);
        }
        if far(old.used, new.used) {
            note.ask(new.used, origin);
        }
        if new.used < old.used {
            let why = format!(
                "its {window} reading of {}% is below the kept {}% of the same window",
                new.used, old.used
            );
            return Taken::Refused(note, why);
        }
    }
    if origin != Origin::Snapshot {
        note.failed = None;
    }
    note.source = Some(origin);
    note.taken = Some(at.as_second());
    Taken::Kept(note)
}

/// The reading that counts of a window, kept at `kept.0` and read from a file at `file.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Counted {
    /// The time that says how fresh the reading is: only a run or the probe makes it fresh.
    pub at: Timestamp,
    pub reading: Reading,
    pub origin: Option<Origin>,
    /// When its source read it.
    pub taken: Timestamp,
    /// Whether the file's number waits for a probe.
    pub doubted: bool,
}

/// The reading that counts at `now` when the kept reading and the file's have the same
/// `resets_at`: the higher one, since usage only grows until the reset. A file read before the
/// kept reading, or whose number a probe refuted, does not count. The file never makes the
/// reading fresher, since an idle session stamps its old number with a new time. None for two
/// windows, when the newer counts.
pub fn count(
    kept: (Timestamp, &Reading),
    note: &Note,
    file: (Timestamp, &Reading),
    now: Timestamp,
) -> Option<Counted> {
    let ((kept_at, kept), (file_at, file)) = (kept, file);
    if kept.resets_at.is_none() || kept.resets_at != file.resets_at {
        return None;
    }
    let ours = Counted {
        at: kept_at,
        reading: *kept,
        origin: note.source,
        taken: kept_at,
        doubted: false,
    };
    if file_at <= kept_at || note.refutes(kept.used, file.used, now) {
        return Some(ours);
    }
    let doubted = note.doubts(kept.used, file.used, now);
    if file.used > kept.used {
        return Some(Counted {
            reading: *file,
            origin: Some(Origin::Snapshot),
            taken: file_at,
            doubted,
            ..ours
        });
    }
    Some(Counted { doubted, ..ours })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `resetsAt` a probe read after the reset of the brief.
    const RESETS: i64 = 1_798_520_400;
    const NOW: i64 = 1_798_150_000;
    const WINDOW: PlanWindow = PlanWindow::SevenDay;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(second).unwrap()
    }

    fn used(used: f64) -> Reading {
        Reading {
            used,
            resets_at: Some(at(RESETS)),
        }
    }

    fn kept(note: Taken) -> Note {
        match note {
            Taken::Kept(note) => note,
            Taken::Refused(_, why) => panic!("refused: {why}"),
        }
    }

    fn run(old: f64, note: &Note, new: f64, second: i64) -> Taken {
        take(
            WINDOW,
            Some((&used(old), note)),
            &used(new),
            Origin::Run,
            at(second),
        )
    }

    fn probe(old: f64, note: &Note, new: f64, second: i64) -> Note {
        kept(take(
            WINDOW,
            Some((&used(old), note)),
            &used(new),
            Origin::Probe,
            at(second),
        ))
    }

    /// The kept 64% of a run, then the probe's 0% of the same window: the reset of the brief.
    fn after_reset() -> Note {
        let first = kept(take(WINDOW, None, &used(64.0), Origin::Run, at(NOW)));
        probe(64.0, &first, 0.0, NOW + 60)
    }

    fn counted(kept: f64, note: &Note, file: f64, second: i64) -> (f64, bool) {
        let counted = count(
            (at(NOW + 60), &used(kept)),
            note,
            (at(second), &used(file)),
            at(second),
        )
        .unwrap();
        (counted.reading.used, counted.doubted)
    }

    #[test]
    fn plan_usage_lets_the_probe_lower_a_window_and_records_the_reset() {
        let note = after_reset();
        assert_eq!(note.source, Some(Origin::Probe));
        assert_eq!(note.taken, Some(NOW + 60));
        let reset = note.reset.unwrap();
        assert_eq!((reset.at, reset.from, reset.to), (NOW + 60, 64.0, 0.0));
        let first = kept(take(WINDOW, None, &used(64.0), Origin::Run, at(NOW)));
        let Taken::Refused(note, why) = run(64.0, &first, 0.0, NOW + 60) else {
            panic!("a run lowered the window");
        };
        assert!(why.contains("below the kept 64%"), "{why}");
        assert_eq!(note.taken, Some(NOW), "a refused reading dates nothing");
        assert_eq!(note.pending.len(), 1);
    }

    #[test]
    fn plan_usage_refuses_a_run_s_refuted_number_and_asks_the_probe_for_a_far_one() {
        let Taken::Refused(_, why) = run(0.0, &after_reset(), 64.0, NOW + 120) else {
            panic!("a run brought back the refuted 64%");
        };
        assert!(why.contains("refuted"), "{why}");
        let note = kept(run(0.0, &after_reset(), 30.0, NOW + 120));
        assert_eq!(
            (note.source, note.taken),
            (Some(Origin::Run), Some(NOW + 120))
        );
        assert_eq!(note.pending.len(), 1);
        let note = kept(run(0.0, &after_reset(), 2.0, NOW + 120));
        assert!(note.pending.is_empty());
    }

    #[test]
    fn plan_usage_counts_a_newer_higher_snapshot_without_making_it_fresh() {
        let note = kept(take(WINDOW, None, &used(64.0), Origin::Run, at(NOW + 60)));
        let file = (at(NOW + 120), &used(66.0));
        let higher = count((at(NOW + 60), &used(64.0)), &note, file, at(NOW + 120)).unwrap();
        assert_eq!(
            (higher.reading.used, higher.origin),
            (66.0, Some(Origin::Snapshot))
        );
        assert_eq!((higher.at, higher.taken), (at(NOW + 60), at(NOW + 120)));
        assert_eq!(counted(64.0, &note, 60.0, NOW + 120), (64.0, false));
        assert_eq!(counted(64.0, &note, 0.0, NOW + 120), (64.0, true));
        assert_eq!(
            counted(0.0, &note, 60.0, NOW),
            (0.0, false),
            "read before the kept"
        );
        let other = Reading {
            used: 3.0,
            resets_at: Some(at(RESETS + 604_800)),
        };
        let file = (at(NOW + 120), &other);
        assert_eq!(
            count((at(NOW), &used(64.0)), &note, file, at(NOW + 120)),
            None
        );
    }

    #[test]
    fn plan_usage_counts_an_old_session_s_number_until_a_probe_refutes_it_for_an_hour() {
        let mut note = after_reset();
        let mut seen = Vec::new();
        for file in [0.0, 60.0, 42.0, 0.0] {
            let (counts, doubted) = counted(0.0, &note, file, NOW + 120);
            if doubted {
                note.ask(file, Origin::Snapshot);
            }
            seen.push((counts, doubted));
        }
        assert_eq!(
            seen,
            [(0.0, false), (60.0, true), (42.0, true), (0.0, false)]
        );
        let note = probe(0.0, &note, 0.0, NOW + 660);
        assert!(note.pending.is_empty());
        for file in [60.0, 42.0] {
            assert_eq!(counted(0.0, &note, file, NOW + 700), (0.0, false));
        }
        let later = NOW + 660 + LIFE;
        assert_eq!(counted(0.0, &note, 60.0, later), (60.0, true));
    }

    #[test]
    fn plan_usage_counts_a_refuted_number_once_real_use_comes_near_it() {
        let mut note = after_reset();
        note.ask(60.0, Origin::Snapshot);
        let note = probe(0.0, &note, 1.0, NOW + 660);
        assert_eq!(counted(1.0, &note, 60.0, NOW + 700), (1.0, false));
        let note = kept(run(1.0, &note, 55.0, NOW + 800));
        assert_eq!(counted(55.0, &note, 60.0, NOW + 900), (60.0, false));
    }
}
