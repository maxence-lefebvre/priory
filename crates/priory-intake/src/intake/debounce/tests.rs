use super::*;
use crate::intake::{TASK_REQUESTED, id};
use crate::log::{Delivery, Result as LogResult};
use herdr_bus::{Output, Seq, Stored};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const TRIGGER: &str = "alarms";

fn at(minute: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + minute * 60).unwrap()
}

/// A log in memory that stamps each message with its own clock. Each handle is one process,
/// with an identity of its own, and counts the rows it read.
struct Memory {
    clock: Rc<Cell<Timestamp>>,
    messages: Rc<RefCell<Vec<Stored>>>,
    identity: String,
    read: Cell<usize>,
}

impl Memory {
    fn new() -> Memory {
        Memory {
            clock: Rc::new(Cell::new(at(0))),
            messages: Rc::default(),
            identity: Uuid::now_v7().to_string(),
            read: Cell::new(0),
        }
    }

    /// A handle on the same log for another process.
    fn beside(&self) -> Memory {
        Memory {
            clock: Rc::clone(&self.clock),
            messages: Rc::clone(&self.messages),
            identity: Uuid::now_v7().to_string(),
            read: Cell::new(0),
        }
    }

    /// The rows it read since the last call.
    fn reads(&self) -> usize {
        self.read.replace(0)
    }
}

impl Log for Memory {
    fn declare(&self, _output: &Output) -> LogResult<()> {
        Ok(())
    }

    fn publish(&self, output: &str, message: &Message) -> LogResult<Seq> {
        let mut messages = self.messages.borrow_mut();
        if let Some(stored) = messages
            .iter()
            .find(|stored| stored.message.id == message.id)
        {
            return Ok(stored.seq);
        }
        let seq = Seq(messages.len() as i64 + 1);
        messages.push(Stored {
            seq,
            output: output.to_owned(),
            published: self.clock.get(),
            message: message.clone(),
            request: None,
        });
        Ok(seq)
    }

    fn message(&self, seq: Seq) -> LogResult<Stored> {
        Ok(self.messages.borrow()[seq.0 as usize - 1].clone())
    }

    fn messages(&self, _output: &str, before: Option<Seq>, limit: usize) -> LogResult<Vec<Stored>> {
        let messages = self.messages.borrow();
        let page: Vec<Stored> = messages
            .iter()
            .rev()
            .filter(|stored| before.is_none_or(|before| stored.seq.0 < before.0))
            .take(limit)
            .cloned()
            .collect();
        self.read.set(self.read.get() + page.len());
        Ok(page)
    }

    fn identity(&self) -> Option<String> {
        Some(self.identity.clone())
    }

    fn read(&self, _consumer: &str, _output: &str, _limit: usize) -> LogResult<Vec<Delivery>> {
        unimplemented!()
    }

    fn ack(&self, _consumer: &str, _delivery: &Delivery) -> LogResult<()> {
        unimplemented!()
    }

    fn backlog(&self, _output: &str) -> LogResult<Vec<(String, u64)>> {
        unimplemented!()
    }
}

/// One intake on one log, its clocks set to the minute of each call.
struct Intake {
    log: Memory,
    trigger: Trigger,
    events: u32,
}

impl Intake {
    fn new(debounce: Value) -> Intake {
        let trigger = json!({ "source": "cloudwatch", "workflow": "triage", "debounce": debounce });
        Intake {
            log: Memory::new(),
            trigger: serde_json::from_value(trigger).unwrap(),
            events: 0,
        }
    }

    /// Another process on the same log, such as the server beside the intake.
    fn beside(&self) -> Intake {
        Intake {
            log: self.log.beside(),
            trigger: self.trigger.clone(),
            events: self.events + 1000,
        }
    }

    /// Publishes `count` messages of another kind, numbered from `from`.
    fn noise(&self, from: usize, count: usize) {
        for n in from..from + count {
            let message = Message::new("slack.message.posted", json!({ "n": n }))
                .id(id(&format!("noise-{n}")));
            self.log.publish(OUTPUT, &message).unwrap();
        }
    }

    fn edges(edges: &str) -> Intake {
        Intake::new(json!({ "edges": edges, "quiet": "10m", "max_wait": "1h" }))
    }

    fn debounce(&self) -> &Debounce {
        self.trigger.debounce.as_ref().unwrap()
    }

