//! The rules that hold after every step, each as `docs/daemon/` states it. Each returns the broken
//! rule as a line, or None.

use super::driver::{Done, Shuffle};
use super::github::{Pull, REPO, State};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// What the rules compare across one step.
pub(super) struct Before {
    states: BTreeMap<i64, String>,
    reports: i64,
    delivered: usize,
    /// The state's digest, for a step that must leave the state as it was.
    digest: Option<String>,
    /// The tasks asleep on a checks gate with nothing else open.
    quiet: BTreeSet<i64>,
    /// The open `ci-timeout` asks, each with how many gates of its task had fired.
    timeouts: BTreeMap<i64, i64>,
    /// The tasks asleep under a hold, each with its step and queued prompts.
    held_asleep: BTreeMap<i64, String>,
}

pub(super) fn before(shuffle: &Shuffle, digested: bool) -> Before {
    Before {
        states: states(&shuffle.db),
        reports: green_reports(&shuffle.db).len() as i64,
        delivered: shuffle.delivered.len(),
        digest: digested.then(|| digest(&shuffle.db)),
        quiet: quiet(&shuffle.db),
        held_asleep: held_asleep(&shuffle.db),
        timeouts: shuffle
            .db
            .prepare(
                "SELECT asks.id, (SELECT count(*) FROM waits WHERE waits.task = asks.task
                   AND daemon AND fired IS NOT NULL)
                 FROM asks WHERE name LIKE 'ci-timeout-%' AND answer IS NULL AND withdrawn IS NULL",
            )
            .expect("asks read")
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("asks read")
            .map(|row| row.expect("asks read"))
            .collect(),
    }
}

