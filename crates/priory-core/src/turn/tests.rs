use super::*;
use crate::state;
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use std::cell::Cell;

const NOW: &str = "2026-12-25T12:00:00Z";

fn now() -> Timestamp {
    NOW.parse().unwrap()
}

/// A state with task 1 in `state` at step `build`, changed at 10:00, and run 1 of it ended.
fn task(state: &str) -> Connection {
    let db = state::memory();
    db.execute_batch(&format!(
        "INSERT INTO tasks (key, workflow, step, state, trigger, source, changed, lane)
           VALUES ('cli:1', 'w', 'build', '{state}', 't', 'e', '2026-12-25T10:00:00Z', 'core');
         INSERT INTO runs (task, step, tmux, session, started, ended)
           VALUES (1, 'plan', 't', 's', '2026-12-25T09:00:00Z', '2026-12-25T09:30:00Z');"
    ))
    .unwrap();
    db
}

fn turn_of(db: &Connection, id: i64) -> Turn {
    Facts::read(db, &[id], now()).unwrap().task(id).unwrap()
}

fn said(turn: &Turn) -> (Party, Option<&str>, &str, Source) {
    (
        turn.party,
        turn.since.as_deref(),
        turn.why.as_str(),
        turn.on.kind,
    )
}

fn hold(db: &Connection, task: i64, kind: &str, columns: &str, values: &str) {
    db.execute_batch(&format!(
        "INSERT INTO holds (task, reason, kind, resume, created{columns})
           VALUES ({task}, 'one deploy a day', '{kind}', 'queued', '2026-12-25T11:00:00Z'{values})"
    ))
    .unwrap();
}

fn wait(db: &Connection, task: i64, kind: &str, columns: &str, values: &str) {
    db.execute_batch(&format!(
        "INSERT INTO waits (task, run, kind, created{columns})
           VALUES ({task}, 1, '{kind}', '2026-12-25T11:00:00Z'{values})"
    ))
    .unwrap();
}

fn ask(db: &Connection, task: i64, columns: &str, values: &str) {
    db.execute_batch(&format!(
        "INSERT INTO asks (task, run, step, kind, question, options, created{columns})
           VALUES ({task}, 1, 'build', 'agent', 'Which cluster?\nMore context.', '[\"a\",\"b\"]',
             '2026-12-25T11:30:00Z'{values})"
    ))
    .unwrap();
}

#[test]
fn each_task_state_gives_its_party_since_and_why() {
    let queued = task("queued");
    queued
        .execute_batch("UPDATE tasks SET reason = 'waits for its lane: 2 of 2 running'")
        .unwrap();
    assert_eq!(
        said(&turn_of(&queued, 1)),
        (
            Party::Room,
            Some("2026-12-25T10:00:00Z"),
            "waits for its lane: 2 of 2 running",
            Source::Queue
        )
    );
    let ready = task("ready");
    assert_eq!(said(&turn_of(&ready, 1)).2, "woken, waits to run");
    assert_eq!(said(&turn_of(&ready, 1)).0, Party::Room);

    let running = task("running");
    running
        .execute_batch(
            "INSERT INTO runs (task, step, tmux, session, started)
               VALUES (1, 'build', 't', 's', '2026-12-25T11:57:00Z')",
        )
        .unwrap();
    let turn = turn_of(&running, 1);
    assert_eq!(
        said(&turn),
        (
            Party::Agent,
            Some("2026-12-25T11:57:00Z"),
            "build, run 2, 3 min",
            Source::Run
        )
    );
    assert_eq!(turn.on.id, Some(2));
    assert_eq!(
        said(&turn_of(&task("running"), 1)),
        (
            Party::Agent,
            Some("2026-12-25T10:00:00Z"),
            "runs its build step",
            Source::Run
        )
    );

    let blocked = task("blocked");
    blocked
        .execute_batch("UPDATE tasks SET reason = 'the tests need a token\nand more'")
        .unwrap();
    assert_eq!(said(&turn_of(&blocked, 1)).0, Party::You);
    assert_eq!(said(&turn_of(&blocked, 1)).2, "the tests need a token");

    let failed = task("failed");
    failed
        .execute_batch(
            "UPDATE tasks SET reason = 'exit 1';
             INSERT INTO task_ends (task, generation, state, created, ended, run)
               VALUES (1, 1, 'failed', '2026-12-25T09:00:00Z', '2026-12-25T10:05:00Z', 1);",
        )
        .unwrap();
    assert_eq!(
        said(&turn_of(&failed, 1)),
        (
            Party::You,
            Some("2026-12-25T10:05:00Z"),
            "failed at build: exit 1",
            Source::End
        )
    );

    let done = task("done");
    done.execute_batch(
        "INSERT INTO pull_requests (task, resource, branch, base, state)
           VALUES (1, 'github:o/r#212', 'b', 'main', 'merged')",
    )
    .unwrap();
    assert_eq!(said(&turn_of(&done, 1)).0, Party::Nobody);
    assert_eq!(said(&turn_of(&done, 1)).2, "done: o/r#212 merged");
    assert_eq!(said(&turn_of(&task("dropped"), 1)).2, "dropped");
}