    /// A source event of `key`, numbered in order, and the request its `pre` script kept, titled
    /// by that number.
    fn next(&mut self, key: &str) -> (Message, Message) {
        self.events += 1;
        let n = self.events;
        let source = Message::new("cloudwatch.alarm.state_changed", json!({ "n": n }))
            .id(id(&format!("event-{n}")));
        let request = Message::new(
            TASK_REQUESTED,
            json!({ "key": key, "title": format!("e{n}") }),
        )
        .id(id(&format!("request-{n}")));
        (source, request)
    }

    fn arrive(&self, source: &Message, request: Message, minute: i64) {
        self.log.clock.set(at(minute));
        let debounce = self.debounce();
        arrive_at(
            &self.log,
            TRIGGER,
            debounce,
            source,
            request,
            at(minute),
            at(minute),
        )
        .unwrap();
    }

    fn event(&mut self, key: &str, minute: i64) -> Message {
        let (source, request) = self.next(key);
        self.arrive(&source, request, minute);
        source
    }

    fn tick(&self, minute: i64) {
        self.log.clock.set(at(minute));
        let triggers = [(TRIGGER, &self.trigger)];
        fire_at(&self.log, &triggers, at(minute), at(minute)).unwrap();
    }

    fn of(&self, kind: &str) -> Vec<Message> {
        let messages = self.log.messages.borrow();
        let of = messages.iter().filter(|stored| stored.message.kind == kind);
        of.map(|stored| stored.message.clone()).collect()
    }

    /// The edge, key, title and folded count of each task it started, in order.
    fn started(&self) -> Vec<(String, String, String, u64)> {
        let started = self.of(TASK_REQUESTED).into_iter().map(|request| {
            let text = |field: &str| request.data[field].as_str().unwrap_or_default().to_owned();
            let debounce = &request.data["debounce"];
            let edge = debounce["edge"].as_str().unwrap().to_owned();
            let folded = debounce["folded"].as_u64().unwrap_or(0);
            (edge, text("key"), text("title"), folded)
        });
        started.collect()
    }
}

fn start(edge: &str, key: &str, title: &str, folded: u64) -> (String, String, String, u64) {
    (edge.to_owned(), key.to_owned(), title.to_owned(), folded)
}

fn burst(edges: &str) -> Vec<(String, String, String, u64)> {
    let mut intake = Intake::edges(edges);
    for minute in 0..5 {
        intake.event("disk", minute);
        intake.tick(minute);
    }
    intake.tick(14);
    intake.tick(15);
    intake.started()
}

#[test]
fn a_burst_of_5_events_on_both_edges_starts_a_leading_and_a_trailing_task() {
    assert_eq!(
        burst("both"),
        [
            start("leading", "disk", "e1", 0),
            start("trailing", "disk", "e5", 4)
        ]
    );
}

#[test]
fn a_burst_on_the_leading_edge_starts_only_its_first_event() {
    assert_eq!(burst("leading"), [start("leading", "disk", "e1", 0)]);
}

#[test]
fn a_burst_on_the_trailing_edge_starts_one_task_once_quiet_counting_every_event() {
    assert_eq!(burst("trailing"), [start("trailing", "disk", "e5", 5)]);
}

#[test]
fn a_single_event_starts_one_task_on_any_edges() {
    for (edges, edge) in [
        ("both", "leading"),
        ("leading", "leading"),
        ("trailing", "trailing"),
    ] {
        let mut intake = Intake::edges(edges);
        intake.event("disk", 0);
        intake.tick(30);
        intake.tick(31);
        let started = intake.started();
        assert_eq!(started.len(), 1, "{edges}");
        assert_eq!(started[0].0, edge, "{edges}");
    }
}

#[test]
fn a_group_that_never_goes_quiet_starts_its_trailing_task_at_max_wait() {
    let mut intake = Intake::edges("both");
    for minute in (0..60).step_by(5) {
        intake.event("disk", minute);
        intake.tick(minute);
    }
    assert_eq!(intake.started(), [start("leading", "disk", "e1", 0)]);
    intake.tick(60);
    intake.event("disk", 61);
    assert_eq!(
        intake.started(),
        [
            start("leading", "disk", "e1", 0),
            start("trailing", "disk", "e12", 11),
            start("leading", "disk", "e13", 0),
        ]
    );
}

#[test]
fn different_keys_fold_into_different_groups() {
    let mut intake = Intake::edges("both");
    for (key, minute) in [("disk", 0), ("cpu", 1), ("disk", 2), ("cpu", 3), ("cpu", 4)] {
        intake.event(key, minute);
    }
    intake.tick(20);
    assert_eq!(
        intake.started(),
        [
            start("leading", "disk", "e1", 0),
            start("leading", "cpu", "e2", 0),
            start("trailing", "disk", "e3", 1),
            start("trailing", "cpu", "e5", 2),
        ]
    );
}

