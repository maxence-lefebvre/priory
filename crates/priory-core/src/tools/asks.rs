use super::*;

/// The longest `rationale` an ask takes, in characters.
const RATIONALE_LIMIT: usize = 200;

/// A stated confidence and its rationale, refused unless the confidence comes with a one-line
/// rationale of at most `RATIONALE_LIMIT` characters.
pub(super) fn stated(arguments: &Value) -> Result<(Option<Confidence>, Option<String>), String> {
    checked(&arguments["confidence"], optional(arguments, "rationale")?)
}

/// `confidence` and `rationale` as `stated` takes them.
fn checked(
    confidence: &Value,
    rationale: Option<String>,
) -> Result<(Option<Confidence>, Option<String>), String> {
    let confidence = match confidence {
        Value::Null => None,
        Value::String(word) => {
            Some(Confidence::parse(word).ok_or("confidence must be high, medium or low")?)
        }
        _ => return Err("confidence must be high, medium or low".to_owned()),
    };
    let rationale = rationale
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

/// Why the tool refuses an ask with options that states neither a confidence nor a rationale.
const UNSTATED: &str = "an ask with options needs a confidence: add confidence (high, medium or low) and a one-line rationale on why. With no preference, leave confidence out, and say why in rationale";

/// What may follow an option, then a space, to start the why an agent wrote after it. An em
/// dash or a bracket after a space starts one too.
const SEPARATORS: [&str; 5] = [":", ",", ";", ".", " -"];

/// A recommendation with a stated confidence and its rationale, and a why to add to the text.
struct Recommended {
    option: String,
    stated: (Option<Confidence>, Option<String>),
    why: Option<String>,
}

/// An ask's recommendation, its confidence and rationale as `stated` takes them. With a
/// confidence, the recommendation is one of the options, or one followed by a separator and a
/// why. The why becomes the rationale when none was sent and it fits, and else goes to the text.
fn confidence(
    arguments: &Value,
    options: &[&str],
    recommendation: String,
) -> Result<Recommended, String> {
    let rationale = optional(arguments, "rationale")?;
    let (option, why) = match arguments["confidence"].is_null() {
        true => (recommendation, None),
        false => chosen(options, &recommendation)?,
    };
    let sent = rationale
        .as_deref()
        .is_some_and(|text| !text.trim().is_empty());
    let fits = why
        .as_deref()
        .is_some_and(|why| !why.contains(['\n', '\r']) && why.chars().count() <= RATIONALE_LIMIT);
    let (rationale, why) = match (sent, fits) {
        (false, true) => (why, None),
        _ => (rationale, why),
    };
    let stated = checked(&arguments["confidence"], rationale)?;
    Ok(Recommended {
        option,
        stated,
        why,
    })
}

/// The option `recommendation` names, and the why after it: the whole recommendation when it is
/// an option, or an option, a separator and a why. Refused when another option starts with that
/// option, since then the why could be the rest of it.
fn chosen(options: &[&str], recommendation: &str) -> Result<(String, Option<String>), String> {
    if options.contains(&recommendation) {
        return Ok((recommendation.to_owned(), None));
    }
    if options.is_empty() {
        return Err(
            "a confidence needs options: leave confidence out of an ask with no options".to_owned(),
        );
    }
    let led: Vec<(&str, &str)> = options
        .iter()
        .filter_map(|option| {
            let rest = recommendation.strip_prefix(option)?;
            let spaced = SEPARATORS
                .iter()
                .find_map(|separator| rest.strip_prefix(separator))
                .filter(|why| why.starts_with(char::is_whitespace));
            let dashed = rest.trim_start().strip_prefix('\u{2014}');
            let bracketed = rest.strip_prefix(' ').filter(|why| why.starts_with('('));
            let why = spaced.or(dashed).or(bracketed)?.trim();
            (!why.is_empty()).then_some((*option, why))
        })
        .collect();
    if let [(option, why)] = led[..]
        && !options
            .iter()
            .any(|other| *other != option && other.starts_with(option))
    {
        return Ok((option.to_owned(), Some(why.to_owned())));
    }
    let refused = format!(
        "a confidence needs a recommendation that is one of the options, word for word: {}",
        options.join(", ")
    );
    let lower = recommendation.to_lowercase();
    match options
        .iter()
        .filter(|option| lower.starts_with(&option.to_lowercase()))
        .collect::<Vec<_>>()[..]
    {
        [meant] => Err(format!(
            "{refused}. Send {meant:?} and put the why in rationale"
        )),
        _ => Err(refused),
    }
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
        let Recommended {
            option: recommendation,
            stated,
            why,
        } = confidence(arguments, &options, text(arguments, "recommendation")?)?;
        if !options.is_empty() && stated == (None, None) {
            return Err(UNSTATED.to_owned());
        }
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
        let folder = worktree.as_deref().map(Path::new);
        let attached = crate::plan::Attachment::read(&arguments["plans"], folder)?;
        let approves = crate::plan::carried::approves(arguments, &options, attached.is_some())?;
        Ok::<_, String>((
            text(arguments, "question")?,
            serde_json::to_string(&options).expect("options serialize"),
            recommendation,
            text(arguments, "tradeoff")?,
            with_why(described(arguments)?, why),
            command,
            stated,
            (links, attached, approves),
            review,
        ))
    })();
    let (question, options, recommendation, tradeoff, described, command, stated, links, review) =
        match fields {
            Ok(fields) => fields,
            Err(error) => return Ok(Err(error)),
        };
    let (links, attached, approves) = links;
    let shown = [Some(question.as_str()), described[1].as_deref()]
        .into_iter()
        .flatten()
        .map(Into::into)
        .chain(attached.iter().flat_map(crate::plan::Attachment::texts));
    let folder = worktree.as_deref().map(Path::new);
    let pictures = crate::pictures::Pictures::read_for_task(tx, run.task, folder, shown)?;
    if let Some(refused) = unfit(&pictures) {
        return Ok(Err(refused));
    }
    let unattached = match attached {
        Some(_) => None,
        None => unattached(&question, &described),
    };
    let [title, body, what_waits, next_action] = described;
    let (confidence, rationale) = stated;
    let level = level.as_deref().and_then(Confidence::parse);
    // An ask for a person's review, or one recommending what only a person knows, goes to them.
    let personal = crate::autopilot::kept_for_a_person(review, Some(&recommendation)).is_some();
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
    if let Some(attached) = &attached {
        attached.store(tx, id)?;
    }
    crate::plan::carried::mark(tx, id, &approves, None)?;
    pictures.store(tx, id)?;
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
    let hint = unattached
        .map(|path| plan_hint(&path, "the plans field"))
        .unwrap_or_default();
    let unshown = unshown_hint(&pictures.refused());
    Ok(Ok(format!(
        "ask {id} stored: end your turn now; the answer arrives as your next prompt{hint}{unshown}"
    )))
}