#[test]
fn an_asleep_or_held_task_takes_the_turn_of_what_it_waits_on() {
    let asleep = task("asleep");
    ask(&asleep, 1, "", "");
    assert_eq!(
        said(&turn_of(&asleep, 1)),
        (
            Party::You,
            Some("2026-12-25T11:30:00Z"),
            "Which cluster?",
            Source::Ask
        )
    );
    let asleep = task("asleep");
    wait(&asleep, 1, "checks", ", resource", ", 'github:o/r#212'");
    assert_eq!(
        said(&turn_of(&asleep, 1)),
        (
            Party::World,
            Some("2026-12-25T11:00:00Z"),
            "waits on CI of o/r#212",
            Source::Wait
        )
    );
    let held = task("held");
    hold(&held, 1, "person", "", "");
    assert_eq!(
        said(&turn_of(&held, 1)),
        (
            Party::You,
            Some("2026-12-25T11:00:00Z"),
            "held: one deploy a day",
            Source::Hold
        )
    );
}

#[test]
fn each_ask_gives_its_party() {
    let party = |columns: &str, values: &str, setup: &str| {
        let db = task("asleep");
        ask(&db, 1, columns, values);
        db.execute_batch(setup).unwrap();
        let turn = turn_of(&db, 1);
        (turn.party, turn.why)
    };
    assert_eq!(party("", "", ""), (Party::You, "Which cluster?".to_owned()));
    assert_eq!(
        party(", routed", ", 'lead-a'", ""),
        (Party::Agent, "with lead lead-a: Which cluster?".to_owned())
    );
    let window = "INSERT INTO autopilot_windows (setting, started, until, level, lanes)
      VALUES ('s', '2026-12-25T00:00:00Z', '2999-01-01T00:00:00Z', 'high', '[]');";
    assert_eq!(
        party("", "", window).0,
        Party::Agent,
        "autopilot answers it next"
    );
    let left = format!(
        "{window} INSERT INTO autopilot_asks (window, ask, revision, verdict, why)
           VALUES (1, 1, 1, 'left', 'its lane is not covered');"
    );
    assert_eq!(party("", "", &left).0, Party::You);
    let other_lane = "INSERT INTO autopilot_windows (setting, started, until, level, lanes)
      VALUES ('s', '2026-12-25T00:00:00Z', '2999-01-01T00:00:00Z', 'high', '[\"web\"]');";
    assert_eq!(party("", "", other_lane).0, Party::You);
    let review = format!("{window} INSERT INTO ask_reviews (ask) VALUES (1);");
    assert_eq!(party(", routed", ", 'lead-a'", &review).0, Party::You);
    assert_eq!(
        party(
            ", command",
            ", '{\"argv\":[\"deploy\"],\"runs\":[\"a\"]}'",
            window
        )
        .0,
        Party::You,
        "an ask that runs a command waits on a person"
    );
}

#[test]
fn a_re_asked_question_waits_since_its_new_revision() {
    let db = task("asleep");
    ask(&db, 1, "", "");
    db.execute_batch(
        "UPDATE asks SET revision = 2, question = 'Which zone?';
         UPDATE ask_revisions SET created = '2026-12-25T11:50:00Z' WHERE revision = 2;",
    )
    .unwrap();
    assert_eq!(
        said(&turn_of(&db, 1)),
        (
            Party::You,
            Some("2026-12-25T11:50:00Z"),
            "Which zone?",
            Source::Ask
        )
    );
}

#[test]
fn each_hold_kind_gives_its_party_and_why_with_the_reason_it_was_held_for() {
    let cases = [
        ("person", "", "", Party::You, "held: one deploy a day"),
        (
            "time",
            ", until",
            ", '2026-12-26T09:00:00Z'",
            Party::World,
            "held: one deploy a day, until 2026-12-26T09:00:00Z",
        ),
        (
            "merge",
            ", resource",
            ", 'github:o/r#3'",
            Party::World,
            "held: one deploy a day, waits for o/r#3 to merge",
        ),
        (
            "blockers",
            ", resource",
            ", 'linear:ENG-2'",
            Party::World,
            "held: one deploy a day, waits for ENG-2 to have no open blocker",
        ),
        (
            "issue",
            ", resource",
            ", 'linear:ENG-1'",
            Party::World,
            "held: one deploy a day, waits for ENG-1 to be Done",
        ),
        (
            "parked",
            ", resource",
            ", 'github:o/r#4'",
            Party::World,
            "held: one deploy a day, parked on o/r#4: a comment or review wakes it",
        ),
        (
            "task",
            ", target",
            ", 2",
            Party::Agent,
            "held: one deploy a day, waits for task cli:2 to end",
        ),
        (
            "merged",
            ", target",
            ", 2",
            Party::Agent,
            "held: one deploy a day, waits for cli:2's pull requests to merge",
        ),
        (
            "waiting",
            ", target",
            ", 2",
            Party::Agent,
            "held: one deploy a day, waits for cli:2 to wait on its pull request",
        ),
    ];
    for (kind, columns, values, party, why) in cases {
        let db = task("held");
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('cli:2', 'w', 'build', 'running', 't', 'e');",
        )
        .unwrap();
        hold(&db, 1, kind, columns, values);
        let turn = turn_of(&db, 1);
        assert_eq!((turn.party, turn.why.as_str()), (party, why), "{kind}");
        assert_eq!(turn.on.task, values.contains(", 2").then_some(2), "{kind}");
    }
}

#[test]
fn a_deploy_hold_and_a_hold_with_an_open_ask_give_theirs() {
    let db = task("held");
    hold(&db, 1, "time", "", "");
    db.execute_batch(
        "INSERT INTO deploy_holds (hold, repo, environment, give_up_days, give_up)
           VALUES (1, 'o/r', 'production', 3, '2026-12-28T00:00:00Z')",
    )
    .unwrap();
    assert_eq!(
        said(&turn_of(&db, 1)).2,
        "held: one deploy a day, waits for its commit to be live in production"
    );
    let db = task("held");
    ask(&db, 1, "", "");
    hold(&db, 1, "merge", ", resource, ask", ", 'github:o/r#3', 1");
    assert_eq!(
        turn_of(&db, 1).party,
        Party::You,
        "a merge hold alone is the world's"
    );
}

