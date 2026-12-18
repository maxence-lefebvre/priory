//! Debounced triggers: a group of events with one key starts a task on its first event, on its
//! close, or both. Only an event whose `pre` script kept it joins a group. The groups live on the
//! output as `factory.intake.debounced` records, so the intake and the server share them and a
//! restart reads them back. Each process reads the window once, then only the records past its
//! cursor. See `docs/intake/debounce.md`.

mod groups;
#[cfg(test)]
mod tests;

pub use groups::{Carry, Edge, Group, Groups, Place, Record};

use super::{LOOKBACK_MESSAGES, LOOKBACK_SECONDS, OUTPUT, now, publish};
use crate::log::Log;
use herdr_bus::{Message, Seq, Timestamp, Uuid};
use priory_factory::debounce::Debounce;
use priory_factory::factory::Trigger;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, PoisonError};

/// An event a debounced trigger matched, and the group it joined.
pub const DEBOUNCED: &str = "factory.intake.debounced";

/// Takes `request`, which trigger `name` built from `source` and its `pre` script kept, into its
/// group: it starts at once for a group's leading event, else it folds into the group. Before a new
/// group opens, the closed one before it starts its trailing task.
pub(crate) fn arrive(
    bus: &dyn Log,
    name: &str,
    debounce: &Debounce,
    source: &Message,
    request: Message,
) -> Result<(), String> {
    arrive_at(
        bus,
        name,
        debounce,
        source,
        request,
        now()?,
        Timestamp::now(),
    )
}

/// `arrive` at `now` by the intake's clock and `wall` by the log's.
fn arrive_at(
    bus: &dyn Log,
    name: &str,
    debounce: &Debounce,
    source: &Message,
    request: Message,
    now: Timestamp,
    wall: Timestamp,
) -> Result<(), String> {
    let key = match &debounce.key {
        Some(template) => template.render(&source.data),
        None => request.data["key"].as_str().map(str::to_owned),
    };
    let Some(key) = key else {
        return publish(bus, &request);
    };
    known(bus, wall, |known| {
        if known.records.contains_key(&Record::id(name, source.id)) {
            return Ok(());
        }
        if let Some(group) = known.groups.newest(name, &key)
            && !group.open(debounce, now)
            && group.owes(debounce)
        {
            let group = group.id;
            known.fire_trailing(bus, group)?;
        }
        let place = known.next_place(wall);
        let record = known
            .groups
            .take(debounce, name, &key, source.clone(), request, now, place);
        known.records.insert(record.own_id(), place);
        publish(bus, &record.message())?;
        if record.edge == Edge::Leading {
            publish(bus, &record.request)?;
            if let Some(group) = known.groups.get_mut(record.group) {
                group.leading_fired = true;
            }
        }
        Ok(())
    })
}

/// For each group of `triggers` by `now`: publishes its leading request if a stop lost it, starts
/// its trailing task once it closed, and carries a live group whose records near the window's end.
pub(crate) fn fire(
    bus: &dyn Log,
    triggers: &[(&str, &Trigger)],
    now: Timestamp,
) -> Result<(), String> {
    fire_at(bus, triggers, now, Timestamp::now())
}

/// `fire` at `now` by the intake's clock and `wall` by the log's.
fn fire_at(
    bus: &dyn Log,
    triggers: &[(&str, &Trigger)],
    now: Timestamp,
    wall: Timestamp,
) -> Result<(), String> {
    if triggers.is_empty() {
        return Ok(());
    }
    known(bus, wall, |known| {
        let due: Vec<(Uuid, &Debounce)> = known
            .groups
            .all()
            .into_iter()
            .filter_map(|group| {
                let (_, trigger) = triggers.iter().find(|(name, _)| *name == group.trigger)?;
                Some((group.id, trigger.debounce.as_ref()?))
            })
            .collect();
        for (id, debounce) in due {
            let Some(group) = known.groups.get_mut(id) else {
                continue;
            };
            if let Some(leading) = group.leading.clone()
                && !group.leading_fired
            {
                publish(bus, &leading)?;
                group.leading_fired = true;
            }
            let (open, owes) = (group.open(debounce, now), group.owes(debounce));
            let (newest, carried) = (group.newest.1, group.carried(now));
            if owes && !open {
                known.fire_trailing(bus, id)?;
            } else if (open || owes) && known.stale(&newest, wall) {
                let place = known.next_place(wall);
                known.records.insert(carried.own_id(), place);
                publish(bus, &carried.message())?;
                known.groups.join(carried, place);
            }
        }
        Ok(())
    })
}

/// What this process knows of the groups on one log, kept between calls.
#[derive(Default)]
struct Known {
    /// The newest seq of the output it read.
    cursor: Option<Seq>,
    /// How many messages of the output it passed: the newest rank a `Place` can hold.
    passed: u64,
    groups: Groups,
    /// Where each record it read or published sits, by the record's id.
    records: HashMap<Uuid, Place>,
}

/// What each process knows of each log it has an identity for.
static KNOWN: Mutex<BTreeMap<String, Known>> = Mutex::new(BTreeMap::new());

