use super::{id, publish, task_requested};
use crate::log::Log;
use herdr_bus::{Message, Timestamp};
use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, ToSpan};
use priory_factory::factory::{Trigger, Until};
use serde_json::json;
use std::collections::HashMap;

pub(super) const FIRED: &str = "schedule.fired";

/// Publishes each schedule's latest firing, under an id that names it so the log drops a repeat.
/// A trigger with a `pre` script runs it for a new firing only, and on the intake's first poll for
/// the latest one, which a stopped intake may not have decided. A firing older than the trigger's
/// `late` is skipped and logged. `handled` keeps each trigger's last slot it published or skipped,
/// so a slot is decided once.
pub(super) fn fire(
    bus: &dyn Log,
    triggers: &[(&str, &Trigger)],
    now: Timestamp,
    first: bool,
    handled: &mut HashMap<String, Timestamp>,
) -> Result<(), String> {
    for (name, trigger) in triggers {
        let Some(slot) = latest(trigger, now) else {
            continue;
        };
        if handled.insert((*name).to_owned(), slot) == Some(slot) {
            continue;
        }
        let firing = format!("{name}@{slot}");
        if trigger.expired(slot, now) {
            eprintln!("schedule {name}: skipped the {slot} firing, later than `late` at {now}");
            continue;
        }
        let data = json!({ "trigger": name, "scheduled": slot.to_string() });
        let source = Message::new(FIRED, data)
            .id(id(&format!("{FIRED}:{firing}")))
            .subject(format!("schedule:{firing}"))
            .time(slot);
        let task = request(name, trigger, &source);
        if trigger.pre.is_none() {
            super::publish_polled(bus, &source, "schedule", false)?;
            publish(bus, &task)?;
            continue;
        }
        let newest = bus
            .messages(super::OUTPUT, None, 1)
            .map_err(|error| error.to_string())?
            .first()
            .map(|stored| stored.seq);
        let seq = bus
            .publish(super::OUTPUT, &source)
            .map_err(|error| format!("publish on {}: {error}", super::OUTPUT))?;
        let appended = newest.is_none_or(|newest| seq > newest);
        if appended {
            super::counted("schedule", "poll", "published");
        }
        let new = first || appended;
        if new && let Some(decided) = crate::pre::apply(name, trigger, &source, task)? {
            publish(bus, &decided)?;
        }
    }
    Ok(())
}

/// The task request of a schedule's firing `source`.
pub(super) fn request(name: &str, trigger: &Trigger, source: &Message) -> Message {
    let firing = source.subject.as_deref().unwrap_or_default();
    let firing = firing.strip_prefix("schedule:").unwrap_or(firing);
    let key = match &trigger.key {
        Some(key) => format!("schedule:{key}"),
        None => format!("schedule:{firing}"),
    };
    let mut task = task_requested(name, trigger, source, key);
    task.data["scheduled"] = source.data["scheduled"].clone();
    if let Some(due) = due(trigger, &source.data["scheduled"]) {
        task.data["due"] = json!(due);
    }
    task.data["prompt"] = json!(trigger.prompt);
    task
}

/// When the firing was due, as the civil time of the trigger's zone, such as `2026-12-25T02:00:00`.
fn due(trigger: &Trigger, scheduled: &serde_json::Value) -> Option<String> {
    let scheduled: Timestamp = scheduled.as_str()?.parse().ok()?;
    let zone = trigger.timezone.clone().unwrap_or_else(TimeZone::system);
    Some(scheduled.to_zoned(zone).datetime().to_string())
}

/// The latest time at or before `now` that the trigger fires, in the last 7 days; none when it
/// did not fire then.
pub fn latest(trigger: &Trigger, now: Timestamp) -> Option<Timestamp> {
    days(trigger, now, -7..=0).rev().find_map(|(first, end)| {
        let last = end.min(now);
        if last < first {
            return None;
        }
        let Some(every) = trigger.every else {
            return Some(first);
        };
        let every = every.as_secs() as i64;
        let steps = (last.as_second() - first.as_second()) / every;
        first
            .checked_add(SignedDuration::from_secs(steps * every))
            .ok()
    })
}

