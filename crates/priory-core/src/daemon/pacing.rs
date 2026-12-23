use super::*;

/// When a socket line lets the loop's next full pass start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pass {
    /// A person's line, or one that ended a run and so freed room: the pass starts at once.
    Now,
    /// Any other line: the pass waits until `EVERY` after the last one began.
    Paced,
}

/// The wait between two full passes of the loop. After a line, the next pass starts `EVERY` after
/// the last one began, or at once when that is past, so a long pass adds no wait. After a locked
/// state file, the next pass tries again at that time too, even with messages left in the log.
pub(super) struct Pace {
    began: Instant,
    lined: bool,
    now: bool,
    locked: bool,
}

impl Pace {
    /// The wait after the pass that began at `began`.
    pub(super) fn after(began: Instant) -> Pace {
        Pace {
            began,
            lined: false,
            now: false,
            locked: false,
        }
    }

    /// The wait after the pass that began at `began` and met a locked state file.
    pub(super) fn after_lock(began: Instant) -> Pace {
        let mut pace = Pace::after(began);
        pace.lock();
        pace
    }

    /// Notes a line the loop could not apply, since the state file was locked.
    pub(super) fn lock(&mut self) {
        self.lined = true;
        self.locked = true;
    }

    /// Notes a line the loop applied while it waited.
    pub(super) fn line(&mut self, pass: Pass) {
        self.lined = true;
        self.now |= pass == Pass::Now;
    }

    /// How long to wait for the next line at `at`, or None when the next pass starts now. `behind`
    /// says the log has messages left, and `enter` when a pasted prompt's Enter is due.
    pub(super) fn wait(
        &self,
        at: Instant,
        behind: bool,
        enter: Option<Duration>,
    ) -> Option<Duration> {
        let enter = enter.map_or(EVERY, |due| due.min(EVERY));
        if !self.lined {
            return Some(if behind { Duration::ZERO } else { enter });
        }
        if self.now || (behind && !self.locked) {
            return None;
        }
        let left = (self.began + EVERY)
            .saturating_duration_since(at)
            .min(enter);
        (!left.is_zero()).then_some(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASS: Duration = Duration::from_millis(230);

    /// Runs the loop on a fake clock for `seconds`, with a pass of `PASS` and a line every `gap`,
    /// each line `pass`. Returns how many full passes began.
    fn passes(seconds: u64, gap: Duration, pass: Pass) -> usize {
        let start = Instant::now();
        let end = start + Duration::from_secs(seconds);
        let mut lines = std::iter::successors(Some(start), |at| Some(*at + gap)).peekable();
        let (mut clock, mut passes) = (start, 0);
        while clock < end {
            passes += 1;
            let mut pace = Pace::after(clock);
            clock += PASS;
            while let Some(wait) = pace.wait(clock, false, None) {
                let line = *lines.peek().unwrap();
                if line > clock + wait {
                    clock += wait;
                    break;
                }
                lines.next();
                clock = clock.max(line);
                pace.line(pass);
            }
        }
        passes
    }

    #[test]
    fn fifty_lines_in_a_second_start_at_most_two_passes() {
        assert!(passes(1, Duration::from_millis(20), Pass::Paced) <= 2);
        // Without the pace, each line started a pass.
        assert!(passes(1, Duration::from_millis(20), Pass::Now) >= 4);
    }

    /// How `apply` paces the next pass after each of `texts`, sent by this process.
    fn paced(db: &mut Connection, texts: &[&str]) -> Vec<Pass> {
        let factory = Factory::default();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let (searching, _searches) = std::sync::mpsc::channel();
        let mut adds = Adds::default();
        let mut paced = Vec::new();
        for text in texts {
            let (applied, reply) = std::sync::mpsc::channel();
            let line = Line {
                text: (*text).to_owned(),
                peer: Peer::Process(std::process::id()),
                applied,
            };
            let pass = apply(
                db,
                line,
                &trace,
                None,
                Default::default(),
                &searching,
                &mut adds,
                &mut VecDeque::new(),
            );
            paced.push(pass.unwrap());
            assert!(
                reply.try_recv().is_ok(),
                "{text} got no reply before the pass"
            );
        }
        paced
    }

    #[test]
    fn a_persons_answer_starts_the_pass_at_once_and_a_runs_version_waits() {
        let mut db = state::memory();
        db.execute_batch(
            "INSERT INTO asks (id, kind, name, question, options)
             VALUES (1, 'outside', 'o', 'q', '[\"yes\"]')",
        )
        .unwrap();

        let passes = paced(
            &mut db,
            &[
                r#"{"version":true}"#,
                r#"{"ask":1,"text":"yes","revision":1,"by":"serve"}"#,
            ],
        );

        assert_eq!(passes, [Pass::Paced, Pass::Now]);
    }

    #[test]
    fn a_line_that_cannot_wait_starts_the_pass_at_once() {
        let began = Instant::now();
        let mut pace = Pace::after(began);
        pace.line(Pass::Paced);
        assert!(pace.wait(began + PASS, false, None).is_some());

        pace.line(Pass::Now);

        assert_eq!(pace.wait(began + PASS, false, None), None);
    }

    #[test]
    fn a_due_enter_cuts_the_wait_after_a_line() {
        let began = Instant::now();
        let mut pace = Pace::after(began);
        pace.line(Pass::Paced);
        let enter = Duration::from_millis(50);

        assert_eq!(pace.wait(began + PASS, false, Some(enter)), Some(enter));
        assert_eq!(pace.wait(began + PASS, false, Some(Duration::ZERO)), None);
    }

    #[test]
    fn a_pass_longer_than_a_second_starts_the_next_at_its_first_line() {
        let began = Instant::now();
        let mut pace = Pace::after(began);
        let end = began + Duration::from_secs(2);
        assert_eq!(pace.wait(end, false, None), Some(EVERY));

        pace.line(Pass::Paced);

        assert_eq!(pace.wait(end, false, None), None);
    }

    #[test]
    fn a_pass_that_met_a_lock_tries_again_a_second_after_it_began_even_behind() {
        let began = Instant::now();
        let pace = Pace::after_lock(began);

        assert_eq!(pace.wait(began + PASS, true, None), Some(EVERY - PASS));
        assert_eq!(pace.wait(began + EVERY, true, None), None);
    }

    #[test]
    fn a_log_with_messages_left_waits_for_no_line() {
        let began = Instant::now();
        let mut pace = Pace::after(began);
        assert_eq!(pace.wait(began + PASS, true, None), Some(Duration::ZERO));

        pace.line(Pass::Paced);

        assert_eq!(pace.wait(began + PASS, true, None), None);
    }
}