/// Runs `then` on what this process knows of `bus`, caught up to the output under the lock. A
/// failure forgets it, so the next call reads the window again.
fn known<T>(
    bus: &dyn Log,
    wall: Timestamp,
    then: impl FnOnce(&mut Known) -> Result<T, String>,
) -> Result<T, String> {
    let _lock = lock()?;
    let identity = bus.identity();
    let mut every = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let mut fresh = Known::default();
    let known = match &identity {
        Some(identity) => every.entry(identity.clone()).or_default(),
        None => &mut fresh,
    };
    let result = known.catch_up(bus, wall).and_then(|()| then(known));
    if result.is_err()
        && let Some(identity) = &identity
    {
        every.remove(identity);
    }
    result
}

impl Known {
    /// Reads the records past the cursor: the window, at the first call.
    fn catch_up(&mut self, bus: &dyn Log, wall: Timestamp) -> Result<(), String> {
        let since = Timestamp::from_second(wall.as_second() - LOOKBACK_SECONDS)
            .map_err(|error| error.to_string())?;
        let first = self.cursor.is_none();
        let recent = bus
            .recent(OUTPUT, DEBOUNCED, self.cursor, LOOKBACK_MESSAGES, since)
            .map_err(|error| format!("read {OUTPUT}: {error}"))?;
        self.passed += recent.passed as u64;
        self.cursor = recent.newest;
        let mut oldest = None;
        for (stored, depth) in recent.messages {
            let place = Place {
                published: stored.published,
                ordinal: self.passed - depth as u64,
                seq: stored.seq,
            };
            oldest = oldest.or(Some(stored.seq));
            let id = stored.message.id;
            if self.records.insert(id, place).is_some() {
                self.groups.place(id, place);
            } else if let Some(record) = Record::read(&stored.message) {
                self.groups.join(record, place);
            }
        }
        let gone = |place: &Place| {
            place.published < since
                || self.passed - place.ordinal.min(self.passed) >= LOOKBACK_MESSAGES as u64
        };
        self.groups.prune(gone);
        self.records.retain(|_, place| !gone(place));
        match oldest {
            Some(oldest) if first => self.fired(bus, Seq(oldest.0 - 1)),
            _ => Ok(()),
        }
    }

    /// Marks the leading and trailing requests the output holds past `after`, for the groups a
    /// first read found.
    fn fired(&mut self, bus: &dyn Log, after: Seq) -> Result<(), String> {
        let groups = self.groups.all();
        let leading = groups
            .iter()
            .filter_map(|group| Some(group.leading.as_ref()?.id));
        let ids: Vec<Uuid> = leading
            .chain(groups.iter().map(|group| group.trailing_id()))
            .collect();
        let held = bus
            .holds(OUTPUT, &ids, after)
            .map_err(|error| format!("read {OUTPUT}: {error}"))?;
        let ids: Vec<Uuid> = groups.iter().map(|group| group.id).collect();
        for id in ids {
            let group = self.groups.get_mut(id).expect("listed above");
            group.leading_fired = group
                .leading
                .as_ref()
                .is_some_and(|leading| held.contains(&leading.id));
            group.trailing_fired = held.contains(&group.trailing_id());
        }
        Ok(())
    }

    /// Publishes the trailing request of `group`.
    fn fire_trailing(&mut self, bus: &dyn Log, group: Uuid) -> Result<(), String> {
        let Some(group) = self.groups.get_mut(group) else {
            return Ok(());
        };
        publish(bus, &group.trailing())?;
        group.trailing_fired = true;
        Ok(())
    }

    /// Where a record this process publishes now sits, until the next read places it.
    fn next_place(&self, wall: Timestamp) -> Place {
        Place {
            published: wall,
            ordinal: self.passed + 1,
            seq: Seq(self.cursor.map_or(0, |seq| seq.0) + 1),
        }
    }

    /// Whether a record at `place` nears the end of the window, at `wall`.
    fn stale(&self, place: &Place, wall: Timestamp) -> bool {
        wall.as_second() - place.published.as_second() > LOOKBACK_SECONDS / 2
            || self.passed.saturating_sub(place.ordinal) > LOOKBACK_MESSAGES as u64 / 2
    }
}

/// The id of the request a record's event was decided as, so `resume_pre` runs its script once.
pub(crate) fn decided(message: &Message) -> Option<Uuid> {
    Record::read(message)
        .filter(|record| record.edge != Edge::Carried)
        .map(|record| record.request.id)
}

/// An exclusive lock between the intake and the server over the groups, released when dropped. It
/// is not `claim`'s lock, which a poll may hold while it dispatches.
fn lock() -> Result<std::fs::File, String> {
    let path = if cfg!(test) {
        std::env::temp_dir().join("priory-intake-tests.debounce.lock")
    } else {
        herdr_bus::Bus::default_path()
            .map_err(|error| error.to_string())?
            .with_extension("debounce.lock")
    };
    std::fs::File::create(&path)
        .and_then(|file| file.lock().map(|()| file))
        .map_err(|error| format!("lock {}: {error}", path.display()))
}
