//! Sending a review with an optional answer, both or neither; its undo; and its delivery to the
//! task's agent once the hold ends.

use super::{EVENT, Event, NOW_MS, PERSON, Pull, REVIEW, Subject, TEXT, is_sha, refused};
use crate::tools::{self, Answer};
use crate::trace::Trace;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::path::Path;

/// `POST /api/tasks/{id}/review`: the drafts the page showed, an optional summary and answer, the
/// head the person read, and how long to hold it for an undo.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Send {
    #[serde(default)]
    pub task: i64,
    /// A pull request no task holds, in place of `task`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<Pull>,
    pub drafts: Vec<i64>,
    #[serde(default)]
    pub summary: String,
    pub head: String,
    pub answer: Option<Answered>,
    pub hold_ms: Option<u64>,
    #[serde(default)]
    pub event: Event,
    /// The login the page named on the pull request's ends, which the post checks again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    /// The second tap of an approval that may merge, which the post checks again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub merges: bool,
}

/// The answer a review carries: to ask `ask` at `revision`, an option or a written text.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answered {
    pub ask: i64,
    pub revision: i64,
    pub text: String,
    #[serde(default)]
    pub run: bool,
}

/// One sent comment, as the agent's message and the GitHub post read it.
pub(super) struct Sent {
    pub(super) id: i64,
    pub(super) head: String,
    pub(super) anchor: super::Anchor,
    pub(super) body: String,
    /// A screenshot's caption.
    pub(super) caption: Option<String>,
}