#[test]
fn each_wait_kind_gives_its_party_and_why() {
    let cases = [
        (
            "pull_request",
            ", resource",
            ", 'github:o/r#212'",
            Party::World,
            "waits on o/r#212",
        ),
        (
            "checks",
            ", resource",
            ", 'github:o/r#212'",
            Party::World,
            "waits on CI of o/r#212",
        ),
        (
            "review",
            ", resource",
            ", 'github:o/r#212'",
            Party::World,
            "waits for a review on o/r#212",
        ),
        (
            "time",
            ", until",
            ", '2026-12-26T09:00:00Z'",
            Party::World,
            "sleeps until 2026-12-26T09:00:00Z",
        ),
        (
            "task",
            ", target",
            ", 2",
            Party::Agent,
            "waits for task cli:2",
        ),
        (
            "linear_comment",
            ", resource",
            ", 'linear:ENG-1'",
            Party::World,
            "waits for a reply on ENG-1",
        ),
        (
            "linear_state",
            ", resource",
            ", 'linear:ENG-1'",
            Party::World,
            "waits for ENG-1 to change state",
        ),
        (
            "slack_reply",
            ", resource",
            ", 'slack:C1/1.2'",
            Party::World,
            "waits for a reply on C1/1.2",
        ),
        (
            "disk",
            ", bytes",
            ", 1",
            Party::Room,
            "waits for disk space",
        ),
    ];
    for (kind, columns, values, party, why) in cases {
        let db = task("asleep");
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('cli:2', 'w', 'build', 'running', 't', 'e');",
        )
        .unwrap();
        wait(&db, 1, kind, columns, values);
        let turn = turn_of(&db, 1);
        assert_eq!((turn.party, turn.why.as_str()), (party, why), "{kind}");
    }
}

#[test]
fn each_queue_reason_gives_its_party() {
    let cases = [
        ("waits: priory is paused", Party::You),
        ("no runner accepts it until 18:00", Party::Room),
        (
            "a person holds cli:1 until 2026-12-25T18:00:00Z",
            Party::You,
        ),
        (
            "waits: spend cap: lane core spent $12.40 of its day cap of $10.00",
            Party::You,
        ),
        ("waits: abbot lookout runs 2 workers", Party::Room),
        (
            "waits: abbot lookout paused by its breaker; the message starts a wake once a person answers its ask",
            Party::You,
        ),
        (
            "waits: usage cap: five_hour at 91% of its ceiling of 90%",
            Party::Room,
        ),
        (
            "waits: review limit: lane core has 5 pull requests waiting for a person, at the limit of 5",
            Party::You,
        ),
        (
            "waits: rollout window: batch 4 opened 3 pull requests in the last day, at the window of 3",
            Party::You,
        ),
        ("waits for its lane: 2 of 2 running", Party::Room),
        ("waits for its trigger: 1 of 1 running", Party::Room),
        ("waits for its claim to reach the log", Party::World),
        (
            "waits for agent lead: its shared session serves task 4",
            Party::Agent,
        ),
        (
            "waits for a cloud run to end: 2 of at most 2 run",
            Party::Room,
        ),
        (
            "waits for room: 1.0 GB of memory free, needs 4.0 GB and keeps 2.0 GB free",
            Party::Room,
        ),
        ("waits behind task 3, which waits for room", Party::Room),
        (
            "waits for main of o/r to turn green: test fail there too",
            Party::World,
        ),
        ("waits to fetch o/r: timed out", Party::World),
        (
            "waits for workflow ship, which the factory lacks",
            Party::You,
        ),
        ("first in the queue", Party::Room),
        ("queue position 4", Party::Room),
        ("runs its setup", Party::Agent),
        ("runs its resume", Party::Agent),
        ("makes its worktree", Party::Room),
        ("makes its detached checkout", Party::Room),
        (
            "runner desktop's filter !project=oss holds it until 18:00",
            Party::Room,
        ),
    ];
    for (reason, party) in cases {
        assert_eq!(queue_party(reason), Some(party), "{reason}");
    }
    assert_eq!(queue_party("waits for a sign"), None);
}

#[test]
fn a_reason_with_no_rule_waits_for_room_and_a_state_with_none_gives_no_turn() {
    let db = task("queued");
    db.execute_batch("UPDATE tasks SET reason = 'waits for a sign'")
        .unwrap();
    assert_eq!(queue_party("waits for a sign"), None);
    let facts = Facts::read(&db, &[1], now()).unwrap();
    assert_eq!(facts.task(1).unwrap().party, Party::Room);
    db.execute_batch("UPDATE tasks SET state = 'pondering'")
        .unwrap();
    let facts = Facts::read(&db, &[1], now()).unwrap();
    assert!(facts.task(1).is_err());
}

/// Every string literal of `path`, before its tests, that starts with one of `starts`.
fn literals(path: &str, starts: &[&str]) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap();
    let text = text.split("#[cfg(test)]").next().unwrap();
    let literal = regex::Regex::new(r#""((?:[^"\\]|\\.)*)""#).unwrap();
    literal
        .captures_iter(text)
        .map(|found| found[1].to_owned())
        .filter(|text| starts.iter().any(|start| text.starts_with(start)))
        .collect()
}