/// Why an ask is not stored when a picture it names will not show because of its own file.
fn unfit(pictures: &crate::pictures::Pictures) -> Option<String> {
    let unfit = pictures.unfit();
    (!unfit.is_empty()).then(|| {
        format!(
            "ask not stored, since a picture it names will not show: {}. Put each file in place, or take the picture out of the text, then ask again. An image inside a fenced code block names no file",
            unfit.join("; ")
        )
    })
}

/// The local Markdown file an ask's question, title or text names, when it attaches no plan.
fn unattached(question: &str, described: &[Option<String>; 4]) -> Option<String> {
    let [title, text, ..] = described;
    crate::plan::named_document(
        [Some(question), title.as_deref(), text.as_deref()]
            .into_iter()
            .flatten(),
    )
}

/// What a stored ask's reply adds when it names `path` but attaches no plan: `how` attaches one.
pub fn plan_hint(path: &str, how: &str) -> String {
    format!(
        ". It names {path} but attaches no plan, so the person cannot open it: pass the file in {how} to show it in the ask's Plan section, where the person can comment on its lines"
    )
}

/// What a stored ask's reply adds for each picture it names that shows none.
pub fn unshown_hint(unshown: &[String]) -> String {
    unshown
        .iter()
        .map(|line| format!(". {line}"))
        .collect::<String>()
}

/// `described` with `why` as the last paragraph of its text.
fn with_why(mut described: [Option<String>; 4], why: Option<String>) -> [Option<String>; 4] {
    if let Some(why) = why {
        described[1] = Some(match described[1].take() {
            Some(text) if !text.trim().is_empty() => format!("{}\n\n{why}", text.trim_end()),
            _ => why,
        });
    }
    described
}

