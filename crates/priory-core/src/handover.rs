use crate::tools::{self, OUTSIDE_FACTS, OutsideFacts};
use crate::trace::{self, Trace};
use priory_factory::factory::{Loaded, Workflow, lead_workflow};
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// The factory's workflows, which name each lead's own.
pub(crate) type Workflows = BTreeMap<String, Loaded<Workflow>>;

/// `priory handover`: `person` hands the open ask `handover` to the lead its task's trigger names,
/// at `revision` if given.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Handover {
    pub handover: i64,
    pub revision: Option<i64>,
    pub person: String,
}

/// `POST /api/asks/{id}/takeback`: `person` takes the ask `take_back` back from its lead, at
/// `revision`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeBack {
    pub take_back: i64,
    pub revision: i64,
    pub person: String,
}

/// Routes an open ask to its task's lead, as `hands-off` routes a new one, and queues the lead's
/// task. It refuses every ask the `hands-off` rules keep for a person, naming the rule.
pub(crate) fn handover(
    db: &mut Connection,
    handover: &Handover,
    trace: &Trace,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let handed = handover_in(&tx, handover, trace)?;
    if handed.is_ok() {
        tx.commit()?;
    }
    Ok(handed)
}

/// As `handover`, in `tx`, which the caller commits.
pub(crate) fn handover_in(
    tx: &Transaction,
    handover: &Handover,
    trace: &Trace,
) -> rusqlite::Result<Result<String, String>> {
    let id = handover.handover;
    let Some(ask) = facts_of(tx, id)? else {
        return Ok(Err(format!("there is no ask {id}")));
    };
    if let Err(closed) = tools::still_open(tx, id, handover.revision.unwrap_or(ask.revision))? {
        return Ok(Err(closed));
    }
    let lead = match refusal(&ask, &trace.factory.workflows) {
        Ok(lead) => lead,
        Err(why) => return Ok(Err(why)),
    };
    tx.execute(
        "UPDATE asks SET routed = ?2 WHERE id = ?1",
        params![id, lead],
    )?;
    tx.execute("DELETE FROM ask_takebacks WHERE ask = ?1", [id])?;
    let why = format!("ask {} went to lead {lead} first", ask.label);
    end_held_handovers(tx, id, &why)?;
    tools::call_lead(tx, id, &lead)?;
    record(
        tx,
        trace,
        "factory.desk.handed_over",
        &ask,
        &lead,
        &handover.person,
    )?;
    Ok(Ok(format!(
        "ask {} is with lead {lead}: it answers in your place, and you can still answer first",
        ask.label
    )))
}

/// Gives a routed ask back to the person before its lead answers: each lead task of the ask with
/// no live run is dropped, and a running one's answer is refused, since the ask is no longer
/// routed. A hand-over that waits for its undo ends too.
pub(crate) fn take_back(
    db: &mut Connection,
    called: &tools::Called<TakeBack>,
    trace: &Trace,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(before) = called.before(&tx)? {
        return Ok(before);
    }
    let line = &called.write;
    let id = line.take_back;
    let Some(ask) = facts_of(&tx, id)? else {
        return Ok(Err(format!("there is no ask {id}")));
    };
    if let Err(closed) = tools::still_open(&tx, id, line.revision)? {
        return Ok(Err(closed));
    }
    let Some(lead) = &ask.routed else {
        return Ok(Err(format!("ask {} is with no lead", ask.label)));
    };
    tx.execute("UPDATE asks SET routed = NULL WHERE id = ?1", [id])?;
    // Autopilot leaves it to the person, who took it back to answer it.
    tx.execute(
        "INSERT INTO ask_takebacks (ask, revision, person) VALUES (?1, ?2, ?3)
         ON CONFLICT (ask) DO UPDATE SET revision = ?2, person = ?3,
           at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
        params![id, ask.revision, line.person],
    )?;
    let why = format!("ask {} was taken back by {}", ask.label, line.person);
    end_held_handovers(&tx, id, &why)?;
    tools::drop_idle_leads(&tx, id, &why)?;
    record(
        &tx,
        trace,
        "factory.desk.taken_back",
        &ask,
        lead,
        &line.person,
    )?;
    let reply = format!(
        "ask {} is back with you: lead {lead} no longer answers it",
        ask.label
    );
    called.applied(&tx, &reply)?;
    tx.commit()?;
    Ok(Ok(reply))
}

