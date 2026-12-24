//! A hold's `deployed` condition: until a commit is live in a GitHub environment, as the intake's
//! deployment events say, then a delay. Each judgment reads the inbox again, so a restart in any
//! phase finds the same answer.

use priory_factory::factory::{Deployed, Then};
use rusqlite::{OptionalExtension, Transaction, params};
use std::collections::BTreeMap;

/// One deployment's newest state, from the intake.
pub(crate) const STATUS: &str = "github.deployment.status";
/// A watched commit already live when the intake first read it.
pub(crate) const LIVE: &str = "github.deployment.live";
/// An environment the intake could not read.
pub(crate) const UNREADABLE: &str = "github.deployment.unreadable";
/// The intake read an environment: its first good read, one after it was unreadable, or a new set
/// of watched commits GitHub does not know.
pub(crate) const READ: &str = "github.deployment.read";

/// A `holds` row's kind, with `deploy` for a deploy hold. The row itself says `time`, since the
/// table's kinds are fixed: its `until` stays null until the deploy, so a release before 228 waits
/// until the delay's end once this one wrote it.
pub(crate) const KIND: &str = "CASE WHEN EXISTS (SELECT 1 FROM deploy_holds
  WHERE deploy_holds.hold = holds.id) THEN 'deploy' ELSE holds.kind END";

/// The days a deploy is waited for before a person is asked, unless the hold says.
const GIVE_UP_DAYS: u32 = 14;
/// The most days a hold may wait for its deploy, and the longest delay after it.
const MOST_DAYS: u32 = 90;
/// How long an unreadable environment shows on the reason with no newer word of it.
const UNREADABLE_HOURS: u32 = 26;
/// How long an environment stays unreadable after a deploy's delay before a person is asked, so
/// one failed read asks no one.
const ASK_UNREADABLE_MINUTES: u32 = 60;
/// The words only the ask of a deploy whose environment turned unreadable holds, so a read that
/// shows the commit is not live withdraws it.
const UNSEEN: &str = "so a rollback would go unseen";
const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";

/// A `deployed` condition, checked, as `deploy_holds` stores it.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Spec {
    repo: String,
    environment: String,
    pull_request: Option<i64>,
    sha: Option<String>,
    /// The delay in minutes, or `None` for the next full UTC day.
    then_minutes: Option<i64>,
    give_up_days: u32,
}

impl Spec {
    /// The resource of the hold's row and of the intake's deployment events.
    pub(crate) fn resource(&self) -> String {
        resource(&self.repo, &self.environment)
    }

    /// What it waits for, such as `acme/shop 18e5f79 is live in production, then 24 h`.
    pub(crate) fn awaited(&self) -> String {
        let what = match &self.sha {
            Some(sha) => format!("{} {}", self.repo, short(sha)),
            None => format!(
                "the merge commit of {}#{}",
                self.repo,
                self.pull_request.unwrap_or_default()
            ),
        };
        format!(
            "{what} is live in {}{}",
            self.environment,
            delay(self.then_minutes)
        )
    }
}

/// `, then 24 h`, or nothing for no delay.
fn delay(then_minutes: Option<i64>) -> String {
    match then_minutes {
        None => ", then a full UTC day".to_owned(),
        Some(0) => String::new(),
        Some(minutes) if minutes % 60 == 0 => format!(", then {} h", minutes / 60),
        Some(minutes) => format!(", then {minutes} min"),
    }
}

/// `github:<owner/name>@deploy:<environment>`. A branch name cannot hold `:`, so no branch watch
/// reads the same.
pub(crate) fn resource(repo: &str, environment: &str) -> String {
    format!("github:{repo}@deploy:{environment}")
}

/// `deployed` checked, with the task's repository `repo` when it names none.
pub(crate) fn spec(
    tx: &Transaction,
    deployed: &Deployed,
    repo: Option<&str>,
) -> rusqlite::Result<Result<Spec, String>> {
    let spec = match checked(deployed, repo) {
        Ok(spec) => spec,
        Err(error) => return Ok(Err(error)),
    };
    if let Some(why) = unreadable(tx, &spec.repo, &spec.environment)? {
        return Ok(Err(format!(
            "cannot read deployments of {} in {}: {why}",
            spec.environment, spec.repo
        )));
    }
    Ok(Ok(spec))
}

