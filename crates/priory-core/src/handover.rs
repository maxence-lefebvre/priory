use crate::tools;
use crate::trace::{self, Trace};
use priory_factory::factory::{Factory, lead_workflow};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};

/// `priory handover`: `person` hands the open ask `handover` to the lead its task's trigger names,
/// at `revision` if given.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Handover {
    pub handover: i64,
    pub revision: Option<i64>,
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
    let id = handover.handover;
    let found = tx
        .query_row(
            "SELECT coalesce(asks.name, CAST(asks.id AS TEXT)), asks.revision, asks.kind,
               asks.routed, asks.confidence, asks.task, tasks.lead, tasks.key,
               EXISTS (SELECT 1 FROM ask_reviews WHERE ask_reviews.ask = asks.id)
             FROM asks LEFT JOIN tasks ON tasks.id = asks.task WHERE asks.id = ?1",
            [id],
            |row| {
                Ok(Found {
                    label: row.get(0)?,
                    revision: row.get(1)?,
                    kind: row.get(2)?,
                    routed: row.get(3)?,
                    confidence: row.get(4)?,
                    task: row.get(5)?,
                    lead: row.get(6)?,
                    key: row.get(7)?,
                    review: row.get(8)?,
                })
            },
        )
        .optional()?;
    let Some(ask) = found else {
        return Ok(Err(format!("there is no ask {id}")));
    };
    if let Err(closed) = tools::still_open(&tx, id, handover.revision.unwrap_or(ask.revision))? {
        return Ok(Err(closed));
    }
    let label = &ask.label;
    if let Some(lead) = &ask.routed {
        return Ok(Err(format!("ask {label} is already with lead {lead}")));
    }
    let lead = match refusal(&tx, id, &ask, trace.factory)? {
        Ok(lead) => lead,
        Err(why) => return Ok(Err(format!("ask {label} cannot go to a lead: {why}"))),
    };
    tx.execute(
        "UPDATE asks SET routed = ?2 WHERE id = ?1",
        params![id, lead],
    )?;
    tools::call_lead(&tx, id, &lead)?;
    let mut data = json!({
        "factory": trace.factory.name,
        "factory_revision": trace.revision,
        "machine": trace.machine,
        "ask": label,
        "revision": ask.revision,
        "lead": lead,
        "by": handover.person,
        "task": ask.task.map(|task| task.to_string()),
        "key": ask.key,
    });
    if let Value::Object(fields) = &mut data {
        fields.retain(|_, value| !value.is_null());
    }
    trace::record(&tx, trace, "factory.desk.handed_over", data)?;
    tx.commit()?;
    Ok(Ok(format!(
        "ask {label} is with lead {lead}: it answers in your place, and you can still answer first"
    )))
}

/// The ask's fields that decide whether it may go to a lead.
struct Found {
    label: String,
    revision: i64,
    kind: String,
    routed: Option<String>,
    confidence: Option<String>,
    task: Option<i64>,
    lead: Option<String>,
    key: Option<String>,
    review: bool,
}

/// The lead ask `id` goes to, or the `hands-off` rule that keeps it for a person, as a clause.
fn refusal(
    tx: &rusqlite::Transaction,
    id: i64,
    ask: &Found,
    factory: &Factory,
) -> rusqlite::Result<Result<String, String>> {
    if ask.kind == "outside" {
        return Ok(Err(
            "it is an outside ask, and no trigger names a lead for it".to_owned(),
        ));
    }
    let Some(lead) = &ask.lead else {
        return Ok(Err("its task's trigger names no lead".to_owned()));
    };
    if !factory.workflows.contains_key(&lead_workflow(lead)) {
        return Ok(Err(format!("no trigger names lead {lead} any more")));
    }
    // The checks that bound a person's own session are the ones that bound a lead.
    if let Some(why) = tools::outside_refusal(tx, id, None, None, &factory.workflows)? {
        return Ok(Err(why));
    }
    if ask.confidence.as_deref() == Some("low") {
        return Ok(Err(
            "its agent asked it at low confidence, so a person answers".to_owned(),
        ));
    }
    if ask.review {
        return Ok(Err(
            "its agent asks a person to review something, so a person answers".to_owned(),
        ));
    }
    Ok(Ok(lead.clone()))
}
