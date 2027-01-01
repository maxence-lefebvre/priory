//! The copy of a sent review on GitHub: one review of plain comments, posted with the `gh` login
//! of this runner. A post that may have reached GitHub is found by its mark before any new try,
//! so a review is never posted twice and never lost. Every `gh` and `git` call runs on a thread of
//! its own, as `evidence::tick` runs its commands, so a GitHub that hangs never stops the loop.

use super::place::{self, Diff, Placed};
use super::send::{Sent, sent_with};
use super::{Anchor, EVENT, Event, NOW_MS, Subject, refused};
use priory_runtime::runtime::{self, PostFailed, REVIEW_MARK};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::thread::JoinHandle;
use std::time::Duration;

/// How long a review keeps trying to reach GitHub before the desk says it did not.
const TRYING: &str = "-30 minutes";
/// The most copies that read or post at once.
const RUNNING: usize = 3;
/// The most time one look takes in all: its reads of the reviews, of `gh`'s login and of the diff.
const LOOK: Duration = Duration::from_secs(120);

/// The line that marks the copy of review `call`.
pub(crate) fn mark(call: &str) -> String {
    format!("{REVIEW_MARK}{call} -->")
}

/// The review ids that a mark in `body` names.
pub(crate) fn marked(body: &str) -> impl Iterator<Item = &str> {
    body.match_indices(REVIEW_MARK).filter_map(|(at, _)| {
        let rest = &body[at + REVIEW_MARK.len()..];
        let call = rest.split_once(" -->")?.0;
        uuid::Uuid::parse_str(call).is_ok().then_some(call)
    })
}

/// The copies that read or post now, by review.
#[derive(Default)]
pub struct Posts {
    running: HashMap<String, JoinHandle<Done>>,
    /// The reviews of `running` whose thread posts, rather than reads.
    posting: std::collections::HashSet<String>,
}

impl Posts {
    /// Whether a post runs, which an upgrade waits for.
    pub fn posting(&self) -> bool {
        !self.posting.is_empty()
    }
}

/// On a stop: waits for each post that runs, within its limit, and stores what it did, so the
/// next daemon never posts a review that GitHub takes after this one ends. A read is left to end
/// with the process: it posts nothing.
pub(crate) fn stop(db: &mut Connection, posts: &mut Posts) -> rusqlite::Result<()> {
    let until =
        priory_runtime::clock::stopwatch() + runtime::loop_timeout() + Duration::from_secs(2);
    let calls: Vec<String> = posts.posting.iter().cloned().collect();
    for call in calls {
        let Some(job) = posts.running.remove(&call) else {
            continue;
        };
        posts.posting.remove(&call);
        while !job.is_finished() && priory_runtime::clock::stopwatch() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        if job.is_finished() {
            let done = job
                .join()
                .unwrap_or_else(|_| Done::Later("its thread panicked".to_owned()));
            ended(db, posts, &call, done)?;
        }
    }
    Ok(())
}

/// How a thread of a copy ended.
enum Done {
    /// The copy is on GitHub, at this address.
    Found(String),
    /// Nothing went out, and the copy tries again later, for this reason.
    Later(String),
    /// The copy stops trying: it did not reach GitHub, or `maybe` it did and no read can say.
    Failed { maybe: bool, why: String },
    /// Nothing went out, and nothing will: the comments are drafts again, for this reason.
    Returned(String),
    /// The review to post, as `login`.
    Ready { login: String, body: Vec<u8> },
    /// What the post did.
    Posted(Result<String, PostFailed>),
}

/// Stores what each finished copy did, then starts the copies that are due, up to `RUNNING`.
pub(crate) fn tick(db: &mut Connection, home: &Path, posts: &mut Posts) -> rusqlite::Result<()> {
    let finished: Vec<String> = posts
        .running
        .iter()
        .filter(|(_, job)| job.is_finished())
        .map(|(call, _)| call.clone())
        .collect();
    for call in finished {
        let job = posts.running.remove(&call).expect("a finished copy runs");
        posts.posting.remove(&call);
        let done = job
            .join()
            .unwrap_or_else(|_| Done::Later("its thread panicked".to_owned()));
        ended(db, posts, &call, done)?;
    }
    if posts.running.len() >= RUNNING {
        return Ok(());
    }
    let due = db
        .prepare(&format!(
            "SELECT call FROM reviews WHERE github IN ('due', 'posting', 'unsure')
             AND next_try <= {NOW_MS} ORDER BY next_try LIMIT {}",
            RUNNING * 2
        ))?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for call in due {
        if posts.running.len() >= RUNNING {
            break;
        }
        if !posts.running.contains_key(&call) {
            start(db, home, posts, &call)?;
        }
    }
    Ok(())
}