/// `deployed` checked on its own, with no state.
fn checked(deployed: &Deployed, repo: Option<&str>) -> Result<Spec, String> {
    let Some(repo) = deployed.repo.as_deref().or(repo) else {
        return Err("deployed needs a repo, owner/name, since the task has none".to_owned());
    };
    let named = |part: &str| {
        !part.is_empty()
            && part.len() <= 100
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    if !repo
        .split_once('/')
        .is_some_and(|(owner, name)| named(owner) && named(name))
    {
        return Err(format!("deployed repo takes owner/name, not {repo:?}"));
    }
    let environment = deployed.environment.trim();
    if environment.is_empty()
        || environment.len() > 255
        || environment.chars().any(char::is_control)
    {
        return Err("deployed environment must be 1 to 255 bytes on one line".to_owned());
    }
    let sha = match (&deployed.commit, deployed.pull_request) {
        (Some(_), Some(_)) | (None, None) => {
            return Err("deployed takes one of commit or pull_request".to_owned());
        }
        (Some(commit), None) => {
            let commit = commit.trim().to_ascii_lowercase();
            if !(7..=40).contains(&commit.len()) || !commit.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(format!(
                    "deployed commit takes 7 to 40 hexadecimal digits, not {commit:?}"
                ));
            }
            Some(commit)
        }
        (None, Some(_)) => None,
    };
    let pull_request = match deployed.pull_request.map(i64::try_from) {
        Some(Ok(number)) if number > 0 => Some(number),
        Some(_) => return Err("deployed pull_request takes a number from 1".to_owned()),
        None => None,
    };
    let then_minutes = match &deployed.then {
        None => Some(0),
        Some(Then::Named(_)) => None,
        Some(Then::Span(span)) => Some(span.minutes()),
    };
    if then_minutes.is_some_and(|minutes| minutes > u64::from(MOST_DAYS) * 1440) {
        return Err(format!(
            "deployed then is more than {MOST_DAYS} days: give a shorter delay"
        ));
    }
    let then_minutes = then_minutes.map(|minutes| minutes as i64);
    let give_up_days = deployed.give_up_days.unwrap_or(GIVE_UP_DAYS);
    if !(1..=MOST_DAYS).contains(&give_up_days) {
        return Err(format!(
            "deployed give_up_days takes 1 to {MOST_DAYS}, not {give_up_days}"
        ));
    }
    Ok(Spec {
        repo: repo.to_owned(),
        environment: environment.to_owned(),
        pull_request,
        sha,
        then_minutes,
        give_up_days,
    })
}

/// Records `spec` for the new `holds` row `hold`.
pub(crate) fn insert(tx: &Transaction, hold: i64, spec: &Spec) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO deploy_holds
           (hold, repo, environment, pull_request, sha, then_minutes, give_up_days, give_up)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+' || ?7 || ' days'))",
        params![
            hold,
            spec.repo,
            spec.environment,
            spec.pull_request,
            spec.sha,
            spec.then_minutes,
            spec.give_up_days
        ],
    )
    .map(drop)
}

/// A deploy hold's row, with what it last read.
struct Row {
    task: i64,
    reason: String,
    ask: Option<i64>,
    repo: String,
    environment: String,
    pull_request: Option<i64>,
    sha: Option<String>,
    then_minutes: Option<i64>,
    deployed: Option<String>,
    rolled_back: Option<String>,
    unreadable: Option<String>,
    until: Option<String>,
}

fn row(tx: &Transaction, hold: i64) -> rusqlite::Result<Option<Row>> {
    tx.query_row(
        "SELECT holds.task, holds.reason, holds.ask, d.repo, d.environment, d.pull_request, d.sha,
           d.then_minutes, d.deployed, d.rolled_back, d.unreadable, holds.until
         FROM holds JOIN deploy_holds AS d ON d.hold = holds.id WHERE holds.id = ?1",
        [hold],
        |row| {
            Ok(Row {
                task: row.get(0)?,
                reason: row.get(1)?,
                ask: row.get(2)?,
                repo: row.get(3)?,
                environment: row.get(4)?,
                pull_request: row.get(5)?,
                sha: row.get(6)?,
                then_minutes: row.get(7)?,
                deployed: row.get(8)?,
                rolled_back: row.get(9)?,
                unreadable: row.get(10)?,
                until: row.get(11)?,
            })
        },
    )
    .optional()
}

/// What the hold `hold` waits for, as its task's reason says it.
pub(crate) fn text(tx: &Transaction, hold: i64) -> rusqlite::Result<String> {
    let Some(row) = row(tx, hold)? else {
        return Ok("until its deploy".to_owned());
    };
    let delay = delay(row.then_minutes);
    let mut text = match (&row.deployed, &row.until, &row.sha) {
        (Some(deployed), Some(until), _) => {
            format!(
                "waits until {}, deployed at {}",
                seconds(until),
                seconds(deployed)
            )
        }
        (_, _, Some(sha)) => format!(
            "waits for {} {} in {}{delay}",
            row.repo,
            short(sha),
            row.environment
        ),
        (_, _, None) => format!(
            "waits for {}#{} to merge, then for its merge commit in {}{delay}",
            row.repo,
            row.pull_request.unwrap_or_default(),
            row.environment
        ),
    };
    if let (None, Some(at)) = (&row.deployed, &row.rolled_back) {
        text.push_str(&format!(" (rolled back at {})", seconds(at)));
    }
    if let (None, Some(sha)) = (&row.deployed, &row.sha)
        && unknown(tx, &row.repo, &row.environment, sha)?
    {
        text.push_str(&format!(
            " (GitHub does not know commit {} in {}: a commit lost in a squash merge never deploys, so hold on its pull request)",
            short(sha),
            row.repo
        ));
    }
    if let Some(why) = &row.unreadable {
        text.push_str(&format!(
            " (cannot read deployments of {} in {}: {why})",
            row.environment, row.repo
        ));
    }
    Ok(text)
}

