use super::*;

/// How many messages, and how long, one tick's drain takes before the loop does its other work.
pub(super) const DRAIN: usize = 100;

const DRAIN_FOR: Duration = Duration::from_secs(1);

/// Handles every message past `consumer`'s cursor.
pub(super) fn drain(
    bus: &dyn Log,
    consumer: &str,
    db: &mut Connection,
    trace: &Trace,
    counter: Option<&embed::Counter>,
) -> Result<(), Error> {
    while !drain_some(bus, consumer, db, trace, counter, false, &mut |_| Ok(()))? {}
    Ok(())
}

/// Handles the oldest messages past `consumer`'s cursor, up to the bounds of one tick, and returns
/// whether none is left. With `probe`, times the first read as the tick's probe of the log.
/// `between` runs before each message.
pub(super) fn drain_some(
    bus: &dyn Log,
    consumer: &str,
    db: &mut Connection,
    trace: &Trace,
    counter: Option<&embed::Counter>,
    probe: bool,
    between: &mut dyn FnMut(&mut Connection) -> Result<(), Error>,
) -> Result<bool, Error> {
    let mut handled = ticks::part("drain").counting("messages");
    some(bus, consumer, probe, &mut |delivery| {
        {
            let _part = ticks::part("people");
            between(db)?;
        }
        handled.add();
        // A read handed again after a crash: the model's triage and the route ran already.
        if state::drained(db, consumer, &delivery.message)? {
            return Ok(());
        }
        let mut message = runners::clocked(delivery.message.clone(), delivery.logged);
        {
            let _part = ticks::part("triage");
            crate::decision::triage(db, trace, &mut message)?;
        }
        let ended = state::handle_drained(db, consumer, &message, trace, counter)?;
        ended
            .into_iter()
            .flatten()
            .for_each(|tmux| runtime::kill(&tmux));
        Ok(())
    })
}

/// Hands `handle` each message past `consumer`'s cursor, until none is left (`true`) or a bound of
/// one tick's drain is reached, and acknowledges the last message handled of each read, in one
/// call on the log. A crash before that hands the read again, which the state's ledger of what was
/// drained keeps a no-op. A failed `handle` acknowledges what came before it when the log answers.
pub(super) fn some(
    bus: &dyn Log,
    consumer: &str,
    probe: bool,
    handle: &mut dyn FnMut(&log::Delivery) -> Result<(), Error>,
) -> Result<bool, Error> {
    let mut probe = probe.then(priory_runtime::clock::stopwatch);
    let mut handled = 0;
    // The clock starts after the first read, so a slow log leaves a pass its time.
    let mut started = None;
    loop {
        let deliveries = read(bus, consumer, &mut probe)?;
        let started = *started.get_or_insert_with(priory_runtime::clock::stopwatch);
        if deliveries.is_empty() {
            return Ok(true);
        }
        let mut last = None;
        let mut bounded = false;
        for delivery in deliveries {
            if let Err(error) = handle(&delivery) {
                if let Some(last) = &last {
                    let _ = bus.ack(consumer, last);
                }
                return Err(error);
            }
            handled += 1;
            // A part costs little to handle, so the bounds wait for the next other message: a pass
            // that stopped amid the parts would read the rest again on a slow link.
            let part = delivery.message.kind == intake::PICTURE_SENT;
            last = Some(delivery);
            if !part && (handled >= DRAIN || started.elapsed() >= DRAIN_FOR) {
                bounded = true;
                break;
            }
        }
        if let Some(last) = &last {
            bus.ack(consumer, last)?;
        }
        if bounded || handled >= DRAIN || started.elapsed() >= DRAIN_FOR {
            return Ok(false);
        }
    }
}

/// Reads up to `DRAIN` messages past `consumer`'s cursor, timing the read as the log's probe when
/// `probe` holds when it started, and then clearing it.
fn read(
    bus: &dyn Log,
    consumer: &str,
    probe: &mut Option<Instant>,
) -> Result<Vec<log::Delivery>, Error> {
    let read = bus.read(consumer, OUTPUT, DRAIN);
    if let Some(started) = probe.take() {
        metrics::probed(
            started.elapsed(),
            read.as_ref().map(|_| ()).map_err(|error| &**error),
        );
    }
    read
}

/// Samples the log's backlog for the metrics once a try on the log reached it, and forgets the
/// last one when it did not.
pub(super) fn metered(bus: &dyn Log, tried: Result<(), &Error>) {
    match tried {
        Ok(()) => metrics::sample_backlog(bus),
        Err(_) => metrics::unreached(),
    }
}

#[cfg(test)]
mod redelivered;

#[cfg(test)]
mod tests {
    use super::super::test_support::{backlog, workflow};
    use super::*;
    use std::fs;

    #[test]
    fn a_tick_handles_100_messages_at_most_and_the_next_ones_go_on_in_order() {
        let bus = backlog("bounded-drain", 250);
        let mut seen = Vec::new();

        let mut passes = vec![0];
        loop {
            let caught_up = some(&bus, "c", false, &mut |delivery| {
                seen.push(delivery.message.data["at"].as_u64().unwrap());
                Ok(())
            });
            passes.push(seen.len());
            if caught_up.unwrap() {
                break;
            }
        }

        // A slow disk may end a pass sooner, so only the most is certain.
        assert!(
            passes.windows(2).all(|pass| pass[1] - pass[0] <= 100),
            "{passes:?}"
        );
        assert!(seen.into_iter().eq(0..250));
    }