struct Due {
    repo: String,
    pull: u64,
    task: Option<i64>,
    /// The head the person read.
    head: String,
    event: Event,
    summary: String,
    github: String,
    login: Option<String>,
    flat: bool,
    late: bool,
    why: Option<String>,
    /// For a pull request no task holds: the login its page named.
    shown: Option<String>,
    /// For a pull request no task holds: the person's second tap on an approval that may merge.
    merges: bool,
}

fn due(db: &Connection, call: &str) -> rusqlite::Result<Due> {
    db.query_row(
        &format!(
            "SELECT repo, pull, task, summary, github, login, flat,
               first_try IS NOT NULL AND first_try < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '{TRYING}'),
               github_why, head, {EVENT},
               (SELECT login FROM review_events WHERE review_events.call = reviews.call),
               coalesce((SELECT merges FROM review_events WHERE review_events.call = reviews.call), 0)
             FROM reviews WHERE call = ?1"
        ),
        [call],
        |row| {
            Ok(Due {
                repo: row.get(0)?,
                pull: row.get::<_, i64>(1)? as u64,
                task: row.get(2)?,
                summary: row.get(3)?,
                github: row.get(4)?,
                login: row.get(5)?,
                flat: row.get(6)?,
                late: row.get(7)?,
                why: row.get(8)?,
                head: row.get(9)?,
                event: Event::of(&row.get::<_, String>(10)?).unwrap_or_default(),
                shown: row.get(11)?,
                merges: row.get(12)?,
            })
        },
    )
}

/// Reads what the copy of review `call` needs from the state, then looks on a thread.
fn start(db: &Connection, home: &Path, posts: &mut Posts, call: &str) -> rusqlite::Result<()> {
    let due = due(db, call)?;
    let comments = sent_with(db, call)?;
    // The review's own pull request, even once its task works on another branch of a stack.
    let subject = format!("{}#{}", due.repo, due.pull);
    let located = match due.task {
        Some(task) => match crate::diff::locate_pull(db, home, task, &subject)? {
            Some(located) => Some(located),
            None => {
                let why = "its task is gone, and the diff that places its comments with it";
                return failed(db, call, &due, false, why);
            }
        },
        None => {
            // A task can take the pull request during the hold: its review goes on its own page.
            if due.github == "due"
                && let Some(task) = crate::listing::owning(db, &due.repo, due.pull)?
            {
                let (id, key) = (task["id"].as_i64().unwrap_or_default(), &task["key"]);
                let why = super::acts::owned(&subject, id, key.as_str().unwrap_or_default());
                return returned(db, call, &due, &why);
            }
            let pinned = crate::diff::locate_pinned(db, home, &due.repo, due.pull)?;
            Some(pinned.ok_or_else(|| {
                crate::diff::Missing::none(format!("no fetch pinned the diff of {subject} yet"))
            }))
        }
    };
    let mark = mark(call);
    let job = priory_runtime::clock::spawn(move || look(&due, located, &comments, &mark));
    posts.running.insert(call.to_owned(), job);
    Ok(())
}

