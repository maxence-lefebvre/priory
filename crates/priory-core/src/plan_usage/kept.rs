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

/// How close two percents are to count as the same number.
const SAME: f64 = 0.5;

/// The most numbers a window keeps waiting for a probe, or refuted by one.
const MOST: usize = 8;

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

/// What the daemon knows of a kept window beyond its reading, for as long as its `resets_at` holds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Origin>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reset: Option<Reset>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refuted: Vec<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<Pending>,
}

/// Each kept window's note.
pub type Notes = BTreeMap<PlanWindow, Note>;

impl Note {
    /// Whether a probe read far from `used` after it was seen.
    pub fn refutes(&self, used: f64) -> bool {
        self.refuted.iter().any(|old| (old - used).abs() < SAME)
    }

    /// Whether `used` disagrees enough with the kept `kept` to ask the probe: far below it, or,
    /// after a reset, far above it and no higher than before the reset, as an old session shows.
    pub fn doubts(&self, kept: f64, used: f64) -> bool {
        if self.refutes(used) {
            return false;
        }
        used <= kept - FAR
            || self
                .reset
                .is_some_and(|reset| used >= kept + FAR && used <= reset.from)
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

    fn refute(&mut self, used: f64) {
        if self.refutes(used) {
            return;
        }
        if self.refuted.len() >= MOST {
            self.refuted.remove(0);
        }
        self.refuted.push(used);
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
/// lands: it records a reset when it is far below, and refutes each waiting number far from it. A
/// run cannot lower a window or bring back a refuted number.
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
            note.refute(old.used);
        }
        for pending in std::mem::take(&mut note.pending) {
            if (pending.used - new.used).abs() >= FAR {
                note.refute(pending.used);
            }
        }
        note.source = Some(origin);
        return Taken::Kept(note);
    }
    if note.refutes(new.used) {
        let why = format!(
            "its {window} reading of {}% is one a probe refuted",
            new.used
        );
        return Taken::Refused(note, why);
    }
    if note.doubts(old.used, new.used) {
        note.ask(new.used, origin);
    }
    if new.used < old.used {
        let why = format!(
            "its {window} reading of {}% is below the kept {}% of the same window",
            new.used, old.used
        );
        return Taken::Refused(note, why);
    }
    note.source = Some(origin);
    Taken::Kept(note)
}

/// The reading that counts of a window, kept at `kept.0` and read from a file at `file.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Counted {
    /// The time that says how fresh the reading is.
    pub at: Timestamp,
    pub reading: Reading,
    pub origin: Option<Origin>,
    /// When its source read it.
    pub taken: Timestamp,
    /// Whether the file's number waits for a probe.
    pub doubted: bool,
}

