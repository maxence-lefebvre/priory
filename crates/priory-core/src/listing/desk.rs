//! The desk: its items, their ranking, and what comes next.

use super::{
    ASK_ID, LETS, before_day, by_id, desk_items, dropped_requests, outsider_events, owner,
    parse_back_early, risk_estimates, rows, unheard_events, unrouted_resources,
};
use crate::{post, stall, state, sweep};
use jiff::Timestamp;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

/// The person a desk is for when no one is named.
pub const ME: &str = "me";

/// Why an alarm ranks first.
const ALARM: &str = "work stopped and waits on a person";

/// The priorities, first to last.
const PRIORITIES: [&str; 4] = ["alarm", "warning", "caution", "info"];

/// Why an item ranks where it does when nothing more specific says so.
const WAITS: &str = "it waits on a person";

/// An open ask's order inside the warnings, first to last, each with why it ranks there.
/// Irreversible and review asks share a place, and every other warning ranks after the asks.
const ASKS: [(&str, usize, &str); 4] = [
    (
        "irreversible",
        0,
        "its answer lets an irreversible step run",
    ),
    ("review", 0, "it reviews a pull request"),
    ("plan", 1, "it approves a plan"),
    ("ask", 2, WAITS),
];

/// Whether an item ranks: the queue and batch rows never do.
fn ranks(item: &Value) -> bool {
    !matches!(item["kind"].as_str(), Some("queue" | "batch"))
}

/// Whether a ranked item can be the desk's `next`: an alarm, a warning or a to-do.
fn can_be_next(item: &Value) -> bool {
    matches!(item["priority"].as_str(), Some("alarm" | "warning")) || item["kind"] == "todo"
}

/// What waits on a person, best first: by priority, unacknowledged first inside each priority,
/// asks first inside the warnings in `ASKS` order, then oldest first. The queue, batches, planned
/// holds and snoozed items never rank. Each item gains `why` and keeps its `title`.
fn rank(items: &[Value]) -> Vec<Value> {
    let mut ranked: Vec<((usize, bool, usize), Value)> = items
        .iter()
        .filter(|item| ranks(item) && item["snoozed_until"].is_null() && item["planned"].is_null())
        .map(|item| {
            let priority = PRIORITIES
                .iter()
                .position(|priority| item["priority"] == *priority)
                .unwrap_or(PRIORITIES.len());
            let (order, why) = match ASKS.iter().find(|(order, ..)| item["ask_order"] == *order) {
                Some((_, order, why)) => (*order, *why),
                None if item["priority"] == "alarm" => (0, ALARM),
                None if item["kind"] == "todo" => (ASKS.len(), "a to-do of yours"),
                None => (ASKS.len(), WAITS),
            };
            let acknowledged = !item["acknowledged_by"].is_null();
            let mut item = item.clone();
            let object = item.as_object_mut().expect("rows are objects");
            object.remove("ask_order");
            keep_mark(object);
            let acts = object.remove("acts").filter(|acts| !acts.is_null());
            object.insert("why".to_owned(), acts.unwrap_or(json!(why)));
            ((priority, acknowledged, order), item)
        })
        .collect();
    ranked.sort_by(|(a, x), (b, y)| (a, x["since"].as_str()).cmp(&(b, y["since"].as_str())));
    ranked.into_iter().map(|(_, item)| item).collect()
}

/// The desk's `next` at `now`: the first ranked alarm, warning or to-do, if any waits on a person.
pub(crate) fn next(db: &Connection, now: Timestamp) -> rusqlite::Result<Option<Value>> {
    let mut items = rows(db, &desk_items(), [])?;
    let items = items.as_array_mut().expect("rows are an array");
    stall::escalate(items, now);
    crate::jam::words(db, items, now)?;
    ask_facts(db, items)?;
    crate::suppress::intake(db, items)?;
    Ok(rank(items).into_iter().find(can_be_next))
}

