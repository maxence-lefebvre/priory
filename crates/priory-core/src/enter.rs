//! Submits the prompts the outbox pasted. Enter goes as its own key press, a moment after the
//! paste, so the agent never reads it as part of the paste. When no `UserPromptSubmit` follows,
//! Enter goes once more while the paste still shows in the agent's input, and the text is never
//! pasted again. A turn the agent starts by itself defers each Enter to the turn's end.

use crate::state::{self, Delivery};
use priory_factory::factory::{Effect, Factory};
use priory_runtime::runtime;
use rusqlite::{Connection, OptionalExtension};
use std::time::{Duration, Instant};

/// How long after a paste Enter goes.
pub(crate) const GAP: Duration = Duration::from_millis(300);
/// How long a pressed Enter waits for its `UserPromptSubmit` before Enter goes once more.
pub(crate) const AGAIN: Duration = Duration::from_secs(5);
/// How long the second Enter waits before the prompt is `uncertain`.
pub(crate) const UNCONFIRMED: Duration = Duration::from_secs(10);
/// How long a prompt's presses may keep failing, or its input row stay unread, before it is
/// `uncertain`.
pub(crate) const FAILING: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    Pasted,
    /// The press meant to move the prompt to the stage `Pressed` names failed. An unsure one may
    /// have reached the agent anyway, as when `send-keys` timed out after tmux sent it.
    Unpressed(Failure, Pressed),
    Entered,
    Again,
    /// An unsure press into a pane without an input row. No Enter follows, since one could answer
    /// whatever dialog the first opened.
    Unseen,
}

/// The stage a press moves a prompt to.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Pressed {
    Entered,
    Again,
}

impl Pressed {
    fn stage(self) -> Stage {
        match self {
            Pressed::Entered => Stage::Entered,
            Pressed::Again => Stage::Again,
        }
    }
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
    /// Its input row is empty, so the unsure press delivered its Enter.
    Took,
    Press,
    /// Nothing tells whether the unsure press took.
    Unseen,
    /// tmux could not capture the pane, so its input row is read again later.
    Unread(String),
}

/// Since when a prompt's presses fail, or its input row stays unread, and the latest reason.
struct Failing {
    since: Instant,
    why: String,
}

struct Pasted {
    outbox: i64,
    pane: String,
    text: String,
    compact: bool,
    stage: Stage,
    at: Instant,
    failing: Option<Failing>,
}

impl Pasted {
    fn wait(&self) -> Duration {
        match self.stage {
            Stage::Pasted | Stage::Unpressed(..) => GAP,
            Stage::Entered => AGAIN,
            Stage::Again | Stage::Unseen => UNCONFIRMED,
        }
    }

    /// What this prompt, whose press failed with `failure`, gets next. A refused press sent
    /// nothing, so it is pressed again whatever the row shows. After an unsure one, a paste still
    /// in the input row gets another press: an Enter there submits it.
    fn retry(&self, failure: Failure) -> Retry {
        if failure == Failure::Refused {
            return Retry::Press;
        }
        match runtime::holds_paste(&self.pane, &self.text) {
            Err(error) => Retry::Unread(error),
            Ok(Some(false)) => Retry::Took,
            Ok(Some(true)) => Retry::Press,
            Ok(None) => Retry::Unseen,
        }
    }

    /// Presses Enter, then moves to the stage `pressed` names, or to `Unpressed` when the press
    /// fails.
    fn press(&mut self, pressed: Pressed) {
        let result = runtime::press(&self.pane, "Enter");
        self.pressed(result, pressed);
    }

    /// Moves on from a press that ended in `result`.
    fn pressed(&mut self, result: Result<(), runtime::Unpressed>, pressed: Pressed) {
        self.stage = match result {
            Ok(()) => {
                self.failing = None;
                pressed.stage()
            }
            Err(error) => {
                let failure = match error {
                    runtime::Unpressed::Refused(_) => Failure::Refused,
                    runtime::Unpressed::Unsure(_) => Failure::Unsure,
                };
                self.failed(format!("pressing Enter in {}: {error}", self.pane));
                Stage::Unpressed(failure, pressed)
            }
        };
        self.at = priory_runtime::clock::instant();
    }

    /// Moves to `stage` with no failure pending.
    fn moved(&mut self, stage: Stage) {
        self.stage = stage;
        self.failing = None;
        self.at = priory_runtime::clock::instant();
    }