/// The reading that counts when the kept reading and the file's have the same `resets_at`: the
/// higher one, since usage only grows until the reset, unless a probe refuted the file's number.
/// None for two windows, when the newer counts.
pub fn count(
    kept: (Timestamp, &Reading),
    note: &Note,
    file: (Timestamp, &Reading),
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
    if note.refutes(file.used) {
        return Some(ours);
    }
    let at = kept_at.max(file_at);
    let doubted = note.doubts(kept.used, file.used);
    if file.used > kept.used {
        return Some(Counted {
            at,
            reading: *file,
            origin: Some(Origin::Snapshot),
            taken: file_at,
            doubted,
        });
    }
    Some(Counted {
        at,
        doubted,
        ..ours
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `resetsAt` a probe read after the reset of the brief.
    const RESETS: i64 = 1_798_520_400;
    const NOW: i64 = 1_798_150_000;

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

    fn refused(note: Taken) -> (Note, String) {
        match note {
            Taken::Refused(note, why) => (note, why),
            Taken::Kept(note) => panic!("kept: {note:?}"),
        }
    }

    const WINDOW: PlanWindow = PlanWindow::SevenDay;

    /// The kept 64% of a run, then the probe's 0% of the same window: the reset of the brief.
    fn after_reset() -> Note {
        let run = kept(take(WINDOW, None, &used(64.0), Origin::Run, at(NOW)));
        kept(take(
            WINDOW,
            Some((&used(64.0), &run)),
            &used(0.0),
            Origin::Probe,
            at(NOW + 60),
        ))
    }

    #[test]
    fn plan_usage_lets_the_probe_lower_a_window_and_records_the_reset() {
        let note = after_reset();
        assert_eq!(note.source, Some(Origin::Probe));
        assert_eq!(
            note.reset,
            Some(Reset {
                at: NOW + 60,
                from: 64.0,
                to: 0.0
            })
        );
        let run = kept(take(WINDOW, None, &used(64.0), Origin::Run, at(NOW)));
        let (note, why) = refused(take(
            WINDOW,
            Some((&used(64.0), &run)),
            &used(0.0),
            Origin::Run,
            at(NOW + 60),
        ));
        assert!(why.contains("below the kept 64%"), "{why}");
        assert_eq!(
            note.pending,
            [Pending {
                used: 0.0,
                from: Origin::Run
            }]
        );
    }

    #[test]
    fn plan_usage_refuses_a_run_s_old_number_after_the_probe_saw_a_reset() {
        let note = after_reset();
        let (_, why) = refused(take(
            WINDOW,
            Some((&used(0.0), &note)),
            &used(64.0),
            Origin::Run,
            at(NOW + 120),
        ));
        assert!(why.contains("a probe refuted"), "{why}");
        let grown = kept(take(
            WINDOW,
            Some((&used(0.0), &note)),
            &used(2.0),
            Origin::Run,
            at(NOW + 120),
        ));
        assert!(grown.pending.is_empty());
        assert_eq!(grown.reset, note.reset);
    }

    #[test]
    fn plan_usage_reads_the_higher_of_the_kept_reading_and_the_snapshot_of_one_window() {
        let run = kept(take(WINDOW, None, &used(64.0), Origin::Run, at(NOW)));
        let counted = count((at(NOW), &used(64.0)), &run, (at(NOW + 60), &used(60.0))).unwrap();
        assert_eq!(counted.reading.used, 64.0);
        assert_eq!(counted.at, at(NOW + 60));
        assert_eq!(counted.taken, at(NOW));
        assert!(!counted.doubted, "60% is not 10 points below 64%");
        let counted = count((at(NOW), &used(64.0)), &run, (at(NOW + 60), &used(0.0))).unwrap();
        assert_eq!(counted.reading.used, 64.0);
        assert!(counted.doubted);
        let counted = count((at(NOW), &used(64.0)), &run, (at(NOW + 60), &used(66.0))).unwrap();
        assert_eq!(counted.origin, Some(Origin::Snapshot));
        assert_eq!(counted.reading.used, 66.0);
        let other = Reading {
            used: 3.0,
            resets_at: Some(at(RESETS + 604_800)),
        };
        assert_eq!(
            count((at(NOW), &used(64.0)), &run, (at(NOW + 60), &other)),
            None
        );
    }

    #[test]
    fn plan_usage_counts_an_old_session_s_number_until_a_probe_refutes_it() {
        let mut note = after_reset();
        let kept_reading = used(0.0);
        let mut seen = Vec::new();
        for snapshot in [0.0, 60.0, 42.0, 0.0] {
            let counted = count(
                (at(NOW + 60), &kept_reading),
                &note,
                (at(NOW + 120), &used(snapshot)),
            )
            .unwrap();
            if counted.doubted {
                note.ask(snapshot, Origin::Snapshot);
            }
            seen.push((counted.reading.used, counted.doubted));
        }
        assert_eq!(
            seen,
            [(0.0, false), (60.0, true), (42.0, true), (0.0, false)]
        );
        assert_eq!(note.pending.len(), 2);
        let note = kept(take(
            WINDOW,
            Some((&kept_reading, &note)),
            &used(1.0),
            Origin::Probe,
            at(NOW + 660),
        ));
        assert!(note.pending.is_empty());
        for snapshot in [60.0, 42.0] {
            let counted = count(
                (at(NOW + 660), &used(1.0)),
                &note,
                (at(NOW + 700), &used(snapshot)),
            )
            .unwrap();
            assert_eq!((counted.reading.used, counted.doubted), (1.0, false));
        }
    }

    #[test]
    fn plan_usage_takes_real_use_after_a_reset_once_the_probe_confirms_it() {
        let note = after_reset();
        let counted = count(
            (at(NOW + 60), &used(0.0)),
            &note,
            (at(NOW + 120), &used(11.0)),
        )
        .unwrap();
        assert_eq!((counted.reading.used, counted.doubted), (11.0, true));
        let mut asked = note.clone();
        asked.ask(11.0, Origin::Snapshot);
        let confirmed = kept(take(
            WINDOW,
            Some((&used(0.0), &asked)),
            &used(11.0),
            Origin::Probe,
            at(NOW + 660),
        ));
        assert!(confirmed.refuted.iter().all(|refuted| *refuted != 11.0));
        let counted = count(
            (at(NOW + 660), &used(11.0)),
            &confirmed,
            (at(NOW + 700), &used(12.0)),
        )
        .unwrap();
        assert_eq!((counted.reading.used, counted.doubted), (12.0, false));
    }

    #[test]
    fn plan_usage_refutes_a_low_number_the_probe_did_not_confirm() {
        let run = kept(take(WINDOW, None, &used(64.0), Origin::Run, at(NOW)));
        let mut asked = run.clone();
        asked.ask(0.0, Origin::Snapshot);
        let confirmed = kept(take(
            WINDOW,
            Some((&used(64.0), &asked)),
            &used(64.0),
            Origin::Probe,
            at(NOW + 60),
        ));
        assert_eq!(confirmed.reset, None);
        assert_eq!(confirmed.refuted, [0.0]);
        let counted = count(
            (at(NOW + 60), &used(64.0)),
            &confirmed,
            (at(NOW + 120), &used(0.0)),
        )
        .unwrap();
        assert_eq!((counted.reading.used, counted.doubted), (64.0, false));
    }
}