/// Ends each hand-over of ask `id` that waits for its undo, as refused for `why`, so it never
/// sends the ask to a lead after a person moved it.
fn end_held_handovers(tx: &Transaction, id: i64, why: &str) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE pending_acts SET outcome = 'refused', why = ?2,
           ended = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE act = 'handover' AND kind = 'ask' AND item = CAST(?1 AS TEXT) AND outcome IS NULL",
        params![id, why],
    )?;
    Ok(())
}

fn record(
    tx: &Transaction,
    trace: &Trace,
    kind: &str,
    ask: &Facts,
    lead: &str,
    person: &str,
) -> rusqlite::Result<()> {
    let mut data = json!({
        "factory": trace.factory.name,
        "factory_revision": trace.revision,
        "machine": trace.machine,
        "ask": ask.label,
        "revision": ask.revision,
        "lead": lead,
        "by": person,
        "task": ask.task.map(|task| task.to_string()),
        "key": ask.key,
    });
    if let Value::Object(fields) = &mut data {
        fields.retain(|_, value| !value.is_null());
    }
    trace::record(tx, trace, kind, data)
}

/// The ask's fields that decide whether it may go to a lead.
pub(crate) struct Facts {
    label: String,
    revision: i64,
    kind: String,
    routed: Option<String>,
    confidence: Option<String>,
    task: Option<i64>,
    lead: Option<String>,
    key: Option<String>,
    /// A lead task of this revision has not ended, so a second one cannot start.
    leading: bool,
    /// The held answer that waits on the ask's revision: its text, who sent it and when it applies.
    held: Option<[String; 3]>,
    outside: OutsideFacts,
}

/// The facts of each of `asks` that exists, by the id the desk lists: its name, else its number.
/// A number finds any ask, and a name an open one, in one statement.
pub(crate) fn facts(db: &Connection, asks: &[Value]) -> rusqlite::Result<HashMap<String, Facts>> {
    let mut statement = db.prepare_cached(&facts_sql())?;
    let ids = Value::from(asks.to_vec()).to_string();
    let rows = statement.query_map(params![ids, tools::LEAD_TRIGGER], |row| {
        let label: String = row.get(0)?;
        Ok((
            label.clone(),
            Facts {
                label,
                revision: row.get(1)?,
                kind: row.get(2)?,
                routed: row.get(3)?,
                confidence: row.get(4)?,
                task: row.get(5)?,
                lead: row.get(6)?,
                key: row.get(7)?,
                leading: row.get(8)?,
                held: match row.get::<_, Option<String>>(9)? {
                    Some(answer) => Some([answer, row.get(10)?, row.get(11)?]),
                    None => None,
                },
                outside: OutsideFacts::read(row, 12)?,
            },
        ))
    })?;
    rows.collect()
}

/// The statement of `facts`: `?1` is the JSON array of ids, `?2` the lead trigger.
fn facts_sql() -> String {
    let columns = format!(
        "coalesce(asks.name, CAST(asks.id AS TEXT)), asks.revision, asks.kind,
           asks.routed, asks.confidence, asks.task, tasks.lead, tasks.key,
           EXISTS (SELECT 1 FROM tasks AS leading WHERE leading.trigger = ?2
             AND leading.state NOT IN ('done', 'failed', 'dropped')
             AND leading.key = 'priory:ask:' || asks.id || ':' || asks.revision),
           held.answer, held.by, held.due, {OUTSIDE_FACTS}
         FROM asks LEFT JOIN tasks ON tasks.id = asks.task
         LEFT JOIN pending_answers AS held ON held.ask = asks.id AND held.revision = asks.revision
           AND held.outcome IS NULL"
    );
    format!(
        "SELECT {columns} WHERE asks.id IN
           (SELECT value FROM json_each(?1) WHERE type = 'integer')
         UNION ALL
         SELECT {columns} WHERE asks.answer IS NULL AND asks.withdrawn IS NULL AND asks.name IN
           (SELECT value FROM json_each(?1) WHERE type = 'text')"
    )
}

/// The facts of ask `id`, by its number.
fn facts_of(db: &Connection, id: i64) -> rusqlite::Result<Option<Facts>> {
    Ok(facts(db, &[json!(id)])?.into_values().next())
}