    /// Notes a failure, logged when it starts a run of failures or gives another reason.
    fn failed(&mut self, why: String) {
        if self
            .failing
            .as_ref()
            .is_none_or(|failing| failing.why != why)
        {
            eprintln!("priory daemon: prompt {}: {why}", self.outbox);
        }
        let since = self
            .failing
            .take()
            .map_or_else(priory_runtime::clock::instant, |failing| failing.since);
        self.failing = Some(Failing { since, why });
        self.at = priory_runtime::clock::instant();
    }

    /// Starts its run of failures over, keeping its stage: a tick whose tmux gave no answer pressed
    /// nothing, so that tick's wait is not a failure.
    fn paused(&mut self) {
        if let Some(failing) = &mut self.failing {
            failing.since = priory_runtime::clock::instant();
        }
    }

    /// Why the prompt gives up, once its failures have lasted `FAILING`.
    fn given_up(&self) -> Option<String> {
        self.failing
            .as_ref()
            .filter(|failing| priory_runtime::clock::since(failing.since) >= FAILING)
            .map(|failing| format!("its Enter kept failing for a minute: {}", failing.why))
    }
}

/// The pasted prompts that wait for an Enter or for their `UserPromptSubmit`.
#[derive(Default)]
pub(crate) struct Entering {
    pasted: Vec<Pasted>,
}

impl Entering {
    /// Notes that the text of the attempted prompt `outbox` was pasted into `pane`.
    pub(crate) fn pasted(&mut self, outbox: i64, pane: String, text: String, compact: bool) {
        self.pasted.push(Pasted {
            outbox,
            pane,
            text,
            compact,
            stage: Stage::Pasted,
            at: priory_runtime::clock::instant(),
            failing: None,
        });
    }

    /// How long until the next Enter or verdict is due, if any prompt waits.
    pub(crate) fn due(&self) -> Option<Duration> {
        self.pasted
            .iter()
            .map(|pasted| {
                pasted
                    .wait()
                    .saturating_sub(priory_runtime::clock::since(pasted.at))
            })
            .min()
    }