/// A `ci-timeout` ask that an event withdraws on its own had a gate fire, or every gate of its
/// task green: a red check anywhere in a stack still reaches the agent (waits.md, Checks that
/// stay pending).
pub(super) fn timeout_withdrawn(db: &Connection, before: &Before) -> Option<String> {
    for (&ask, &fired) in &before.timeouts {
        let (withdrawn, now, open, green): (bool, i64, i64, i64) = db
            .query_row(
                "SELECT asks.withdrawn_reason IS 'sibling-fired',
                   (SELECT count(*) FROM waits WHERE waits.task = asks.task
                     AND daemon AND fired IS NOT NULL),
                   (SELECT count(*) FROM waits WHERE waits.task = asks.task AND daemon
                     AND kind = 'checks' AND fired IS NULL AND withdrawn IS NULL),
                   (SELECT count(*) FROM waits WHERE waits.task = asks.task AND daemon
                     AND kind = 'checks' AND fired IS NULL AND withdrawn IS NULL AND green IS 1)
                 FROM asks WHERE id = ?1",
                [ask],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("asks read");
        if withdrawn && now == fired && open != green {
            return Some(format!(
                "ask {ask} withdrew on green while {} of {open} gates are not green",
                open - green
            ));
        }
    }
    None
}

fn states(db: &Connection) -> BTreeMap<i64, String> {
    let mut statement = db
        .prepare("SELECT id, state FROM tasks")
        .expect("tasks read");
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("tasks read")
        .collect::<rusqlite::Result<_>>()
        .expect("tasks read")
}

/// The `is green` report lines of stacks, oldest first.
fn green_reports(db: &Connection) -> Vec<String> {
    let mut statement = db
        .prepare(
            "SELECT json_extract(data, '$.line') FROM inbox
             WHERE json_extract(data, '$.line') LIKE 'the stack of task % is green%' ORDER BY seq",
        )
        .expect("reports read");
    statement
        .query_map([], |row| row.get(0))
        .expect("reports read")
        .collect::<rusqlite::Result<_>>()
        .expect("reports read")
}

/// Every row of every table, hashed, so two states compare at once.
pub(super) fn digest(db: &Connection) -> String {
    let tables: Vec<String> = {
        let mut statement = db
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .expect("tables read");
        statement
            .query_map([], |row| row.get(0))
            .expect("tables read")
            .collect::<rusqlite::Result<_>>()
            .expect("tables read")
    };
    let mut hash = Sha256::new();
    for table in tables {
        let mut statement = db
            .prepare(&format!("SELECT * FROM \"{table}\""))
            .expect("rows read");
        let columns = statement.column_count();
        let mut rows = statement.query([]).expect("rows read");
        hash.update(table.as_bytes());
        while let Some(row) = rows.next().expect("a row") {
            for at in 0..columns {
                let value: rusqlite::types::Value = row.get(at).expect("a value");
                hash.update(format!("{value:?}\u{1f}").as_bytes());
            }
            hash.update(b"\x1e");
        }
    }
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The pull requests of `task`'s newest stack, the branches of its last stored result.
fn stack(shuffle: &Shuffle, task: i64) -> Vec<&Pull> {
    let Some(last) = shuffle
        .results
        .iter()
        .rev()
        .find(|pushed| pushed.task == task)
    else {
        return Vec::new();
    };
    last.branches
        .iter()
        .filter_map(|branch| {
            shuffle
                .github
                .pulls
                .iter()
                .rev()
                .find(|pull| pull.task == task && &pull.branch == branch)
        })
        .collect()
}

/// The commit the newest gate of `pull` is pinned to, or `Some(None)` for a lower gate. None before
/// any gate.
fn gate_pin(shuffle: &Shuffle, pull: &Pull) -> Option<Option<String>> {
    shuffle
        .db
        .query_row(
            "SELECT head_sha FROM waits WHERE task = ?1 AND daemon AND kind = 'checks'
               AND resource = ?2 ORDER BY id DESC LIMIT 1",
            params![pull.task, format!("github:{REPO}#{}", pull.number)],
            |row| row.get(0),
        )
        .optional()
        .expect("waits read")
}

/// The newest head of `pull` the daemon could know: the head of an event delivered after the
/// task's last result, pushed after the commit that result left on the branch, else that commit.
fn known_head(shuffle: &Shuffle, pull: &Pull) -> String {
    let results: Vec<_> = shuffle
        .results
        .iter()
        .filter(|pushed| pushed.task == pull.task)
        .collect();
    let after = results.last().map_or(0, |pushed| pushed.after);
    let at = |head: &str| pull.heads.iter().position(|known| known == head);
    let heard = |from: usize| {
        shuffle.delivered[from..]
            .iter()
            .rev()
            .filter(|message| message.data["pull_request"].as_u64() == Some(pull.number))
            .filter_map(|message| message.data["head_sha"].as_str())
            .filter_map(|head| at(head).map(|place| (place, head)))
    };
    // The worktree's commit, even when the daemon could not read it: GitHub's read then confirms it.
    let read = results
        .last()
        .and_then(|pushed| pushed.heads.get(&pull.branch))
        .and_then(|head| at(head));
    let pushed = pull
        .heads
        .iter()
        .rposition(|head| results.iter().any(|pushed| &pushed.commit == head));
    let gate = gate_pin(shuffle, pull);
    let pin = match &gate {
        Some(Some(sha)) => at(sha),
        _ => None,
    };
    // GitHub's read of a lower head since the result names what was pushed, once the pull request
    // had the worktree's commit as its head before the read's head. Events and reads interleave:
    // read `d` came after the first `d` messages.
    let first = |head: &str| {
        let events = shuffle
            .delivered
            .iter()
            .enumerate()
            .filter_map(|(place, message)| {
                (message.data["pull_request"].as_u64() == Some(pull.number)
                    && message.data["head_sha"].as_str() == Some(head))
                .then_some(2 * place + 1)
            });
        let reads = shuffle
            .reads
            .iter()
            .filter(|(_, number, sha)| *number == pull.number && sha == head)
            .map(|(delivered, _, _)| 2 * delivered);
        events.chain(reads).min()
    };
    let local = results
        .last()
        .and_then(|pushed| pushed.heads.get(&pull.branch));
    let fetched = shuffle
        .reads
        .iter()
        .rev()
        .find(|(delivered, number, _)| *delivered >= after && *number == pull.number)
        .filter(|(_, _, head)| {
            local.is_some_and(|local| first(local).is_some_and(|known| Some(known) < first(head)))
        })
        .and_then(|(_, _, head)| at(head))
        .filter(|_| gate == Some(None));
    // A gate pinned before the newest result does not hide the head that result left.
    let pinned = fetched.or_else(|| [pin, read, pushed].into_iter().flatten().max());
    match pinned {
        // A head pushed after the result's commit, that an event since the result named. A late
        // event of an older head moves nothing.
        Some(pinned) => heard(after)
            .filter(|(place, _)| *place > pinned)
            .max_by_key(|(place, _)| *place)
            .map_or_else(|| pull.heads[pinned].clone(), |(_, head)| head.to_owned()),
        // A pull request no result pushed reaches the daemon only through an event.
        None => heard(0)
            .next()
            .map_or_else(|| pull.head().to_owned(), |(_, head)| head.to_owned()),
    }
}

/// A task done on its checks has every open pull request of its stack green at its newest head,
/// and a stack is done only once none of its pull requests is open (waits.md, Done and checks).
fn done_on_checks(shuffle: &Shuffle, before: &Before) -> Option<String> {
    for (task, state) in states(&shuffle.db) {
        if state != "done" || before.states.get(&task).is_some_and(|was| was == "done") {
            continue;
        }
        let stack = stack(shuffle, task);
        let open: Vec<&&Pull> = stack
            .iter()
            .filter(|pull| pull.state == State::Open)
            .collect();
        if stack.len() > 1 && !open.is_empty() {
            return Some(format!(
                "task {task} is done while #{} of its stack of {} is open",
                open[0].number,
                stack.len()
            ));
        }
        for pull in open {
            let head = known_head(shuffle, pull);
            if !shuffle.github.green(&head) {
                return Some(format!(
                    "task {task} is done while the checks of #{} at its newest head {} are {:?}",
                    pull.number,
                    &head[..12],
                    shuffle.github.checks.get(&head)
                ));
            }
        }
    }
    None
}

/// A red check of a head that GitHub already replaced reopens no done task: the daemon reads the
/// head first, and tells only when the read fails (waits.md, Red checks with no wait).
fn replaced_red(shuffle: &Shuffle, before: &Before) -> Option<String> {
    let now = states(&shuffle.db);
    for message in &shuffle.delivered[before.delivered..] {
        if message.kind != priory_intake::intake::CHECKED || message.data["conclusion"] != "failure"
        {
            continue;
        }
        let number = message.data["pull_request"].as_u64();
        let Some(pull) = shuffle
            .github
            .pulls
            .iter()
            .find(|pull| Some(pull.number) == number)
        else {
            continue;
        };
        let sha = message.data["head_sha"].as_str().unwrap_or_default();
        let reopened = before
            .states
            .get(&pull.task)
            .is_some_and(|was| was == "done")
            && now.get(&pull.task).is_some_and(|state| state != "done");
        if reopened && pull.head() != sha {
            return Some(format!(
                "task {} reopened on a red check at {}, while GitHub's head of #{} is {}",
                pull.task,
                &sha[..12],
                pull.number,
                &pull.head()[..12]
            ));
        }
    }
    None
}

/// A stack's green report comes only when every open pull request of it is green at its newest
/// known head (waits.md, A stack of pull requests).
fn green_report(shuffle: &Shuffle, before: &Before) -> Option<String> {
    for line in green_reports(&shuffle.db)
        .iter()
        .skip(before.reports as usize)
    {
        let Some(task) = line
            .strip_prefix("the stack of task ")
            .and_then(|rest| rest.split_once(' '))
            .and_then(|(task, _)| task.parse::<i64>().ok())
        else {
            continue;
        };
        // Every open pull request of the task, also one its last result did not push.
        let open = shuffle
            .github
            .pulls
            .iter()
            .filter(|pull| pull.task == task && pull.state == State::Open);
        for pull in open {
            let head = known_head(shuffle, pull);
            if !shuffle.github.green(&head) {
                return Some(format!(
                    "{line:?} while #{} at {} has {:?}",
                    pull.number,
                    &head[..12],
                    shuffle.github.checks.get(&head)
                ));
            }
        }
    }
    None
}

/// An answer applies once, to the revision it named, or is refused with a line (waits.md, Asks
/// and answers).
fn answered(
    shuffle: &Shuffle,
    done: &Done,
    applied: &mut BTreeMap<(i64, i64), u32>,
) -> Option<String> {
    let answered = done.answered.as_ref()?;
    if answered.reply.is_err() || answered.held {
        return None;
    }
    if answered.revision != answered.current {
        return Some(format!(
            "ask {} took an answer to revision {} at revision {}",
            answered.ask, answered.revision, answered.current
        ));
    }
    let count = applied
        .entry((answered.ask, answered.revision))
        .or_default();
    *count += 1;
    if *count > 1 {
        return Some(format!(
            "ask {} took a second answer at revision {}",
            answered.ask, answered.revision
        ));
    }
    let stored = stored_answer(&shuffle.db, answered.ask, answered.revision);
    (stored.as_deref() != Some(answered.text.as_str())).then(|| {
        format!(
            "ask {} replied that {:?} applied at revision {}, and stores {stored:?}",
            answered.ask, answered.text, answered.revision
        )
    })
}

fn stored_answer(db: &Connection, ask: i64, revision: i64) -> Option<String> {
    db.query_row(
        "SELECT coalesce(
           (SELECT answer FROM ask_revisions WHERE ask = ?1 AND revision = ?2),
           (SELECT answer FROM asks WHERE id = ?1 AND revision = ?2))",
        [ask, revision],
        |row| row.get(0),
    )
    .optional()
    .expect("answers read")
    .flatten()
}

/// A held answer applies or is refused at the first pass after its deadline (waits.md, Held
/// answers).
fn held_answers(db: &Connection) -> Option<String> {
    db.query_row(
        "SELECT ask, answer, due FROM pending_answers
         WHERE outcome IS NULL AND due <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
        [],
        |row| {
            Ok(format!(
                "the held answer {:?} to ask {} is still held after its deadline {}",
                row.get::<_, String>(1)?,
                row.get::<_, i64>(0)?,
                row.get::<_, String>(2)?
            ))
        },
    )
    .optional()
    .expect("held answers read")
}

/// A held answer that applied is stored at the revision it was given to.
fn held_applied(db: &Connection) -> Option<String> {
    let mut statement = db
        .prepare("SELECT ask, revision, answer FROM pending_answers WHERE outcome = 'applied'")
        .expect("held answers read");
    let applied: Vec<(i64, i64, String)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .expect("held answers read")
        .collect::<rusqlite::Result<_>>()
        .expect("held answers read");
    applied.into_iter().find_map(|(ask, revision, answer)| {
        let stored = stored_answer(db, ask, revision);
        (stored.as_deref() != Some(answer.as_str())).then(|| {
            format!(
                "the held answer {answer:?} to ask {ask} applied, and revision {revision} stores {stored:?}"
            )
        })
    })
}

/// A task that has not ended waits on something that can end the wait: a run, a place in the
/// queue, an open wait, an open ask, a hold, a held answer, or a new head after a person's `stop`. A blocked task waits on a person
/// who sees it.
fn stuck(db: &Connection) -> Option<String> {
    db.query_row(
        "SELECT id, state, step FROM tasks
         WHERE state NOT IN ('done', 'failed', 'dropped', 'queued', 'ready', 'blocked')
           AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id AND ended IS NULL)
           AND NOT EXISTS (SELECT 1 FROM waits WHERE waits.task = tasks.id
             AND fired IS NULL AND withdrawn IS NULL)
           AND NOT EXISTS (SELECT 1 FROM asks WHERE asks.task = tasks.id
             AND answer IS NULL AND withdrawn IS NULL)
           AND NOT EXISTS (SELECT 1 FROM holds WHERE holds.task = tasks.id
             AND met IS NULL AND released IS NULL)
           AND NOT EXISTS (SELECT 1 FROM pending_answers JOIN asks ON asks.id = pending_answers.ask
             WHERE asks.task = tasks.id AND outcome IS NULL)
           AND NOT EXISTS (SELECT 1 FROM stopped_watches
             JOIN waits ON waits.id = stopped_watches.wait WHERE waits.task = tasks.id)",
        [],
        |row| {
            Ok(format!(
                "task {} is {} at {} with no run, queue place, wait, ask or hold",
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?
            ))
        },
    )
    .optional()
    .expect("tasks read")
}

