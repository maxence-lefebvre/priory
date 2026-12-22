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

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Pasted,
    /// The first Enter's press failed. tmux may have delivered it anyway, as when `send-keys` timed
    /// out after it did.
    Unpressed,
    Entered,
    Again,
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
            Stage::Pasted | Stage::Unpressed => GAP,
            Stage::Entered => AGAIN,
            Stage::Again => UNCONFIRMED,
        }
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
    /// still without one `UNCONFIRMED` later, or whose run ended first. A `/compact` gets one Enter:
    /// its end is a `SessionStart`, which can take minutes. While a person holds the run's keyboard,
    /// or the agent is in a turn of its own, each wait starts over.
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
            if pasted.compact {
                press(&pasted);
                continue;
            }
            match (state::delivery(db, pasted.outbox)?, pasted.stage) {
                (Delivery::Settled, _) => {}
                (Delivery::Ended, _) => {
                    eprintln!(
                        "priory daemon: prompt {} is uncertain: its run ended before it was submitted",
                        pasted.outbox
                    );
                    state::unconfirmed(db, pasted.outbox)?;
                }
                (Delivery::Busy, _) => {
                    pasted.at = Instant::now();
                    kept.push(pasted);
                }
                (Delivery::Idle, Stage::Pasted) => {
                    pasted.stage = if press(&pasted) {
                        Stage::Entered
                    } else {
                        Stage::Unpressed
                    };
                    pasted.at = Instant::now();
                    kept.push(pasted);
                }
                (Delivery::Idle, Stage::Unpressed) => {
                    // An empty input row means the failed press delivered its Enter after all.
                    if runtime::holds_paste(&pasted.pane, &pasted.text) == Some(false)
                        || press(&pasted)
                    {
                        pasted.stage = Stage::Entered;
                    }
                    pasted.at = Instant::now();
                    kept.push(pasted);
                }
                (Delivery::Idle, Stage::Entered) => {
                    // An empty input row means the first Enter took it, and its submit is late.
                    if runtime::holds_paste(&pasted.pane, &pasted.text) == Some(false)
                        || press(&pasted)
                    {
                        pasted.stage = Stage::Again;
                    }
                    pasted.at = Instant::now();
                    kept.push(pasted);
                }
                (Delivery::Idle, Stage::Again) => {
                    let why = match runtime::holds_paste(&pasted.pane, &pasted.text) {
                        Some(true) => "it still sits pasted in the agent's input",
                        _ => "no UserPromptSubmit confirmed it",
                    };
                    eprintln!(
                        "priory daemon: prompt {} is uncertain after two Enters: {why}",
                        pasted.outbox
                    );
                    state::unconfirmed(db, pasted.outbox)?;
                }
            }
        }
        self.0 = kept;
        Ok(())
    }
}

/// Presses Enter in the prompt's pane. A failed press keeps the prompt waiting, so a run that ends
/// meanwhile, as one whose tmux server is gone does, marks it `uncertain`.
fn press(pasted: &Pasted) -> bool {
    match runtime::press(&pasted.pane, "Enter") {
        Ok(()) => true,
        Err(error) => {
            eprintln!(
                "priory daemon: pressing Enter in {} for prompt {}: {error}",
                pasted.pane, pasted.outbox
            );
            false
        }
    }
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

    #[test]
    fn a_prompt_whose_enter_fails_turns_uncertain_once_its_run_ends() {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, branch)
             VALUES ('cli:a', 'build', 'implement', 'running', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'priory/1');
             INSERT INTO runs (task, step, agent, tmux, session)
             VALUES (1, 'implement', 'implementer', 'priory-no-such-session', 's');
             INSERT INTO outbox (task, run, text, state, attempted)
             VALUES (1, 1, 'A person says: push.', 'attempted', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'));",
        )
        .unwrap();
        let mut entering = Entering::default();
        entering.pasted(
            1,
            "priory-no-such-session:0".into(),
            "A person says: push.".into(),
            false,
        );

        due(&mut entering);
        entering.tick(&db).unwrap();

        assert!(
            entering.0[0].stage == Stage::Unpressed,
            "a failed Enter keeps the prompt"
        );
        assert_eq!(state(&db, 1), "attempted");

        db.execute(
            "UPDATE runs SET ended = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
            [],
        )
        .unwrap();
        due(&mut entering);
        entering.tick(&db).unwrap();

        assert_eq!(state(&db, 1), "uncertain");
        assert!(entering.due().is_none());
    }
}