    /// Presses Enter on each prompt pasted `GAP` ago, again every `GAP` while that press fails and
    /// the paste may still show, presses it once more on each that got no
    /// `UserPromptSubmit` within `AGAIN` while its paste still shows, and marks `uncertain` each
    /// still without one `UNCONFIRMED` later, whose run ended first, or whose presses kept failing
    /// for `FAILING`. A press that may have gone into a pane without an input row gets no second
    /// Enter. A `/compact` leaves once its Enter is pressed: its end is a `SessionStart`, which can
    /// take minutes. While a person holds the run's keyboard, or the agent is in a turn of its own,
    /// each wait starts over. While the tick gets no answer from tmux, each prompt stays as it is,
    /// until that silence lasts `runtime::silence_limit`: then the prompt is `uncertain`.
    pub(crate) fn tick(&mut self, db: &Connection, factory: &Factory) -> rusqlite::Result<()> {
        let mut kept = Vec::with_capacity(self.pasted.len());
        for mut pasted in std::mem::take(&mut self.pasted) {
            if runtime::silent_briefly() {
                pasted.paused();
                kept.push(pasted);
                continue;
            }
            if runtime::unanswered() {
                uncertain(db, &pasted, &silent())?;
                continue;
            }
            if priory_runtime::clock::since(pasted.at) < pasted.wait() {
                kept.push(pasted);
                continue;
            }
            if state::keyboard_held(db, pasted.outbox)? {
                pasted.moved(pasted.stage);
                kept.push(pasted);
                continue;
            }
            let delivery = state::delivery(db, pasted.outbox)?;
            // A `/compact` reads `Busy` until it settles, so its clock runs on there.
            let unbounded = matches!(delivery, Delivery::Settled | Delivery::Ended)
                || (delivery == Delivery::Busy && !pasted.compact);
            if !unbounded && let Some(why) = pasted.given_up() {
                uncertain(db, &pasted, &why)?;
                continue;
            }
            if pasted.compact {
                let done = match (delivery, pasted.stage) {
                    (Delivery::Settled, _) => true,
                    (Delivery::Ended, _) => {
                        uncertain(db, &pasted, ENDED)?;
                        true
                    }
                    (_, Stage::Unpressed(failure, _)) => match pasted.retry(failure) {
                        Retry::Took => true,
                        Retry::Press => {
                            pasted.press(Pressed::Entered);
                            pasted.stage == Stage::Entered
                        }
                        Retry::Unseen => {
                            uncertain(db, &pasted, UNSEEN)?;
                            true
                        }
                        Retry::Unread(error) => {
                            pasted.failed(format!("cannot read its input row: {error}"));
                            false
                        }
                    },
                    _ => {
                        pasted.press(Pressed::Entered);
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
                    ended(db, factory, &pasted)?;
                    continue;
                }
                (Delivery::Busy, _) => pasted.moved(pasted.stage),
                (Delivery::Idle, Stage::Pasted) => pasted.press(Pressed::Entered),
                (Delivery::Idle, Stage::Unpressed(failure, pressed)) => {
                    match pasted.retry(failure) {
                        Retry::Took => pasted.moved(pressed.stage()),
                        Retry::Press => pasted.press(pressed),
                        Retry::Unseen => {
                            eprintln!(
                                "priory daemon: prompt {} gets no second Enter: {UNSEEN}",
                                pasted.outbox
                            );
                            pasted.moved(Stage::Unseen);
                        }
                        Retry::Unread(error) => {
                            pasted.failed(format!("cannot read its input row: {error}"));
                        }
                    }
                }
                (Delivery::Idle, Stage::Entered) => {
                    // An empty input row means the first Enter took it, and its submit is late.
                    match runtime::holds_paste(&pasted.pane, &pasted.text) {
                        Ok(Some(false)) => pasted.moved(Stage::Again),
                        Ok(_) => pasted.press(Pressed::Again),
                        Err(error) => pasted.failed(format!("cannot read its input row: {error}")),
                    }
                }
                (Delivery::Idle, Stage::Again) => {
                    let settled = match runtime::holds_paste(&pasted.pane, &pasted.text) {
                        // A capture the silent tick did not get is read again on a later one.
                        Err(_) if runtime::silent_briefly() => false,
                        Ok(Some(true)) => {
                            let why = "two Enters left it pasted in the agent's input";
                            uncertain(db, &pasted, why)?;
                            true
                        }
                        Ok(Some(false)) => lost(db, factory, &pasted)?,
                        _ => {
                            let why = "no UserPromptSubmit confirmed it after two Enters";
                            uncertain(db, &pasted, why)?;
                            true
                        }
                    };
                    if settled {
                        continue;
                    }
                }
                (Delivery::Idle, Stage::Unseen) => {
                    uncertain(db, &pasted, UNSEEN)?;
                    continue;
                }
            }
            kept.push(pasted);
        }
        self.pasted = kept;
        Ok(())
    }
}

const ENDED: &str = "its run ended before it was submitted";
const UNSEEN: &str =
    "its Enter's press timed out, and the pane shows no input row to tell whether it took";

/// Marks the prompt `uncertain`, as no submit came, and queues its copy when its input row reads
/// empty. A prompt of an irreversible step goes to the desk instead, as a person must judge it.
/// Returns false, and decides nothing, when a silent tick could not read the input row.
fn lost(db: &Connection, factory: &Factory, pasted: &Pasted) -> rusqlite::Result<bool> {
    let empty = runtime::input_empty(&pasted.pane);
    if empty.is_err() && runtime::silent_briefly() {
        return Ok(false);
    }
    if empty != Ok(Some(true)) {
        let why = "its input row holds other text and no UserPromptSubmit came";
        return uncertain(db, pasted, why).map(|()| true);
    }
    if irreversible(db, factory, pasted.outbox)? {
        let why = "its input row reads empty, and its step is irreversible";
        return uncertain(db, pasted, why).map(|()| true);
    }
    let why = "its input row reads empty and no UserPromptSubmit confirmed it";
    match state::resend(db, pasted.outbox)? {
        Some(copy) => eprintln!(
            "priory daemon: prompt {} is uncertain: {why}; queued it again as prompt {copy}",
            pasted.outbox
        ),
        None => eprintln!(
            "priory daemon: prompt {} is uncertain: {why}",
            pasted.outbox
        ),
    }
    Ok(true)
}

/// Marks the prompt `uncertain` as its run ended before a submit, and queues a copy of a person's
/// say for its active task's next run, unless the step it was typed at is irreversible. The desk
/// shows the say until it or its copy is confirmed.
fn ended(db: &Connection, factory: &Factory, pasted: &Pasted) -> rusqlite::Result<()> {
    let said: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM says JOIN outbox ON outbox.id = says.outbox
           JOIN tasks ON tasks.id = outbox.task
           WHERE says.outbox = ?1 AND tasks.state NOT IN ('done', 'failed', 'dropped'))",
        [pasted.outbox],
        |row| row.get(0),
    )?;
    if said
        && !irreversible(db, factory, pasted.outbox)?
        && let Some(copy) = state::resend(db, pasted.outbox)?
    {
        eprintln!(
            "priory daemon: prompt {} is uncertain: {ENDED}; queued it again as prompt {copy}",
            pasted.outbox
        );
        return Ok(());
    }
    uncertain(db, pasted, ENDED)
}