/// Off the loop: whether GitHub holds the copy already, else the review to post.
fn look(
    due: &Due,
    located: Option<Result<crate::diff::Located, crate::diff::Missing>>,
    comments: &[Sent],
    mark: &str,
) -> Done {
    let deadline = priory_runtime::clock::stopwatch() + LOOK;
    // A post that may have reached GitHub posts nothing new until a read of every page says no.
    // The read comes before the 30 minutes count, so a desktop that slept finds its copy.
    if due.github != "due" {
        let Some(login) = due
            .login
            .clone()
            .or_else(priory_intake::intake::github_login_now)
        else {
            let why = "gh names no login to read the reviews as".to_owned();
            return match due.late {
                true => Done::Failed { maybe: true, why },
                false => Done::Later(why),
            };
        };
        match priory_intake::intake::review_with(&due.repo, due.pull, mark, &login, deadline) {
            Ok(Some((_, url))) => return Done::Found(url),
            Ok(None) => {}
            Err(why) if due.late => {
                let why = format!("reading its reviews failed: {why}");
                return Done::Failed { maybe: true, why };
            }
            Err(why) => return Done::Later(format!("reading the reviews failed: {why}")),
        }
    }
    if due.late {
        let why = due.why.as_deref().unwrap_or("GitHub did not answer");
        let why = format!("for 30 minutes: {why}");
        return Done::Failed { maybe: false, why };
    }
    // Asked again for each post: a person can switch `gh`'s login.
    let Some(login) = priory_intake::intake::github_login_now() else {
        return Done::Later("gh names no login to post as".to_owned());
    };
    if due.task.is_none()
        && let Err(done) = still(due, &login)
    {
        return done;
    }
    let paths: Vec<&str> = comments
        .iter()
        .filter_map(|comment| match &comment.anchor {
            Anchor::Line { path, .. } => Some(path.as_str()),
            Anchor::Shot { .. } => None,
        })
        .collect();
    let review = Diff::now(located, &paths).and_then(|diff| payload(&diff, due, comments, mark));
    match review {
        Ok(review) => Done::Ready {
            login,
            body: serde_json::to_vec(&review).expect("a review serializes"),
        },
        Err(why) => Done::Later(format!("the diff is not ready: {why}")),
    }
}

/// Whether the review of a pull request no task holds may still go, read right before its post:
/// `gh` posts as the login the page named, GitHub takes its end, an approval covers the head now,
/// and one that may merge now had the second tap. GitHub takes an approval of an older commit and
/// of a merged pull request, so only this read stops them.
fn still(due: &Due, login: &str) -> Result<(), Done> {
    if let Some(shown) = &due.shown
        && !shown.eq_ignore_ascii_case(login)
    {
        return Err(Done::Returned(super::acts::switched(login, shown)));
    }
    use priory_intake::intake::pull_body;
    let read = pull_body::read(&due.repo, due.pull)
        .map_err(|why| Done::Later(format!("reading the pull request before the post: {why}")))?;
    let gates = pull_body::gates(&due.repo, due.pull);
    if let Err(why) = &gates
        && due.event == Event::Approve
        && !due.merges
    {
        let why = format!("reading whether the approval may merge it: {why}");
        return Err(Done::Later(why));
    }
    let gates = gates.as_ref().map_err(String::as_str);
    let facts = super::acts::Facts {
        repo: &due.repo,
        number: due.pull,
        state: super::acts::state_of(&read),
        author: read.user.as_ref().map(|user| user.login.as_str()),
        login: Some(login),
        gates,
    };
    super::acts::open(&facts, due.event).map_err(Done::Returned)?;
    if due.event != Event::Approve {
        return Ok(());
    }
    if read.head.sha != due.head {
        return Err(Done::Returned(super::send::pushed(&read.head.sha)));
    }
    match super::acts::merges(gates) {
        Some(reason) if !due.merges => Err(Done::Returned(format!(
            "Approving {}#{} may merge it at once now: {reason}. Tap Approve again to approve it anyway",
            due.repo, due.pull
        ))),
        _ => Ok(()),
    }
}

fn ended(db: &Connection, posts: &mut Posts, call: &str, done: Done) -> rusqlite::Result<()> {
    let due = due(db, call)?;
    match done {
        Done::Found(url) => posted(db, call, &url),
        Done::Later(why) => later(db, call, &why),
        Done::Failed { maybe: false, why } if due.task.is_none() => returned(db, call, &due, &why),
        Done::Failed { maybe, why } => failed(db, call, &due, maybe, &why),
        Done::Returned(why) => returned(db, call, &due, &why),
        Done::Ready { login, body } => {
            // Stored before the post starts: a restart in the post reads for the copy first, and
            // only once the post's limit has passed, so a `gh` that outlived a crash is done.
            let after = runtime::loop_timeout().as_secs() + 5;
            db.execute(
                &format!(
                    "UPDATE reviews SET github = 'posting', tries = tries + 1, login = ?2,
                       first_try = coalesce(first_try, {NOW_MS}),
                       next_try = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+{after} seconds')
                     WHERE call = ?1"
                ),
                params![call, login],
            )?;
            let (repo, pull) = (due.repo.clone(), due.pull);
            let job = priory_runtime::clock::spawn(move || {
                Done::Posted(runtime::post_review(&repo, pull, &body))
            });
            posts.running.insert(call.to_owned(), job);
            posts.posting.insert(call.to_owned());
            Ok(())
        }
        Done::Posted(Ok(reply)) => {
            let reply: Value = serde_json::from_str(&reply).unwrap_or(Value::Null);
            match reply["html_url"].as_str() {
                Some(url) => posted(db, call, url),
                None => unsure(db, call, "GitHub's answer named no review"),
            }
        }
        Done::Posted(Err(PostFailed::Unsure(why))) => unsure(db, call, &why),
        // Nothing was posted: the next try puts every comment in the review's body.
        Done::Posted(Err(PostFailed::Refused { why, lines: true })) if !due.flat => {
            db.execute(
                &format!(
                    "UPDATE reviews SET github = 'due', flat = 1, next_try = {NOW_MS}, github_why = ?2
                     WHERE call = ?1"
                ),
                params![call, why],
            )?;
            Ok(())
        }
        Done::Posted(Err(PostFailed::Refused { why, .. })) if due.task.is_none() => {
            returned(db, call, &due, &why)
        }
        Done::Posted(Err(PostFailed::Refused { why, .. })) => failed(db, call, &due, false, &why),
    }
}