/// On a log that gives back each message at once, no task still waits for its claim after a pass
/// (runners.md, When ownership applies).
fn unclaimed(shuffle: &Shuffle) -> Option<String> {
    shuffle.runner?;
    shuffle
        .db
        .query_row(
            "SELECT id, generation FROM tasks WHERE state IN ('queued', 'ready')
               AND reason = ?1 ORDER BY id LIMIT 1",
            [crate::runners::CLAIMING],
            |row| {
                Ok(format!(
                    "task {} at generation {} still waits for its claim on a log that answers",
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?
                ))
            },
        )
        .optional()
        .expect("tasks read")
}

/// A task asleep on its gates wakes on a red check at the head of an open pull request pinned to
/// one of its results, or a person is asked (waits.md, Done and checks).
fn red_sleeps(shuffle: &Shuffle) -> Option<String> {
    for (task, state) in states(&shuffle.db) {
        let open_ask: bool = shuffle
            .db
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM asks WHERE task = ?1
                   AND answer IS NULL AND withdrawn IS NULL)",
                [task],
                |row| row.get(0),
            )
            .expect("asks read");
        if state != "asleep" || open_ask {
            continue;
        }
        // A lower pull request's gate pins no commit, so only a pinned one counts.
        // A gate pinned to a commit not on its pull request waits for the head to reach it.
        let pinned = |pull: &Pull| match gate_pin(shuffle, pull) {
            Some(pin) => pin.is_some_and(|pin| pull.heads.contains(&pin)),
            None => shuffle
                .results
                .iter()
                .any(|pushed| pushed.task == task && pull.heads.contains(&pushed.commit)),
        };
        for pull in stack(shuffle, task).into_iter().filter(|pull| pinned(pull)) {
            let head = known_head(shuffle, pull);
            // The newest conclusion of each check heard for this head since the task's last
            // result, which answered any red before it.
            let after = shuffle
                .results
                .iter()
                .rev()
                .find(|pushed| pushed.task == pull.task)
                .map_or(0, |pushed| pushed.after);
            // The daemon follows the head its inbox saw last, even a late one of an older push.
            let last = shuffle.delivered[after..]
                .iter()
                .rev()
                .filter(|message| message.data["pull_request"].as_u64() == Some(pull.number))
                .find_map(|message| message.data["head_sha"].as_str());
            // A head the inbox saw before the result is one the result answered.
            let seen = shuffle.delivered[..after].iter().any(|message| {
                message.data["pull_request"].as_u64() == Some(pull.number)
                    && message.data["head_sha"].as_str() == Some(head.as_str())
            });
            if seen || last.is_some_and(|last| last != head) {
                continue;
            }
            let mut heard = BTreeMap::new();
            for (at, message) in shuffle.delivered.iter().enumerate().skip(after) {
                let data = &message.data;
                // An event delivered again is one the inbox already holds, from before the result.
                let again = shuffle.delivered[..at]
                    .iter()
                    .any(|old| old.id == message.id);
                if !again
                    && data["pull_request"].as_u64() == Some(pull.number)
                    && data["head_sha"].as_str() == Some(head.as_str())
                    && let (Some(name), Some(conclusion)) =
                        (data["name"].as_str(), data["conclusion"].as_str())
                {
                    heard.insert(name, conclusion);
                }
            }
            let red = heard
                .iter()
                .find(|(_, conclusion)| **conclusion == "failure");
            if pull.state == State::Open
                && let Some((name, _)) = red
            {
                return Some(format!(
                    "task {task} sleeps while check {name} of #{} at {} is red",
                    pull.number,
                    &head[..12]
                ));
            }
        }
    }
    None
}

