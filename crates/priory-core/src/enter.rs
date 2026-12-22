//! Submits the prompts the outbox pasted. Enter goes as its own key press, a moment after the
//! paste, so the agent never reads it as part of the paste. When no `UserPromptSubmit` follows,
//! Enter goes once more while the paste still shows in the agent's input, and the text is never
//! pasted again. A turn the agent starts by itself defers each Enter to the turn's end.

use crate::state::{self, Delivery};
use priory_runtime::runtime;
use rusqlite::Connection;
use std::time::{Duration, Instant};

/// How long after a paste Enter goes.
pub(crate) const GAP: Duration = Duration::from_millis(300);
/// How long a pressed Enter waits for its `UserPromptSubmit` before Enter goes once more.
pub(crate) const AGAIN: Duration = Duration::from_secs(5);
/// How long the second Enter waits before the prompt is `uncertain`.
pub(crate) const UNCONFIRMED: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    Pasted,
    /// The last Enter's press failed. An unsure one may have reached the agent anyway, as when
    /// `send-keys` timed out after tmux sent it.
    Unpressed(Failure),
    Entered,
    Again,
    /// An unsure press into a pane without an input row. No Enter follows, since one could answer
    /// whatever dialog the first opened.
    Unseen,
}

/// How an Enter's press failed.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Failure {
    /// tmux sent nothing, so pressing again is safe.
    Refused,
    /// The key may have gone.
    Unsure,
}

/// What a prompt whose press failed gets next.
enum Retry {
    /// Its input row is empty, so the failed press delivered its Enter after all.
    Took,
    Press,
    /// Nothing tells whether the unsure press took.
    Unseen,
}

struct Pasted {
    outbox: i64,
    pane: String,
    text: String,
    compact: bool,
    stage: Stage,
    at: Instant,
}

impl Pasted {
    fn wait(&self) -> Duration {
        match self.stage {
            Stage::Pasted | Stage::Unpressed(_) => GAP,
            Stage::Entered => AGAIN,
            Stage::Again | Stage::Unseen => UNCONFIRMED,
        }
    }

    /// What this prompt, whose press failed with `failure`, gets next. A paste still in the input
    /// row gets another press: an Enter there submits it.
    fn retry(&self, failure: Failure) -> Retry {
        match (runtime::holds_paste(&self.pane, &self.text), failure) {
            (Some(false), _) => Retry::Took,
            (Some(true), _) | (None, Failure::Refused) => Retry::Press,
            (None, Failure::Unsure) => Retry::Unseen,
        }
    }

    /// Presses Enter, then moves to `pressed`, or to `Unpressed` when the press fails.
    fn press(&mut self, pressed: Stage) {
        self.stage = match press(self) {
            Ok(()) => pressed,
            Err(failure) => Stage::Unpressed(failure),
        };
        self.at = Instant::now();
    }
}

/// The pasted prompts that wait for an Enter or for their `UserPromptSubmit`.
#[derive(Default)]
pub(crate) struct Entering(Vec<Pasted>);

impl Entering {
    /// Notes that the text of the attempted prompt `outbox` was pasted into `pane`.
    pub(crate) fn pasted(&mut self, outbox: i64, pane: String, text: String, compact: bool) {
        self.0.push(Pasted {
            outbox,
            pane,
            text,
            compact,
            stage: Stage::Pasted,
            at: Instant::now(),
        });
    }

    /// How long until the next Enter or verdict is due, if any prompt waits.
    pub(crate) fn due(&self) -> Option<Duration> {
        self.0
            .iter()
            .map(|pasted| pasted.wait().saturating_sub(pasted.at.elapsed()))
            .min()
    }

    /// Presses Enter on each prompt pasted `GAP` ago, again every `GAP` while that press fails and
    /// the paste may still show, presses it once more on each that got no
    /// `UserPromptSubmit` within `AGAIN` while its paste still shows, and marks `uncertain` each
    /// still without one `UNCONFIRMED` later, or whose run ended first. A press that may have gone
    /// into a pane without an input row gets no second Enter. A `/compact` leaves once its Enter is
    /// pressed: its end is a `SessionStart`, which can take minutes. While a person holds the run's
    /// keyboard, or the agent is in a turn of its own, each wait starts over.
    pub(crate) fn tick(&mut self, db: &Connection) -> rusqlite::Result<()> {
        let mut kept = Vec::with_capacity(self.0.len());
        for mut pasted in std::mem::take(&mut self.0) {
            if pasted.at.elapsed() < pasted.wait() {
                kept.push(pasted);
                continue;
            }
            if state::keyboard_held(db, pasted.outbox)? {
                pasted.at = Instant::now();
                kept.push(pasted);
                continue;
            }
            let delivery = state::delivery(db, pasted.outbox)?;
            if pasted.compact {
                let done = match (delivery, pasted.stage) {
                    (Delivery::Settled, _) => true,
                    (Delivery::Ended, _) => {
                        uncertain(db, &pasted, ENDED)?;
                        true
                    }
                    (_, Stage::Unpressed(failure)) => match pasted.retry(failure) {
                        Retry::Took => true,
                        Retry::Press => {
                            pasted.press(Stage::Entered);
                            pasted.stage == Stage::Entered
                        }
                        Retry::Unseen => {
                            uncertain(db, &pasted, UNSEEN)?;
                            true
                        }
                    },
                    _ => {
                        pasted.press(Stage::Entered);
                        pasted.stage == Stage::Entered
                    }
                };
                if !done {
                    kept.push(pasted);
                }
                continue;
            }
            match (delivery, pasted.stage) {
                (Delivery::Settled, _) => continue,
                (Delivery::Ended, _) => {
                    uncertain(db, &pasted, ENDED)?;
                    continue;
                }
                (Delivery::Busy, _) => pasted.at = Instant::now(),
                (Delivery::Idle, Stage::Pasted) => pasted.press(Stage::Entered),
                (Delivery::Idle, Stage::Unpressed(failure)) => match pasted.retry(failure) {
                    Retry::Took => {
                        pasted.stage = Stage::Entered;
                        pasted.at = Instant::now();
                    }
                    Retry::Press => pasted.press(Stage::Entered),
                    Retry::Unseen => {
                        eprintln!(
                            "priory daemon: prompt {} gets no second Enter: {UNSEEN}",
                            pasted.outbox
                        );
                        pasted.stage = Stage::Unseen;
                        pasted.at = Instant::now();
                    }
                },
                (Delivery::Idle, Stage::Entered) => {
                    // An empty input row means the first Enter took it, and its submit is late.
                    if runtime::holds_paste(&pasted.pane, &pasted.text) == Some(false) {
                        pasted.stage = Stage::Again;
                        pasted.at = Instant::now();
                    } else {
                        pasted.press(Stage::Again);
                    }
                }
                (Delivery::Idle, Stage::Again) => {
                    let why = match runtime::holds_paste(&pasted.pane, &pasted.text) {
                        Some(true) => "two Enters left it pasted in the agent's input",
                        _ => "no UserPromptSubmit confirmed it after two Enters",
                    };
                    uncertain(db, &pasted, why)?;
                    continue;
                }
                (Delivery::Idle, Stage::Unseen) => {
                    uncertain(db, &pasted, UNSEEN)?;
                    continue;
                }
            }
            kept.push(pasted);
        }
        self.0 = kept;
        Ok(())
    }
}