#[test]
fn an_event_after_a_quiet_close_starts_the_closed_groups_trailing_task_before_its_own() {
    let mut intake = Intake::edges("both");
    for minute in [0, 1, 12] {
        intake.event("disk", minute);
    }
    intake.tick(13);
    assert_eq!(
        intake.started(),
        [
            start("leading", "disk", "e1", 0),
            start("trailing", "disk", "e2", 1),
            start("leading", "disk", "e3", 0),
        ]
    );
}

#[test]
fn an_event_after_a_max_wait_close_starts_the_closed_groups_trailing_task_before_its_own() {
    let mut intake = Intake::edges("both");
    for minute in (0..=60).step_by(5) {
        intake.event("disk", minute);
    }
    assert_eq!(
        intake.started(),
        [
            start("leading", "disk", "e1", 0),
            start("trailing", "disk", "e12", 11),
            start("leading", "disk", "e13", 0),
        ]
    );
}

#[test]
fn a_restart_that_dispatches_two_groups_again_before_its_first_fire_loses_neither() {
    let mut intake = Intake::edges("trailing");
    let mut sources = Vec::new();
    for (key, minute) in [("disk", 0), ("cpu", 1), ("disk", 15), ("cpu", 16)] {
        let (source, request) = intake.next(key);
        intake.arrive(&source, request.clone(), minute);
        sources.push((source, request, minute));
    }
    // The restart dispatches every recent event again before its first fire.
    for (source, request, minute) in &sources {
        intake.arrive(source, request.clone(), *minute + 30);
    }
    intake.tick(60);
    assert_eq!(
        intake.started(),
        [
            start("trailing", "disk", "e1", 1),
            start("trailing", "cpu", "e2", 1),
            start("trailing", "disk", "e3", 1),
            start("trailing", "cpu", "e4", 1),
        ]
    );
    assert_eq!(
        intake.of(DEBOUNCED).len(),
        4,
        "each event joined one group once"
    );
}

#[test]
fn the_trailing_task_starts_from_the_request_its_latest_event_was_decided_as() {
    let mut intake = Intake::edges("both");
    intake.event("disk", 0);
    let (source, mut request) = intake.next("disk");
    request.data["title"] = json!("as the script changed it");
    intake.arrive(&source, request, 1);
    intake.tick(20);
    let started = intake.started();
    assert_eq!(
        started[1],
        start("trailing", "disk", "as the script changed it", 1)
    );
    let trailing = &intake.of(TASK_REQUESTED)[1];
    assert_eq!(
        trailing.data["debounce"]["latest"],
        json!(source.id.to_string())
    );
}

#[test]
fn a_stop_between_a_leading_record_and_its_request_starts_the_leading_task_at_the_next_fire() {
    let mut intake = Intake::edges("leading");
    let (source, request) = intake.next("disk");
    let mut groups = Groups::default();
    let debounce = intake.debounce().clone();
    let place = Place {
        published: at(0),
        ordinal: 1,
        seq: Seq(1),
    };
    let record = groups.take(&debounce, TRIGGER, "disk", source, request, at(0), place);
    intake.log.publish(OUTPUT, &record.message()).unwrap();
    assert!(intake.started().is_empty());

    intake.tick(1);
    intake.tick(2);
    assert_eq!(intake.started(), [start("leading", "disk", "e1", 0)]);
}

#[test]
fn a_live_group_older_than_half_the_window_is_carried_and_still_starts_its_trailing_task() {
    let day = 24 * 60;
    let mut intake = Intake::new(json!({ "edges": "trailing", "quiet": "6d", "max_wait": "7d" }));
    intake.event("disk", 0);
    intake.tick(3 * day);
    assert!(
        intake.of(DEBOUNCED).len() == 1,
        "not yet near the window's end"
    );

    intake.tick(4 * day);
    assert_eq!(intake.of(DEBOUNCED).len(), 2, "carried");
    intake.tick(7 * day + 60);
    assert_eq!(intake.started(), [start("trailing", "disk", "e1", 1)]);
}

#[test]
fn a_live_group_past_half_the_messages_read_back_is_carried_and_still_starts_its_trailing_task() {
    let mut intake = Intake::edges("trailing");
    intake.event("disk", 0);
    intake.noise(0, LOOKBACK_MESSAGES / 2 + 100);
    intake.tick(1);
    assert_eq!(intake.of(DEBOUNCED).len(), 2, "carried");

    intake.noise(LOOKBACK_MESSAGES, LOOKBACK_MESSAGES / 2 + 100);
    intake.tick(20);
    assert_eq!(intake.started(), [start("trailing", "disk", "e1", 1)]);
}