/// The tasks asleep on a checks gate with nothing else open: no ask, run, queued prompt or hold.
fn quiet(db: &Connection) -> BTreeSet<i64> {
    db.prepare(
        "SELECT id FROM tasks WHERE state = 'asleep'
           AND EXISTS (SELECT 1 FROM waits WHERE task = tasks.id AND daemon AND kind = 'checks'
             AND fired IS NULL AND withdrawn IS NULL)
           AND NOT EXISTS (SELECT 1 FROM asks WHERE task = tasks.id
             AND answer IS NULL AND withdrawn IS NULL)
           AND NOT EXISTS (SELECT 1 FROM runs WHERE task = tasks.id AND ended IS NULL)
           AND NOT EXISTS (SELECT 1 FROM outbox WHERE task = tasks.id AND state = 'queued')
           AND NOT EXISTS (SELECT 1 FROM holds WHERE task = tasks.id
             AND met IS NULL AND released IS NULL)",
    )
    .expect("tasks read")
    .query_map([], |row| row.get(0))
    .expect("tasks read")
    .map(|row| row.expect("tasks read"))
    .collect()
}

/// A quiet task on one pull request is done once a step delivers a new event with every check
/// green at its result's commit (waits.md, Done and checks).
fn green_finishes(shuffle: &Shuffle, before: &Before) -> Option<String> {
    let states = states(&shuffle.db);
    for &task in &before.quiet {
        let [pull] = stack(shuffle, task)[..] else {
            continue;
        };
        let Some(pushed) = shuffle
            .results
            .iter()
            .rev()
            .find(|pushed| pushed.task == task)
        else {
            continue;
        };
        let green = shuffle.delivered[before.delivered..]
            .iter()
            .rev()
            .find(|message| message.data["pull_request"].as_u64() == Some(pull.number))
            .is_some_and(|message| {
                // An event delivered again is old news, which a later check may have replaced.
                let again = shuffle.delivered[..before.delivered]
                    .iter()
                    .any(|old| old.id == message.id);
                !again
                    && message.data["head_sha"].as_str() == Some(pushed.commit.as_str())
                    && message.data["conclusion"].as_str() == Some("success")
                    && message.data["pending"].as_u64() == Some(0)
                    && message.data["failing"].as_u64() == Some(0)
            });
        let state = states.get(&task).map_or("gone", String::as_str);
        // Any other pull request of the task, open or merged, makes a stack, done once all merged.
        let alone = shuffle
            .github
            .pulls
            .iter()
            .filter(|other| other.task == task)
            .count()
            == 1;
        if green && alone && pull.state == State::Open && state != "done" {
            return Some(format!(
                "task {task} is {state}, not done, on green checks of #{} at {}",
                pull.number,
                &pushed.commit[..12]
            ));
        }
    }
    None
}