/// GitHub's body for the review: one comment per line it can take, every other comment in the
/// body with its file and line, and the mark on the body and on each comment.
fn payload(diff: &Diff, due: &Due, comments: &[Sent], mark: &str) -> Result<Value, String> {
    let mut inline = Vec::new();
    let mut outside = Vec::new();
    for comment in comments {
        let Anchor::Line {
            path,
            side,
            first,
            last,
            quote,
        } = &comment.anchor
        else {
            continue;
        };
        let placed = match due.flat {
            true => Placed::Outside,
            false => place::place(
                *side,
                *first,
                *last,
                quote,
                comment.head == diff.head,
                diff.shown(path)?,
            ),
        };
        let Some((start, line)) = placed.lines() else {
            let why = match placed {
                Placed::Older => "on an older commit",
                _ => "outside the diff",
            };
            let entry = super::in_body(path, *first, *last, why, quote, &comment.body);
            outside.push(entry);
            continue;
        };
        let mut posted = json!({
            "path": path,
            "line": line,
            "side": side.name(),
            "body": format!("{}\n\n{mark}", comment.body),
        });
        if start != line {
            posted["start_line"] = json!(start);
            posted["start_side"] = json!(side.name());
        }
        inline.push(posted);
    }
    let mut body: Vec<String> = Vec::new();
    if !due.summary.trim().is_empty() {
        body.push(due.summary.clone());
    }
    body.extend(outside);
    body.push(mark.to_owned());
    if due.event == Event::Approve && diff.head != due.head {
        return Err(format!(
            "the diff's head is {}, not the one approved",
            diff.head
        ));
    }
    Ok(json!({
        "commit_id": diff.head,
        "event": due.event.name(),
        "body": body.join("\n\n"),
        "comments": inline,
    }))
}

fn posted(db: &Connection, call: &str, url: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE reviews SET github = 'posted', url = ?2, github_why = NULL, next_try = NULL
         WHERE call = ?1",
        params![call, url],
    )?;
    Ok(())
}

/// The post may have reached GitHub: the next try reads first, after a wait that doubles from 5 s
/// up to 10 minutes.
fn unsure(db: &Connection, call: &str, why: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE reviews SET github = 'unsure', github_why = ?2,
           next_try = strftime('%Y-%m-%dT%H:%M:%fZ', 'now',
             '+' || min(600, 5 << max(0, min(tries, 8) - 1)) || ' seconds')
         WHERE call = ?1",
        params![call, why],
    )?;
    Ok(())
}

/// Nothing reached GitHub yet: the same state tries again after the same wait.
fn later(db: &Connection, call: &str, why: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE reviews SET github_why = ?2, first_try = coalesce(first_try,
             strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
           next_try = strftime('%Y-%m-%dT%H:%M:%fZ', 'now',
             '+' || min(600, 5 << max(0, min(tries, 8) - 1)) || ' seconds'),
           tries = tries + 1
         WHERE call = ?1",
        params![call, why],
    )?;
    Ok(())
}

/// The copy stops trying: the desk says whether it did not reach GitHub or may have, and whether
/// its comments reached the agent. The comments stay with their review. The state and the line are
/// written together, so no read finds the review failed with no line on the desk.
fn failed(db: &Connection, call: &str, due: &Due, maybe: bool, why: &str) -> rusqlite::Result<()> {
    db.execute_batch("SAVEPOINT review_failed")?;
    match stop_trying(db, call, due, maybe, why) {
        Ok(()) => db.execute_batch("RELEASE review_failed"),
        Err(error) => {
            db.execute_batch("ROLLBACK TO review_failed; RELEASE review_failed")?;
            Err(error)
        }
    }
}

