use super::*;

/// The longest `rationale` an ask takes, in characters.
const RATIONALE_LIMIT: usize = 200;

/// A stated confidence and its rationale, refused unless the confidence comes with a one-line
/// rationale of at most `RATIONALE_LIMIT` characters.
pub(super) fn stated(arguments: &Value) -> Result<(Option<Confidence>, Option<String>), String> {
    let confidence = match &arguments["confidence"] {
        Value::Null => None,
        Value::String(word) => {
            Some(Confidence::parse(word).ok_or("confidence must be high, medium or low")?)
        }
        _ => return Err("confidence must be high, medium or low".to_owned()),
    };
    let rationale = optional(arguments, "rationale")?
        .map(|rationale| rationale.trim().to_owned())
        .filter(|rationale| !rationale.is_empty());
    if let Some(rationale) = &rationale {
        if rationale.contains(['\n', '\r']) {
            return Err("rationale must be one line".to_owned());
        }
        if rationale.chars().count() > RATIONALE_LIMIT {
            return Err(format!(
                "rationale must be at most {RATIONALE_LIMIT} characters"
            ));
        }
    }
    if confidence.is_some() && rationale.is_none() {
        return Err("a confidence needs a rationale: one line on why".to_owned());
    }
    Ok((confidence, rationale))
}

/// An ask's stated confidence and its rationale, as `stated` takes them, refused unless the
/// recommendation is one of the options.
fn confidence(
    arguments: &Value,
    options: &[&str],
    recommendation: &str,
) -> Result<(Option<Confidence>, Option<String>), String> {
    let (confidence, rationale) = stated(arguments)?;
    if confidence.is_some() && !options.contains(&recommendation) {
        return Err(format!(
            "a confidence needs a recommendation that is one of the options: {}",
            options.join(", ")
        ));
    }
    Ok((confidence, rationale))
}

