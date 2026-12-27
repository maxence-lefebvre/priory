//! The pure rules of ownership: holds, claims, the diocese and who wins a key.

use super::{GAP, GONE, LEASE};
use herdr_bus::Message;
use jiff::Timestamp;
use priory_intake::intake::{
    DIOCESE_ALIVE, RUNNER_ALIVE as ALIVE, RUNNER_WANTED as WANTED, TASK_CLAIMED as CLAIMED,
    TASK_HELD as HELD,
};

/// What another runner may do with a task, as its owner last published it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hold {
    /// Queued or ready, and no run of it ever started: it moves once its runner's lease ends.
    Waiting,
    /// Started or asleep: it stays with its owner until a person gives it away.
    Kept,
    /// Done, failed or dropped: a new request for its key claims it again.
    Ended,
}

impl Hold {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Hold::Waiting => "waiting",
            Hold::Kept => "kept",
            Hold::Ended => "ended",
        }
    }

    pub(super) fn parse(text: &str) -> Hold {
        match text {
            "waiting" => Hold::Waiting,
            "ended" => Hold::Ended,
            _ => Hold::Kept,
        }
    }
}

/// The task a claim of `claims.key` stands for here: its one active task, else its newest. An older
/// task that a revive or a comment brings back holds the key again, though a newer one ended.
pub(crate) const HOLDER: &str = "(SELECT holder.id FROM tasks AS holder
   WHERE holder.key = claims.key
   ORDER BY holder.state IN ('done', 'failed', 'dropped'), holder.id DESC LIMIT 1)";

/// The hold of a task in `state`, which `started` a run or not.
pub(crate) fn hold(state: &str, started: bool) -> Hold {
    match state {
        "done" | "failed" | "dropped" => Hold::Ended,
        "queued" | "ready" if !started => Hold::Waiting,
        _ => Hold::Kept,
    }
}

/// A task's state and step now, and what its runner last said of them on the log.
pub(super) struct Said {
    pub(super) state: String,
    pub(super) step: Option<String>,
    pub(super) changed: Option<String>,
    pub(super) said_state: Option<String>,
    pub(super) said_step: Option<String>,
    /// Whether the task changed in the last 7 days.
    pub(super) recent: bool,
}

impl Said {
    /// Whether the log already has the task's state and step. An ended task's step stays as it was
    /// said, and one that ended before held states is said again only when it ended this week.
    pub(super) fn unchanged(&self, hold: Hold) -> bool {
        match hold {
            Hold::Ended => self
                .said_state
                .as_deref()
                .map_or(!self.recent, |said| said == self.state),
            _ => {
                self.said_state.as_deref() == Some(self.state.as_str())
                    && self.said_step == self.step
            }
        }
    }
}

/// A key's owner, as the log says at a claim's place in it.
pub(crate) struct Owner<'a> {
    pub(crate) runner: &'a str,
    pub(crate) hold: Hold,
    /// The owner's last alive message, if any.
    pub(crate) alive: Option<Timestamp>,
}

/// A claim of a key, read from the log.
pub(crate) struct Claim<'a> {
    /// The owner it takes the key from, for a takeover or a gift.
    pub(crate) from: Option<&'a str>,
    /// A person gave the key, so the hold and the lease do not matter.
    pub(crate) given: bool,
    /// No claim of its request won a key before, so it is not a late copy of one that did.
    pub(crate) fresh: bool,
    /// The diocese's heartbeats read before the claim.
    pub(crate) diocese: Option<Diocese>,
    pub(crate) time: Timestamp,
}

/// The diocese's heartbeats as a machine read them from the log.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Diocese {
    pub(crate) last: Timestamp,
    /// The first heartbeat after the latest gap: the log has been up since then.
    pub(crate) back: Timestamp,
    /// The first runner alive message read since the last heartbeat and more than `GAP` after it.
    pub(crate) silent: Option<Timestamp>,
}

impl Diocese {
    /// Whether the diocese still decides leases at `at`: not once silent for `GONE` while runners
    /// reached the log.
    pub(super) fn counts(&self, at: Timestamp) -> bool {
        self.silent
            .is_none_or(|silent| at.duration_since(silent) < GONE)
    }

    /// Whether no lease runs at `at`, since the last heartbeat is more than `GAP` old.
    pub(super) fn frozen(&self, at: Timestamp) -> bool {
        at.duration_since(self.last) > GAP
    }
}

/// Whether `claim` takes its key from `owner`.
pub(crate) fn wins(claim: &Claim, owner: Option<&Owner>) -> bool {
    let Some(from) = claim.from else {
        return claim.fresh && owner.is_none_or(|owner| owner.hold == Hold::Ended);
    };
    let Some(owner) = owner.filter(|owner| owner.runner == from) else {
        return false;
    };
    match owner.hold {
        Hold::Ended => false,
        _ if claim.given => true,
        Hold::Waiting => lapsed(owner.alive, claim.diocese, claim.time),
        Hold::Kept => false,
    }
}

/// Whether a lease last renewed at `alive` is over at `at`. With a diocese, the lease runs only
/// while its heartbeats go on, and starts again when they come back after a gap.
pub(crate) fn lapsed(alive: Option<Timestamp>, diocese: Option<Diocese>, at: Timestamp) -> bool {
    let Some(diocese) = diocese.filter(|diocese| diocese.counts(at)) else {
        return alive.is_none_or(|alive| at.duration_since(alive) >= LEASE);
    };
    !diocese.frozen(at)
        && alive.is_none_or(|alive| at.duration_since(alive.max(diocese.back)) >= LEASE)
}