/// A time as the reason shows it, to the second.
fn seconds(time: &str) -> String {
    match time.split_once('.') {
        Some((whole, _)) => format!("{whole}Z"),
        None => time.to_owned(),
    }
}

fn short(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

/// Judges the deploy hold `hold` on what the inbox holds: the merge commit of its pull request,
/// whether its commit is live, since when, and whether its delay has passed.
pub(crate) fn judge(tx: &Transaction, hold: i64) -> rusqlite::Result<()> {
    let Some(mut row) = row(tx, hold)? else {
        return Ok(());
    };
    if row.sha.is_none() {
        let Some(pull_request) = row.pull_request else {
            return Ok(());
        };
        let pull = format!("github:{}#{pull_request}", row.repo);
        let closed: Option<(Option<bool>, Option<String>)> = tx
            .query_row(
                "SELECT json_extract(data, '$.merged'), json_extract(data, '$.merge_commit')
                 FROM inbox WHERE type = 'github.pull_request.closed'
                 AND 'github:' || json_extract(data, '$.repo') || '#'
                   || json_extract(data, '$.pull_request') = ?1
                 ORDER BY seq DESC LIMIT 1",
                [&pull],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        match closed {
            Some((Some(true), Some(commit))) => {
                tx.execute(
                    "UPDATE deploy_holds SET sha = ?2 WHERE hold = ?1",
                    params![hold, commit.to_ascii_lowercase()],
                )?;
                row.sha = Some(commit.to_ascii_lowercase());
            }
            Some((merged, _)) if merged != Some(true) && row.ask.is_none() => {
                let question = format!(
                    "Pull request {pull} closed without a merge, and task {} waited for it to be live in {}: {}. Release the task, or drop it?",
                    row.task, row.environment, row.reason
                );
                return crate::hold::ask_person(tx, hold, row.task, &question);
            }
            _ => return crate::hold::renew(tx, row.task),
        }
    }
    let sha = row.sha.clone().unwrap_or_default();
    let live = live(tx, &row.repo, &row.environment, &sha)?;
    let unreadable = unreadable(tx, &row.repo, &row.environment)?;
    // Each write only when something changed, so a hold judged on every tick bumps nothing.
    tx.execute(
        "UPDATE deploy_holds SET
           deployed = strftime('%Y-%m-%dT%H:%M:%fZ', ?2), deployment = ?3,
           rolled_back = strftime('%Y-%m-%dT%H:%M:%fZ', ?4), unreadable = ?5
         WHERE hold = ?1 AND (deployed IS NOT strftime('%Y-%m-%dT%H:%M:%fZ', ?2)
           OR deployment IS NOT ?3 OR rolled_back IS NOT strftime('%Y-%m-%dT%H:%M:%fZ', ?4)
           OR unreadable IS NOT ?5)",
        params![
            hold,
            live.deployed,
            live.deployment,
            live.rolled_back,
            unreadable
        ],
    )?;
    tx.execute(
        &format!(
            "UPDATE holds SET until = (SELECT {UNTIL} FROM deploy_holds WHERE hold = ?1)
             WHERE id = ?1 AND until IS NOT (SELECT {UNTIL} FROM deploy_holds WHERE hold = ?1)"
        ),
        [hold],
    )?;
    crate::hold::renew(tx, row.task)?;
    // An environment the intake cannot read may have rolled back unseen: wait until it reads it.
    if unreadable.is_some() {
        return Ok(());
    }
    if live.deployed.is_none() {
        withdraw_unseen(tx, hold)?;
    }
    let due: Option<String> = tx
        .query_row(
            &format!("SELECT until FROM holds WHERE id = ?1 AND met IS NULL AND until <= {NOW}"),
            [hold],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(until) = due {
        let deployed = live.deployed.as_deref().map(seconds).unwrap_or_default();
        let how = format!(
            "{} {} deployed to {} at {deployed}, and {} passed",
            row.repo,
            short(&sha),
            row.environment,
            seconds(&until)
        );
        crate::hold::meet(tx, hold, &how)?;
    }
    Ok(())
}

/// Withdraws the open ask of `hold` that said its commit was deployed while its environment was
/// unreadable, once a read shows the commit is not live, so the give-up ask can still come.
fn withdraw_unseen(tx: &Transaction, hold: i64) -> rusqlite::Result<()> {
    let withdrawn = tx.execute(
        "UPDATE asks SET withdrawn = 1, withdrawn_reason = 'moved-on'
         WHERE id = (SELECT ask FROM holds WHERE id = ?1) AND answer IS NULL
         AND withdrawn IS NULL AND instr(question, ?2) > 0",
        params![hold, UNSEEN],
    )?;
    if withdrawn > 0 {
        tx.execute("UPDATE holds SET ask = NULL WHERE id = ?1", [hold])?;
    }
    Ok(())
}

/// The end of a deploy hold's delay from its row's `deployed` and `then_minutes`: that many
/// minutes later, or the end of the first UTC day that starts at or after the deploy.
const UNTIL: &str = "CASE WHEN deployed IS NULL THEN NULL
  WHEN then_minutes IS NOT NULL
    THEN strftime('%Y-%m-%dT%H:%M:%fZ', deployed, '+' || then_minutes || ' minutes')
  WHEN strftime('%H:%M:%f', deployed) = '00:00:00.000' THEN date(deployed, '+1 day') || 'T00:00:00.000Z'
  ELSE date(deployed, '+2 days') || 'T00:00:00.000Z' END";

/// Whether a commit is live in an environment, and since when, as the inbox says.
#[derive(Debug, Default, PartialEq)]
struct Live {
    deployed: Option<String>,
    deployment: Option<i64>,
    rolled_back: Option<String>,
}

/// One deployment, as the inbox's events say it.
#[derive(Default)]
struct Deployment {
    state: Option<String>,
    /// When it reached `state`, so an event published late never replaces a newer one.
    state_time: Option<String>,
    succeeded: Option<String>,
    holds: bool,
    since: Option<String>,
}

impl Deployment {
    /// Its state, or `success` when only a live event names it, since that event names the
    /// current deployment it read.
    fn state(&self) -> Option<&str> {
        self.state
            .as_deref()
            .or(self.since.as_ref().map(|_| "success"))
    }

    /// When it went live: the live event's time, else its success.
    fn time(&self) -> Option<String> {
        self.since.clone().or_else(|| self.succeeded.clone())
    }
}

/// Whether `sha` is live in `environment` of `repo`. Deployments whose state is `success`, or
/// `inactive` once a newer success replaced them, count by when they succeeded, then by id, since
/// two jobs of one release can finish in either order. The current deployment is the newest whose
/// state is still `success`, and it decides: only a success counts, so a failed or pending deploy
/// changes nothing. The commit went live with the oldest deployment of the run, from the current
/// one back, that each contain it.
fn live(tx: &Transaction, repo: &str, environment: &str, sha: &str) -> rusqlite::Result<Live> {
    let mut deployments: BTreeMap<i64, Deployment> = BTreeMap::new();
    let mut statement = tx.prepare(
        "SELECT type, json_extract(data, '$.deployment'), json_extract(data, '$.state'),
           json_extract(data, '$.succeeded'), coalesce(json_extract(data, '$.contains'), '[]'),
           json_extract(data, '$.commit'), json_extract(data, '$.time')
         FROM inbox WHERE type IN (?1, ?2) AND json_extract(data, '$.repo') = ?3
         AND json_extract(data, '$.environment') = ?4 ORDER BY seq",
    )?;
    let mut rows = statement.query(params![STATUS, LIVE, repo, environment])?;
    while let Some(row) = rows.next()? {
        let kind: String = row.get(0)?;
        let Some(id) = row.get::<_, Option<i64>>(1)? else {
            continue;
        };
        let deployment = deployments.entry(id).or_default();
        if kind == LIVE {
            if row.get::<_, Option<String>>(5)?.as_deref() == Some(sha) {
                deployment.holds = true;
                deployment.since = row.get(6)?;
            }
            continue;
        }
        let time: Option<String> = row.get(6)?;
        let newer = match (&deployment.state_time, &time) {
            (Some(known), Some(time)) => normalized(time) >= normalized(known),
            _ => true,
        };
        if newer {
            deployment.state = row.get(2)?;
            let succeeded: Option<String> = row.get(3)?;
            // A success after the live event starts the deployment's run again, from itself.
            if deployment.since.is_some()
                && deployment.state.as_deref() == Some("success")
                && deployment.state_time.is_some()
                && succeeded != deployment.succeeded
            {
                deployment.since = None;
            }
            deployment.state_time = time;
            if let Some(succeeded) = succeeded {
                deployment.succeeded = Some(succeeded);
            }
        }
        let contains: String = row.get(4)?;
        let contains: Vec<String> = serde_json::from_str(&contains).unwrap_or_default();
        deployment.holds |= contains.iter().any(|one| one == sha);
    }
    let mut candidates: Vec<(i64, &Deployment)> = deployments
        .iter()
        .filter(|(_, one)| matches!(one.state(), Some("success" | "inactive")))
        .map(|(id, one)| (*id, one))
        .collect();
    // By success: the live event's `since` is its run's oldest success, so it orders only a
    // deployment whose own status the inbox lacks.
    candidates.sort_by(|(a, one), (b, other)| {
        let at = |one: &Deployment| {
            one.succeeded
                .as_deref()
                .or(one.since.as_deref())
                .map(normalized)
        };
        (at(other), b).cmp(&(at(one), a))
    });
    let once = candidates.iter().any(|(_, one)| one.holds);
    let Some(current) = candidates
        .iter()
        .position(|(_, one)| one.state() == Some("success"))
    else {
        return Ok(Live {
            rolled_back: candidates
                .first()
                .filter(|_| once)
                .and_then(|(_, one)| one.time()),
            ..Live::default()
        });
    };
    let (newest, top) = candidates[current];
    if !top.holds {
        return Ok(Live {
            rolled_back: once.then(|| top.time()).flatten(),
            ..Live::default()
        });
    }
    let deployed = candidates[current..]
        .iter()
        .take_while(|(_, one)| one.holds)
        .filter_map(|(_, one)| one.time())
        .min_by(|a, b| normalized(a).cmp(&normalized(b)));
    Ok(Live {
        deployed,
        deployment: Some(newest),
        rolled_back: None,
    })
}

/// Whether the intake's newest read of `environment` of `repo` says GitHub does not know `sha`.
fn unknown(tx: &Transaction, repo: &str, environment: &str, sha: &str) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM json_each(coalesce((SELECT json_extract(data, '$.unknown')
           FROM inbox WHERE type = ?1 AND json_extract(data, '$.repo') = ?2
           AND json_extract(data, '$.environment') = ?3 ORDER BY seq DESC LIMIT 1), '[]'))
           WHERE value = ?4)",
        params![READ, repo, environment, sha],
        |row| row.get(0),
    )
}