pub(super) fn ask(
    tx: &Transaction,
    run: &Run,
    arguments: &Value,
    trace: &Trace,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<Result<String, String>> {
    let factory = trace.factory;
    let (worktree, level): (Option<String>, Option<String>) = tx.query_row(
        "SELECT worktree, auto_answer FROM tasks WHERE id = ?1",
        [run.task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let fields = (|| {
        let options = arguments["options"]
            .as_array()
            .and_then(|options| {
                options
                    .iter()
                    .map(Value::as_str)
                    .collect::<Option<Vec<_>>>()
            })
            .ok_or("options must be an array of strings")?;
        let recommendation = text(arguments, "recommendation")?;
        let stated = confidence(arguments, &options, &recommendation)?;
        let links = crate::links::check(&arguments["links"], &crate::evidence::secrets(factory))?;
        let review = match &arguments["review"] {
            Value::Null => false,
            Value::Bool(review) => *review,
            _ => return Err("review must be true or false".to_owned()),
        };
        let command = match &arguments["command"] {
            Value::Null => None,
            command => {
                let worktree = worktree.as_deref();
                let parsed = command::parse(command, &options, &recommendation, worktree, factory)?;
                Some(serde_json::to_string(&parsed).expect("a command serializes"))
            }
        };
        Ok::<_, String>((
            text(arguments, "question")?,
            serde_json::to_string(&options).expect("options serialize"),
            recommendation,
            text(arguments, "tradeoff")?,
            described(arguments)?,
            command,
            stated,
            links,
            review,
        ))
    })();
    let (question, options, recommendation, tradeoff, described, command, stated, links, review) =
        match fields {
            Ok(fields) => fields,
            Err(error) => return Ok(Err(error)),
        };
    let [title, body, what_waits, next_action] = described;
    let (confidence, rationale) = stated;
    let level = level.as_deref().and_then(Confidence::parse);
    // An ask for a person's review, or one recommending what only a person knows, goes to them.
    let personal = review || crate::autopilot::reports_an_act(&recommendation);
    let eligible = !personal
        && factory.workflows.get(&run.workflow).is_some_and(|flow| {
            explain::auto_answerable(&flow.value, &run.step, command.is_some(), level, confidence)
        });
    let audited = eligible && crate::audit::samples(tx, factory.audit(), run.task)?;
    let auto = eligible && !audited;
    let pilot = match factory
        .workflows
        .get(&run.workflow)
        .filter(|_| !eligible && !personal)
    {
        Some(flow) => crate::autopilot::answers(
            tx,
            &flow.value,
            run.task,
            &run.step,
            command.is_some(),
            confidence,
        )?,
        None => None,
    };
    // A low confidence or a review is the agent saying a person must look: a lead's guess is no answer.
    let lead = match eligible || pilot.is_some() || personal || confidence == Some(Confidence::Low)
    {
        true => None,
        false => lead_of(
            tx,
            run.task,
            &run.step,
            command.is_some(),
            &factory.workflows,
        )?,
    };
    tx.execute(
        "INSERT INTO asks (task, run, step, kind, question, options, recommendation, tradeoff,
           title, text, what_waits, next_action, command, routed, confidence, rationale)
         VALUES (?1, ?2, ?3, 'agent', ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            run.task,
            run.id,
            run.step,
            question,
            options,
            recommendation,
            tradeoff,
            title,
            body,
            what_waits,
            next_action,
            command,
            lead,
            confidence.map(Confidence::as_str),
            rationale
        ],
    )?;
    let id = tx.last_insert_rowid();
    store_links(tx, id, &links)?;
    if review {
        tx.execute("INSERT INTO ask_reviews (ask) VALUES (?1)", [id])?;
    }
    if audited {
        crate::audit::mark(tx, id)?;
    }
    if let Some(lead) = &lead {
        call_lead(tx, id, lead)?;
    }
    if let (true, Some(level), Some(confidence)) = (auto, level, confidence) {
        match factory.asks() {
            Some(_) => crate::decision::asks::weigh(tx, id)?,
            None => {
                let rationale = rationale.as_deref().unwrap_or_default();
                auto_answer(tx, trace, run.id, id, [confidence, level], rationale, head)?;
            }
        }
    }
    if let Some(window) = pilot
        && crate::autopilot::judge(tx, id, &window, trace, head)?
    {
        tx.execute(
            "DELETE FROM push_queue WHERE kind = 'ask' AND item = ?1",
            [id],
        )?;
    }
    Ok(Ok(format!(
        "ask {id} stored: end your turn now; the answer arrives as your next prompt"
    )))
}

/// Stores `links` as ask `id`'s, in place of the ones it had.
fn store_links(tx: &Transaction, id: i64, links: &[crate::links::Link]) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM ask_links WHERE ask = ?1", [id])?;
    if let Some(links) = crate::links::stored(links) {
        tx.execute(
            "INSERT INTO ask_links (ask, links) VALUES (?1, ?2)",
            params![id, links],
        )?;
    }
    Ok(())
}

/// The fields `priory ask` stores, as Fleet's `priory ask` names them.
const OUTSIDE_FIELDS: [&str; 14] = [
    "links",
    "question",
    "options",
    "recommendation",
    "tradeoff",
    "title",
    "text",
    "whatWaits",
    "nextAction",
    "command",
    "coordinator",
    "key",
    "runId",
    "session",
];

/// Stores an ask from a session Priory did not start, under `name`, and returns the fields it
/// ignored. Asking again with other fields replaces them all and starts a new revision, which
/// reopens an answered or dismissed ask; the same fields change nothing.
pub fn ask_outside(
    db: &mut Connection,
    name: &str,
    arguments: &Value,
    secrets: &[crate::evidence::Secret],
) -> rusqlite::Result<Result<Vec<String>, String>> {
    let named = (1..=100).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        && !name.bytes().all(|byte| byte.is_ascii_digit())
        && !name.bytes().all(|byte| byte == b'.');
    if !named {
        return Ok(Err(format!(
            "not an ask id: {name:?}; use 1 to 100 letters, digits, '.', '_' or '-', not only digits or dots"
        )));
    }
    let Some(fields) = arguments.as_object() else {
        return Ok(Err("ask fields must be a JSON object".to_owned()));
    };
    let parsed = (|| {
        let options = match &arguments["options"] {
            Value::Null => Vec::new(),
            options => options
                .as_array()
                .and_then(|options| {
                    options
                        .iter()
                        .map(Value::as_str)
                        .collect::<Option<Vec<_>>>()
                })
                .ok_or("options must be an array of strings")?,
        };
        let mut texts = Vec::new();
        for field in OUTSIDE_FIELDS.iter().skip(3) {
            texts.push(optional(arguments, field)?);
        }
        // A Fleet-shaped ask names its question `title`.
        let question = optional(arguments, "question")?
            .or(optional(arguments, "title")?)
            .ok_or("question or title must be a string")?;
        Ok::<_, String>((
            question,
            serde_json::to_string(&options).expect("options serialize"),
            texts,
            crate::links::check(&arguments["links"], secrets)?,
        ))
    })();
    let (question, options, texts, links) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => return Ok(Err(error)),
    };
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "INSERT INTO asks (kind, name, question, options, recommendation, tradeoff, title, text,
           what_waits, next_action, command, coordinator, key, run_id, session)
         VALUES ('outside', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
         ON CONFLICT (name) DO UPDATE SET revision = revision + 1, answer = NULL, answered = NULL, answered_by = NULL,
           withdrawn = NULL, withdrawn_reason = NULL, question = excluded.question, options = excluded.options,
           recommendation = excluded.recommendation, tradeoff = excluded.tradeoff,
           title = excluded.title, text = excluded.text, what_waits = excluded.what_waits,
           next_action = excluded.next_action, command = excluded.command,
           coordinator = excluded.coordinator, key = excluded.key, run_id = excluded.run_id,
           session = excluded.session
         WHERE (question, options, recommendation, tradeoff, title, text, what_waits, next_action,
           command, coordinator, key, run_id, session)
           IS NOT (excluded.question, excluded.options, excluded.recommendation,
           excluded.tradeoff, excluded.title, excluded.text, excluded.what_waits,
           excluded.next_action, excluded.command, excluded.coordinator, excluded.key,
           excluded.run_id, excluded.session)
           OR (SELECT links FROM ask_links WHERE ask = asks.id) IS NOT ?15",
        rusqlite::params_from_iter(
            [Some(name.to_owned()), Some(question), Some(options)]
                .into_iter()
                .chain(texts)
                .chain([crate::links::stored(&links)]),
        ),
    )?;
    let id: i64 = tx.query_row("SELECT id FROM asks WHERE name = ?1", [name], |row| {
        row.get(0)
    })?;
    store_links(&tx, id, &links)?;
    tx.commit()?;
    Ok(Ok(fields
        .keys()
        .filter(|field| !OUTSIDE_FIELDS.contains(&field.as_str()))
        .cloned()
        .collect()))
}

/// The number of the outside ask stored under `name`.
pub fn ask_named(db: &Connection, name: &str) -> Result<i64, String> {
    db.query_row("SELECT id FROM asks WHERE name = ?1", [name], |row| {
        row.get(0)
    })
    .optional()
    .map_err(|error| error.to_string())?
    .ok_or_else(|| format!("there is no ask {name}"))
}

/// The revision of ask `id` while it is open: neither answered nor withdrawn.
pub fn open_revision(db: &Connection, id: i64) -> rusqlite::Result<Option<i64>> {
    db.query_row(
        "SELECT revision FROM asks WHERE id = ?1 AND answer IS NULL AND withdrawn_reason IS NULL",
        [id],
        |row| row.get(0),
    )
    .optional()
}