/// No run hears one event line twice, and no question is open twice.
fn twice(db: &Connection) -> Option<String> {
    let news = db
        .query_row(
            // Only an event line is news: a run that ends two turns in text only hears the nudge twice.
            "SELECT run, text FROM outbox WHERE run IS NOT NULL
             AND instr(char(10) || text, char(10) || 'github.') > 0
             GROUP BY run, text HAVING count(*) > 1",
            [],
            |row| {
                Ok(format!(
                    "run {} hears {:?} twice",
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?
                ))
            },
        )
        .optional()
        .expect("outbox read");
    news.or_else(|| {
        db.query_row(
            "SELECT task, coalesce(name, question) FROM asks
             WHERE answer IS NULL AND withdrawn IS NULL
             GROUP BY task, coalesce(name, question) HAVING count(*) > 1",
            [],
            |row| {
                Ok(format!(
                    "task {} has two open asks {:?}",
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?
                ))
            },
        )
        .optional()
        .expect("asks read")
    })
}

/// A task's step and the ids of its queued prompts.
const AT: &str = "step || ' with prompts ' || coalesce((SELECT group_concat(id) FROM outbox
  WHERE outbox.task = tasks.id AND outbox.state = 'queued'), 'none')";

/// The tasks asleep under a hold, each with its step and the ids of its queued prompts.
fn held_asleep(db: &Connection) -> BTreeMap<i64, String> {
    db.prepare(&format!(
        "SELECT id, {AT} FROM tasks WHERE state = 'asleep'
           AND EXISTS (SELECT 1 FROM holds WHERE task = tasks.id AND released IS NULL)"
    ))
    .expect("tasks read")
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
    .expect("tasks read")
    .map(|row| row.expect("tasks read"))
    .collect()
}