/// `message` at the log's own time when the log gives one, so leases compare one clock rather than
/// each runner's. Only the runners' messages take it: routing reads the others' event times.
pub(crate) fn clocked(mut message: Message, logged: Option<Timestamp>) -> Message {
    if let Some(logged) = logged
        && [ALIVE, DIOCESE_ALIVE, CLAIMED, HELD, WANTED].contains(&message.kind.as_str())
    {
        message.time = logged;
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    use herdr_bus::Message;

    use priory_intake::intake::RUNNER_ALIVE as ALIVE;

    use serde_json::json;

    use crate::runners::tests::at;

    #[test]
    fn a_runner_message_takes_the_logs_time_and_an_event_keeps_its_own() {
        let alive = Message::new(ALIVE, json!({ "runner": "a" })).time(at(0));
        let request = Message::new("factory.task.requested", json!({})).time(at(0));
        assert_eq!(clocked(alive.clone(), Some(at(5))).time, at(5));
        assert_eq!(clocked(alive, None).time, at(0));
        assert_eq!(clocked(request, Some(at(5))).time, at(0));
    }

    fn owner(runner: &str, hold: Hold, alive: i64) -> Owner<'_> {
        Owner {
            runner,
            hold,
            alive: Some(at(alive)),
        }
    }

    fn claim(from: Option<&str>, given: bool, minutes: i64) -> Claim<'_> {
        Claim {
            from,
            given,
            fresh: true,
            diocese: None,
            time: at(minutes),
        }
    }

    #[test]
    fn a_late_claim_of_a_request_that_already_won_loses_even_once_its_task_ended() {
        let late = Claim {
            fresh: false,
            ..claim(None, false, 0)
        };
        assert!(!wins(&late, None));
        assert!(!wins(&late, Some(&owner("a", Hold::Ended, 0))));
    }

    #[test]
    fn a_first_claim_takes_an_unowned_key_or_one_whose_task_ended() {
        assert!(wins(&claim(None, false, 0), None));
        assert!(wins(
            &claim(None, false, 0),
            Some(&owner("a", Hold::Ended, 0))
        ));
    }

    #[test]
    fn a_second_claim_of_an_owned_key_loses_whatever_its_hold() {
        for hold in [Hold::Waiting, Hold::Kept] {
            assert!(!wins(&claim(None, false, 90), Some(&owner("a", hold, 0))));
        }
    }

    #[test]
    fn a_takeover_wins_a_waiting_key_only_once_its_owners_lease_is_over() {
        let waiting = owner("a", Hold::Waiting, 0);
        assert!(!wins(&claim(Some("a"), false, 29), Some(&waiting)));
        assert!(wins(&claim(Some("a"), false, 30), Some(&waiting)));
    }

    #[test]
    fn a_takeover_never_wins_a_kept_or_ended_key() {
        for hold in [Hold::Kept, Hold::Ended] {
            assert!(!wins(
                &claim(Some("a"), false, 600),
                Some(&owner("a", hold, 0))
            ));
        }
    }

    #[test]
    fn a_takeover_or_gift_from_a_runner_that_no_longer_owns_the_key_loses() {
        let other = owner("b", Hold::Waiting, 0);
        assert!(!wins(&claim(Some("a"), false, 600), Some(&other)));
        assert!(!wins(&claim(Some("a"), true, 600), Some(&other)));
        assert!(!wins(&claim(Some("a"), true, 0), None));
    }

    #[test]
    fn a_gift_takes_a_kept_key_from_a_live_runner() {
        assert!(wins(
            &claim(Some("a"), true, 1),
            Some(&owner("a", Hold::Kept, 0))
        ));
    }

    #[test]
    fn a_runner_never_seen_alive_holds_no_lease() {
        assert!(lapsed(None, None, at(0)));
        assert!(!lapsed(Some(at(0)), None, at(29)));
        assert!(lapsed(Some(at(0)), None, at(30)));
    }

    #[test]
    fn only_a_task_that_never_started_a_run_waits() {
        assert_eq!(hold("queued", false), Hold::Waiting);
        assert_eq!(hold("ready", false), Hold::Waiting);
        assert_eq!(hold("ready", true), Hold::Kept);
        for state in ["running", "blocked", "held", "asleep"] {
            assert_eq!(hold(state, false), Hold::Kept, "{state}");
        }
        for state in ["done", "failed", "dropped"] {
            assert_eq!(hold(state, true), Hold::Ended, "{state}");
        }
    }

    fn diocese_at(last: i64, back: i64) -> Option<Diocese> {
        Some(Diocese {
            last: at(last),
            back: at(back),
            silent: None,
        })
    }

    #[test]
    fn a_lease_runs_only_while_the_diocese_was_heard_within_three_minutes() {
        assert!(lapsed(Some(at(0)), diocese_at(57, 0), at(60)));
        assert!(!lapsed(Some(at(0)), diocese_at(56, 0), at(60)));
    }

    #[test]
    fn a_lease_starts_again_when_the_diocese_comes_back_after_a_gap() {
        assert!(!lapsed(Some(at(0)), diocese_at(69, 40), at(69)));
        assert!(lapsed(Some(at(0)), diocese_at(70, 40), at(70)));
        assert!(lapsed(None, diocese_at(70, 40), at(70)));
    }

    #[test]
    fn a_diocese_silent_an_hour_while_runners_reach_the_log_is_gone() {
        let silent = Some(Diocese {
            silent: Some(at(10)),
            ..diocese_at(0, 0).unwrap()
        });
        assert!(!lapsed(Some(at(0)), silent, at(69)));
        assert!(lapsed(Some(at(0)), silent, at(70)));
    }
}
