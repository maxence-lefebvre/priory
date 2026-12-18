//! Debounced triggers: a group of events with one key starts a task on its first event, on its
//! close, or both. The groups live on the output as `factory.intake.debounced` records, so the
//! intake and the server share them and a restart reads them back. See `docs/intake/debounce.md`.

use super::{TASK_REQUESTED, id, lately, now, publish, request_for, start};
use crate::log::Log;
use herdr_bus::{Message, Timestamp, Uuid};
use priory_factory::debounce::Debounce;
use priory_factory::factory::Trigger;
use serde_json::json;
use std::collections::{BTreeMap, HashSet};

/// An event a debounced trigger matched, and the group it joined.
pub const DEBOUNCED: &str = "factory.intake.debounced";

/// How a group took an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// The group's first event, which started a task at once.
    Leading,
    /// An event the group's trailing start counts.
    Folded,
}

impl Edge {
    fn name(self) -> &'static str {
        match self {
            Edge::Leading => "leading",
            Edge::Folded => "folded",
        }
    }
}

/// One event a group took.
#[derive(Clone, Debug)]
pub struct Record {
    pub trigger: String,
    pub key: String,
    pub group: Uuid,
    pub edge: Edge,
    /// When the group took it, by the clock of the process that decided.
    pub time: Timestamp,
    pub source: Message,
}

impl Record {
    /// Its id: one per trigger and source event, so a replayed event joins no group twice.
    pub fn id(trigger: &str, source: Uuid) -> Uuid {
        id(&format!("{DEBOUNCED}:{trigger}:{source}"))
    }

    pub fn message(&self) -> Message {
        let data = json!({
            "trigger": self.trigger,
            "key": self.key,
            "group": self.group.to_string(),
            "edge": self.edge.name(),
            "source": self.source,
        });
        Message::new(DEBOUNCED, data)
            .id(Record::id(&self.trigger, self.source.id))
            .subject(self.key.clone())
            .time(self.time)
    }

    pub fn read(message: &Message) -> Option<Record> {
        let data = &message.data;
        let edge = match data["edge"].as_str()? {
            "leading" => Edge::Leading,
            "folded" => Edge::Folded,
            _ => return None,
        };
        Some(Record {
            trigger: data["trigger"].as_str()?.to_owned(),
            key: data["key"].as_str()?.to_owned(),
            group: data["group"].as_str()?.parse().ok()?,
            edge,
            time: message.time,
            source: serde_json::from_value(data["source"].clone()).ok()?,
        })
    }
}

/// The events one key of one trigger took since its group opened.
#[derive(Clone, Debug)]
pub struct Group {
    pub trigger: String,
    pub key: String,
    /// The id of its first event.
    pub id: Uuid,
    pub first: Timestamp,
    pub last: Timestamp,
    /// The events its trailing start counts: all but a leading one.
    pub folded: u32,
    pub latest: Message,
}

impl Group {
    /// Whether it still takes events at `now`: within `quiet` of its last event, and within
    /// `max_wait` of its first.
    pub fn open(&self, debounce: &Debounce, now: Timestamp) -> bool {
        let since = |at: Timestamp| now.as_second().saturating_sub(at.as_second());
        since(self.last) < debounce.quiet().as_secs() as i64
            && since(self.first) < debounce.max_wait().as_secs() as i64
    }

    /// The id of its trailing task request, so a restart that fires it again publishes nothing.
    pub fn trailing_id(&self) -> Uuid {
        id(&format!(
            "{TASK_REQUESTED}:{}:trailing:{}",
            self.trigger, self.id
        ))
    }
}

/// The newest group of each trigger and key.
#[derive(Default, Debug)]
pub struct Groups(BTreeMap<(String, String), Group>);

impl Groups {
    /// The groups `records`, oldest first, leave.
    pub fn replay(records: impl IntoIterator<Item = Record>) -> Groups {
        let mut groups = Groups::default();
        for record in records {
            groups.join(record);
        }
        groups
    }

    /// Adds `source`, which trigger `trigger` matched with `key` at `now`, to its open group, or
    /// opens one; returns the record to publish.
    pub fn take(
        &mut self,
        debounce: &Debounce,
        trigger: &str,
        key: &str,
        source: Message,
        now: Timestamp,
    ) -> Record {
        let open = self
            .0
            .get(&(trigger.to_owned(), key.to_owned()))
            .filter(|group| group.open(debounce, now));
        let (group, edge) = match open {
            Some(group) => (group.id, Edge::Folded),
            None if debounce.edges.leading() => (source.id, Edge::Leading),
            None => (source.id, Edge::Folded),
        };
        let record = Record {
            trigger: trigger.to_owned(),
            key: key.to_owned(),
            group,
            edge,
            time: now,
            source,
        };
        self.join(record.clone());
        record
    }

