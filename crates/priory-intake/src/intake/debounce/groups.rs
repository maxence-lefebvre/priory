//! The records a debounced trigger publishes, and the groups they replay into.

use super::super::{TASK_REQUESTED, id};
use super::DEBOUNCED;
use herdr_bus::{Message, Timestamp, Uuid};
use priory_factory::debounce::Debounce;
use serde_json::json;
use std::collections::{BTreeMap, HashSet};

/// How a group took an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// The group's first event, which started a task at once.
    Leading,
    /// An event the group's trailing start counts.
    Folded,
    /// A copy of the whole group, published so the group outlives its first records.
    Carried,
}

impl Edge {
    fn name(self) -> &'static str {
        match self {
            Edge::Leading => "leading",
            Edge::Folded => "folded",
            Edge::Carried => "carried",
        }
    }
}

/// What a carried record copies of its group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Carry {
    pub first: Timestamp,
    pub last: Timestamp,
    pub folded: u32,
}

/// One event a group took, or a copy of the group.
#[derive(Clone, Debug)]
pub struct Record {
    pub trigger: String,
    pub key: String,
    pub group: Uuid,
    pub edge: Edge,
    /// When the group took it, by the clock of the process that decided.
    pub time: Timestamp,
    pub source: Message,
    /// The task request the trigger and its `pre` script decided for `source`.
    pub request: Message,
    /// Set on a carried record only.
    pub carry: Option<Carry>,
}

impl Record {
    /// The id of the record of `source`: one per trigger and source event, so a replayed event
    /// joins no group twice.
    pub fn id(trigger: &str, source: Uuid) -> Uuid {
        id(&format!("{DEBOUNCED}:{trigger}:{source}"))
    }

    fn own_id(&self) -> Uuid {
        match &self.carry {
            Some(carry) => id(&format!(
                "{DEBOUNCED}:{}:{}:carried:{}:{}",
                self.trigger,
                self.group,
                self.source.id,
                self.time.as_second() - carry.first.as_second()
            )),
            None => Record::id(&self.trigger, self.source.id),
        }
    }

    pub fn message(&self) -> Message {
        let mut data = json!({
            "trigger": self.trigger,
            "key": self.key,
            "group": self.group.to_string(),
            "edge": self.edge.name(),
            "source": self.source,
            "request": self.request,
        });
        if let Some(carry) = &self.carry {
            data["first"] = json!(carry.first.to_string());
            data["last"] = json!(carry.last.to_string());
            data["folded"] = json!(carry.folded);
        }
        Message::new(DEBOUNCED, data)
            .id(self.own_id())
            .subject(self.key.clone())
            .time(self.time)
    }

    pub fn read(message: &Message) -> Option<Record> {
        let data = &message.data;
        let edge = match data["edge"].as_str()? {
            "leading" => Edge::Leading,
            "folded" => Edge::Folded,
            "carried" => Edge::Carried,
            _ => return None,
        };
        let carry = match edge {
            Edge::Carried => Some(Carry {
                first: data["first"].as_str()?.parse().ok()?,
                last: data["last"].as_str()?.parse().ok()?,
                folded: u32::try_from(data["folded"].as_u64()?).ok()?,
            }),
            _ => None,
        };
        Some(Record {
            trigger: data["trigger"].as_str()?.to_owned(),
            key: data["key"].as_str()?.to_owned(),
            group: data["group"].as_str()?.parse().ok()?,
            edge,
            time: message.time,
            source: serde_json::from_value(data["source"].clone()).ok()?,
            request: serde_json::from_value(data["request"].clone()).ok()?,
            carry,
        })
    }
}

/// Where a group's newest record sits on the output.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// When the log stored it.
    pub published: Timestamp,
    /// How many messages of the output are newer.
    pub depth: usize,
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
    /// The request decided for `latest`, which the trailing task starts from.
    pub request: Message,
    /// The leading task's request, while the group's leading record is in the window.
    pub leading: Option<Message>,
    pub newest: Place,
}

impl Group {
    /// Whether it still takes events at `now`: within `quiet` of its last event, and within
    /// `max_wait` of its first.
    pub fn open(&self, debounce: &Debounce, now: Timestamp) -> bool {
        let since = |at: Timestamp| now.as_second().saturating_sub(at.as_second());
        since(self.last) < debounce.quiet().as_secs() as i64
            && since(self.first) < debounce.max_wait().as_secs() as i64
    }