    /// A log whose every read takes as long as a tick's whole time.
    struct Slow(herdr_bus::Bus);

    impl Log for Slow {
        fn declare(&self, output: &herdr_bus::Output) -> log::Result<()> {
            Log::declare(&self.0, output)
        }
        fn publish(
            &self,
            output: &str,
            message: &herdr_bus::Message,
        ) -> log::Result<herdr_bus::Seq> {
            Log::publish(&self.0, output, message)
        }
        fn message(&self, seq: herdr_bus::Seq) -> log::Result<herdr_bus::Stored> {
            Log::message(&self.0, seq)
        }
        fn messages(
            &self,
            output: &str,
            before: Option<herdr_bus::Seq>,
            limit: usize,
        ) -> log::Result<Vec<herdr_bus::Stored>> {
            Log::messages(&self.0, output, before, limit)
        }
        fn read(
            &self,
            consumer: &str,
            output: &str,
            limit: usize,
        ) -> log::Result<Vec<log::Delivery>> {
            std::thread::sleep(DRAIN_FOR);
            Log::read(&self.0, consumer, output, limit)
        }
        fn ack(&self, consumer: &str, delivery: &log::Delivery) -> log::Result<()> {
            Log::ack(&self.0, consumer, delivery)
        }
        fn backlog(&self, output: &str) -> log::Result<Vec<(String, u64)>> {
            Log::backlog(&self.0, output)
        }
    }

    #[test]
    fn a_tick_whose_read_took_its_whole_time_still_handles_what_it_read() {
        let bus = Slow(backlog("slow-read", 3));
        let mut handled = 0;

        let drained = some(&bus, "c", false, &mut |_| {
            handled += 1;
            Ok(())
        });

        drained.unwrap();
        assert_eq!(handled, 3);
    }