    /// The groups closed at `now` that owe a trailing start, by the `debounce` of their trigger.
    pub fn due<'a>(
        &'a self,
        debounce: impl Fn(&str) -> Option<&'a Debounce> + 'a,
        now: Timestamp,
    ) -> impl Iterator<Item = &'a Group> + 'a {
        self.0.values().filter(move |group| {
            debounce(&group.trigger).is_some_and(|debounce| {
                debounce.edges.trailing() && group.folded > 0 && !group.open(debounce, now)
            })
        })
    }

    fn join(&mut self, record: Record) {
        let folded = u32::from(record.edge == Edge::Folded);
        let slot = (record.trigger.clone(), record.key.clone());
        match self.0.get_mut(&slot) {
            Some(group) if group.id == record.group => {
                group.last = group.last.max(record.time);
                group.folded += folded;
                group.latest = record.source;
            }
            _ => {
                let group = Group {
                    trigger: record.trigger,
                    key: record.key,
                    id: record.group,
                    first: record.time,
                    last: record.time,
                    folded,
                    latest: record.source,
                };
                self.0.insert(slot, group);
            }
        }
    }
}

/// Starts `request`, which trigger `name` built from `source`, as its `debounce` decides: at once
/// for a group's leading event, or never, its event folded into the group.
pub(crate) fn arrive(
    bus: &dyn Log,
    name: &str,
    trigger: &Trigger,
    debounce: &Debounce,
    source: &Message,
    mut request: Message,
) -> Result<(), String> {
    let key = match &debounce.key {
        Some(template) => template.render(&source.data),
        None => request.data["key"].as_str().map(str::to_owned),
    };
    let Some(key) = key else {
        return start(bus, name, trigger, source, request);
    };
    let _lock = lock()?;
    let (records, _) = read(bus)?;
    let id = Record::id(name, source.id);
    if records
        .iter()
        .any(|record| Record::id(&record.trigger, record.source.id) == id)
    {
        return Ok(());
    }
    let mut groups = Groups::replay(records);
    let record = groups.take(debounce, name, &key, source.clone(), now()?);
    if record.edge == Edge::Leading {
        request.data["debounce"] = json!({
            "group": record.group.to_string(),
            "edge": "leading",
            "trailing": debounce.edges.trailing(),
        });
        start(bus, name, trigger, source, request)?;
    }
    publish(bus, &record.message())
}

/// Starts the trailing task of each group of `triggers` that closed by `now`, once.
pub(crate) fn fire(
    bus: &dyn Log,
    triggers: &[(&str, &Trigger)],
    now: Timestamp,
) -> Result<(), String> {
    if triggers.is_empty() {
        return Ok(());
    }
    let _lock = lock()?;
    let (records, fired) = read(bus)?;
    let groups = Groups::replay(records);
    let find = |trigger: &str| triggers.iter().find(|(name, _)| *name == trigger).copied();
    let debounce = |trigger: &str| find(trigger).and_then(|(_, trigger)| trigger.debounce.as_ref());
    for group in groups.due(debounce, now) {
        let (name, trigger) = find(&group.trigger).expect("a due group's trigger is debounced");
        let id = group.trailing_id();
        if fired.contains(&id) {
            continue;
        }
        let mut request = request_for(name, trigger, &group.latest);
        request.id = id;
        request.data["debounce"] = json!({
            "group": group.id.to_string(),
            "edge": "trailing",
            "folded": group.folded,
            "latest": group.latest.id.to_string(),
        });
        start(bus, name, trigger, &group.latest, request)?;
    }
    Ok(())
}

/// The records on the output, oldest first, and the ids of the task requests and drops there.
fn read(bus: &dyn Log) -> Result<(Vec<Record>, HashSet<Uuid>), String> {
    let decided = [TASK_REQUESTED, crate::pre::DROPPED];
    let mut messages = lately(bus, |message| {
        message.kind == DEBOUNCED || decided.contains(&message.kind.as_str())
    })?;
    messages.reverse();
    let fired = messages
        .iter()
        .filter(|message| decided.contains(&message.kind.as_str()))
        .map(|message| message.id)
        .collect();
    let records = messages
        .iter()
        .filter(|message| message.kind == DEBOUNCED)
        .filter_map(Record::read)
        .collect();
    Ok((records, fired))
}