/// Stores `links` as ask `id`'s, in place of the ones it had.
pub(crate) fn store_links(
    tx: &Transaction,
    id: i64,
    links: &[crate::links::Link],
) -> rusqlite::Result<()> {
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

/// What storing an outside ask reports: the fields it ignored, and the local Markdown file its
/// text names when it attaches no plan.
pub struct Stored {
    pub ignored: Vec<String>,
    pub unattached: Option<String>,
    /// A line per picture the ask names that shows none, and why.
    pub unshown: Vec<String>,
}

/// Stores an ask from a session Priory did not start, under `name`, with the plans its `plans`
/// field names beneath `folder`. Asking again with other fields or other plan content replaces
/// them all and starts a new revision, which reopens an answered or dismissed ask; the same fields
/// change nothing.
pub fn ask_outside(
    db: &mut Connection,
    name: &str,
    arguments: &Value,
    folder: Option<&Path>,
    secrets: &[crate::evidence::Secret],
) -> rusqlite::Result<Result<Stored, String>> {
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
        let attached = crate::plan::Attachment::read(&arguments["plans"], folder)?;
        let approves = crate::plan::carried::approves(arguments, &options, attached.is_some())?;
        let repo = match optional(arguments, "repo")? {
            Some(repo) => Some(repo),
            None if approves.is_empty() => None,
            None => folder.and_then(crate::private::origin),
        };
        Ok::<_, String>((
            question,
            serde_json::to_string(&options).expect("options serialize"),
            texts,
            (
                crate::links::check(&arguments["links"], secrets)?,
                attached,
                (approves, repo),
            ),
        ))
    })();
    let (question, options, texts, (links, attached, (approves, repo))) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => return Ok(Err(error)),
    };
    let shown = [Some(&question), texts[3].as_ref()]
        .into_iter()
        .flatten()
        .map(|text| text.as_str().into())
        .chain(attached.iter().flat_map(crate::plan::Attachment::texts));
    let pictures = crate::pictures::Pictures::read(folder, shown);
    if let Some(refused) = unfit(&pictures) {
        return Ok(Err(refused));
    }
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
           OR (SELECT links FROM ask_links WHERE ask = asks.id) IS NOT ?15
           OR (SELECT contents FROM ask_attachments WHERE ask = asks.id) IS NOT ?16
           OR (SELECT group_concat(path || ' ' || coalesce(sha256, reason), char(10) ORDER BY n)
               FROM ask_pictures WHERE ask = asks.id) IS NOT ?17
           OR (SELECT options || char(10) || coalesce(repo, '') FROM ask_plan_options
               WHERE ask = asks.id) IS NOT ?18",
        rusqlite::params_from_iter(
            [Some(name.to_owned()), Some(question.clone()), Some(options)]
                .into_iter()
                .chain(texts.iter().cloned())
                .chain([
                    crate::links::stored(&links),
                    attached.as_ref().map(crate::plan::Attachment::hashes),
                    pictures.digest(),
                    (!approves.is_empty()).then(|| {
                        format!(
                            "{}\n{}",
                            serde_json::to_string(&approves).expect("options serialize"),
                            repo.as_deref().unwrap_or_default()
                        )
                    }),
                ]),
        ),
    )?;
    let id: i64 = tx.query_row("SELECT id FROM asks WHERE name = ?1", [name], |row| {
        row.get(0)
    })?;
    store_links(&tx, id, &links)?;
    pictures.store(&tx, id)?;
    crate::plan::carried::mark(&tx, id, &approves, repo.as_deref())?;
    match &attached {
        Some(attached) => attached.store(&tx, id)?,
        None => {
            tx.execute("DELETE FROM ask_attachments WHERE ask = ?1", [id])?;
        }
    }
    tx.commit()?;
    // `texts` starts at `recommendation`, then `tradeoff`, `title` and `text`.
    let unattached = attached
        .is_none()
        .then(|| {
            crate::plan::named_document(
                [Some(&question), texts[2].as_ref(), texts[3].as_ref()]
                    .into_iter()
                    .flatten()
                    .map(String::as_str),
            )
        })
        .flatten();
    let ignored = fields
        .keys()
        .filter(|field| {
            !OUTSIDE_FIELDS.contains(&field.as_str())
                && !["plans", "approves", "repo"].contains(&field.as_str())
        })
        .cloned()
        .collect();
    Ok(Ok(Stored {
        ignored,
        unattached,
        unshown: pictures.refused(),
    }))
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

#[cfg(test)]
mod tests {
    use super::chosen;

    #[test]
    fn an_option_and_a_why_after_a_separator_give_the_option_and_the_why() {
        let options = ["sqlite", "postgres"];
        for (recommendation, why) in [
            ("sqlite: one file", "one file"),
            ("sqlite - one file", "one file"),
            ("sqlite \u{2014} one file", "one file"),
            ("sqlite\u{2014}one file", "one file"),
            ("sqlite (one file)", "(one file)"),
            ("sqlite. One file.", "One file."),
        ] {
            assert_eq!(
                chosen(&options, recommendation),
                Ok(("sqlite".to_owned(), Some(why.to_owned()))),
                "{recommendation}"
            );
        }
    }

    #[test]
    fn a_word_that_only_starts_with_an_option_is_refused() {
        let refused = "a confidence needs a recommendation that is one of the options, word for word: v1, v2. Send \"v1\" and put the why in rationale";
        for recommendation in ["v1.2 now", "v1-beta", "v1,000 rows", "v1:"] {
            assert_eq!(
                chosen(&["v1", "v2"], recommendation),
                Err(refused.to_owned()),
                "{recommendation}"
            );
        }
    }
}