/// Drops the fields an item carries only for ranking and notifications.
fn unlisted(item: &mut Value) {
    let item = item.as_object_mut().expect("rows are objects");
    item.remove("ask_order");
    item.remove("acts");
    // A jam's title is the sentence its row draws, since its `what` lists the holders too.
    if item.get("kind").is_none_or(|kind| kind != "jam") {
        item.remove("title");
    }
    keep_mark(item);
}

/// Drops the `mark` of an item that takes no Seen. An alarm or a warning keeps it, which
/// `POST /api/ack` sends back, so a Seen applies only to the occurrence the page showed.
fn keep_mark(item: &mut serde_json::Map<String, Value>) {
    let seen = matches!(
        item.get("priority").and_then(Value::as_str),
        Some("alarm" | "warning")
    );
    if !seen {
        item.remove("mark");
    }
}

/// The alarms, and the asks no lead holds, that no person acknowledged or snoozed at `now`, each
/// with its `mark`: what the daemon tells again.
pub(crate) fn unseen(db: &Connection, now: Timestamp) -> rusqlite::Result<Vec<Value>> {
    let mut items = rows(db, &desk_items(), [])?;
    let items = items.as_array_mut().expect("rows are an array");
    stall::escalate(items, now);
    crate::jam::words(db, items, now)?;
    crate::suppress::intake(db, items)?;
    let routed = by_id(
        db,
        concat!(
            "SELECT ",
            ask_id!(),
            " AS id, routed IS NOT NULL AS routed FROM asks WHERE ",
            ask_id!(),
            " IN (SELECT value FROM json_each(?1)) ORDER BY asks.id"
        ),
        &ask_ids(items),
    )?;
    let mut unseen = Vec::new();
    for item in items.drain(..) {
        if !item["snoozed_until"].is_null() || !item["acknowledged_by"].is_null() {
            continue;
        }
        let ask = item["kind"] == "ask"
            && routed
                .get(&item["id"].to_string())
                .is_none_or(|row| row["routed"] != 1);
        if item["priority"] == "alarm" || ask {
            unseen.push(item);
        }
    }
    Ok(unseen)
}

/// The title and task of the desk's `kind` item `id` while it is an alarm at `now` and no one
/// snoozed it, for a push.
pub(crate) fn alarm(
    db: &Connection,
    kind: &str,
    id: &Value,
    now: Timestamp,
) -> rusqlite::Result<Option<(String, Option<i64>)>> {
    let mut items = rows(db, &desk_items(), [])?;
    let items = items.as_array_mut().expect("rows are an array");
    stall::escalate(items, now);
    crate::jam::words(db, items, now)?;
    Ok(items
        .iter()
        .find(|item| {
            item["kind"] == kind
                && item["id"] == *id
                && item["priority"] == "alarm"
                && item["snoozed_until"].is_null()
        })
        .map(|item| {
            (
                item["title"].as_str().unwrap_or_default().to_owned(),
                item["task"].as_i64(),
            )
        }))
}