/// The top-level arguments of the call or macro whose opening bracket ends at `start`.
fn arguments(text: &str, start: usize) -> Vec<String> {
    let (mut depth, mut quoted, mut escaped) = (0, false, false);
    let (mut current, mut found) = (String::new(), vec![]);
    for c in text[start..].chars() {
        match (quoted, c) {
            (true, _) if escaped => escaped = false,
            (true, '\\') => escaped = true,
            (true, '"') => quoted = false,
            (false, '"') => quoted = true,
            (false, '(' | '[' | '{') => depth += 1,
            (false, ')' | ']' | '}') if depth == 0 => {
                found.push(current.trim().to_owned());
                return found;
            }
            (false, ')' | ']' | '}') => depth -= 1,
            (false, ',') if depth == 0 => {
                found.push(std::mem::take(&mut current).trim().to_owned());
                continue;
            }
            _ => {}
        }
        current.push(c);
    }
    found
}

/// Every place that writes a task's `reason`, as its file and the expression it writes, skipping
/// a statement that sets a state no queue reason belongs to.
fn reason_writes(root: &str) -> Vec<(String, String)> {
    let update = regex::Regex::new(
        r#"UPDATE tasks SET((?:[^"\\]|\\.)*?)\breason = \?(\d)((?:[^"\\]|\\.)*)""#,
    )
    .unwrap();
    let other =
        regex::Regex::new(r"state = '(held|done|dropped|blocked|asleep|failed|running)'").unwrap();
    let mut writes = vec![];
    for path in walk(&format!("{root}/src")) {
        if path.ends_with("tests.rs") || path.contains("/schema_v") {
            continue;
        }
        let file = path.split("/src/").last().unwrap().to_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        let text = text.split("#[cfg(test)]").next().unwrap();
        for found in update.captures_iter(text) {
            if other.is_match(&found[0]) {
                continue;
            }
            let at = found.get(0).unwrap().end();
            let Some(params) = text[at..].find("params![").filter(|params| *params < 400) else {
                continue;
            };
            let arguments = arguments(text, at + params + "params![".len());
            let index: usize = found[2].parse().unwrap();
            writes.push((file.clone(), arguments[index - 1].clone()));
        }
        for (at, _) in text.match_indices("set_reason(") {
            if text[..at].ends_with("fn ") {
                continue;
            }
            let arguments = arguments(text, at + "set_reason(".len());
            writes.push((file.clone(), arguments[2].clone()));
        }
    }
    writes
}