/// The lead an open ask goes to, or the sentence that refuses it: the `hands-off` rules that keep
/// it for a person, a lead it already has, or a lead task of its revision that has not ended.
pub(crate) fn refusal(ask: &Facts, workflows: &Workflows) -> Result<String, String> {
    let label = &ask.label;
    if let Some(lead) = &ask.routed {
        return Err(format!("ask {label} is already with lead {lead}"));
    }
    if let Some([answer, by, due]) = &ask.held {
        return Err(tools::undo::holds(label, answer, by, due));
    }
    if ask.leading {
        return Err(format!(
            "ask {label} cannot go to a lead yet: the lead task called for it has not ended"
        ));
    }
    let cannot = |why: String| Err(format!("ask {label} cannot go to a lead: {why}"));
    if ask.kind == "outside" {
        return cannot("it is an outside ask, and no trigger names a lead for it".to_owned());
    }
    let Some(lead) = &ask.lead else {
        return cannot("its task's trigger names no lead".to_owned());
    };
    if !workflows.contains_key(&lead_workflow(lead)) {
        return cannot(format!("no trigger names lead {lead} any more"));
    }
    // The checks that bound a person's own session are the ones that bound a lead.
    if let Some(why) = ask.outside.refusal(None, None, workflows) {
        return cannot(why);
    }
    if ask.confidence.as_deref() == Some("low") {
        return cannot("its agent asked it at low confidence, so a person answers".to_owned());
    }
    Ok(lead.clone())
}

/// Gives each `ask` item of the desk `lead`, the lead its task's trigger names, and `lead_refusal`,
/// the sentence `priory handover` would refuse it with now, from one read of every ask's facts.
pub(crate) fn desk_leads(
    db: &Connection,
    desk: &mut Value,
    workflows: &Workflows,
) -> rusqlite::Result<()> {
    let mut asks: Vec<Value> = ["items", "ranked"]
        .into_iter()
        .flat_map(|list| desk[list].as_array().into_iter().flatten())
        .filter(|item| item["kind"] == "ask")
        .map(|item| item["id"].clone())
        .collect();
    asks.sort_by_key(Value::to_string);
    asks.dedup();
    // Each ask is listed in `items` and again in `ranked`: its refusal is made once.
    let leads: HashMap<String, (Value, Value)> = facts(db, &asks)?
        .into_iter()
        .map(|(id, ask)| {
            let refused = refusal(&ask, workflows).err();
            (id, (json!(ask.lead), json!(refused)))
        })
        .collect();
    for list in ["items", "ranked"] {
        for item in desk[list].as_array_mut().into_iter().flatten() {
            if item["kind"] != "ask" {
                continue;
            }
            let id = match &item["id"] {
                Value::String(name) => name.clone(),
                id => id.to_string(),
            };
            let (lead, refused) = match leads.get(&id) {
                Some((lead, refused)) => (lead.clone(), refused.clone()),
                None => (Value::Null, json!(remote(&id))),
            };
            item["lead"] = lead;
            item["lead_refusal"] = refused;
        }
    }
    Ok(())
}

/// The sentence that refuses a hand-over of another runner's ask `<runner>:<ask>`, which only
/// that runner routes.
pub(crate) fn remote(id: &str) -> String {
    let runner = id.split_once(':').map_or("another", |(runner, _)| runner);
    format!("ask {id} is runner {runner}'s: only that runner hands it to a lead")
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_facts_of_the_desk_asks_read_each_table_by_an_index() {
        let db = crate::state::memory();
        let plan = crate::state::query_plan(&db, &super::facts_sql());
        // The open holds are read once per statement, as a list, never once per ask.
        let scans: Vec<_> = plan
            .lines()
            .filter(|step| step.contains("SCAN") && !step.contains("json_each"))
            .filter(|step| !step.contains("SCAN holds USING INDEX open_holds"))
            .collect();
        assert!(scans.is_empty(), "{plan}");
        let steps: Vec<_> = plan.lines().map(str::trim).collect();
        for pair in steps.windows(2) {
            if pair[1].contains("SCAN holds") {
                assert!(pair[0].contains("LIST SUBQUERY"), "{plan}");
            }
        }
    }
}