/// Gives each `ask` item, from one read, its `question` alone, as `what` ends with the options
/// for the command line. A numbered ask also gains the lead it is routed to, the confidence and
/// rationale its agent stated, why autopilot left it, and `acts`: what its answer does, when it
/// runs a command or lets an irreversible step run. Each is null when it has none. The command's
/// `runs` is non-empty for an ask that runs one (see `IRREVERSIBLE`).
fn ask_facts(db: &Connection, items: &mut [Value]) -> rusqlite::Result<()> {
    let facts = by_id(
        db,
        &format!(
            "SELECT {ASK_ID} AS id, asks.question, asks.routed, {} AS confidence,
               {} AS rationale, {} AS autopilot_left, asks.command, {LETS} AS lets
             FROM asks LEFT JOIN tasks ON tasks.id = asks.task
             WHERE {ASK_ID} IN (SELECT value FROM json_each(?1)) ORDER BY asks.id",
            crate::audit::hidden("confidence"),
            crate::audit::hidden("rationale"),
            autopilot_left!(),
        ),
        &ask_ids(items),
    )?;
    for item in items.iter_mut().filter(|item| item["kind"] == "ask") {
        let row = facts.get(&item["id"].to_string());
        item["question"] = row.map_or(Value::Null, |row| row["question"].clone());
        let numbered = row.filter(|_| item["id"].is_i64());
        let field = |name: &str| numbered.map_or(Value::Null, |row| row[name].clone());
        item["routed_to"] = field("routed");
        item["confidence"] = field("confidence");
        item["rationale"] = field("rationale");
        item["autopilot_left"] = field("autopilot_left");
        let (command, lets) = (field("command"), field("lets"));
        item["lets"] = lets.clone();
        let lets = lets
            .as_str()
            .and_then(|lets| serde_json::from_str::<(String, String)>(lets).ok())
            .map(|(_, step)| step);
        item["acts"] = command
            .as_str()
            .and_then(|command| serde_json::from_str::<Value>(command).ok())
            .filter(|command| {
                command["runs"]
                    .as_array()
                    .is_some_and(|runs| !runs.is_empty())
            })
            .and_then(|command| {
                let program = command["argv"][0].as_str()?;
                let target = command["target"].as_str().unwrap_or("worktree");
                Some(json!(format!("it runs `{program}` in {target}")))
            })
            .or_else(|| lets.map(|step| json!(format!("it lets step `{step}` run"))))
            .unwrap_or(Value::Null);
    }
    Ok(())
}

/// The one ranked item for the `count` events and requests of the last 24 hours that no trigger
/// took, last, since it has no age of its own. None while `count` is 0.
fn unrouted_item(db: &Connection, count: usize) -> rusqlite::Result<Option<Value>> {
    if count == 0 {
        return Ok(None);
    }
    let what = format!(
        "{count} {} no trigger took",
        if count == 1 { "event" } else { "events" }
    );
    let mut item = [json!({
        "since": null, "priority": "info", "kind": "unrouted", "id": "events", "task": null,
        "key": null, "step": null, "lane": null, "what": what, "title": what, "why": WAITS,
        "generation": null, "snoozed_until": null, "snoozed_at": null, "back_early": null,
        "acknowledged_by": null, "acknowledged_at": null,
    })];
    crate::turn::attach_desk(db, &mut [&mut item[..]])?;
    let [item] = item;
    Ok(Some(item))
}

/// The ids of `items`' asks, numbers and names.
fn ask_ids(items: &[Value]) -> Vec<Value> {
    items
        .iter()
        .filter(|item| item["kind"] == "ask")
        .map(|item| item["id"].clone())
        .collect()
}