/// The text of the `&str` constant `path` names, searched in this crate and the runtime's.
fn constant(root: &str, path: &str) -> Option<String> {
    let name = path.rsplit("::").next()?;
    let pattern =
        regex::Regex::new(&format!(r#"const {name}: &str = "((?:[^"\\]|\\.)*)""#)).ok()?;
    let mut files = walk(&format!("{root}/src"));
    files.extend(walk(&format!("{root}/../priory-runtime/src")));
    files.iter().find_map(|file| {
        let text = std::fs::read_to_string(file).ok()?;
        Some(pattern.captures(&text)?[1].to_owned())
    })
}

#[test]
fn every_write_of_a_queue_reason_has_a_rule() {
    let root = env!("CARGO_MANIFEST_DIR");
    // The writes whose text a variable carries, which this test cannot read, and where it comes
    // from. Those that can be a queue reason come from the files the next test scans.
    let carried = BTreeSet::from([
        ("daemon/actions.rs", "&reason"), // filters, a person's claim, room, fetch: scanned
        ("daemon/actions.rs", "reason"),  // the same, through `wait_reason`
        ("daemon/starts.rs", "&reason"),  // a worktree's fetch or orphan wait: scanned
        ("state/admission.rs", "&reason"), // the start checks: scanned
        ("red_base.rs", "&reason"),       // a red base branch: scanned
        ("tools/wakes.rs", "&reason"),    // a missing workflow: scanned
        ("recipe.rs", "reason"),          // a recipe that runs: scanned
        ("state/open.rs", "reason"),      // set_reason itself
        ("state/routing.rs", "reason"),   // a pre script's stop, with its own state
        ("tools/steps.rs", "reason"),     // a result's reason, with the state it moves to
        ("tools/answers.rs", "line"),     // a stop answer's line: the task ends
        ("hold.rs", "format!(\"{prefix}{why}\")"), // a running task's hold for after its turn
        ("hold.rs", "format!(\"held: {why}\")"), // a held task
        ("hold.rs", "format!(\"{AFTER_TURN}{held}; {why}\")"), // a running task's protected hold
        ("hold.rs", "renoted"),           // a held task's release note
        ("state/delivery.rs", "format!(\"{WITHOUT_ENVRC}{why}\")"), // a running task
    ]);
    let literal = regex::Regex::new(r#"^&?(?:format!\()?"((?:[^"\\]|\\.)*)""#).unwrap();
    let placeholder = regex::Regex::new(r"\{[^}]*\}").unwrap();
    let mut seen = BTreeSet::new();
    let writes = reason_writes(root);
    for (file, expression) in &writes {
        if carried.contains(&(file.as_str(), expression.as_str())) {
            seen.insert((file.as_str(), expression.as_str()));
            continue;
        }
        let text = match literal.captures(expression) {
            Some(found) => found[1].to_owned(),
            None => constant(root, expression)
                .unwrap_or_else(|| panic!("{file}: cannot read the reason {expression}")),
        };
        let sample = placeholder.replace_all(&text, "x");
        assert!(
            queue_party(&sample).is_some(),
            "{file}: no rule for {text:?}"
        );
    }
    let stale: Vec<_> = carried.difference(&seen).collect();
    assert!(stale.is_empty(), "no longer written: {stale:?}");
    assert!(
        writes.len() > 20,
        "the scan found the writes: {}",
        writes.len()
    );
}

#[test]
fn every_queue_reason_the_start_checks_write_has_a_rule() {
    let root = env!("CARGO_MANIFEST_DIR");
    // The files whose text the carried writes above take. This scan reads their literals by
    // their first words, so it cannot see a queue reason that starts with any other word.
    let files = [
        "src/state/admission.rs",
        "src/starts.rs",
        "src/cloud.rs",
        "src/room.rs",
        "src/spend.rs",
        "src/review.rs",
        "src/plan_usage.rs",
        "src/abbots/caps/ledger.rs",
        "src/abbots/projects.rs",
        "src/person_claims.rs",
        "src/runners/outbox.rs",
        "src/runners/requests.rs",
        "src/daemon/tending.rs",
        "src/daemon/actions.rs",
        "src/red_base.rs",
        "src/tools/wakes.rs",
        "src/connectors.rs",
        "src/suppress.rs",
        "src/recipe.rs",
        "src/daemon/making.rs",
        "../priory-runtime/src/runtime/checkouts.rs",
    ];
    // Prefixes the code tests for, or `waits: ` before a cap's own line, which the cases above give.
    let parts = [
        "waits",
        "waits: {}",
        "waits: {reason}",
        "waits: {hold}: ",
        "waits for its {kind}: ",
        "waits for room: ",
        "waits behind",
        "waits for room",
    ];
    let starts = [
        "waits",
        "no runner",
        "a person holds",
        "stopped for",
        "checks its",
        "runs its",
        "makes its",
        "runner {runner}'s filter",
    ];
    let placeholder = regex::Regex::new(r"\{[^}]*\}").unwrap();
    let mut seen = 0;
    for file in files {
        for text in literals(&format!("{root}/{file}"), &starts) {
            seen += 1;
            if parts.contains(&text.as_str()) {
                continue;
            }
            let sample = placeholder.replace_all(&text, "x");
            let sample = sample
                .replace("waits for its x: ", "waits for its lane: ")
                .replace("waits: x: ", "waits: review limit: ")
                .replace("x's filter", "desktop's filter");
            assert!(
                queue_party(&sample).is_some(),
                "{file}: no rule for {text:?}"
            );
        }
    }
    assert!(seen > 40, "the scan found the reasons: {seen}");
}

#[test]
fn every_task_state_hold_kind_wait_kind_and_desk_kind_has_a_rule() {
    let root = env!("CARGO_MANIFEST_DIR");
    let set = regex::Regex::new(r"UPDATE tasks SET[^;]*?\bstate = '([a-z]+)'").unwrap();
    let mut written = BTreeSet::from(["queued".to_owned()]);
    for entry in walk(&format!("{root}/src")) {
        if entry.ends_with("tests.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&entry).unwrap();
        let text = text.split("#[cfg(test)]").next().unwrap();
        written.extend(set.captures_iter(text).map(|found| found[1].to_owned()));
    }
    for state in &written {
        assert!(
            STATES.contains(&state.as_str()),
            "no rule for task state {state}"
        );
    }

    let db = state::memory();
    let kinds = |table: &str| -> Vec<String> {
        let sql: String = db
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = ?1",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        let check = sql.split("kind IN").nth(1).unwrap();
        let list = &check[..check.find(')').unwrap()];
        regex::Regex::new(r"'([a-z_]+)'")
            .unwrap()
            .captures_iter(list)
            .map(|found| found[1].to_owned())
            .collect()
    };
    let facts = Facts::read(&db, &[], now()).unwrap();
    for kind in kinds("holds") {
        let hold = Hold {
            id: 1,
            kind: kind.clone(),
            reason: "r".into(),
            until: None,
            target: None,
            resource: None,
            created: NOW.into(),
            ask: None,
            environment: None,
            met: false,
        };
        assert!(
            facts.hold(&hold, true).is_ok(),
            "no rule for hold kind {kind}"
        );
    }
    for kind in kinds("waits") {
        let wait = Wait {
            id: 1,
            kind: kind.clone(),
            resource: None,
            until: None,
            target: None,
            created: NOW.into(),
        };
        assert!(
            facts.wait(&wait, true).is_ok(),
            "no rule for wait kind {kind}"
        );
    }

    let serve = std::fs::read_to_string(format!("{root}/../../docs/reference/serve.md")).unwrap();
    let row = serve
        .lines()
        .find(|line| line.starts_with("| `kind` | string | `ask`"))
        .unwrap();
    let documented = regex::Regex::new(r"`([a-z]+)`").unwrap();
    for found in documented.captures_iter(row).skip(1) {
        let kind = &found[1];
        if kind == "string" {
            continue;
        }
        assert!(DESK_KINDS.contains(&kind), "no rule for desk kind {kind}");
        let item = json!({ "kind": kind, "task": null, "id": 1, "since": NOW, "what": "w" });
        assert!(
            desk_turn(&facts, &Reports::default(), &BTreeSet::new(), &item).is_ok()
                || kind == "ask",
            "desk kind {kind}"
        );
    }
}

fn walk(dir: &str) -> Vec<String> {
    let mut files = vec![];
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(walk(path.to_str().unwrap()));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path.to_str().unwrap().to_owned());
        }
    }
    files
}

#[test]
fn of_two_parties_at_once_the_first_in_precedence_wins() {
    // you over agent: a running task whose agent asked.
    let db = task("running");
    db.execute_batch("INSERT INTO runs (task, step, tmux, session) VALUES (1, 'build', 't', 's')")
        .unwrap();
    ask(&db, 1, "", "");
    assert_eq!(turn_of(&db, 1).party, Party::You);
    // agent over world: a running task with a wait stored before its turn ends.
    let db = task("running");
    db.execute_batch("INSERT INTO runs (task, step, tmux, session) VALUES (1, 'build', 't', 's')")
        .unwrap();
    wait(&db, 1, "time", ", until", ", '2026-12-26T00:00:00Z'");
    assert_eq!(turn_of(&db, 1).party, Party::Agent);
    // agent over world: a running task with a hold for later.
    let db = task("running");
    db.execute_batch("INSERT INTO runs (task, step, tmux, session) VALUES (1, 'build', 't', 's')")
        .unwrap();
    hold(&db, 1, "person", "", "");
    assert_eq!(turn_of(&db, 1).party, Party::Agent);
    // you over world: a hold on a person and a time.
    let db = task("held");
    hold(&db, 1, "time", ", until", ", '2026-12-26T00:00:00Z'");
    hold(&db, 1, "person", "", "");
    assert_eq!(turn_of(&db, 1).why, "held: one deploy a day");
    // world over room: asleep on a pull request and on disk.
    let db = task("asleep");
    wait(&db, 1, "disk", ", bytes", ", 1");
    wait(&db, 1, "checks", ", resource", ", 'github:o/r#1'");
    assert_eq!(turn_of(&db, 1).party, Party::World);
    // you over room, and agent over room: a queued task with an ask, then a routed one.
    let db = task("queued");
    ask(&db, 1, "", "");
    assert_eq!(turn_of(&db, 1).party, Party::You);
    db.execute_batch("UPDATE asks SET routed = 'lead-a'")
        .unwrap();
    assert_eq!(turn_of(&db, 1).party, Party::Agent);
    // Within one party, the oldest wins.
    let db = task("asleep");
    wait(&db, 1, "checks", ", resource", ", 'github:o/r#1'");
    db.execute_batch(
        "INSERT INTO waits (task, run, kind, resource, created)
           VALUES (1, 1, 'review', 'github:o/r#2', '2026-12-25T08:00:00Z')",
    )
    .unwrap();
    assert_eq!(turn_of(&db, 1).why, "waits for a review on o/r#2");
}

#[test]
fn a_chain_of_holds_copies_one_step_and_a_cycle_stops() {
    let db = task("held");
    db.execute_batch(
        "INSERT INTO tasks (key, workflow, step, state, trigger, source)
           VALUES ('cli:2', 'w', 'build', 'held', 't', 'e'), ('cli:3', 'w', 'build', 'held', 't', 'e');",
    )
    .unwrap();
    hold(&db, 1, "task", ", target", ", 2");
    hold(&db, 2, "task", ", target", ", 3");
    hold(&db, 3, "person", "", "");
    let facts = Facts::read(&db, &[1, 2, 3], now()).unwrap();
    let first = facts.task(1).unwrap();
    assert_eq!((first.party, first.on.task), (Party::World, Some(2)));
    assert_eq!(facts.task(2).unwrap().party, Party::You);

    let db = task("held");
    db.execute_batch(
        "INSERT INTO tasks (key, workflow, step, state, trigger, source)
           VALUES ('cli:2', 'w', 'build', 'held', 't', 'e');",
    )
    .unwrap();
    hold(&db, 1, "task", ", target", ", 2");
    hold(&db, 2, "merged", ", target", ", 1");
    let facts = Facts::read(&db, &[1, 2], now()).unwrap();
    assert_eq!(facts.task(1).unwrap().party, Party::World);
    assert_eq!(facts.task(2).unwrap().party, Party::World);
}

#[test]
fn another_runners_task_is_a_persons_turn_once_its_lease_lapsed() {
    let db = state::memory();
    let alive = now().as_second() - 60;
    db.execute_batch(&format!(
        "INSERT INTO leases (runner, alive) VALUES ('desktop', {alive}), ('laptop', 0)"
    ))
    .unwrap();
    let mut leases = Leases::new(&db, now());
    let row = |runner: &str, state: &str| {
        json!({ "id": null, "runner": runner, "state": state, "since": "2026-12-25T11:00:00Z",
                "last_seen": "2026-12-25T10:00:00Z", "reason": null })
    };
    let live = remote(&row("desktop", "running"), None, &mut leases)
        .unwrap()
        .unwrap();
    assert_eq!(
        said(&live),
        (
            Party::Agent,
            Some("2026-12-25T11:00:00Z"),
            "running on desktop",
            Source::Claim
        )
    );
    let lapsed = remote(&row("laptop", "running"), None, &mut leases)
        .unwrap()
        .unwrap();
    assert_eq!(
        said(&lapsed),
        (
            Party::You,
            Some("2026-12-25T10:00:00Z"),
            "laptop was last seen 2 h ago; it may still run this task",
            Source::Lease
        )
    );
    let done = remote(&row("laptop", "done"), None, &mut leases)
        .unwrap()
        .unwrap();
    assert_eq!(done.party, Party::Nobody, "an ended task stays ended");
    let unaccepted = json!({ "id": null, "runner": null, "state": null, "since": NOW,
        "reason": "no runner accepts it until 18:00" });
    assert_eq!(
        remote(&unaccepted, None, &mut leases)
            .unwrap()
            .unwrap()
            .party,
        Party::Room
    );
}

#[test]
fn a_why_is_one_line_of_at_most_200_characters() {
    let long = format!("{}\nsecond line", "word ".repeat(80));
    let why = clip(&long);
    assert!(why.chars().count() <= WHY_CHARS);
    assert!(!why.contains('\n'));
    assert!(why.ends_with('\u{2026}'));
    let db = task("blocked");
    db.execute_batch(&format!("UPDATE tasks SET reason = '{long}'"))
        .unwrap();
    assert!(turn_of(&db, 1).why.chars().count() <= WHY_CHARS);
}

thread_local! {
    static STATEMENTS: Cell<usize> = const { Cell::new(0) };
}

fn counted(event: TraceEvent<'_>) {
    if let TraceEvent::Stmt(..) = event {
        STATEMENTS.set(STATEMENTS.get() + 1);
    }
}

#[test]
fn the_turns_read_as_many_statements_for_50_tasks_as_for_5() {
    let statements = |tasks: i64| {
        let db = state::memory();
        for id in 1..=tasks {
            db.execute_batch(&format!(
                "INSERT INTO tasks (key, workflow, step, state, trigger, source)
                   VALUES ('cli:{id}', 'w', 'build', 'held', 't', 'e');
                 INSERT INTO runs (task, step, tmux, session) VALUES ({id}, 'plan', 't', 's{id}');
                 INSERT INTO holds (task, reason, kind, resume, target)
                   VALUES ({id}, 'r', 'task', 'queued', {});
                 INSERT INTO waits (task, run, kind, resource) VALUES ({id}, {id}, 'checks', 'r');
                 INSERT INTO asks (task, run, step, kind, question, options)
                   VALUES ({id}, {id}, 'build', 'agent', 'q', '[]');",
                (id - 1).max(1)
            ))
            .unwrap();
        }
        let mut rows: Vec<Value> = (1..=tasks).map(|id| json!({ "id": id })).collect();
        STATEMENTS.set(0);
        db.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(counted));
        attach(&db, &mut rows, "id", None).unwrap();
        db.trace_v2(TraceEventCodes::empty(), None);
        assert!(rows.iter().all(|row| row["turn"]["party"] == "you"));
        STATEMENTS.get()
    };
    assert_eq!(statements(5), statements(50));
}