/// The first time after `now` that the trigger fires; none when it never does.
pub fn next(trigger: &Trigger, now: Timestamp) -> Option<Timestamp> {
    days(trigger, now, 0..=7).find_map(|(first, end)| {
        let slot = match trigger.every {
            _ if first > now => first,
            None => return None,
            Some(every) => {
                let every = every.as_secs() as i64;
                let steps = (now.as_second() - first.as_second()) / every + 1;
                first
                    .checked_add(SignedDuration::from_secs(steps * every))
                    .ok()?
            }
        };
        (slot <= end).then_some(slot)
    })
}

/// The first and last instants of each firing day from `offsets` days after today, in order.
fn days(
    trigger: &Trigger,
    now: Timestamp,
    offsets: std::ops::RangeInclusive<i64>,
) -> impl DoubleEndedIterator<Item = (Timestamp, Timestamp)> + '_ {
    let zone = trigger.timezone.clone().unwrap_or_else(TimeZone::system);
    let today = now.to_zoned(zone.clone()).date();
    let instant = move |day: Date, time: Time| {
        let zoned = day.to_datetime(time).to_zoned(zone.clone()).ok()?;
        Some(zoned.timestamp())
    };
    offsets
        .filter_map(move |offset| today.checked_add(offset.days()).ok())
        .filter(|day| {
            trigger
                .days
                .as_ref()
                .is_none_or(|days| days.contains(&day.weekday()))
        })
        .filter_map(move |day| {
            let first = instant(day, trigger.at?)?;
            let midnight = instant(day, Time::MAX)?;
            let end = match trigger.until {
                Some(Until::At(until)) => instant(day, until)?,
                Some(Until::After(after)) => first.checked_add(after).ok()?.min(midnight),
                None => midnight,
            };
            Some((first, end))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use herdr_bus::Bus;

    #[test]
    fn days_of_polls_keep_one_handled_firing_per_trigger_and_publish_each_day_once() {
        let dir = std::env::temp_dir().join(format!("priory-schedule-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bus = Bus::open(&dir.join("bus.db")).unwrap();
        bus.declare(&super::super::output()).unwrap();
        let trigger: Trigger = serde_json::from_value(json!({
            "source": "schedule", "repo": "o/n", "at": "07:00", "timezone": "UTC",
            "workflow": "w", "late": "3h"
        }))
        .unwrap();
        let triggers = [("report", &trigger)];
        let mut handled = Default::default();

        for day in 1..=3 {
            for time in ["07:00:30", "10:00:31", "23:00:00"] {
                let now = format!("2026-12-0{day}T{time}Z").parse().unwrap();
                fire(
                    &bus,
                    &triggers,
                    now,
                    day == 1 && time == "07:00:30",
                    &mut handled,
                )
                .unwrap();
            }
        }

        let requests = Log::messages(&bus, super::super::OUTPUT, None, 100)
            .unwrap()
            .into_iter()
            .filter(|stored| stored.message.kind == super::super::TASK_REQUESTED)
            .count();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(requests, 3);
        assert_eq!(handled.len(), 1);
    }

    #[test]
    fn a_firings_request_is_due_at_its_zones_own_time_in_summer_and_in_winter() {
        let trigger: Trigger = serde_json::from_value(json!({
            "source": "schedule", "repo": "o/n", "at": "02:00",
            "timezone": "Europe/Paris", "workflow": "w"
        }))
        .unwrap();
        let due = |scheduled: &str| {
            let source = Message::new(FIRED, json!({ "scheduled": scheduled }))
                .subject(format!("schedule:cleanup@{scheduled}"));
            request("cleanup", &trigger, &source).data["due"].clone()
        };

        assert_eq!(due("2026-07-14T00:00:00Z"), json!("2026-07-14T02:00:00"));
        assert_eq!(due("2026-12-25T01:00:00Z"), json!("2026-12-25T02:00:00"));
    }
}