    #[test]
    fn a_persons_writes_apply_in_order_between_two_messages_of_the_drain_and_the_other_lines_keep_theirs()
     {
        let dir = std::env::temp_dir().join(format!("priory-between-{}", std::process::id()));
        fs::create_dir_all(dir.join("workflows")).unwrap();
        fs::write(dir.join("factory.toml"), "name = \"t\"\n").unwrap();
        fs::write(dir.join("workflows/w.toml"), workflow(&["a"])).unwrap();
        let factory = priory_factory::rules::validated(&dir).unwrap();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let mut db = state::memory();
        db.execute_batch(
            "INSERT INTO asks (id, kind, name, question, options)
             VALUES (1, 'outside', 'o', 'q', '[\"yes\"]')",
        )
        .unwrap();
        let bus = backlog("between", 3);
        let (sender, socket) = std::sync::mpsc::channel();
        let (applied, reply) = std::sync::mpsc::channel();
        let send = |text: &str| {
            let applied = applied.clone();
            let text = text.to_owned();
            sender
                .send(Line {
                    text,
                    peer: Peer::Process(std::process::id()),
                    applied,
                })
                .unwrap();
        };
        let mut lines = Lines {
            socket: &socket,
            waiting: VecDeque::new(),
            again: None,
        };
        let mut passes = 0;

        let drained = drain_some(&bus, "c", &mut db, &trace, None, false, &mut |db| {
            passes += 1;
            if passes == 2 {
                send(r#"{"version":true}"#);
                send(r#"{"act":"cancel","task":7}"#);
                send(r#"{"ask":1,"text":"yes","revision":1,"by":"serve"}"#);
                send(r#"{"dismiss":1,"revision":1}"#);
                send(r#"{"keyboard":{"run":1,"label":"l","hash":"h"}}"#);
                send(r#"{"read":9}"#);
            }
            lines.people(db, &trace)?;
            if passes == 2 {
                let cancelled = reply.try_recv().expect("the cancel waited for the drain");
                assert!(
                    cancelled.contains("Err") && cancelled.contains('7'),
                    "{cancelled}"
                );
                let replied = reply.try_recv().expect("the answer waited for the drain");
                assert_eq!(replied, r#"{"Ok":"ask o answered"}"#);
                assert!(reply.try_recv().unwrap().contains("Err"));
                let read = reply.try_recv().expect("the read waited for the drain");
                assert_eq!(read, r#"{"Err":"9 is not a report"}"#);
                assert!(
                    reply.try_recv().is_err(),
                    "the keyboard line waits for the tick"
                );
            }
            Ok(())
        });

        assert!(drained.unwrap());
        assert_eq!(passes, 3);
        let waiting: Vec<_> = lines.waiting.iter().map(|line| &line.text).collect();
        assert_eq!(
            waiting,
            [
                r#"{"version":true}"#,
                r#"{"keyboard":{"run":1,"label":"l","hash":"h"}}"#
            ]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// A log that counts its reads and acknowledgements, and refuses each acknowledgement while
    /// `cut` holds, as one whose link went down after the read.
    pub(super) struct Counted {
        pub(super) bus: herdr_bus::Bus,
        pub(super) reads: std::cell::Cell<usize>,
        pub(super) acks: std::cell::Cell<usize>,
        pub(super) cut: std::cell::Cell<bool>,
    }

    impl Counted {
        pub(super) fn new(bus: herdr_bus::Bus) -> Counted {
            Counted {
                bus,
                reads: Default::default(),
                acks: Default::default(),
                cut: Default::default(),
            }
        }
    }

    impl Log for Counted {
        fn declare(&self, output: &herdr_bus::Output) -> log::Result<()> {
            Log::declare(&self.bus, output)
        }
        fn publish(
            &self,
            output: &str,
            message: &herdr_bus::Message,
        ) -> log::Result<herdr_bus::Seq> {
            Log::publish(&self.bus, output, message)
        }
        fn message(&self, seq: herdr_bus::Seq) -> log::Result<herdr_bus::Stored> {
            Log::message(&self.bus, seq)
        }
        fn messages(
            &self,
            output: &str,
            before: Option<herdr_bus::Seq>,
            limit: usize,
        ) -> log::Result<Vec<herdr_bus::Stored>> {
            Log::messages(&self.bus, output, before, limit)
        }
        fn read(
            &self,
            consumer: &str,
            output: &str,
            limit: usize,
        ) -> log::Result<Vec<log::Delivery>> {
            self.reads.set(self.reads.get() + 1);
            Log::read(&self.bus, consumer, output, limit)
        }
        fn ack(&self, consumer: &str, delivery: &log::Delivery) -> log::Result<()> {
            if self.cut.get() {
                return Err(Box::new(log::Unreachable("cut".to_owned())));
            }
            self.acks.set(self.acks.get() + 1);
            Log::ack(&self.bus, consumer, delivery)
        }
        fn backlog(&self, output: &str) -> log::Result<Vec<(String, u64)>> {
            Log::backlog(&self.bus, output)
        }
    }

    #[test]
    fn a_read_of_100_messages_costs_one_read_and_one_acknowledgement() {
        let bus = Counted::new(backlog("one-ack", 100));

        let caught_up = some(&bus, "c", false, &mut |_| Ok(())).unwrap();

        assert!(
            !caught_up,
            "a read of `DRAIN` messages leaves the next pass to look again"
        );
        assert_eq!((bus.reads.get(), bus.acks.get()), (1, 1));
        assert!(Log::read(&bus.bus, "c", OUTPUT, 10).unwrap().is_empty());
    }

    #[test]
    fn a_failed_message_acknowledges_the_ones_before_it_and_the_next_pass_starts_at_it() {
        let bus = Counted::new(backlog("failed-ack", 5));
        let at = |delivery: &log::Delivery| delivery.message.data["at"].as_u64().unwrap();

        let failed = some(&bus, "c", false, &mut |delivery| match at(delivery) {
            2 => Err("no".into()),
            _ => Ok(()),
        });

        assert!(failed.is_err());
        assert_eq!(bus.acks.get(), 1);
        let left = Log::read(&bus.bus, "c", OUTPUT, 10).unwrap();
        assert_eq!(left.iter().map(at).collect::<Vec<_>>(), [2, 3, 4]);
    }

    #[test]
    fn a_pictures_parts_are_acknowledged_with_the_rest_of_their_read() {
        let bus = Counted::new(backlog("parts-acked", 1));
        let part = |at: usize| {
            herdr_bus::Message::new(intake::PICTURE_SENT, serde_json::json!({ "at": at }))
        };
        for at in 1..=150 {
            Log::publish(&bus, OUTPUT, &part(at)).unwrap();
        }
        let say = herdr_bus::Message::new("t.event", serde_json::json!({ "at": 151 }));
        Log::publish(&bus, OUTPUT, &say).unwrap();
        for at in 152..=154 {
            Log::publish(&bus, OUTPUT, &part(at)).unwrap();
        }
        let mut seen = Vec::new();

        while !some(&bus, "c", false, &mut |delivery| {
            seen.push(delivery.message.data["at"].as_u64().unwrap());
            Ok(())
        })
        .unwrap()
        {}

        assert!(seen.iter().copied().eq(0..=154), "each message once");
        assert!(
            bus.acks.get() <= 3,
            "{} acknowledgements for 155 messages",
            bus.acks.get()
        );
        let left = Log::read(&bus.bus, "c", OUTPUT, 10).unwrap();
        assert!(left.is_empty(), "the last parts were acknowledged too");
    }

    #[test]
    fn a_tick_past_its_time_stops_after_the_message_it_handles() {
        let bus = backlog("slow-drain", 3);
        let mut handled = 0;
        let mut slow = || {
            some(&bus, "c", false, &mut |_| {
                handled += 1;
                std::thread::sleep(DRAIN_FOR);
                Ok(())
            })
            .unwrap()
        };

        let first = slow();
        let second = slow();

        assert!(!first && !second);
        assert_eq!(handled, 2);
    }
}