/// GitHub's `2026-12-24T10:00:00Z` and `...:00.000Z` compare by their seconds.
fn normalized(time: &str) -> String {
    seconds(time)
}

/// Why the intake last could not read `environment` of `repo`, when it said so less than
/// `UNREADABLE_HOURS` ago and no `read` event since says it read it again. A status event does
/// not: it may be an old one, published after the outage.
fn unreadable(tx: &Transaction, repo: &str, environment: &str) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        &format!(
            "SELECT json_extract(data, '$.error') FROM inbox AS failed
             WHERE type = ?1 AND json_extract(data, '$.repo') = ?3
             AND json_extract(data, '$.environment') = ?4
             AND julianday('now') - julianday(json_extract(data, '$.time')) < {UNREADABLE_HOURS} / 24.0
             AND NOT EXISTS (SELECT 1 FROM inbox AS read WHERE read.seq > failed.seq
               AND read.type = ?2 AND json_extract(read.data, '$.repo') = ?3
               AND json_extract(read.data, '$.environment') = ?4)
             ORDER BY seq DESC LIMIT 1"
        ),
        params![UNREADABLE, READ, repo, environment],
        |row| row.get(0),
    )
    .optional()
    .map(Option::flatten)
}

/// Judges each open deploy hold that a message about `resources` concerns: its environment's
/// deployment events, or its pull request's close.
pub(crate) fn event(tx: &Transaction, resources: &[String]) -> rusqlite::Result<()> {
    let listed = serde_json::to_string(resources).expect("resources serialize");
    let open: Vec<i64> = tx
        .prepare(
            "SELECT holds.id FROM holds JOIN deploy_holds AS d ON d.hold = holds.id
             JOIN tasks ON tasks.id = holds.task
             WHERE holds.released IS NULL AND holds.met IS NULL
             AND tasks.state = 'held' AND d.sha IS NULL
             AND 'github:' || d.repo || '#' || d.pull_request IN (SELECT value FROM json_each(?1))
             ORDER BY holds.id",
        )?
        .query_map([&listed], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for hold in open {
        judge(tx, hold)?;
    }
    Ok(())
}

/// Judges each open deploy hold whose delay has passed, which meets it unless the inbox now says
/// otherwise, then asks a person once about each whose deploy has not come by its give-up time.
/// The hold keeps waiting: a deploy before the answer still releases it.
pub(crate) fn due(tx: &Transaction) -> rusqlite::Result<()> {
    let passed: Vec<i64> = tx
        .prepare(&format!(
            "SELECT holds.id FROM holds JOIN deploy_holds AS d ON d.hold = holds.id
             JOIN tasks ON tasks.id = holds.task
             WHERE holds.released IS NULL AND holds.met IS NULL AND tasks.state = 'held'
             AND holds.until <= {NOW} ORDER BY holds.id"
        ))?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for hold in passed {
        judge(tx, hold)?;
    }
    let late: Vec<(i64, i64, String)> = tx
        .prepare(&format!(
            "SELECT holds.id, holds.task, d.repo, d.environment, d.sha, d.pull_request,
               d.give_up_days, holds.reason, d.deployed, d.unreadable
             FROM holds JOIN deploy_holds AS d ON d.hold = holds.id
             JOIN tasks ON tasks.id = holds.task
             WHERE holds.released IS NULL AND holds.met IS NULL
             AND holds.ask IS NULL AND tasks.state = 'held'
             AND ((d.deployed IS NULL AND d.give_up <= {NOW})
               -- Deployed and past its delay, but unreadable for a while: it may never be read again.
               OR (d.deployed IS NOT NULL AND d.unreadable IS NOT NULL AND holds.until <= {NOW}
                 AND EXISTS (SELECT 1 FROM inbox AS failed WHERE failed.type = ?1
                   AND json_extract(failed.data, '$.repo') = d.repo
                   AND json_extract(failed.data, '$.environment') = d.environment
                   AND julianday('now') - julianday(json_extract(failed.data, '$.time'))
                     >= {ASK_UNREADABLE_MINUTES} / 1440.0
                   AND NOT EXISTS (SELECT 1 FROM inbox AS read WHERE read.seq > failed.seq
                     AND read.type = ?2 AND json_extract(read.data, '$.repo') = d.repo
                     AND json_extract(read.data, '$.environment') = d.environment))))
             ORDER BY holds.id"
        ))?
        .query_map(params![UNREADABLE, READ], |row| {
            let (task, repo, environment): (i64, String, String) =
                (row.get(1)?, row.get(2)?, row.get(3)?);
            let what = match row.get::<_, Option<String>>(4)? {
                Some(sha) => format!("Commit {repo} {}", short(&sha)),
                None => format!(
                    "Pull request {repo}#{}",
                    row.get::<_, Option<i64>>(5)?.unwrap_or_default()
                ),
            };
            let (days, reason): (i64, String) = (row.get(6)?, row.get(7)?);
            let (deployed, unreadable): (Option<String>, Option<String>) =
                (row.get(8)?, row.get(9)?);
            let question = match (deployed, unreadable) {
                (Some(deployed), Some(why)) => format!(
                    "{what} was deployed to {environment} at {}, and its delay has passed, but the intake cannot read deployments of {environment} since ({why}), {UNSEEN}. Task {task} waits on it: {reason}. It keeps waiting until the intake reads them or you answer. Release the task, or drop it?",
                    seconds(&deployed)
                ),
                _ => format!(
                    "{what} is still not live in {environment} after {days} days, and task {task} waits on it: {reason}. It keeps waiting until you answer. Release the task, or drop it?"
                ),
            };
            Ok((row.get(0)?, task, question))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (hold, task, question) in late {
        crate::hold::ask_person(tx, hold, task, &question)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use priory_factory::factory::{Named, Span};
    use proptest::prelude::*;
    use rusqlite::Connection;

    fn deployed(commit: &str) -> Deployed {
        Deployed {
            repo: Some("acme/shop".to_owned()),
            commit: Some(commit.to_owned()),
            environment: "production".to_owned(),
            ..Deployed::default()
        }
    }

    #[test]
    fn a_deployed_condition_takes_one_commit_or_pull_request_and_bounded_days() {
        let spec = checked(&deployed("18E5F79"), None).unwrap();
        assert_eq!(spec.sha.as_deref(), Some("18e5f79"));
        assert_eq!(spec.then_minutes, Some(0));
        assert_eq!(spec.give_up_days, 14);
        assert_eq!(spec.resource(), "github:acme/shop@deploy:production");
        assert!(checked(&deployed("18e5f"), None).is_err());
        assert!(checked(&deployed("not-a-sha"), None).is_err());
        let both = Deployed {
            pull_request: Some(4),
            ..deployed("18e5f79")
        };
        assert!(checked(&both, None).is_err());
        let neither = Deployed {
            commit: None,
            ..deployed("18e5f79")
        };
        assert!(checked(&neither, None).is_err());
        let long = Deployed {
            then: Some(Then::Span(Span {
                days: Some(91),
                ..Span::default()
            })),
            ..deployed("18e5f79")
        };
        assert!(checked(&long, None).is_err());
        let late = Deployed {
            give_up_days: Some(91),
            ..deployed("18e5f79")
        };
        assert!(checked(&late, None).is_err());
        let day = Deployed {
            then: Some(Then::Named(Named::FullUtcDay)),
            repo: None,
            ..deployed("18e5f79")
        };
        assert_eq!(checked(&day, Some("o/n")).unwrap().then_minutes, None);
        assert!(checked(&day, None).is_err());
    }

    /// The end of the delay for a deploy at `deployed` and `then_minutes`.
    fn until(deployed: &str, then_minutes: Option<i64>) -> String {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE deploy_holds (deployed TEXT, then_minutes INTEGER);")
            .unwrap();
        db.execute(
            "INSERT INTO deploy_holds VALUES (strftime('%Y-%m-%dT%H:%M:%fZ', ?1), ?2)",
            params![deployed, then_minutes],
        )
        .unwrap();
        db.query_row(&format!("SELECT {UNTIL} FROM deploy_holds"), [], |row| {
            row.get(0)
        })
        .unwrap()
    }

    #[test]
    fn a_full_utc_day_ends_at_the_second_midnight_unless_the_deploy_was_at_midnight() {
        assert_eq!(
            until("2026-12-24T10:00:00Z", None),
            "2026-12-26T00:00:00.000Z"
        );
        assert_eq!(
            until("2026-12-24T23:59:59Z", None),
            "2026-12-26T00:00:00.000Z"
        );
        assert_eq!(
            until("2026-12-25T00:00:00Z", None),
            "2026-12-26T00:00:00.000Z"
        );
        assert_eq!(
            until("2026-12-31T23:59:59Z", None),
            "2027-01-02T00:00:00.000Z"
        );
        assert_eq!(
            until("2026-12-24T23:30:00Z", Some(24 * 60)),
            "2026-12-25T23:30:00.000Z"
        );
    }

    fn inbox(events: &[(&str, serde_json::Value)]) -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE inbox (seq INTEGER PRIMARY KEY, type TEXT, data TEXT);")
            .unwrap();
        for (kind, data) in events {
            db.execute(
                "INSERT INTO inbox (type, data) VALUES (?1, ?2)",
                params![kind, data.to_string()],
            )
            .unwrap();
        }
        db
    }

    fn status(
        id: i64,
        state: &str,
        at: &str,
        contains: &[&str],
    ) -> (&'static str, serde_json::Value) {
        let succeeded = matches!(state, "success" | "inactive").then_some(at);
        (
            STATUS,
            serde_json::json!({ "repo": "acme/shop", "environment": "production",
                "deployment": id, "state": state, "time": at, "succeeded": succeeded,
                "contains": contains }),
        )
    }

    fn live_of(events: &[(&str, serde_json::Value)]) -> Live {
        let mut db = inbox(events);
        let tx = db.transaction().unwrap();
        live(&tx, "acme/shop", "production", "18e5f79").unwrap()
    }

    const C: &str = "18e5f79";

    #[test]
    fn a_status_published_late_never_replaces_a_newer_one_and_a_success_again_counts() {
        let at = "2026-12-20T10:00:00Z";
        let later = "2026-12-21T10:00:00Z";
        let late = live_of(&[
            status(5, "success", later, &[C]),
            status(5, "inactive", at, &[C]),
        ]);
        assert_eq!(late.deployed.as_deref(), Some(later));
        let again = live_of(&[
            status(5, "success", at, &[C]),
            status(5, "inactive", later, &[C]),
            status(5, "success", "2026-12-22T10:00:00Z", &[C]),
        ]);
        assert_eq!(again.deployment, Some(5));
    }

    #[test]
    fn the_newest_read_says_whether_github_knows_the_commit() {
        let read = |unknown: &[&str]| {
            (
                READ,
                serde_json::json!({ "repo": "acme/shop", "environment": "production",
                    "unknown": unknown, "time": "2026-12-24T10:00:00Z" }),
            )
        };
        let known = |events: &[(&str, serde_json::Value)]| {
            let mut db = inbox(events);
            let tx = db.transaction().unwrap();
            unknown(&tx, "acme/shop", "production", C).unwrap()
        };
        assert!(!known(&[]));
        assert!(known(&[read(&[C])]));
        assert!(!known(&[read(&[C]), read(&[])]));
        assert!(!known(&[read(&["deadbee"])]));
    }

    #[test]
    fn only_the_newest_success_decides_and_the_run_that_holds_the_commit_dates_it() {
        let first = "2026-12-20T10:00:00Z";
        let second = "2026-12-21T10:00:00Z";
        let third = "2026-12-22T10:00:00Z";
        assert_eq!(live_of(&[]), Live::default());
        let without_then_with = live_of(&[
            status(1, "success", first, &[]),
            status(2, "success", second, &[C]),
        ]);
        assert_eq!(without_then_with.deployed.as_deref(), Some(second));
        assert_eq!(without_then_with.deployment, Some(2));
        let failed_then_good = live_of(&[
            status(1, "failure", first, &[C]),
            status(2, "success", second, &[C]),
        ]);
        assert_eq!(failed_then_good.deployed.as_deref(), Some(second));
        let good_then_failed = live_of(&[
            status(1, "success", first, &[C]),
            status(2, "failure", second, &[]),
        ]);
        assert_eq!(good_then_failed.deployed.as_deref(), Some(first));
        let kept = live_of(&[
            status(1, "inactive", first, &[C]),
            status(2, "success", second, &[C]),
        ]);
        assert_eq!(kept.deployed.as_deref(), Some(first));
        let rolled_back = live_of(&[
            status(1, "inactive", first, &[C]),
            status(2, "success", third, &[]),
        ]);
        assert_eq!(rolled_back.deployed, None);
        assert_eq!(rolled_back.rolled_back.as_deref(), Some(third));
        let torn_down = live_of(&[status(1, "inactive", first, &[C])]);
        assert_eq!(torn_down.deployed, None);
    }

    /// Four jobs of one release, recorded from a public repository's environment.
    #[test]
    fn parallel_deploys_of_one_commit_are_live_whatever_order_they_finished_in() {
        let found = live_of(&[
            status(8357754062, "inactive", "2026-12-07T19:00:52Z", &[C]),
            status(8357590888, "inactive", "2026-12-07T19:02:02Z", &[C]),
            status(8357590871, "inactive", "2026-12-07T19:02:24Z", &[C]),
            status(8357590890, "success", "2026-12-07T19:02:20Z", &[C]),
        ]);
        assert!(found.deployed.is_some(), "{found:?}");
    }

    #[test]
    fn an_older_deployment_that_succeeded_last_decides() {
        let found = live_of(&[
            status(7, "success", "2026-12-07T19:00:00Z", &[C]),
            status(6, "success", "2026-12-07T19:05:00Z", &[]),
        ]);
        assert_eq!(found.deployed, None);
    }

    #[test]
    fn a_given_task_carries_its_deploy_condition_as_a_person() {
        let path = std::env::temp_dir().join(format!("priory-rev1025-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut db = crate::state::open_at(&path).unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON;")
            .unwrap();
        let tx = db.transaction().unwrap();
        tx.execute_batch("INSERT INTO holds (id, task, reason, kind, until, resume) VALUES (1, 1, 'r', 'time', '2026-12-25T00:00:00.000Z', 'queued');
          INSERT INTO holds (id, task, reason, kind, resource, resume) VALUES (2, 1, 'r', 'time', 'github:acme/shop@deploy:production', 'queued');").unwrap();
        insert(&tx, 2, &checked(&deployed(C), None).unwrap()).unwrap();
        let spec = crate::hold::spec(&tx, 1).unwrap().unwrap();
        let kinds: Vec<_> = spec["conditions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|one| one["kind"].as_str().unwrap())
            .collect();
        assert!(
            kinds.contains(&"person") || kinds.contains(&"deploy"),
            "{spec}"
        );
    }

    fn live_event(id: i64, at: &str) -> (&'static str, serde_json::Value) {
        (
            LIVE,
            serde_json::json!({ "repo": "acme/shop", "environment": "production",
            "deployment": id, "commit": C, "time": at }),
        )
    }

    /// Three jobs, all still `success`, read before C was watched; then C is watched and live.
    #[test]
    fn probe2_live_event_among_several_successes() {
        let found = live_of(&[
            status(11, "success", "2026-12-20T10:00:00Z", &[]),
            status(12, "success", "2026-12-20T10:01:00Z", &[]),
            status(13, "success", "2026-12-20T10:02:00Z", &[]),
            live_event(13, "2026-12-20T10:00:00Z"),
        ]);
        assert!(found.deployed.is_some(), "{found:?}");
    }

    /// 5 live at the hold (live event), rolled back by 6, then 5 made active again.
    #[test]
    fn probe2_delay_restarts_after_a_rollback_undone_on_the_same_deployment() {
        let found = live_of(&[
            status(5, "success", "2026-12-20T10:00:00Z", &[C]),
            live_event(5, "2026-12-20T10:00:00Z"),
            status(5, "inactive", "2026-12-20T12:00:00Z", &[C]),
            status(6, "success", "2026-12-20T12:00:00Z", &[]),
            status(6, "inactive", "2026-12-20T15:00:00Z", &[]),
            status(5, "success", "2026-12-20T15:00:00Z", &[C]),
        ]);
        assert_eq!(found.deployed.as_deref(), Some("2026-12-20T15:00:00Z"));
    }

    #[test]
    fn a_live_event_names_a_deploy_whose_status_came_before_the_commit_was_watched() {
        let before = "2026-12-20T10:00:00Z";
        let found = live_of(&[
            status(1, "success", before, &[]),
            (
                LIVE,
                serde_json::json!({ "repo": "acme/shop", "environment": "production",
                    "deployment": 1, "commit": C, "time": before }),
            ),
        ]);
        assert_eq!(found.deployed.as_deref(), Some(before));
        let other = live_of(&[
            status(1, "success", before, &[]),
            (
                LIVE,
                serde_json::json!({ "repo": "acme/shop", "environment": "production",
                    "deployment": 1, "commit": "abcdef0", "time": before }),
            ),
        ]);
        assert_eq!(other.deployed, None);
    }

    proptest! {
        #[test]
        fn any_deployed_condition_is_checked_without_panicking(
            repo in ".{0,40}", commit in ".{0,48}", environment in ".{0,40}",
            pull in proptest::option::of(any::<u64>()), days in proptest::option::of(any::<u32>()),
            minutes in proptest::option::of(any::<u32>()),
        ) {
            let deployed = Deployed {
                repo: Some(repo),
                commit: Some(commit),
                pull_request: pull,
                environment,
                then: Some(Then::Span(Span { days, hours: minutes, minutes })),
                give_up_days: days,
            };
            let _ = checked(&deployed, None);
        }

        #[test]
        fn any_deployment_events_are_read_without_panicking(
            events in proptest::collection::vec(
                (any::<bool>(), any::<i64>(), ".{0,12}", ".{0,24}", proptest::collection::vec(".{0,8}", 0..3)),
                0..6,
            ),
        ) {
            let events: Vec<(&str, serde_json::Value)> = events
                .into_iter()
                .map(|(is_live, id, state, at, contains)| {
                    let data = serde_json::json!({ "repo": "acme/shop", "environment": "production",
                        "deployment": id, "state": state, "time": at, "succeeded": at,
                        "contains": contains, "commit": C });
                    (if is_live { LIVE } else { STATUS }, data)
                })
                .collect();
            let _ = live_of(&events);
        }
    }
}