const ENDED: &str = "its run ended before it was submitted";
const UNSEEN: &str =
    "its Enter's press timed out, and the pane shows no input row to tell whether it took";

/// Marks the prompt `uncertain` and logs `why`.
fn uncertain(db: &Connection, pasted: &Pasted, why: &str) -> rusqlite::Result<()> {
    eprintln!(
        "priory daemon: prompt {} is uncertain: {why}",
        pasted.outbox
    );
    state::unconfirmed(db, pasted.outbox)
}

/// Presses Enter in the prompt's pane. A failed press keeps the prompt waiting, so a run that ends
/// meanwhile, as one whose tmux server is gone does, marks it `uncertain`.
fn press(pasted: &Pasted) -> Result<(), Failure> {
    runtime::press(&pasted.pane, "Enter").map_err(|error| {
        eprintln!(
            "priory daemon: pressing Enter in {} for prompt {}: {error}",
            pasted.pane, pasted.outbox
        );
        match error {
            runtime::Unpressed::Refused(_) => Failure::Refused,
            runtime::Unpressed::Unsure(_) => Failure::Unsure,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(db: &Connection, outbox: i64) -> String {
        db.query_row("SELECT state FROM outbox WHERE id = ?1", [outbox], |row| {
            row.get(0)
        })
        .unwrap()
    }

    /// Lets the next tick find every entry due.
    fn due(entering: &mut Entering) {
        for pasted in &mut entering.0 {
            pasted.at = Instant::now() - UNCONFIRMED;
        }
    }

    /// A state whose task 1 has the live run 1 in a tmux session that does not exist, and its
    /// prompt 1, `text`, attempted. A `/compact` stamps the run's turn when it is attempted.
    fn pasted_into_a_gone_session(text: &str, compact: bool) -> (Connection, Entering) {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, branch)
             VALUES ('cli:a', 'build', 'implement', 'running', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'priory/1');
             INSERT INTO runs (task, step, agent, tmux, session)
             VALUES (1, 'implement', 'implementer', 'priory-no-such-session', 's');",
        )
        .unwrap();
        db.execute(
            "INSERT INTO outbox (task, run, text, state, attempted, compact)
             VALUES (1, 1, ?1, 'attempted', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), ?2)",
            rusqlite::params![text, compact],
        )
        .unwrap();
        if compact {
            db.execute(
                "UPDATE runs SET turn = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
                [],
            )
            .unwrap();
        }
        let mut entering = Entering::default();
        entering.pasted(1, "priory-no-such-session:0".into(), text.into(), compact);
        (db, entering)
    }

    fn end_run(db: &Connection) {
        db.execute(
            "UPDATE runs SET ended = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
            [],
        )
        .unwrap();
    }

    #[test]
    fn a_prompt_whose_enter_fails_turns_uncertain_once_its_run_ends() {
        let (db, mut entering) = pasted_into_a_gone_session("A person says: push.", false);

        due(&mut entering);
        entering.tick(&db).unwrap();

        assert!(entering.due().is_some(), "a failed Enter keeps the prompt");
        assert_eq!(state(&db, 1), "attempted");

        end_run(&db);
        due(&mut entering);
        entering.tick(&db).unwrap();

        assert_eq!(state(&db, 1), "uncertain");
        assert!(entering.due().is_none());
    }

    #[test]
    fn a_compact_whose_enter_fails_turns_uncertain_once_its_run_ends() {
        let (db, mut entering) = pasted_into_a_gone_session("/compact the plan", true);

        due(&mut entering);
        entering.tick(&db).unwrap();

        assert!(
            entering.due().is_some(),
            "a failed Enter keeps the /compact"
        );
        assert_eq!(state(&db, 1), "attempted");

        end_run(&db);
        due(&mut entering);
        entering.tick(&db).unwrap();

        assert_eq!(state(&db, 1), "uncertain");
        assert!(entering.due().is_none());
    }
}