/// Why a prompt is `uncertain` once tmux's silence outlasted `runtime::silence_limit`.
fn silent() -> String {
    format!(
        "tmux gave no answer for {}s while it waited to be submitted",
        runtime::silence_limit().as_secs()
    )
}

/// Whether the prompt `outbox` was typed at a step with an irreversible effect. A next step that
/// carries the prompt on does not change that.
fn irreversible(db: &Connection, factory: &Factory, outbox: i64) -> rusqlite::Result<bool> {
    let step: Option<(String, String)> = db
        .query_row(
            "SELECT tasks.workflow, typed.step FROM outbox_typed AS typed
             JOIN outbox ON outbox.id = typed.outbox JOIN tasks ON tasks.id = outbox.task
             WHERE typed.outbox = ?1",
            [outbox],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(step.is_some_and(|(workflow, step)| {
        factory
            .workflows
            .get(&workflow)
            .and_then(|flow| flow.value.step(&step))
            .is_some_and(|at| at.effect == Effect::Irreversible)
    }))
}

/// Marks the prompt `uncertain` and logs `why`, when it was still `attempted`.
fn uncertain(db: &Connection, pasted: &Pasted, why: &str) -> rusqlite::Result<()> {
    if state::unconfirmed(db, pasted.outbox)? {
        eprintln!(
            "priory daemon: prompt {} is uncertain: {why}",
            pasted.outbox
        );
    }
    Ok(())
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
        for pasted in &mut entering.pasted {
            pasted.at = priory_runtime::clock::stopwatch() - UNCONFIRMED;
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
        entering.tick(&db, &Factory::default()).unwrap();

        assert!(entering.due().is_some(), "a failed Enter keeps the prompt");
        assert_eq!(state(&db, 1), "attempted");

        end_run(&db);
        due(&mut entering);
        entering.tick(&db, &Factory::default()).unwrap();

        assert_eq!(state(&db, 1), "uncertain");
        assert!(entering.due().is_none());
    }

    #[test]
    fn a_persons_say_whose_run_ends_before_its_submit_gets_a_copy_for_the_next_run() {
        let (db, mut entering) = pasted_into_a_gone_session("A person says: push.", false);
        db.execute_batch(
            "INSERT INTO says (outbox, said) VALUES (1, 'A person says: push.');
             INSERT INTO outbox_typed (outbox, step) VALUES (1, 'implement');",
        )
        .unwrap();

        end_run(&db);
        due(&mut entering);
        entering.tick(&db, &Factory::default()).unwrap();

        assert_eq!(state(&db, 1), "uncertain");
        let copy: (String, String) = db
            .query_row(
                "SELECT outbox.state, says.said FROM outbox_resent
                 JOIN outbox ON outbox.id = outbox_resent.copy JOIN says ON says.outbox = outbox.id
                 WHERE outbox_resent.outbox = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            copy,
            ("queued".to_owned(), "A person says: push.".to_owned())
        );
    }

    #[test]
    fn a_say_that_resumes_queues_no_second_copy_of_words_typed_and_not_submitted() {
        let (mut db, mut entering) = pasted_into_a_gone_session("A person says: rebase.", false);
        db.execute_batch(
            "INSERT INTO says (outbox, said) VALUES (1, 'A person says: rebase.');
             INSERT INTO outbox_typed (outbox, step) VALUES (1, 'implement');
             UPDATE tasks SET state = 'blocked', reason = 'run 1 exited';",
        )
        .unwrap();
        let factory = Factory::default();
        let trace = crate::trace::Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let rebase: crate::tools::Act =
            serde_json::from_str(r#"{"act": "say", "task": 1, "text": "rebase.", "resume": true}"#)
                .unwrap();
        let copies = |db: &Connection| -> i64 {
            db.query_row(
                "SELECT count(*) FROM outbox WHERE state IN ('queued', 'attempted')
                   AND instr(text, 'rebase.') > 0",
                [],
                |row| row.get(0),
            )
            .unwrap()
        };

        // Pressed while the cut run's end is unread, and again once its copy waits.
        let typed = crate::tools::act(&mut db, &rebase, &trace).unwrap().0;
        assert!(typed.unwrap().contains("already has this say queued"));
        db.execute("UPDATE tasks SET state = 'blocked'", [])
            .unwrap();
        end_run(&db);
        due(&mut entering);
        entering.tick(&db, &factory).unwrap();
        let copied = crate::tools::act(&mut db, &rebase, &trace).unwrap().0;

        assert!(copied.unwrap().contains("already has this say queued"));
        assert_eq!(copies(&db), 1, "only the copy carries the words");
    }

    #[test]
    fn a_compact_whose_enter_fails_turns_uncertain_once_its_run_ends() {
        let (db, mut entering) = pasted_into_a_gone_session("/compact the plan", true);

        due(&mut entering);
        entering.tick(&db, &Factory::default()).unwrap();

        assert!(
            entering.due().is_some(),
            "a failed Enter keeps the /compact"
        );
        assert_eq!(state(&db, 1), "attempted");

        end_run(&db);
        due(&mut entering);
        entering.tick(&db, &Factory::default()).unwrap();

        assert_eq!(state(&db, 1), "uncertain");
        assert!(entering.due().is_none());
    }

    #[test]
    fn a_prompt_whose_enter_tmux_keeps_refusing_turns_uncertain_after_a_minute() {
        let (db, mut entering) = pasted_into_a_gone_session("A person says: push.", false);
        due(&mut entering);
        entering.tick(&db, &Factory::default()).unwrap();
        due(&mut entering);
        entering.tick(&db, &Factory::default()).unwrap();
        assert_eq!(state(&db, 1), "attempted");

        for pasted in &mut entering.pasted {
            if let Some(failing) = &mut pasted.failing {
                failing.since = priory_runtime::clock::stopwatch() - FAILING;
            }
        }
        due(&mut entering);
        entering.tick(&db, &Factory::default()).unwrap();

        assert_eq!(state(&db, 1), "uncertain");
        assert!(entering.due().is_none());
    }

    /// Moves every entry `by` into the past, its failure clock included.
    fn age(entering: &mut Entering, by: Duration) {
        for pasted in &mut entering.pasted {
            pasted.at = priory_runtime::clock::stopwatch() - by;
            if let Some(failing) = &mut pasted.failing {
                failing.since -= by;
            }
        }
    }

    #[test]
    fn a_held_keyboard_after_one_refused_enter_does_not_run_out_its_minute() {
        let (db, mut entering) = pasted_into_a_gone_session("A person says: push.", false);
        due(&mut entering);
        entering.tick(&db, &Factory::default()).unwrap();
        db.execute_batch(
            "INSERT INTO keyboard_grants (run, hash, label, started, ends)
             VALUES (1, 'h', 'l', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
               strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '+10 minutes'))",
        )
        .unwrap();
        age(&mut entering, Duration::from_secs(70));
        entering.tick(&db, &Factory::default()).unwrap();
        assert_eq!(state(&db, 1), "attempted", "while held");

        db.execute_batch("UPDATE keyboard_grants SET ended = ends")
            .unwrap();
        due(&mut entering);
        entering.tick(&db, &Factory::default()).unwrap();

        assert_eq!(state(&db, 1), "attempted");
    }

    #[test]
    fn a_turn_of_its_own_after_one_refused_enter_does_not_run_out_its_minute() {
        let (db, mut entering) = pasted_into_a_gone_session("A person says: push.", false);
        due(&mut entering);
        entering.tick(&db, &Factory::default()).unwrap();
        db.execute_batch("UPDATE runs SET turn = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')")
            .unwrap();
        age(&mut entering, Duration::from_secs(70));
        entering.tick(&db, &Factory::default()).unwrap();
        assert_eq!(state(&db, 1), "attempted", "in the turn");

        db.execute_batch("UPDATE runs SET turn = NULL").unwrap();
        due(&mut entering);
        entering.tick(&db, &Factory::default()).unwrap();

        assert_eq!(state(&db, 1), "attempted");
    }

    #[test]
    fn a_press_that_goes_through_starts_the_next_failures_minute_over() {
        let (db, mut entering) = pasted_into_a_gone_session("A person says: push.", false);
        due(&mut entering);
        entering.tick(&db, &Factory::default()).unwrap();
        entering.pasted[0].pressed(Ok(()), Pressed::Entered);
        age(&mut entering, Duration::from_secs(70));

        entering.tick(&db, &Factory::default()).unwrap();

        assert_eq!(state(&db, 1), "attempted");
        assert!(entering.due().is_some());
    }
}
