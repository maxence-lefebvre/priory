//! Debounced triggers: a group of events with one key starts a task on its first event, on its
//! close, or both. Only an event whose `pre` script kept it joins a group. The groups live on the
//! output as `factory.intake.debounced` records, so the intake and the server share them and a
//! restart reads them back. See `docs/intake/debounce.md`.

mod groups;
#[cfg(test)]
mod tests;

pub use groups::{Carry, Edge, Group, Groups, Place, Record};

use super::{LOOKBACK_MESSAGES, LOOKBACK_SECONDS, OUTPUT, TASK_REQUESTED, now, publish};
use crate::log::Log;
use herdr_bus::{Message, Timestamp, Uuid};
use priory_factory::debounce::Debounce;
use priory_factory::factory::Trigger;
use std::collections::HashSet;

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
    let _lock = lock()?;
    let read = read(bus, wall)?;
    if read.joined.contains(&Record::id(name, source.id)) {
        return Ok(());
    }
    let mut groups = Groups::replay(read.records);
    if let Some(group) = groups.newest(name, &key)
        && !group.open(debounce, now)
        && group.owes(debounce, &read.fired)
    {
        publish(bus, &group.trailing())?;
    }
    let record = groups.take(debounce, name, &key, source.clone(), request, now);
    publish(bus, &record.message())?;
    if record.edge == Edge::Leading {
        publish(bus, &record.request)?;
    }
    Ok(())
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
    let _lock = lock()?;
    let read = read(bus, wall)?;
    let groups = Groups::replay(read.records);
    for group in groups.all() {
        let debounce = triggers
            .iter()
            .find(|(name, _)| *name == group.trigger)
            .and_then(|(_, trigger)| trigger.debounce.as_ref());
        let Some(debounce) = debounce else {
            continue;
        };
        if let Some(leading) = &group.leading
            && !read.fired.contains(&leading.id)
        {
            publish(bus, leading)?;
        }
        let open = group.open(debounce, now);
        let owes = group.owes(debounce, &read.fired);
        if owes && !open {
            publish(bus, &group.trailing())?;
        } else if (open || owes) && stale(group.newest, wall) {
            publish(bus, &group.carried(now).message())?;
        }
    }
    Ok(())
}

/// Whether a record at `place` nears the end of the window the intake reads back, at `wall`.
fn stale(place: Place, wall: Timestamp) -> bool {
    wall.as_second() - place.published.as_second() > LOOKBACK_SECONDS / 2
        || place.depth > LOOKBACK_MESSAGES / 2
}

/// What the output holds back the window from `wall`.
struct Read {
    /// The records, oldest first, and where each sits.
    records: Vec<(Record, Place)>,
    /// The ids of the task requests and drops.
    fired: HashSet<Uuid>,
    /// The ids of the event records.
    joined: HashSet<Uuid>,
}

fn read(bus: &dyn Log, wall: Timestamp) -> Result<Read, String> {
    let since = wall.as_second() - LOOKBACK_SECONDS;
    let mut read = Read {
        records: Vec::new(),
        fired: HashSet::new(),
        joined: HashSet::new(),
    };
    let (mut before, mut depth) = (None, 0);
    while depth < LOOKBACK_MESSAGES {
        let page = bus
            .messages(OUTPUT, before, 500)
            .map_err(|error| format!("read {OUTPUT}: {error}"))?;
        let Some(oldest) = page.last() else {
            break;
        };
        before = Some(oldest.seq);
        let old = oldest.published.as_second() < since;
        for stored in page {
            depth += 1;
            if stored.published.as_second() < since {
                continue;
            }
            let message = &stored.message;
            if message.kind == DEBOUNCED {
                let Some(record) = Record::read(message) else {
                    continue;
                };
                if record.carry.is_none() {
                    read.joined.insert(message.id);
                }
                let place = Place {
                    published: stored.published,
                    depth: depth - 1,
                };
                read.records.push((record, place));
            } else if [TASK_REQUESTED, crate::pre::DROPPED].contains(&message.kind.as_str()) {
                read.fired.insert(message.id);
            }
        }
        if old {
            break;
        }
    }
    read.records.reverse();
    Ok(read)
}

/// The id of the request a record's event was decided as, so `resume_pre` runs its script once.
pub(crate) fn decided(message: &Message) -> Option<Uuid> {
    Record::read(message)
        .filter(|record| record.carry.is_none())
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