#[test]
fn the_task_listing_carries_each_tasks_turn() {
    let db = task("held");
    hold(&db, 1, "person", "", "");
    let listed = crate::listing::tasks(&db, None, None, &[], true).unwrap();
    assert_eq!(
        listed["tasks"][0]["turn"],
        json!({ "party": "you", "since": "2026-12-25T11:00:00Z", "why": "held: one deploy a day",
                "on": { "kind": "hold", "id": 1, "task": null } })
    );
}

#[test]
fn a_run_held_on_its_pane_waits_on_a_person_and_says_why() {
    let db = task("running");
    db.execute_batch(
        "INSERT INTO runs (task, step, tmux, session) VALUES (1, 'build', 't', 's2');
         INSERT INTO run_dialogs (run, since) VALUES (2, '2026-12-25T11:00:00Z');",
    )
    .unwrap();
    assert_eq!(
        said(&turn_of(&db, 1)),
        (
            Party::You,
            Some("2026-12-25T11:00:00Z"),
            "a dialog on the agent's pane holds its prompt back",
            Source::Run
        )
    );
    let db = task("running");
    db.execute_batch(
        "INSERT INTO runs (task, step, tmux, session) VALUES (1, 'build', 't', 's2');
         INSERT INTO outbox (task, run, text, state, attempted)
           VALUES (1, 2, 'Go on.', 'uncertain', '2026-12-25T11:10:00Z');",
    )
    .unwrap();
    assert_eq!(
        turn_of(&db, 1).why,
        "a prompt was typed but never confirmed"
    );
}