/// An exclusive lock between the intake and the server over the groups, released when dropped. It
/// is not `claim`'s lock, which a poll may hold while it dispatches.
fn lock() -> Result<std::fs::File, String> {
    let path = herdr_bus::Bus::default_path()
        .map_err(|error| error.to_string())?
        .with_extension("debounce.lock");
    std::fs::File::create(&path)
        .and_then(|file| file.lock().map(|()| file))
        .map_err(|error| format!("lock {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use priory_factory::debounce::Edges;

    fn debounce(edges: Edges) -> Debounce {
        serde_json::from_value(
            json!({ "edges": edges_name(edges), "quiet": "10m", "max_wait": "1h" }),
        )
        .unwrap()
    }

    fn edges_name(edges: Edges) -> &'static str {
        match edges {
            Edges::Leading => "leading",
            Edges::Trailing => "trailing",
            Edges::Both => "both",
        }
    }

    fn at(minute: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + minute * 60).unwrap()
    }

    /// The intake as one process sees it: every record it published is read back before the next
    /// event, as a restart would.
    #[derive(Default)]
    struct Intake {
        records: Vec<Record>,
        fired: HashSet<Uuid>,
        /// The edge and folded count of each task it started, in order.
        started: Vec<(&'static str, String, u32)>,
        events: u32,
    }

    impl Intake {
        fn event(&mut self, debounce: &Debounce, key: &str, minute: i64) {
            self.events += 1;
            let source = Message::new(
                "cloudwatch.alarm.state_changed",
                json!({ "n": self.events }),
            )
            .id(id(&format!("event-{}", self.events)));
            let mut groups = Groups::replay(self.records.clone());
            let record = groups.take(debounce, "alarms", key, source, at(minute));
            if record.edge == Edge::Leading {
                self.started.push(("leading", key.to_owned(), 0));
            }
            self.records.push(record);
        }

        fn tick(&mut self, debounce: &Debounce, minute: i64) {
            let groups = Groups::replay(self.records.clone());
            let due: Vec<Group> = groups
                .due(|_| Some(debounce), at(minute))
                .cloned()
                .collect();
            for group in due {
                if self.fired.insert(group.trailing_id()) {
                    self.started
                        .push(("trailing", group.key.clone(), group.folded));
                }
            }
        }
    }

    fn burst(edges: Edges) -> Vec<(&'static str, String, u32)> {
        let debounce = debounce(edges);
        let mut intake = Intake::default();
        for minute in 0..5 {
            intake.event(&debounce, "disk", minute);
            intake.tick(&debounce, minute);
        }
        intake.tick(&debounce, 14);
        intake.tick(&debounce, 15);
        intake.started
    }

    #[test]
    fn a_burst_of_5_events_on_both_edges_starts_a_leading_and_a_trailing_task() {
        assert_eq!(
            burst(Edges::Both),
            [
                ("leading", "disk".to_owned(), 0),
                ("trailing", "disk".to_owned(), 4)
            ]
        );
    }

    #[test]
    fn a_burst_on_the_leading_edge_starts_only_its_first_event() {
        assert_eq!(burst(Edges::Leading), [("leading", "disk".to_owned(), 0)]);
    }

    #[test]
    fn a_burst_on_the_trailing_edge_starts_one_task_once_quiet_counting_every_event() {
        assert_eq!(burst(Edges::Trailing), [("trailing", "disk".to_owned(), 5)]);
    }

    #[test]
    fn a_single_event_starts_one_task_on_any_edges() {
        for (edges, edge) in [
            (Edges::Both, "leading"),
            (Edges::Leading, "leading"),
            (Edges::Trailing, "trailing"),
        ] {
            let debounce = debounce(edges);
            let mut intake = Intake::default();
            intake.event(&debounce, "disk", 0);
            intake.tick(&debounce, 30);
            intake.tick(&debounce, 31);
            assert_eq!(intake.started.len(), 1, "{edges:?}");
            assert_eq!(intake.started[0].0, edge, "{edges:?}");
        }
    }

    #[test]
    fn a_group_that_never_goes_quiet_starts_its_trailing_task_at_max_wait() {
        let debounce = debounce(Edges::Both);
        let mut intake = Intake::default();
        for minute in (0..60).step_by(5) {
            intake.event(&debounce, "disk", minute);
            intake.tick(&debounce, minute);
        }
        assert_eq!(intake.started, [("leading", "disk".to_owned(), 0)]);
        intake.tick(&debounce, 60);
        assert_eq!(
            intake.started,
            [
                ("leading", "disk".to_owned(), 0),
                ("trailing", "disk".to_owned(), 11)
            ]
        );
        intake.event(&debounce, "disk", 61);
        assert_eq!(intake.started[2], ("leading", "disk".to_owned(), 0));
    }

    #[test]
    fn different_keys_fold_into_different_groups() {
        let debounce = debounce(Edges::Both);
        let mut intake = Intake::default();
        for (key, minute) in [("disk", 0), ("cpu", 1), ("disk", 2), ("cpu", 3), ("cpu", 4)] {
            intake.event(&debounce, key, minute);
        }
        intake.tick(&debounce, 20);
        assert_eq!(
            intake.started,
            [
                ("leading", "disk".to_owned(), 0),
                ("leading", "cpu".to_owned(), 0),
                ("trailing", "cpu".to_owned(), 2),
                ("trailing", "disk".to_owned(), 1),
            ]
        );
    }

    #[test]
    fn a_record_reads_back_as_written() {
        let source = Message::new("slack.message.posted", json!({ "channel": "C1" })).id(id("s"));
        let record = Record {
            trigger: "alarms".into(),
            key: "C1".into(),
            group: id("g"),
            edge: Edge::Folded,
            time: at(3),
            source,
        };
        let read = Record::read(&record.message()).unwrap();
        assert_eq!(read.message(), record.message());
    }
}