fn stop_trying(
    db: &Connection,
    call: &str,
    due: &Due,
    maybe: bool,
    why: &str,
) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE reviews SET github = 'failed', github_why = ?2, next_try = NULL WHERE call = ?1",
        params![call, why],
    )?;
    let (prompt, unheard): (Option<i64>, Option<String>) = db.query_row(
        "SELECT prompt, unheard FROM reviews WHERE call = ?1",
        [call],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let reached = match maybe {
        true => "may have reached GitHub, but no read can say",
        false => "did not reach GitHub",
    };
    let agent = match (due.task, prompt, unheard) {
        (None, ..) => "It is no task's, so no agent was told".to_owned(),
        (_, Some(prompt), _) => format!("Its comments reached the agent in prompt {prompt}"),
        (_, None, Some(unheard)) => format!("Its comments reached no agent either: {unheard}"),
        (_, None, None) => "Its comments reached no agent either".to_owned(),
    };
    let line = format!(
        "the review of {}#{} {reached}: {why}. {agent}. Retry it from the review page, which reads GitHub first",
        due.repo, due.pull
    );
    crate::post::report(db, "priory", &line)
        .map_err(|why| rusqlite::Error::ToSqlConversionFailure(why.into()))
}

/// The post of a pull request no task holds did not reach GitHub, and will not: its comments are
/// drafts again, as the person wrote them, and the review says why. The desk says so too.
fn returned(db: &Connection, call: &str, due: &Due, why: &str) -> rusqlite::Result<()> {
    db.execute_batch("SAVEPOINT review_returned")?;
    let done = (|| {
        db.execute(
            &format!(
                "UPDATE reviews SET outcome = 'refused', why = ?2, ended = {NOW_MS}, github = 'none',
                   github_why = ?2, next_try = NULL WHERE call = ?1"
            ),
            params![call, why],
        )?;
        db.execute(
            "UPDATE review_drafts SET review = NULL WHERE review = ?1",
            [call],
        )?;
        let line = format!(
            "the review of {}#{} did not reach GitHub: {why} Its comments are drafts again on the review page",
            due.repo, due.pull
        );
        crate::post::report(db, "priory", &line)
            .map_err(|why| rusqlite::Error::ToSqlConversionFailure(why.into()))
    })();
    match done {
        Ok(()) => db.execute_batch("RELEASE review_returned"),
        Err(error) => {
            db.execute_batch("ROLLBACK TO review_returned; RELEASE review_returned")?;
            Err(error)
        }
    }
}

/// `POST .../review/{call}/retry`: tries a failed copy again, reading GitHub first.
pub(super) fn retry(
    tx: &Transaction,
    subject: &Subject,
    call: uuid::Uuid,
) -> rusqlite::Result<Result<String, String>> {
    let call = call.to_string();
    let github: Option<(Option<i64>, String, i64, String)> = tx
        .query_row(
            "SELECT task, repo, pull, github FROM reviews WHERE call = ?1",
            [&call],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let github = github
        .filter(|(task, repo, pull, _)| subject.sent(*task, repo, *pull))
        .map(|(.., github)| github);
    match github {
        Some(github) if github == "failed" => {
            tx.execute(
                &format!(
                    "UPDATE reviews SET github = 'unsure', first_try = NULL, tries = 0,
                       next_try = {NOW_MS} WHERE call = ?1"
                ),
                [&call],
            )?;
            Ok(Ok(format!("review {call} tries GitHub again")))
        }
        Some(github) => Ok(Err(refused(
            409,
            format!("review {call} is {github} on GitHub, not failed"),
        ))),
        None => Ok(Err(refused(
            404,
            format!("{} sent no review {call}", subject.name()),
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_names_its_review_and_text_that_only_looks_like_one_names_none() {
        let call = "0a1b2c3d-0000-4000-8000-0000000000b1";
        let body = format!(
            "x {} y <!-- priory-review:nope --> {}",
            mark(call),
            mark(call)
        );
        assert_eq!(marked(&body).collect::<Vec<_>>(), [call, call]);
        assert_eq!(marked("<!-- priory-review:").count(), 0);
    }
}