#[test]
fn an_ask_a_model_still_weighs_is_an_agents_turn() {
    let db = task("asleep");
    ask(&db, 1, "", "");
    db.execute_batch("INSERT INTO ask_weighs (ask, revision) VALUES (1, 1)")
        .unwrap();
    assert_eq!(
        (turn_of(&db, 1).party, turn_of(&db, 1).why),
        (Party::Agent, "a model weighs it: Which cluster?".to_owned())
    );
}

#[test]
fn a_copied_party_waits_since_the_later_time_and_a_pause_since_the_pause() {
    let db = task("held");
    db.execute_batch(
        "INSERT INTO tasks (key, workflow, step, state, trigger, source)
           VALUES ('cli:2', 'w', 'build', 'blocked', 't', 'e');
         UPDATE tasks SET changed = '2026-12-25T11:40:00Z' WHERE id = 2;",
    )
    .unwrap();
    hold(&db, 1, "task", ", target", ", 2");
    let turn = turn_of(&db, 1);
    assert_eq!(
        (turn.party, turn.since.as_deref()),
        (Party::You, Some("2026-12-25T11:40:00Z"))
    );

    let db = task("held");
    ask(&db, 1, "", "");
    hold(&db, 1, "merge", ", resource, ask", ", 'github:o/r#3', 1");
    let turn = turn_of(&db, 1);
    assert_eq!(
        said(&turn),
        (
            Party::You,
            Some("2026-12-25T11:30:00Z"),
            "Which cluster?",
            Source::Ask
        )
    );

    let db = task("queued");
    db.execute_batch(
        "UPDATE tasks SET reason = 'waits: priory is paused';
         INSERT INTO pause (id, reason, since) VALUES (1, 'release', '2026-12-25T08:00:00Z');",
    )
    .unwrap();
    assert_eq!(said(&turn_of(&db, 1)).1, Some("2026-12-25T08:00:00Z"));
}