pub(super) fn send(
    tx: &Transaction,
    sent: &Send,
    call: Option<uuid::Uuid>,
    trace: &Trace,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<Result<String, String>> {
    let Some(call) = call else {
        return Ok(Err(refused(
            422,
            "a review needs a call id, which its undo names",
        )));
    };
    if let Some(known) = known(tx, &call.to_string())? {
        return Ok(Err(known));
    }
    let subject = match Subject::of(tx, sent.task, sent.pull.as_ref())? {
        Ok(subject) => subject,
        Err(why) => return Ok(Err(why)),
    };
    let (repo, pull) = (subject.repo.clone(), subject.pull);
    if let Some(why) = checked(tx, sent, &subject)? {
        return Ok(Err(why));
    }
    let Some(task) = subject.task else {
        if sent.event == Event::Approve
            && let Some(why) = approvable(tx, &subject, &sent.head)?
        {
            return Ok(Err(why));
        }
        return store(tx, trace, sent, &subject, &call.to_string(), None);
    };
    let answer = sent.answer.as_ref().map(|answer| Answer {
        ask: answer.ask,
        revision: answer.revision,
        text: answer.text.clone(),
        run: answer.run,
        by: "serve".to_owned(),
        comments: Vec::new(),
    });
    if let Some(answer) = &answer
        && let Some(why) = answerable(tx, task, answer, &sent.head, &repo, pull)?
    {
        return Ok(Err(why));
    }
    match (&answer, sent.hold_ms) {
        (Some(answer), Some(hold_ms)) => {
            if let Err(why) = tools::undo::hold_in(tx, call, answer, hold_ms, trace, head)? {
                return Ok(Err(refused(422, why)));
            }
        }
        (Some(answer), None) => {
            if let Err(why) = tools::answer_in_tx(tx, answer, trace, head)? {
                return Ok(Err(refused(422, why)));
            }
        }
        (None, _) => {
            // Delivered and rolled back, so a review that would reach no agent is refused now.
            tx.execute_batch("SAVEPOINT heard")?;
            let text = message(&repo, pull, &sent.summary, &comments_of(tx, &sent.drafts)?);
            let heard = deliver(tx, trace, task, &repo, pull, &text)?;
            tx.execute_batch("ROLLBACK TO heard; RELEASE heard")?;
            if let Err(why) = heard {
                return Ok(Err(refused(
                    422,
                    format!("the comments would reach no agent: {why}"),
                )));
            }
        }
    }
    let ask = answer.as_ref().map(|answer| answer.ask);
    store(tx, trace, sent, &subject, &call.to_string(), ask)
}

/// Stores the review of `sent` under `call` with the drafts it takes, held until its time, or
/// applied now when it holds for no undo.
fn store(
    tx: &Transaction,
    trace: &Trace,
    sent: &Send,
    subject: &Subject,
    call: &str,
    ask: Option<i64>,
) -> rusqlite::Result<Result<String, String>> {
    let (repo, pull) = (&subject.repo, subject.pull);
    let due: String = tx.query_row(
        "INSERT INTO reviews (call, repo, pull, head, task, by, summary, ask, due)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
           strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+' || (?9 / 1000.0) || ' seconds'))
         RETURNING due",
        params![
            call,
            repo,
            pull as i64,
            sent.head,
            subject.task,
            PERSON,
            sent.summary,
            ask,
            sent.hold_ms.unwrap_or(0) as i64
        ],
        |row| row.get(0),
    )?;
    if subject.task.is_none() {
        tx.execute(
            "INSERT INTO review_events (call, event, login, merges) VALUES (?1, ?2, ?3, ?4)",
            params![call, sent.event.name(), sent.login, sent.merges],
        )?;
    }
    for draft in &sent.drafts {
        tx.execute(
            "UPDATE review_drafts SET review = ?2 WHERE id = ?1",
            params![draft, call],
        )?;
    }
    let what = format!(
        "the review of {repo}#{pull} with {} comments",
        sent.drafts.len()
    );
    if sent.hold_ms.is_none() {
        apply(tx, trace, call)?;
        return Ok(Ok(format!("{what} is sent")));
    }
    Ok(Ok(format!(
        "{what} is sent at {due}, unless it is undone first"
    )))
}

/// Why an approval of `subject` at `read` cannot go: the last fetch pinned a newer head, or
/// none yet. GitHub would take it on an older commit, which is not what the person read.
fn approvable(tx: &Transaction, subject: &Subject, read: &str) -> rusqlite::Result<Option<String>> {
    let home = priory_runtime::runtime::home();
    let located = crate::diff::locate_pinned(tx, &home, &subject.repo, subject.pull)?;
    let pinned = located.as_ref().and_then(crate::diff::pinned_head);
    Ok(match pinned {
        None => Some(refused(
            409,
            format!(
                "Priory knows no head of {}#{} yet: read the diff, then approve",
                subject.repo, subject.pull
            ),
        )),
        Some((pinned, _)) if pinned != read => Some(refused(409, pushed(&pinned))),
        Some(_) => None,
    })
}

/// What the page says when a push came after the head `newer` the person did not read.
pub(crate) fn pushed(newer: &str) -> String {
    let short = &newer[..7.min(newer.len())];
    format!("A push came: head {short}. Show it before you approve.")
}

/// Why call `call` sends no new review: an undo came first, or it sent one already.
fn known(tx: &Transaction, call: &str) -> rusqlite::Result<Option<String>> {
    let found: Option<String> = tx
        .query_row("SELECT repo FROM reviews WHERE call = ?1", [call], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(found.map(|repo| match repo.as_str() {
        "" => refused(
            409,
            format!("call {call} was undone before its review arrived: nothing was sent"),
        ),
        _ => refused(409, format!("call {call} already sent a review")),
    }))
}

/// Why `sent` cannot go: another review waits, a draft is not one of the person's on this pull
/// request, or it passes a cap.
fn checked(tx: &Transaction, sent: &Send, subject: &Subject) -> rusqlite::Result<Option<String>> {
    let (repo, pull) = (subject.repo.as_str(), subject.pull);
    if subject.task.is_some() && sent.event != Event::Comment {
        return Ok(Some(refused(
            422,
            "a task's review goes to GitHub as a comment: approve or request changes on GitHub",
        )));
    }
    if subject.task.is_none() && sent.answer.is_some() {
        return Ok(Some(refused(
            422,
            format!("{repo}#{pull} is no task's: it has no ask to answer"),
        )));
    }
    let held: Option<String> = tx
        .query_row(
            "SELECT due FROM reviews WHERE repo = ?1 AND pull = ?2 AND by = ?3 AND outcome IS NULL",
            params![repo, pull as i64, PERSON],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(due) = held {
        return Ok(Some(refused(
            409,
            format!("a review of {repo}#{pull} is sent at {due}: undo it or wait"),
        )));
    }
    // A pull request's review is all its copy on GitHub: a second one while the first may still
    // land would post the same review twice.
    let on_its_way: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM reviews WHERE repo = ?1 AND pull = ?2 AND task IS NULL
           AND outcome = 'applied' AND github IN ('due', 'posting', 'unsure'))",
        params![repo, pull as i64],
        |row| row.get(0),
    )?;
    if subject.task.is_none() && on_its_way {
        return Ok(Some(refused(
            409,
            format!(
                "your last review of {repo}#{pull} is still on its way to GitHub: send again once it is posted or refused"
            ),
        )));
    }
    if !is_sha(&sent.head) {
        return Ok(Some(refused(
            422,
            "head is the full sha of the commit the page read",
        )));
    }
    if sent.drafts.is_empty()
        && sent.summary.trim().is_empty()
        && sent.answer.is_none()
        && sent.event != Event::Approve
    {
        return Ok(Some(refused(
            422,
            "a review sends drafts, a summary or an answer",
        )));
    }
    if sent.summary.len() > TEXT {
        return Ok(Some(refused(422, format!("summary is over {TEXT} bytes"))));
    }
    if let Some(hold_ms) = sent.hold_ms
        && !tools::undo::HOLD_MS.contains(&hold_ms)
    {
        return Ok(Some(refused(
            422,
            format!("hold_ms is {hold_ms}: hold a review for 1 to 10000 ms"),
        )));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut found = Vec::new();
    for draft in &sent.drafts {
        if !seen.insert(draft) {
            return Ok(Some(refused(422, format!("draft {draft} is named twice"))));
        }
        let draft_of: Option<(String, i64, String, Option<String>)> = tx
            .query_row(
                "SELECT repo, pull, by, review FROM review_drafts WHERE id = ?1",
                [draft],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        match draft_of {
            Some((of, number, by, None)) if of == repo && number == pull as i64 && by == PERSON => {
                found.push(*draft);
            }
            Some((_, _, _, Some(review))) => {
                return Ok(Some(refused(
                    409,
                    format!("draft {draft} went with review {review}"),
                )));
            }
            _ => {
                return Ok(Some(refused(
                    409,
                    format!("{repo}#{pull} has no draft {draft}"),
                )));
            }
        }
    }
    let bytes = flat_size(&sent.summary, &comments_of(tx, &found)?);
    if bytes > REVIEW {
        return Ok(Some(refused(
            422,
            format!(
                "the review would be {bytes} bytes on GitHub with every comment in its body, over {REVIEW}: send it in two reviews"
            ),
        )));
    }
    Ok(None)
}

/// The bytes of the review's body on GitHub when every comment goes in it, as after GitHub
/// refuses a comment's line: the most the body can hold, counted before anything goes out.
pub(super) fn flat_size(summary: &str, comments: &[Sent]) -> usize {
    let mark = super::post::mark(&uuid::Uuid::nil().to_string());
    let mut bytes = summary.len() + mark.len() + 2;
    for comment in comments {
        if let super::Anchor::Line {
            path,
            first,
            last,
            quote,
            ..
        } = &comment.anchor
        {
            let entry = super::in_body(
                path,
                *first,
                *last,
                "on an older commit",
                quote,
                &comment.body,
            );
            bytes += entry.len() + 2;
        }
    }
    bytes
}

/// Why `answer` cannot go with a review of `task`: its ask is another task's, moved or closed, or
/// it lets an irreversible step run while the pull request's head is not the one the person read.
fn answerable(
    tx: &Transaction,
    task: i64,
    answer: &Answer,
    read: &str,
    repo: &str,
    pull: u64,
) -> rusqlite::Result<Option<String>> {
    let irreversible = crate::listing::IRREVERSIBLE;
    let found: Option<(Option<i64>, i64, bool, bool)> = tx
        .query_row(
            &format!(
                "SELECT asks.task, asks.revision, asks.answer IS NULL AND asks.withdrawn IS NULL,
                   {irreversible}
                 FROM asks LEFT JOIN tasks ON tasks.id = asks.task WHERE asks.id = ?1"
            ),
            [answer.ask],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let ask = answer.ask;
    let Some((_, revision, open, irreversible)) = found.filter(|found| found.0 == Some(task))
    else {
        return Ok(Some(refused(422, format!("task {task} has no ask {ask}"))));
    };
    if !open || revision != answer.revision {
        return Ok(Some(refused(
            409,
            format!(
                "ask {ask} is answered or asked again since revision {}",
                answer.revision
            ),
        )));
    }
    if !irreversible {
        return Ok(None);
    }
    let subject = format!("{repo}#{pull}");
    // The page shows the mirror's head, which a fetch pins: the intake may not have read a push
    // yet. A head event the intake read after that fetch is newer, and so is its head; without a
    // fetch, the intake's head stands in.
    let located = crate::diff::locate_pull(tx, &priory_runtime::runtime::home(), task, &subject)?;
    let located = located.and_then(Result::ok);
    let pinned = located.as_ref().and_then(crate::diff::pinned_head);
    let intake: Option<String> = tx
        .query_row(
            "SELECT json_extract(data, '$.head_sha') FROM inbox
             WHERE subject = ?1 AND type LIKE 'github.pull_request%'
               AND json_extract(data, '$.head_sha') IS NOT NULL
             ORDER BY seq DESC LIMIT 1",
            [&subject],
            |row| row.get(0),
        )
        .optional()?;
    // An event's time says when it was written on GitHub, not when the intake read its head, so
    // only the fetch's own note orders the two: a fetch that started once the intake knew its head.
    let now = match (pinned, intake) {
        (Some((pinned, _)), None) => Some(pinned),
        (Some((pinned, _)), Some(intake)) if pinned == intake => Some(pinned),
        (Some((pinned, known)), Some(intake)) if known.as_ref() == Some(&intake) => Some(pinned),
        (Some(_), Some(intake)) => {
            if let Some(located) = &located {
                crate::diff::refetch(located);
            }
            return Ok(Some(refused(
                409,
                format!(
                    "the intake read {intake} as the head of {subject} after the page's diff was fetched: read the diff again before this answer"
                ),
            )));
        }
        (None, intake) => intake,
    };
    Ok(match now {
        None => Some(refused(
            409,
            format!("Priory knows no head of {subject} yet: read the diff, then answer"),
        )),
        Some(now) if now != read => Some(refused(
            409,
            format!(
                "{subject} moved to {now} since the page read {read}: read the diff again before this answer"
            ),
        )),
        Some(_) => None,
    })
}

/// The comments `drafts`, in the order the message and the post list them.
fn comments_of(tx: &Connection, drafts: &[i64]) -> rusqlite::Result<Vec<Sent>> {
    let mut comments = Vec::new();
    for draft in drafts {
        if let Some(comment) = comment(tx, "review_drafts.id = ?1", &draft.to_string())?.pop() {
            comments.push(comment);
        }
    }
    order(&mut comments);
    Ok(comments)
}

/// The comments review `call` sent.
pub(super) fn sent_with(db: &Connection, call: &str) -> rusqlite::Result<Vec<Sent>> {
    let mut comments = comment(db, "review_drafts.review = ?1", call)?;
    order(&mut comments);
    Ok(comments)
}

fn order(comments: &mut [Sent]) {
    comments.sort_by_key(|comment| match &comment.anchor {
        super::Anchor::Line { path, first, .. } => (0, path.clone(), *first, comment.id),
        super::Anchor::Shot { evidence, .. } => (1, String::new(), *evidence, comment.id),
    });
}

fn comment(db: &Connection, filter: &str, value: &str) -> rusqlite::Result<Vec<Sent>> {
    let mut statement = db.prepare(&format!(
        "SELECT review_drafts.id, head, path, side, first, last, quote, review_drafts.evidence, x, y,
           body, evidence.caption
         FROM review_drafts LEFT JOIN evidence ON evidence.id = review_drafts.evidence
         WHERE {filter}"
    ))?;
    let rows = statement.query_map([value], |row| {
        let anchor = match row.get::<_, Option<i64>>(7)? {
            Some(evidence) => super::Anchor::Shot {
                evidence,
                x: row.get(8)?,
                y: row.get(9)?,
            },
            None => super::Anchor::Line {
                path: row.get(2)?,
                side: super::Side::of(&row.get::<_, String>(3)?).unwrap_or(super::Side::Right),
                first: row.get(4)?,
                last: row.get(5)?,
                quote: row.get(6)?,
            },
        };
        Ok(Sent {
            id: row.get(0)?,
            head: row.get(1)?,
            anchor,
            body: row.get(10)?,
            caption: row.get(11)?,
        })
    })?;
    rows.collect()
}

/// The one message the task's agent hears: each comment with its file, lines, quoted code and
/// head, or its screenshot and point. Quoted lines start with `>` and the person's with `| `, so
/// no line of theirs reads as a header.
pub(super) fn message(repo: &str, pull: u64, summary: &str, comments: &[Sent]) -> String {
    let mut text = format!(
        "{}The person reviewed {repo}#{pull} in Priory and wrote {} comments. Answer each one, and say what you changed or why you kept it.\n",
        tools::SAYS,
        comments.len()
    );
    let framed = |text: &str| -> String {
        super::broken(text)
            .into_iter()
            .map(|line| format!("| {line}\n"))
            .collect()
    };
    if !summary.trim().is_empty() {
        text.push_str("Summary:\n");
        text.push_str(&framed(summary));
    }
    for (number, comment) in comments.iter().enumerate() {
        let number = number + 1;
        match &comment.anchor {
            super::Anchor::Line {
                path,
                side,
                first,
                last,
                quote,
            } => {
                let lines = match first == last {
                    true => format!("line {first}"),
                    false => format!("lines {first} to {last}"),
                };
                let side = match side {
                    super::Side::Left => "the base's side",
                    super::Side::Right => "the head's side",
                };
                let head = &comment.head[..12.min(comment.head.len())];
                text.push_str(&format!(
                    "Comment {number}, on {} {lines} ({side}) at commit {head}:\n",
                    super::quoted(path)
                ));
                for line in super::broken(quote) {
                    text.push_str(&format!("> {line}\n"));
                }
            }
            super::Anchor::Shot { evidence, x, y } => {
                let caption = comment.caption.as_deref().unwrap_or_default();
                text.push_str(&format!(
                    "Comment {number}, on screenshot {evidence} {caption:?}, {:.0}% across and {:.0}% down:\n",
                    x * 100.0,
                    y * 100.0
                ));
            }
        }
        text.push_str(&framed(&comment.body));
    }
    text
}

/// Gives `text` to `task`'s agent as a say does: it wakes a sleeping agent, waits on an open ask,
/// or reopens the done task on its open pull request.
fn deliver(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    repo: &str,
    pull: u64,
    text: &str,
) -> rusqlite::Result<Result<String, String>> {
    let state: Option<String> = tx
        .query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })
        .optional()?;
    match state.as_deref() {
        None => Ok(Err(format!("there is no task {task}"))),
        Some("done") => {
            let wanted = crate::route::pull_request(repo, pull);
            tools::say_reopens(tx, trace, task, text, Some(&wanted))
        }
        // A person's review comments, as a person's say.
        Some(state) => tools::say_or_hold(
            tx,
            task,
            text,
            state,
            &trace.factory.workflows,
            tools::Speaker::Person,
        ),
    }
}

/// Ends the hold of review `call`: its comments go to the agent in one message, and those on code
/// are due on GitHub. A message no agent can take still lets the post go, with a report line.
pub(super) fn apply(tx: &Transaction, trace: &Trace, call: &str) -> rusqlite::Result<()> {
    let ended = tx
        .query_row(
            &format!(
                "UPDATE reviews SET outcome = 'applied', ended = {NOW_MS}
                 WHERE call = ?1 AND outcome IS NULL RETURNING task, repo, pull, summary"
            ),
            [call],
            |row| {
                Ok((
                    row.get::<_, Option<i64>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((task, repo, pull, summary)) = ended else {
        return Ok(());
    };
    let event: String = tx.query_row(
        &format!("SELECT {EVENT} FROM reviews WHERE call = ?1"),
        [call],
        |row| row.get(0),
    )?;
    let pull = pull as u64;
    let comments = sent_with(tx, call)?;
    let on_code = comments
        .iter()
        .any(|comment| matches!(comment.anchor, super::Anchor::Line { .. }));
    if on_code || !summary.trim().is_empty() || event != Event::Comment.name() {
        tx.execute(
            &format!("UPDATE reviews SET github = 'due', next_try = {NOW_MS} WHERE call = ?1"),
            [call],
        )?;
    }
    // A pull request no task holds has no agent to tell.
    let Some(task) = task else {
        return Ok(());
    };
    let text = message(&repo, pull, &summary, &comments);
    match deliver(tx, trace, task, &repo, pull, &text)? {
        Ok(_) => {
            tx.execute(
                "UPDATE reviews SET prompt = (SELECT max(id) FROM outbox WHERE task = ?2) WHERE call = ?1",
                params![call, task],
            )?;
        }
        Err(why) => {
            tx.execute(
                "UPDATE reviews SET unheard = ?2 WHERE call = ?1",
                params![call, why],
            )?;
            let line = format!("the review of {repo}#{pull} reached no agent: {why}");
            crate::post::report(tx, "priory", &line)
                .map_err(|why| rusqlite::Error::ToSqlConversionFailure(why.into()))?;
        }
    }
    Ok(())
}

/// After the held answer of call `call` applied, or was refused at its deadline: its review goes
/// with it, or its comments become drafts again.
pub(crate) fn answered(
    tx: &Transaction,
    trace: &Trace,
    call: &str,
    applied: bool,
) -> rusqlite::Result<()> {
    if applied {
        return apply(tx, trace, call);
    }
    let refused = tx.execute(
        &format!(
            "UPDATE reviews SET outcome = 'refused', ended = {NOW_MS},
               why = (SELECT why FROM pending_answers WHERE call = ?1)
             WHERE call = ?1 AND outcome IS NULL"
        ),
        [call],
    )?;
    if refused == 1 {
        tx.execute(
            "UPDATE review_drafts SET review = NULL WHERE review = ?1",
            [call],
        )?;
        crate::post::report(
            tx,
            "priory",
            "a review's answer was refused at its deadline: its comments are drafts again",
        )
        .map_err(|why| rusqlite::Error::ToSqlConversionFailure(why.into()))?;
    }
    Ok(())
}

/// After the held answer of call `call` was withdrawn: its review is undone with it.
pub(crate) fn withdrawn_with(tx: &Transaction, call: &str) -> rusqlite::Result<()> {
    let undone = tx.execute(
        &format!(
            "UPDATE reviews SET outcome = 'withdrawn', ended = {NOW_MS}
             WHERE call = ?1 AND outcome IS NULL"
        ),
        [call],
    )?;
    if undone == 1 {
        tx.execute(
            "UPDATE review_drafts SET review = NULL WHERE review = ?1",
            [call],
        )?;
    }
    Ok(())
}

/// A review row's task, repository, pull request, outcome and end.
type Owned = (Option<i64>, String, i64, Option<String>, Option<String>);

/// `DELETE /api/tasks/{id}/review/{call}`: undoes the review and its held answer before the hold
/// ends, and its comments become drafts again. One that comes before its review leaves a mark, so
/// the review is refused when it arrives.
pub(super) fn withdraw(
    tx: &Transaction,
    subject: &Subject,
    call: uuid::Uuid,
) -> rusqlite::Result<Result<String, String>> {
    let call = call.to_string();
    let found: Option<Owned> = tx
        .query_row(
            "SELECT task, repo, pull, outcome, ended FROM reviews WHERE call = ?1",
            [&call],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()?;
    let Some((of, repo, pull, outcome, ended)) = found else {
        tx.execute(
            &format!(
                "INSERT INTO reviews (call, repo, pull, head, task, by, due, outcome, ended, why)
                 VALUES (?1, '', 0, '', ?2, ?3, {NOW_MS}, 'withdrawn', {NOW_MS},
                   'undone before it arrived')"
            ),
            params![call, subject.task, PERSON],
        )?;
        return Ok(Ok(format!(
            "review {call} is undone before it arrived, and nothing will be sent"
        )));
    };
    if !subject.sent(of, &repo, pull) {
        return Ok(Err(refused(
            404,
            format!("{} sent no review {call}", subject.name()),
        )));
    }
    match outcome.as_deref() {
        None => {
            tx.execute(
                &format!(
                    "UPDATE pending_answers SET outcome = 'withdrawn', ended = {NOW_MS}
                     WHERE call = ?1 AND outcome IS NULL"
                ),
                [&call],
            )?;
            withdrawn_with(tx, &call)?;
            Ok(Ok(format!(
                "review {call} is undone: its comments are drafts again, and nothing was sent"
            )))
        }
        Some("withdrawn") => Ok(Ok(format!(
            "review {call} is undone: its comments are drafts again, and nothing was sent"
        ))),
        Some("applied") => Ok(Err(refused(
            409,
            format!("review {call} was sent at {}", ended.unwrap_or_default()),
        ))),
        _ => Ok(Err(refused(
            409,
            format!("review {call} was refused at {}", ended.unwrap_or_default()),
        ))),
    }
}

/// Ends the hold of each review whose time passed and whose answer, if any, is not held: a held
/// answer's tick applies its review. One transaction each, so an undo takes the same lock. A held
/// answer that ended without its review, as a release before reviews ends it, decides the review:
/// it goes only with an answer that applied.
pub(crate) fn tick(db: &mut Connection, trace: &Trace) -> rusqlite::Result<()> {
    let due = db
        .prepare(&format!(
            "SELECT call, (SELECT outcome FROM pending_answers
                 WHERE pending_answers.call = reviews.call)
             FROM reviews WHERE outcome IS NULL AND due <= {NOW_MS}
             AND NOT EXISTS (SELECT 1 FROM pending_answers WHERE pending_answers.call = reviews.call
               AND pending_answers.outcome IS NULL)
             ORDER BY due"
        ))?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (call, answer) in due {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        match answer.as_deref() {
            None => apply(&tx, trace, &call)?,
            Some("withdrawn") => withdrawn_with(&tx, &call)?,
            Some(outcome) => answered(&tx, trace, &call, outcome == "applied")?,
        }
        tx.commit()?;
    }
    Ok(())
}