#[test]
fn a_record_reads_back_as_written() {
    let source = Message::new("slack.message.posted", json!({ "channel": "C1" })).id(id("s"));
    let request = Message::new(TASK_REQUESTED, json!({ "key": "C1" })).id(id("r"));
    let mut record = Record {
        trigger: "alarms".into(),
        key: "C1".into(),
        group: id("g"),
        edge: Edge::Folded,
        time: at(3),
        source,
        request,
        carry: None,
    };
    let read = Record::read(&record.message()).unwrap();
    assert_eq!(read.message(), record.message());
    record.carry = Some(Carry {
        first: at(0),
        last: at(3),
        folded: 2,
    });
    let read = Record::read(&record.message()).unwrap();
    assert_eq!(
        read.carry, record.carry,
        "a folded record copies its group too"
    );
    record.edge = Edge::Carried;
    record.carry = Some(Carry {
        first: at(0),
        last: at(2),
        folded: 3,
    });
    let read = Record::read(&record.message()).unwrap();
    assert_eq!(read.carry, record.carry);
    assert_eq!(read.message(), record.message());
}

#[test]
fn after_its_first_read_a_process_reads_only_the_messages_past_its_cursor() {
    let mut intake = Intake::edges("both");
    intake.noise(0, LOOKBACK_MESSAGES);
    intake.event("disk", 0);
    assert!(
        intake.log.reads() >= LOOKBACK_MESSAGES,
        "the first call reads the window"
    );

    intake.tick(1);
    assert!(
        intake.log.reads() < 20,
        "a tick reads back its own 2 messages"
    );
    intake.tick(1);
    assert_eq!(
        intake.log.reads(),
        1,
        "a tick with nothing new reads one row"
    );
    intake.noise(LOOKBACK_MESSAGES, 10);
    intake.event("disk", 2);
    let reads = intake.log.reads();
    assert!(
        reads <= 2 * 10 + 2,
        "a decision reads what is new, not the window: {reads}"
    );
    intake.tick(20);
    assert_eq!(
        intake.started(),
        [
            start("leading", "disk", "e1", 0),
            start("trailing", "disk", "e2", 1)
        ]
    );
}

#[test]
fn a_factory_without_a_debounced_trigger_reads_nothing_and_takes_no_lock() {
    let intake = Intake::edges("both");
    intake.noise(0, 10);
    let (held, release) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
    let holder = std::thread::spawn(move || {
        let _lock = lock().unwrap();
        held.0.send(()).unwrap();
        release.1.recv().ok();
    });
    held.1.recv().unwrap();
    fire_at(&intake.log, &[], at(1), at(1)).unwrap();
    release.0.send(()).unwrap();
    holder.join().unwrap();
    assert_eq!(intake.log.reads(), 0);
}

#[test]
fn a_process_sees_the_records_another_process_wrote_since_its_last_read() {
    let mut intake = Intake::edges("both");
    let mut server = intake.beside();
    intake.event("disk", 0);
    server.event("disk", 1);
    intake.tick(2);
    server.event("disk", 3);
    intake.tick(20);
    server.tick(21);
    let started = intake.started();
    assert_eq!(
        started.len(),
        2,
        "one leading and one trailing task: {started:?}"
    );
    assert_eq!(started[0], start("leading", "disk", "e1", 0));
    assert_eq!(started[1].0, "trailing");
    assert_eq!(
        started[1].3, 2,
        "the trailing task counts both events the server took"
    );
}

#[test]
fn a_busy_group_whose_first_record_left_the_window_still_closes_at_max_wait_counting_every_event() {
    let mut intake = Intake::edges("both");
    for (n, minute) in (0..60).step_by(5).enumerate() {
        intake.event("disk", minute);
        intake.noise(n * 600, 600);
    }
    let first = &intake.of(DEBOUNCED)[0];
    let newer = intake
        .log
        .messages
        .borrow()
        .iter()
        .filter(|stored| stored.message.id != first.id)
        .count();
    assert!(
        newer > LOOKBACK_MESSAGES,
        "the leading record left the window"
    );
    assert_eq!(intake.of(DEBOUNCED).len(), 12, "no record was carried");

    // A restart reads the group back from the records still in the window.
    let restarted = intake.beside();
    restarted.tick(60);
    assert_eq!(
        intake.started(),
        [
            start("leading", "disk", "e1", 0),
            start("trailing", "disk", "e12", 11)
        ]
    );
}