/// Whether the step released a task asleep under its hold.
pub(super) fn released_asleep(before: &Before, done: &Done) -> bool {
    done.released
        .is_some_and(|task| before.held_asleep.contains_key(&task))
}

/// A release that finds a task asleep under its hold leaves it asleep at the same step with the
/// same queued prompts: what arrived during the hold woke it already (runs.md, Holding a running
/// task).
fn quiet_release(shuffle: &Shuffle, before: &Before, done: &Done) -> Option<String> {
    let task = done.released?;
    let was = before.held_asleep.get(&task)?;
    let (state, now): (String, String) = shuffle
        .db
        .query_row(
            &format!("SELECT state, {AT} FROM tasks WHERE id = ?1"),
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("tasks read");
    (state != "asleep" || &now != was).then(|| {
        format!(
            "the release of task {task}, asleep at {was} under its hold, left it {state} at {now}"
        )
    })
}

/// No task sleeps or ends while a person's say or answer waits in a queued prompt, unless the
/// words show on the open step ask it waits on, or the ended task's reason names them (runs.md,
/// A person's words before a result).
fn unheard(db: &Connection) -> Option<String> {
    db.query_row(
        "SELECT tasks.id, tasks.state, outbox.id FROM tasks JOIN outbox ON outbox.task = tasks.id
         LEFT JOIN says ON says.outbox = outbox.id
         WHERE outbox.state = 'queued' AND tasks.state IN ('asleep', 'done', 'failed', 'dropped')
           AND (says.said IS NOT NULL
             OR instr(char(10) || outbox.text, char(10) || 'Answer to ask ') > 0)
           AND NOT EXISTS (SELECT 1 FROM asks WHERE asks.task = tasks.id AND kind = 'step'
             AND answer IS NULL AND withdrawn IS NULL AND instr(asks.text, says.said) > 0)
           AND (tasks.state = 'asleep' OR instr(coalesce(tasks.reason, ''), 'no run read') = 0)",
        [],
        |row| {
            Ok(format!(
                "task {} is {} while a person's words wait in queued prompt {}",
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?
            ))
        },
    )
    .optional()
    .expect("outbox read")
}

/// The rules after a step and its pass. `unchanged` says the step must leave the state as it was.
pub(super) fn broken(
    shuffle: &Shuffle,
    before: &Before,
    done: &Done,
    unchanged: Option<&str>,
    applied: &mut BTreeMap<(i64, i64), u32>,
) -> Option<String> {
    if let Some(after) = unchanged
        && Some(after) != before.digest.as_deref()
    {
        return Some("the state changed on a step that must leave it as it was".to_owned());
    }
    done_on_checks(shuffle, before)
        .or_else(|| green_report(shuffle, before))
        .or_else(|| replaced_red(shuffle, before))
        .or_else(|| answered(shuffle, done, applied))
        .or_else(|| held_answers(&shuffle.db))
        .or_else(|| held_applied(&shuffle.db))
        .or_else(|| stuck(&shuffle.db))
        .or_else(|| unclaimed(shuffle))
        .or_else(|| red_sleeps(shuffle))
        .or_else(|| green_finishes(shuffle, before))
        .or_else(|| twice(&shuffle.db))
        .or_else(|| unheard(&shuffle.db))
        .or_else(|| quiet_release(shuffle, before, done))
        .or_else(|| unapproved_build(shuffle))
        .or_else(|| super::moves::broken(shuffle))
}

/// No build starts after a plan without a person's approval: an answer to the task's own approval
/// ask, or an earlier ask's option its asker marked, carried over while the plan held the bytes
/// that ask showed (asks.md, A plan approved before its task).
fn unapproved_build(shuffle: &Shuffle) -> Option<String> {
    const PERSON: &str = "coalesce(asks.answered_by, '') NOT IN ('auto', 'autopilot')
        AND coalesce(asks.answered_by, '') NOT LIKE 'agent:%'
        AND coalesce(asks.answered_by, '') NOT LIKE 'session:%'";
    for (task, hash) in &shuffle.builds {
        let asked: bool = shuffle
            .db
            .query_row(
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM asks WHERE task = ?1 AND kind = 'step'
                       AND answer = 'approved' AND withdrawn IS NULL AND {PERSON})"
                ),
                [task],
                |row| row.get(0),
            )
            .expect("asks read");
        let carried: bool = shuffle
            .db
            .query_row(
                &format!(
                    "SELECT EXISTS (SELECT 1 FROM plan_carries
                       JOIN asks ON asks.id = plan_carries.ask
                       JOIN ask_plan_options ON ask_plan_options.ask = asks.id
                     WHERE plan_carries.task = ?1 AND plan_carries.broken IS NULL
                       AND plan_carries.contents = json_array(?2) AND asks.withdrawn IS NULL
                       AND asks.answer IN (SELECT value FROM json_each(ask_plan_options.options))
                       AND NOT EXISTS (SELECT 1 FROM ask_comments WHERE ask_comments.ask = asks.id)
                       AND {PERSON})"
                ),
                params![task, hash],
                |row| row.get(0),
            )
            .expect("carries read");
        if !asked && !carried {
            return Some(format!(
                "task {task}'s build started on a plan of hash {hash:?} that no person approved"
            ));
        }
    }
    None
}