    /// Whether it still owes its trailing start, by `fired`, the ids decided on the output.
    pub fn owes(&self, debounce: &Debounce, fired: &HashSet<Uuid>) -> bool {
        debounce.edges.trailing() && self.folded > 0 && !fired.contains(&self.trailing_id())
    }

    /// The id of its trailing task request, so a restart that fires it again publishes nothing.
    pub fn trailing_id(&self) -> Uuid {
        id(&format!(
            "{TASK_REQUESTED}:{}:trailing:{}",
            self.trigger, self.id
        ))
    }

    /// Its trailing task's request: the latest event's, with its own id.
    pub fn trailing(&self) -> Message {
        let mut request = self.request.clone();
        request.id = self.trailing_id();
        request.data["debounce"] = json!({
            "group": self.id.to_string(),
            "edge": "trailing",
            "folded": self.folded,
            "latest": self.latest.id.to_string(),
        });
        request
    }

    /// The record that copies it at `now`.
    pub fn carried(&self, now: Timestamp) -> Record {
        Record {
            trigger: self.trigger.clone(),
            key: self.key.clone(),
            group: self.id,
            edge: Edge::Carried,
            time: now,
            source: self.latest.clone(),
            request: self.request.clone(),
            carry: Some(Carry {
                first: self.first,
                last: self.last,
                folded: self.folded,
            }),
        }
    }
}

/// Every group the records leave, by id, until its records leave the window.
#[derive(Default, Debug)]
pub struct Groups(BTreeMap<Uuid, Group>);

impl Groups {
    /// The groups `records`, oldest first, leave.
    pub fn replay(records: impl IntoIterator<Item = (Record, Place)>) -> Groups {
        let mut groups = Groups::default();
        for (record, place) in records {
            groups.join(record, place);
        }
        groups
    }

    /// Every group, oldest first.
    pub fn all(&self) -> Vec<&Group> {
        let mut all: Vec<&Group> = self.0.values().collect();
        all.sort_by_key(|group| (group.first, group.id));
        all
    }

    /// The newest group of `trigger` and `key`.
    pub fn newest(&self, trigger: &str, key: &str) -> Option<&Group> {
        self.0
            .values()
            .filter(|group| group.trigger == trigger && group.key == key)
            .max_by_key(|group| (group.first, group.id))
    }

    /// Adds `source`, whose decided request is `request`, which trigger `trigger` matched with
    /// `key` at `now`, to its open group, or opens one; returns the record to publish. A leading
    /// record's request carries the group.
    pub fn take(
        &mut self,
        debounce: &Debounce,
        trigger: &str,
        key: &str,
        source: Message,
        mut request: Message,
        now: Timestamp,
    ) -> Record {
        let open = self
            .newest(trigger, key)
            .filter(|group| group.open(debounce, now));
        let (group, edge) = match open {
            Some(group) => (group.id, Edge::Folded),
            None if debounce.edges.leading() => (source.id, Edge::Leading),
            None => (source.id, Edge::Folded),
        };
        if edge == Edge::Leading {
            request.data["debounce"] = json!({
                "group": group.to_string(),
                "edge": "leading",
                "trailing": debounce.edges.trailing(),
            });
        }
        let record = Record {
            trigger: trigger.to_owned(),
            key: key.to_owned(),
            group,
            edge,
            time: now,
            source,
            request,
            carry: None,
        };
        let place = Place {
            published: now,
            depth: 0,
        };
        self.join(record.clone(), place);
        record
    }

    fn join(&mut self, record: Record, place: Place) {
        let leading = (record.edge == Edge::Leading).then(|| record.request.clone());
        if let Some(carry) = record.carry {
            let group = Group {
                trigger: record.trigger,
                key: record.key,
                id: record.group,
                first: carry.first,
                last: carry.last,
                folded: carry.folded,
                latest: record.source,
                request: record.request,
                leading: self
                    .0
                    .get(&record.group)
                    .and_then(|old| old.leading.clone()),
                newest: place,
            };
            self.0.insert(group.id, group);
            return;
        }
        let folded = u32::from(record.edge == Edge::Folded);
        match self.0.get_mut(&record.group) {
            Some(group) => {
                group.last = group.last.max(record.time);
                group.folded += folded;
                group.latest = record.source;
                group.request = record.request;
                group.leading = group.leading.take().or(leading);
                group.newest = place;
            }
            None => {
                let group = Group {
                    trigger: record.trigger,
                    key: record.key,
                    id: record.group,
                    first: record.time,
                    last: record.time,
                    folded,
                    latest: record.source,
                    request: record.request,
                    leading,
                    newest: place,
                };
                self.0.insert(group.id, group);
            }
        }
    }
}