/// The pause's line, a stalled queue's banner, the intake's banner, the asleep and snoozed counts, what waits on a person, the queue, then
/// every worktree under `home` that stays and why. The snoozed items show only with `all`. Then
/// `person`'s last visit and what happened since.
pub fn desk(db: &Connection, home: &Path, all: bool, now: Timestamp) -> rusqlite::Result<Value> {
    let mut items = rows(db, &desk_items(), [])?;
    let list = items.as_array_mut().expect("rows are an array");
    stall::escalate(list, now);
    crate::jam::words(db, list, now)?;
    list.iter_mut().for_each(parse_back_early);
    for item in list.iter_mut().filter(|item| item["kind"] == "batch") {
        let id = item["id"].as_i64().expect("a batch's id is a number");
        item["what"] = json!(crate::batch::desk_line(db, id)?);
    }
    list.retain(|item| item["kind"] != "batch" || !item["what"].is_null());
    crate::notes::attach(db, list)?;
    ask_facts(db, list)?;
    let snoozed = list
        .iter()
        .filter(|item| !item["snoozed_until"].is_null())
        .count();

    risk_estimates(db, list);
    if let Some(me) = crate::runners::me(db)? {
        for item in list.iter_mut().filter(|item| item["kind"] == "ask") {
            item["runner"] = json!(me);
        }
        // Another runner's asks join what waits on a person, before the queue, oldest first.
        let remote = crate::runners::remote_desk_items(db)?;
        let waiting = list.iter().take_while(|item| ranks(item)).count();
        let added = remote.len();
        list.splice(waiting..waiting, remote);
        list[..waiting + added].sort_by(|a, b| a["since"].as_str().cmp(&b["since"].as_str()));
    }
    for item in list.iter_mut().filter(|item| item["kind"] == "memories") {
        item["candidates"] = json!(crate::memories::list(db, false)?);
    }
    // Both before the ranking, so an item a cause folds is never `next`. The log folds `queue`
    // rows and the intake folds timeout asks, so neither takes the other's rows.
    let mut log = crate::suppress::log(db, list)?;
    crate::suppress::intake(db, list)?;
    let aggregates = crate::aggregate::aggregates(db, list)?;
    let planned = crate::planned::fold(db, list, now)?;
    // Rows that no fold, rank or snooze filter sees, read now so the turns read their facts once.
    let mut trailing = crate::runners::unaccepted_desk_items(db)?;
    trailing.extend(crate::person_claims::desk_items(db)?);
    for (path, task, reason) in sweep::stays(db, home)? {
        trailing.push(json!({
            "since": null, "priority": "info", "kind": "worktree", "id": path, "task": task, "key": null,
            "step": null, "lane": null, "what": reason, "generation": null,
            "snoozed_until": null, "snoozed_at": null, "back_early": null,
            "acknowledged_by": null, "acknowledged_at": null,
        }));
    }
    crate::turn::attach_desk(db, &mut [&mut list[..], &mut trailing[..]])?;
    crate::held_acts::mark(db, list, now)?;
    let returned = crate::returns::mark(db, list, now)?;
    let mut ranked = rank(list);
    for item in list.iter_mut().chain(ranked.iter_mut()) {
        for folded in item["folded"].as_array_mut().into_iter().flatten() {
            unlisted(folded);
        }
    }
    for folded in log
        .get_mut("folded")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        unlisted(folded);
    }
    list.iter_mut().for_each(unlisted);
    // The stopped tasks and prompts put off now, which `items` leaves out: the web view's Snoozed
    // list shows them with Bring back. A snoozed ask comes with the asks listing.
    let put_off: Vec<Value> = list
        .iter()
        .filter(|item| !item["snoozed_until"].is_null() && item["kind"] != "ask")
        .cloned()
        .collect();
    list.retain(|item| all || item["snoozed_until"].is_null());
    if let Some(folded) = log.get_mut("folded").and_then(Value::as_array_mut) {
        folded.retain(|item| all || item["snoozed_until"].is_null());
    }
    let pause = crate::suppress::pause(db, list)?;
    let spend_caps = crate::suppress::caps(db, list)?;
    list.extend(trailing);
    let asleep: i64 = db.query_row(
        "SELECT count(*) FROM tasks WHERE state = 'asleep'",
        [],
        |row| row.get::<_, i64>(0),
    )? + crate::runners::remote_tasks_in(db, &["asleep"], None)?.len() as i64;
    let day_ago = (now - jiff::SignedDuration::from_hours(24)).to_string();
    let day = (day_ago.as_str(), now.to_string());
    let since = before_day(db, day.0)?;
    let mut owners = BTreeMap::new();
    let mut unrouted = 0;
    for resource in unrouted_resources(db, since, (day.0, &day.1))? {
        let owned = match owners.get(&resource) {
            Some(owned) => *owned,
            None => {
                let owned = owner(db, &resource)?.is_some();
                owners.insert(resource, owned);
                owned
            }
        };
        unrouted += usize::from(owned);
    }
    let unheard = unheard_events(db, since, Some((day.0, &day.1)), now)?.len();
    let dropped = dropped_requests(db, since)?
        .iter()
        .filter(|drop| drop["time"].as_str() >= Some(day.0))
        .count();
    ranked.extend(unrouted_item(db, unrouted + unheard + dropped)?);
    let outside = [
        crate::link::banner(db)?,
        post::intake_banner(db)?,
        crate::kit::banner(db)?,
        sweep::fetch_banner(home),
        sweep::slice_banner(home),
        crate::unit::banner(home),
        sweep::moved_banner(home),
        crate::watchdog::banner(home),
    ]
    .into_iter()
    .flatten()
    .reduce(|first, next| format!("{first}; {next}"));
    let outsider = outsider_events(db, since, Some((day.0, &day.1)))?
        .as_array()
        .map_or(0, Vec::len);
    let (paused, paused_until) = state::pause_banner(db)?.unzip();
    let caps = [
        crate::spend::desk_lines(db)?,
        crate::starts::desk_lines(db)?,
        crate::abbots::caps::desk_lines(db)?,
        crate::runners::moves::off_lines(db)?,
    ]
    .concat();
    Ok(json!({
        "paused": paused,
        "paused_until": paused_until.flatten(),
        "pause": pause,
        "log": log,
        "quiet_until": crate::quiet::until(db, now)?
            .map(|until| until.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()),
        "autopilot": crate::autopilot::status(db)?,
        "caps": caps,
        "spend_caps": spend_caps,
        "reviews": crate::review::desk_lines(db)?,
        "moves": crate::runners::moves::desk_lines(db)?,
        "keep_busy": crate::keep_busy::desk(db)?,
        "banner": stall::banner(db)?,
        "intake": outside,
        "reclaim": sweep::reclaim_line(db, now)?,
        "counts": {
            "asleep": asleep, "snoozed": snoozed, "unrouted": unrouted, "unheard": unheard,
            "dropped": dropped, "outsider": outsider,
        },
        "items": items,
        "snoozed": put_off,
        "aggregates": aggregates,
        "planned": planned,
        "returned": returned,
        "next": ranked.iter().find(|item| can_be_next(item)),
        "ranked": ranked,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    #[test]
    fn a_request_no_trigger_took_ranks_last_as_one_turn_of_the_person() {
        let db = state::memory();
        let home = std::env::temp_dir().join(format!("priory-unrouted-{}", std::process::id()));
        let now = priory_runtime::clock::wall();
        let ranked = |db: &Connection| desk(db, &home, false, now).unwrap()["ranked"].clone();
        assert_eq!(ranked(&db), json!([]));

        let data =
            json!({ "key": "github:o/r#1", "trigger": "t", "script": "pre.sh", "reason": "a bot" });
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES ('m1', ?1, 'o/r#1', ?2, ?3, '[]', 'dropped')",
            params![
                priory_intake::pre::DROPPED,
                now.to_string(),
                data.to_string()
            ],
        )
        .unwrap();
        db.execute_batch("INSERT INTO todos (text) VALUES ('call back')")
            .unwrap();

        let ranked = ranked(&db);
        let kinds: Vec<_> = ranked
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["kind"].clone())
            .collect();
        assert_eq!(kinds, [json!("todo"), json!("unrouted")]);
        let item = &ranked[1];
        assert_eq!(item["what"], "1 event no trigger took");
        assert_eq!(item["id"], "events");
        assert_eq!(item["turn"]["party"], "you");
        let items = desk(&db, &home, false, now).unwrap()["items"].clone();
        assert!(
            !items
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["kind"] == "unrouted"),
            "`priory desk` keeps its count lines and prints no row for it"
        );
    }

    #[test]
    fn an_ask_on_the_desk_carries_its_question_without_its_options() {
        let db = state::memory();
        let home = std::env::temp_dir().join(format!("priory-question-{}", std::process::id()));
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('k', 'w', 'build', 'running', 't', 'e');
             INSERT INTO asks (task, kind, question, options) VALUES (1, 'agent', 'Split it?', '[\"yes\",\"no\"]');
             INSERT INTO asks (kind, name, question, options) VALUES ('outside', 'deploy', 'Deploy?', '[\"go\"]');",
        )
        .unwrap();
        let items =
            desk(&db, &home, false, priory_runtime::clock::wall()).unwrap()["items"].clone();
        let asks: Vec<_> = items
            .as_array()
            .unwrap()
            .iter()
            .map(|item| (item["what"].clone(), item["question"].clone()))
            .collect();
        assert_eq!(
            asks,
            [
                (json!("Split it? [\"yes\",\"no\"]"), json!("Split it?")),
                (json!("Deploy? [\"go\"]"), json!("Deploy?"))
            ]
        );
    }

    #[test]
    fn each_ask_on_the_desk_carries_its_own_routing_and_what_its_answer_runs() {
        let db = state::memory();
        let home = std::env::temp_dir().join(format!("priory-routed-{}", std::process::id()));
        db.execute_batch(
            r#"INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('k', 'w', 'build', 'running', 't', 'e');
             INSERT INTO asks (task, kind, question, options, routed, confidence, command)
               VALUES (1, 'agent', 'Deploy?', '["go"]', 'lead', 'high',
                 '{"argv": ["deploy.sh"], "runs": ["go"], "target": "prod"}');
             INSERT INTO asks (task, kind, question, options) VALUES (1, 'agent', 'Split?', '[]');
             INSERT INTO asks (kind, name, question, options, routed)
               VALUES ('outside', 'n1', 'Merge?', '[]', 'lead');"#,
        )
        .unwrap();
        let now = priory_runtime::clock::wall();
        let desk = desk(&db, &home, false, now).unwrap();
        let fields = |list: &str| -> Vec<_> {
            desk[list]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| {
                    (
                        item["id"].clone(),
                        item["routed_to"].clone(),
                        item["confidence"].clone(),
                    )
                })
                .collect()
        };
        assert_eq!(
            fields("items"),
            [
                (json!(1), json!("lead"), json!("high")),
                (json!(2), Value::Null, Value::Null),
                (json!("n1"), Value::Null, Value::Null),
            ],
            "a named ask's routing is not read, as before"
        );
        let why: Vec<_> = desk["ranked"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["why"].clone())
            .collect();
        assert_eq!(why[0], "it runs `deploy.sh` in prod");
        assert_eq!(why[1], WAITS);
        let unseen: Vec<_> = unseen(&db, now)
            .unwrap()
            .iter()
            .map(|item| item["id"].clone())
            .collect();
        assert_eq!(unseen, [json!(2)], "a routed ask is the lead's to see");
    }

    #[test]
    fn a_stopped_task_put_off_leaves_the_items_for_the_snoozed_list() {
        let db = state::memory();
        let home = std::env::temp_dir().join(format!("priory-put-off-{}", std::process::id()));
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source, reason)
               VALUES ('k', 'w', 'build', 'blocked', 't', 'e', 'the cluster refused');
             INSERT INTO snoozes (kind, item, task, snoozed, until)
               VALUES ('task', 1, 1, '2026-01-01T00:00:00Z', '2999-01-01T00:00:00Z');",
        )
        .unwrap();
        let desk = desk(&db, &home, false, priory_runtime::clock::wall()).unwrap();
        let blocked = |list: &Value| {
            list.as_array()
                .unwrap()
                .iter()
                .filter(|item| item["kind"] == "blocked")
                .count()
        };
        assert_eq!(blocked(&desk["items"]), 0);
        assert_eq!(blocked(&desk["snoozed"]), 1);
        assert_eq!(desk["snoozed"][0]["snoozed_until"], "2999-01-01T00:00:00Z");
    }

    #[test]
    fn a_persons_uncertain_say_stays_on_the_desk_after_its_task_moved_on_until_its_copy_is_confirmed()
     {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('k', 'w', 'watch', 'running', 't', 'e');
             INSERT INTO runs (task, step, tmux, session, ended)
               VALUES (1, 'review', 't', 's', '2026-01-01T00:05:00Z');
             INSERT INTO outbox (task, run, text, state, attempted)
               VALUES (1, 1, 'A person says: Hold on.', 'uncertain', '2026-01-01T00:00:00Z');
             INSERT INTO says (outbox, said) VALUES (1, 'A person says: Hold on.');",
        )
        .unwrap();
        let prompts = || {
            rows(&db, &desk_items(), [])
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .filter(|item| item["kind"] == "prompt")
                .count()
        };

        assert_eq!(prompts(), 1);
        db.execute_batch(
            "INSERT INTO outbox (task, text) VALUES (1, 'A person says: Hold on.');
             INSERT INTO outbox_resent (outbox, copy) VALUES (1, 2);",
        )
        .unwrap();
        assert_eq!(prompts(), 1, "its copy is still queued");
        db.execute_batch("UPDATE outbox SET state = 'confirmed' WHERE id = 2")
            .unwrap();
        assert_eq!(prompts(), 0);
    }

    #[test]
    fn an_uncertain_prompt_leaves_the_desk_once_its_run_ended_and_the_task_moved_on() {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('k', 'w', 'build', 'running', 't', 'e');
             INSERT INTO runs (task, step, tmux, session) VALUES (1, 'build', 't', 's');
             INSERT INTO outbox (task, run, text, state, attempted)
               VALUES (1, 1, 'Your last turn ended in text only.', 'uncertain', '2026-01-01T00:00:00Z');",
        )
        .unwrap();
        let prompts = || -> Vec<String> {
            rows(&db, &desk_items(), [])
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .filter(|item| item["kind"] == "prompt")
                .map(|item| item["what"].as_str().unwrap().to_owned())
                .collect()
        };

        assert_eq!(
            prompts(),
            ["a prompt was typed but never confirmed: Your last turn ended in text only."]
        );
        db.execute_batch("INSERT INTO outbox_resent (outbox, copy) VALUES (1, 9)")
            .unwrap();
        assert_eq!(prompts(), Vec::<String>::new(), "its copy settles it");
        db.execute_batch("DELETE FROM outbox_resent").unwrap();
        db.execute_batch("UPDATE runs SET ended = '2026-01-01T00:05:00Z' WHERE id = 1")
            .unwrap();
        assert_eq!(prompts().len(), 1, "nothing later was confirmed");

        db.execute_batch(
            "INSERT INTO runs (task, step, tmux, session) VALUES (1, 'build', 't', 's2');
             INSERT INTO outbox (task, run, text, state) VALUES (1, 2, 'Go on.', 'confirmed');",
        )
        .unwrap();
        assert_eq!(prompts(), Vec::<String>::new());
        assert_eq!(
            alarm(&db, "prompt", &json!(1), priory_runtime::clock::wall()).unwrap(),
            None
        );

        db.execute_batch("UPDATE outbox SET state = 'queued' WHERE id = 2")
            .unwrap();
        assert_eq!(prompts().len(), 1);
        db.execute_batch("UPDATE tasks SET step = 'review'")
            .unwrap();
        assert_eq!(prompts(), Vec::<String>::new());
    }

    #[test]
    fn a_claim_that_has_not_come_back_for_15_minutes_is_an_alarm_while_the_log_answers() {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('cli:k', 'w', 'build', 'ready', 't', 'e');",
        )
        .unwrap();
        db.execute("UPDATE tasks SET reason = ?1", [crate::runners::CLAIMING])
            .unwrap();
        let alarmed = || alarm(&db, "claim", &json!(1), priory_runtime::clock::wall()).unwrap();
        assert_eq!(alarmed(), None, "a claim on its way is no alarm");

        db.execute_batch("UPDATE claim_waits SET since = '2026-01-01T00:00:00Z'")
            .unwrap();
        assert_eq!(
            alarmed(),
            Some(("task cli:k waits for its claim".to_owned(), Some(1)))
        );
        let what: String = rows(&db, &desk_items(), [])
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["kind"] == "claim")
            .unwrap()["what"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            what,
            "its claim of cli:k has not come back from the log since 2026-01-01T00:00:00Z: \
             check its runners with priory runners, then drop it with priory cancel 1 or \
             request it again"
        );

        db.execute_batch(
            "INSERT INTO log_link (id, since, error) VALUES (1, '2026-01-01T00:00:00Z', 'down')",
        )
        .unwrap();
        assert_eq!(alarmed(), None, "the log's own banner says it");
        db.execute_batch("DELETE FROM log_link; UPDATE tasks SET reason = NULL")
            .unwrap();
        assert_eq!(alarmed(), None, "the claim came back");
    }
}
