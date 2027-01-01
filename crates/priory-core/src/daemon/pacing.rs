use super::*;

/// When a socket line lets the loop's next full pass start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pass {
    /// A person's line, or one that ended a run and so freed room: the pass starts at once.
    Now,
    /// Any other line: the pass waits until `EVERY` after the last one began.
    Paced,
    /// The daemon's own line on a new message in the log: the pass starts `WOKEN` after the last
    /// one began, or at once when that is past, so a burst of messages makes few passes.
    Woken,
}

/// The least time between the starts of two passes that a new message in the log woke.
pub(super) const WOKEN: Duration = Duration::from_millis(100);

/// The wait between two full passes of the loop. After a line, the next pass starts `EVERY` after
/// the last one began, or at once when that is past, so a long pass adds no wait. After a locked
/// state file, the next pass tries again at that time too, even with messages left in the log.
pub(super) struct Pace {
    began: Instant,
    lined: bool,
    now: bool,
    woken: bool,
    locked: bool,
}

impl Pace {
    /// The wait after the pass that began at `began`.
    pub(super) fn after(began: Instant) -> Pace {
        Pace {
            began,
            lined: false,
            now: false,
            woken: false,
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

    /// Whether the wait applies lines: not after a lock, so the next pass applies them in their
    /// order, and a runner that is behind holds them.
    pub(super) fn takes_lines(&self) -> bool {
        !self.locked
    }

    /// Notes a line the loop applied while it waited.
    pub(super) fn line(&mut self, pass: Pass) {
        self.lined = true;
        self.now |= pass == Pass::Now;
        self.woken |= pass == Pass::Woken;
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
        let pace = match self.woken && !self.locked {
            true => WOKEN,
            false => EVERY,
        };
        let left = (self.began + pace).saturating_duration_since(at).min(enter);
        (!left.is_zero()).then_some(left)
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support;
    use super::*;

    const PASS: Duration = Duration::from_millis(230);

    /// Runs the loop on a fake clock for `seconds`, with a pass of `PASS` and a line every `gap`,
    /// each line `pass`. Returns how many full passes began.
    fn passes(seconds: u64, gap: Duration, pass: Pass) -> usize {
        passes_of(seconds, gap, pass, PASS)
    }

    /// As `passes`, with passes that each take `took`.
    fn passes_of(seconds: u64, gap: Duration, pass: Pass, took: Duration) -> usize {
        let start = priory_runtime::clock::stopwatch();
        let end = start + Duration::from_secs(seconds);
        let mut lines = std::iter::successors(Some(start), |at| Some(*at + gap)).peekable();
        let (mut clock, mut passes) = (start, 0);
        while clock < end {
            passes += 1;
            let mut pace = Pace::after(clock);
            clock += took;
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

    #[test]
    fn a_thousand_new_messages_in_a_second_start_at_most_eleven_passes() {
        let quick = Duration::from_millis(2);
        let woken = passes_of(1, Duration::from_millis(1), Pass::Woken, quick);
        assert!(woken <= 11, "{woken} passes");
        // Without the least gap, each message started a pass.
        assert!(passes_of(1, Duration::from_millis(1), Pass::Now, quick) >= 300);
    }

    #[test]
    fn a_new_message_starts_the_pass_long_before_the_regular_pace() {
        let began = priory_runtime::clock::stopwatch();
        let mut pace = Pace::after(began);
        pace.line(Pass::Woken);

        assert_eq!(pace.wait(began + PASS, false, None), None);
        assert_eq!(
            pace.wait(began + Duration::from_millis(40), false, None),
            Some(WOKEN - Duration::from_millis(40))
        );
    }

    /// How `apply` paces the next pass after each of `texts`, sent by this process.
    fn paced(db: &mut Connection, texts: &[&str]) -> Vec<Pass> {
        paced_in(&Factory::default(), db, texts)
    }

    /// As `paced`, in `factory`.
    fn paced_in(factory: &Factory, db: &mut Connection, texts: &[&str]) -> Vec<Pass> {
        let trace = Trace {
            factory,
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
                r#"{"session":"s","event":"UserPromptSubmit"}"#,
                r#"{"ask":1,"text":"yes","revision":1,"by":"serve"}"#,
            ],
        );

        assert_eq!(passes, [Pass::Paced, Pass::Paced, Pass::Now]);
    }

    #[test]
    fn a_persons_answer_through_the_outside_tools_starts_the_pass_at_once() {
        let mut db = state::memory();
        db.execute_batch(
            "INSERT INTO asks (id, kind, name, question, options)
             VALUES (1, 'outside', 'o', 'q', '[\"yes\"]')",
        )
        .unwrap();

        let passes = paced(
            &mut db,
            &[
                r#"{"outside":{"tool":"answer","session":"mine","arguments":{"ask":"o","answer":"yes","revision":1}}}"#,
            ],
        );

        let answer: Option<String> = db
            .query_row("SELECT answer FROM asks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(answer.as_deref(), Some("yes"));
        assert_eq!(passes, [Pass::Now]);
    }

    #[test]
    fn a_stop_that_ends_its_run_starts_the_pass_at_once_with_keep_and_without() {
        let dir = std::env::temp_dir().join(format!("priory-pace-stop-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("workflows")).unwrap();
        std::fs::create_dir_all(dir.join("agents")).unwrap();
        std::fs::write(dir.join("factory.toml"), "name = \"t\"\n").unwrap();
        std::fs::write(dir.join("agents/claude.toml"), "harness = \"claude\"\n").unwrap();
        std::fs::write(dir.join("workflows/w.toml"), test_support::workflow(&["a"])).unwrap();
        let mut ended = Vec::new();
        for keep in [false, true] {
            let mut factory = priory_factory::rules::validated(&dir).unwrap();
            factory.workflows.get_mut("w").unwrap().value.steps[0].keep = keep;
            let mut db = state::memory();
            // The run asked, so its Stop ends it to wait for the answer.
            db.execute_batch(
                "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
                   VALUES (1, 'cli:a', 'w', 'a', 'running', 'cli', 'a');
                 INSERT INTO runs (id, task, step, agent, tmux, session)
                   VALUES (1, 1, 'a', 'claude', 'priory-pace-none', 's');
                 INSERT INTO asks (id, task, run, kind, question, options)
                   VALUES (1, 1, 1, 'agent', 'q', '[]');",
            )
            .unwrap();

            let passes = paced_in(&factory, &mut db, &[r#"{"session":"s","event":"Stop"}"#]);

            let live: i64 = db
                .query_row("SELECT count(*) FROM runs WHERE ended IS NULL", [], |row| {
                    row.get(0)
                })
                .unwrap();
            ended.push((keep, live, passes));
        }
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(
            ended,
            [(false, 0, vec![Pass::Now]), (true, 0, vec![Pass::Now])]
        );
    }

    #[test]
    fn a_line_that_cannot_wait_starts_the_pass_at_once() {
        let began = priory_runtime::clock::stopwatch();
        let mut pace = Pace::after(began);
        pace.line(Pass::Paced);
        assert!(pace.wait(began + PASS, false, None).is_some());

        pace.line(Pass::Now);

        assert_eq!(pace.wait(began + PASS, false, None), None);
    }

    #[test]
    fn a_due_enter_cuts_the_wait_after_a_line() {
        let began = priory_runtime::clock::stopwatch();
        let mut pace = Pace::after(began);
        pace.line(Pass::Paced);
        let enter = Duration::from_millis(50);

        assert_eq!(pace.wait(began + PASS, false, Some(enter)), Some(enter));
        assert_eq!(pace.wait(began + PASS, false, Some(Duration::ZERO)), None);
    }

    #[test]
    fn a_pass_longer_than_a_second_starts_the_next_at_its_first_line() {
        let began = priory_runtime::clock::stopwatch();
        let mut pace = Pace::after(began);
        let end = began + Duration::from_secs(2);
        assert_eq!(pace.wait(end, false, None), Some(EVERY));

        pace.line(Pass::Paced);

        assert_eq!(pace.wait(end, false, None), None);
    }

    #[test]
    fn a_pass_that_met_a_lock_tries_again_a_second_after_it_began_even_behind() {
        let began = priory_runtime::clock::stopwatch();
        let pace = Pace::after_lock(began);
        assert!(!pace.takes_lines());

        assert_eq!(pace.wait(began + PASS, true, None), Some(EVERY - PASS));
        assert_eq!(pace.wait(began + EVERY, true, None), None);
    }

    #[test]
    fn a_log_with_messages_left_waits_for_no_line() {
        let began = priory_runtime::clock::stopwatch();
        let mut pace = Pace::after(began);
        assert_eq!(pace.wait(began + PASS, true, None), Some(Duration::ZERO));

        pace.line(Pass::Paced);

        assert_eq!(pace.wait(began + PASS, true, None), None);
    }
}