#[test]
fn a_why_leaves_out_a_recipes_output() {
    let db = task("failed");
    db.execute_batch(
        "UPDATE tasks SET reason = 'setup exited 1. Its output ended with: token=abc'",
    )
    .unwrap();
    assert_eq!(turn_of(&db, 1).why, "failed at build: setup exited 1.");
}

#[test]
fn another_runners_task_on_an_open_ask_waits_on_a_person_or_its_lead() {
    let db = state::memory();
    let alive = priory_runtime::clock::wall().as_second() - 60;
    db.execute_batch(&format!(
        "INSERT INTO leases (runner, alive) VALUES ('desktop', {alive});
         INSERT INTO remote_asks (runner, ask, version, data) VALUES ('desktop', 4, 1,
           '{{\"key\": \"cli:9\", \"state\": \"open\", \"question\": \"Ship it?\",
             \"since\": \"2026-12-25T11:20:00Z\"}}');"
    ))
    .unwrap();
    let mut rows = vec![
        json!({ "id": null, "runner": "desktop", "key": "cli:9", "state": "asleep",
        "since": "2026-12-25T11:00:00Z", "last_seen": NOW }),
    ];
    attach(&db, &mut rows, "id", None).unwrap();
    assert_eq!(
        rows[0]["turn"],
        json!({ "party": "you", "since": "2026-12-25T11:20:00Z", "why": "on desktop: Ship it?",
                "on": { "kind": "ask", "id": null, "task": null } })
    );
    db.execute_batch("UPDATE remote_asks SET data = json_set(data, '$.routed_to', 'lead-a')")
        .unwrap();
    attach(&db, &mut rows, "id", None).unwrap();
    assert_eq!(rows[0]["turn"]["party"], "agent");
}

fn desk_of(db: &Connection, items: &mut [Value]) {
    attach_desk(db, &mut [items]).unwrap();
}

#[test]
fn another_runners_ask_on_the_desk_says_its_question_without_the_options() {
    let db = state::memory();
    let mut items = vec![
        json!({ "kind": "ask", "id": "laptop:3", "task": null, "runner": "laptop",
        "since": NOW, "question": "Split the migration?",
        "what": "Split the migration? [\"split it\",\"keep one\"]" }),
    ];
    desk_of(&db, &mut items);
    assert_eq!(items[0]["turn"]["why"], "on laptop: Split the migration?");
}

#[test]
fn only_the_newest_unread_report_of_a_source_waits_on_a_person() {
    let db = task("running");
    db.execute_batch(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
           ('a', 'priory.report', 'bonjour', '2026-12-24T08:00:00Z',
             '{\"line\": \"Good morning, Monday\", \"task\": 1}', '[]', 'routed'),
           ('b', 'priory.report', 'bonjour', '2026-12-25T08:00:00Z',
             '{\"line\": \"Good morning, Tuesday\", \"task\": 1}', '[]', 'routed');
         INSERT INTO reports (task, revision, report, put) VALUES (1, 1,
           '{\"sections\": [{\"id\": \"s\", \"title\": \"S\", \"rows\": [
              {\"pick\": {\"id\": \"p1\", \"options\": [\"a\"], \"chosen\": null}},
              {\"pick\": {\"id\": \"p2\", \"options\": [\"a\"], \"chosen\": \"a\"}},
              {\"pick\": {\"id\": \"p3\", \"options\": [\"a\"]}}]}]}', 'now');",
    )
    .unwrap();
    let mut items = vec![
        json!({ "kind": "report", "id": 1, "task": 1, "since": "2026-12-24T08:00:00Z" }),
        json!({ "kind": "report", "id": 2, "task": 1, "since": "2026-12-25T08:00:00Z" }),
    ];
    desk_of(&db, &mut items);
    assert_eq!(items[0]["turn"]["party"], "nobody");
    assert_eq!(items[1]["turn"]["party"], "you");
    assert_eq!(
        items[1]["turn"]["why"],
        "Good morning, Tuesday: 2 picks wait on you"
    );
}

#[test]
fn a_retired_worktree_and_a_claimed_key_take_the_turn_that_acts_on_them() {
    let db = task("asleep");
    wait(&db, 1, "checks", ", resource", ", 'github:o/r#1'");
    let mut items = vec![
        json!({ "kind": "retired", "id": 1, "task": 1, "since": NOW, "what": "removed" }),
        json!({ "kind": "worktree", "id": "/w/a", "task": 1, "since": null, "what": "stays" }),
        json!({ "kind": "worktree", "id": "/w/b", "task": null, "since": null, "what": "stays" }),
        json!({ "kind": "queue", "id": "cli:4", "task": null, "since": null,
                "what": "claimed by sam: a person holds cli:4 until 2026-12-25T18:00:00Z" }),
    ];
    desk_of(&db, &mut items);
    let parties: Vec<_> = items
        .iter()
        .map(|item| item["turn"]["party"].clone())
        .collect();
    assert_eq!(
        parties,
        [json!("world"), json!("world"), json!("you"), json!("you")]
    );
}
mod holds;
mod queue;
