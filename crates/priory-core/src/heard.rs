//! A person's say to a running task, shown to its agent on the next tool call of the turn through
//! the `PreToolUse` hook (docs/daemon/routing.md#a-persons-say-during-a-turn). The queued prompt
//! stays the durable copy: only the say's token in the run's transcript cuts the say out of it.

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::io::{Read, Seek};
use std::path::PathBuf;

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";

/// How long an offer stands before the hook may show the say again: Claude Code's hook timeout.
/// Past it, the hook that got the say printed it or was killed, and its transcript line is written.
const OFFER_STANDS: &str = "-30 seconds";

/// The most of a transcript the daemon reads after an offer, so a huge tool output costs no more.
const READ_LIMIT: u64 = 16 * 1024 * 1024;

/// The most characters Claude Code adds to a call as one string, counted in UTF-16 units. Past
/// it, the agent gets a file's path and a preview of the text, and may never read the rest.
const CAP: usize = 10_000;

/// What the says and the call's other added lines may take of `CAP`, with a margin.
pub const ROOM: usize = CAP - 1_000;

/// The hook's line: `{"says": {"session": ..., "room": ..., "held": ...}}`. `room` is what the
/// call's other added lines leave of `ROOM`, and `held` says the call is refused with the says.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Line {
    pub says: Asked,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Asked {
    pub session: String,
    pub room: usize,
    #[serde(default)]
    pub held: bool,
}

/// The length of `text` as Claude Code counts it.
pub fn width(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The says a call shows, each as its words and then its token. The token comes last, so a text
/// that Claude Code cut short never holds the token of a say it cut.
fn lines(said: &[(String, String)]) -> String {
    let lines: Vec<String> = said
        .iter()
        .map(|(token, said)| format!("{said}\n[Priory message {token}]"))
        .collect();
    lines.join("\n\n")
}

/// What a call adds when it shows `said`, as `(token, said)` pairs.
pub fn shown(said: &[(String, String)]) -> String {
    format!(
        "A person sent you this through Priory while you worked. Take it into account now, before your next step. Priory does not type it again after this turn.\n{}",
        lines(said)
    )
}

/// Why an irreversible call is refused once while `said` waits.
pub fn held(said: &[(String, String)]) -> String {
    format!(
        "Priory held this call once: a person sent you this through Priory while you worked, and this call cannot be undone. Take it into account first. Priory does not type it again after this turn.\n{}\nCall again if the call still makes sense.",
        lines(said)
    )
}

/// Whether `said` alone, under a token, fits `ROOM` shown or held.
fn fits(said: &str) -> bool {
    let one = [("0".repeat(16), said.to_owned())];
    width(&shown(&one)).max(width(&held(&one))) <= ROOM
}

/// The file whose presence tells the hook of `session` that a say waits, beside news's marker.
pub(crate) fn marker(session: &str) -> PathBuf {
    priory_runtime::jail::news_dir(&priory_runtime::runtime::home(), session).join("says")
}

/// Records the person's say `said`, queued as `prompt`, for the live run of the running `task`,
/// when that run is Claude Code's: its transcript is what proves the agent got it. Returns whether a
/// tool call may show it: not when it is too long for one, nor behind a say that is, which keeps
/// the order. Those wait for the turn's end, as before.
pub(crate) fn keep(tx: &Transaction, task: i64, prompt: i64, said: &str) -> rusqlite::Result<bool> {
    let run: Option<(i64, String)> = tx
        .query_row(
            "SELECT runs.id, runs.session FROM runs JOIN tasks ON tasks.id = runs.task
             WHERE runs.task = ?1 AND runs.ended IS NULL AND tasks.state = 'running'
             AND runs.harness IS 'claude-code' AND runs.debate IS NULL
             ORDER BY runs.id DESC LIMIT 1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((run, session)) = run else {
        return Ok(false);
    };
    let mut later = !fits(said);
    for (task, said) in pending(tx, run, true)? {
        later |= carrier(tx, task, &said)?.is_some();
    }
    tx.execute(
        &format!(
            "INSERT INTO say_news (task, run, prompt, said, token, created, later)
             VALUES (?1, ?2, ?3, ?4, lower(hex(randomblob(8))), {NOW}, ?5)"
        ),
        params![task, run, prompt, said, later],
    )?;
    if later {
        return Ok(false);
    }
    // Best effort, as news's marker: without it the say is typed after the turn.
    let marker = marker(&session);
    if let Some(folder) = marker.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let _ = std::fs::remove_file(&marker);
    let _ = std::fs::File::create_new(marker);
    Ok(true)
}

/// The says of `run` not read or typed yet, `later` or not, as `(task, said)`.
fn pending(tx: &Connection, run: i64, later: bool) -> rusqlite::Result<Vec<(i64, String)>> {
    tx.prepare(
        "SELECT task, said FROM say_news
         WHERE run = ?1 AND read IS NULL AND ended IS NULL AND later = ?2 ORDER BY id",
    )?
    .query_map(params![run, later], |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

/// The queued or held prompt of `task` that still carries `said`, with its text and its says.
fn carrier(
    tx: &Connection,
    task: i64,
    said: &str,
) -> rusqlite::Result<Option<(i64, String, String)>> {
    tx.query_row(
        "SELECT outbox.id, outbox.text, says.said FROM outbox JOIN says ON says.outbox = outbox.id
         WHERE outbox.task = ?1 AND outbox.state IN ('queued', 'held') AND instr(says.said, ?2) > 0
         ORDER BY outbox.id LIMIT 1",
        params![task, said],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .optional()
}

/// Takes `said` out of the prompt of `task` that carries it. A prompt left with no words but how to
/// end the step is withdrawn, since the agent read what it was for.
fn cut(tx: &Transaction, task: i64, said: &str) -> rusqlite::Result<()> {
    let Some((outbox, text, says)) = carrier(tx, task, said)? else {
        return Ok(());
    };
    let text = crate::cloud::without(&text, said);
    let says = crate::cloud::without(&says, said);
    let ending: Option<String> =
        tx.query_row("SELECT ending FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })?;
    let bare = text
        .lines()
        .all(|line| line.trim().is_empty() || Some(line) == ending.as_deref());
    tx.execute(
        "UPDATE outbox SET text = ?2, state = iif(?3, 'withdrawn', state) WHERE id = ?1",
        params![outbox, text, bare],
    )?;
    match says.is_empty() {
        true => tx.execute("DELETE FROM says WHERE outbox = ?1", [outbox])?,
        false => tx.execute(
            "UPDATE says SET said = ?2 WHERE outbox = ?1",
            params![outbox, says],
        )?,
    };
    Ok(())
}

/// When the transcript at `path`, from byte `from`, holds `token`: the time of the line that does,
/// or none when that line has none. Each token is random and first reaches the agent in the hook's
/// output, so any line that holds it shows the agent got it.
fn found(path: &str, from: u64, token: &str) -> Option<Option<String>> {
    let mut file = std::fs::File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    // A shorter file than the offer saw is another transcript: read it all.
    let from = if from > length { 0 } else { from };
    file.seek(std::io::SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.take(READ_LIMIT).read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let line = text.lines().find(|line| line.contains(token))?;
    let time = serde_json::from_str::<serde_json::Value>(line)
        .ok()
        .and_then(|line| line["timestamp"].as_str().map(str::to_owned));
    Some(time)
}

/// The length of the transcript at `path`, where a search for a say offered now starts.
fn length(path: Option<&str>) -> Option<i64> {
    let length = std::fs::metadata(path?).ok()?.len();
    i64::try_from(length).ok()
}

/// Marks read each say offered to `run` whose token its transcript now holds, and cuts it out of
/// the prompt queued for after the turn. A say whose token is missing stays in that prompt.
pub(crate) fn settle(tx: &Transaction, run: i64) -> rusqlite::Result<()> {
    let transcript: Option<String> = tx
        .query_row("SELECT transcript FROM runs WHERE id = ?1", [run], |row| {
            row.get(0)
        })
        .optional()?
        .flatten();
    let Some(transcript) = transcript else {
        return Ok(());
    };
    let offered: Vec<(i64, i64, String, String, i64)> = tx
        .prepare(
            "SELECT id, task, said, token, coalesce(offset, 0) FROM say_news
             WHERE run = ?1 AND read IS NULL AND ended IS NULL AND offered IS NOT NULL ORDER BY id",
        )?
        .query_map([run], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (id, task, said, token, from) in offered {
        let Some(time) = found(&transcript, u64::try_from(from).unwrap_or(0), &token) else {
            continue;
        };
        // Only a say still queued is read here: one typed or taken back meanwhile is not.
        if carrier(tx, task, &said)?.is_none() {
            continue;
        }
        tx.execute(
            &format!("UPDATE say_news SET read = coalesce(?2, {NOW}) WHERE id = ?1"),
            params![id, time],
        )?;
        cut(tx, task, &said)?;
    }
    Ok(())
}

/// The says of the prompt `outbox`, now typed into its run, no longer wait for a tool call.
pub(crate) fn typed(tx: &Connection, outbox: i64) -> rusqlite::Result<()> {
    tx.execute(
        &format!(
            "UPDATE say_news SET ended = {NOW} WHERE read IS NULL AND ended IS NULL
             AND task = (SELECT task FROM outbox WHERE id = ?1)
             AND instr((SELECT said FROM says WHERE outbox = ?1), say_news.said) > 0"
        ),
        [outbox],
    )
    .map(drop)
}

/// The says this call of `run` shows, oldest first, as `(id, token, said)`: those not read yet and
/// still queued, as many as fit `asked.room` together. It stops at the first that does not fit, or
/// that a call showed within `OFFER_STANDS`, so a later say never goes ahead of an earlier one.
fn waiting(
    tx: &Transaction,
    run: i64,
    asked: &Asked,
) -> rusqlite::Result<Vec<(i64, String, String)>> {
    let rows: Vec<(i64, i64, String, String, bool)> = tx
        .prepare(&format!(
            "SELECT id, task, token, said,
               offered IS NOT NULL AND julianday(offered) > julianday('now', '{OFFER_STANDS}')
             FROM say_news WHERE run = ?1 AND read IS NULL AND ended IS NULL AND later = 0
             ORDER BY id"
        ))?
        .query_map([run], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let wrap = |said: &[(String, String)]| match asked.held {
        true => held(said),
        false => shown(said),
    };
    let (mut kept, mut shows) = (Vec::new(), Vec::new());
    for (id, task, token, said, standing) in rows {
        if carrier(tx, task, &said)?.is_none() {
            continue;
        }
        shows.push((token.clone(), said.clone()));
        if standing || width(&wrap(&shows)) > asked.room {
            break;
        }
        kept.push((id, token, said));
    }
    Ok(kept)
}

/// The hook's answer for `session`: the says it shows on this call, as a JSON list of
/// `[token, said]`, now offered. It settles what earlier calls showed first, and removes the marker
/// once no say of the run can still be shown.
pub(crate) fn asked(
    db: &mut Connection,
    asked: &Asked,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let run: Option<(i64, Option<String>)> = tx
        .query_row(
            "SELECT id, transcript FROM runs WHERE session = ?1 AND ended IS NULL",
            [&asked.session],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((run, transcript)) = run else {
        return Ok(Ok("[]".to_owned()));
    };
    settle(&tx, run)?;
    let shown = waiting(&tx, run, asked)?;
    let from = length(transcript.as_deref());
    for (id, ..) in &shown {
        tx.execute(
            &format!(
                "UPDATE say_news SET offered = {NOW}, offset = coalesce(offset, ?2) WHERE id = ?1"
            ),
            params![id, from],
        )?;
    }
    let open: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM say_news
           WHERE run = ?1 AND read IS NULL AND ended IS NULL AND later = 0)",
        [run],
        |row| row.get(0),
    )?;
    tx.commit()?;
    if !open {
        let _ = std::fs::remove_file(marker(&asked.session));
    }
    let shown: Vec<(String, String)> = shown
        .into_iter()
        .map(|(_, token, said)| (token, said))
        .collect();
    Ok(Ok(serde_json::to_string(&shown).expect("says serialize")))
}

/// When a say was offered, read and ended, if it was.
type Shown = (Option<String>, Option<String>, Option<String>);

/// What `unsay` does to the say queued as `prompt` for `task` that a run's tool call may show: it
/// takes it back while no call showed it, and refuses once one did. None when no such say exists.
pub(crate) fn unsay(
    tx: &Transaction,
    task: i64,
    prompt: i64,
) -> rusqlite::Result<Option<Result<String, String>>> {
    let heard: Option<(i64, String, Shown)> = tx
        .query_row(
            "SELECT id, said, offered, read, ended FROM say_news
             WHERE task = ?1 AND prompt = ?2 ORDER BY id DESC LIMIT 1",
            params![task, prompt],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    (row.get(2)?, row.get(3)?, row.get(4)?),
                ))
            },
        )
        .optional()?;
    let Some((id, said, (offered, read, ended))) = heard else {
        return Ok(None);
    };
    if let Some(read) = read {
        return Ok(Some(Err(format!(
            "task {task}'s agent read say {prompt} at {read}, during its turn: it cannot be taken back"
        ))));
    }
    if let Some(offered) = offered {
        return Ok(Some(Err(format!(
            "task {task}'s agent was shown say {prompt} at {offered}, during its turn: it cannot be taken back"
        ))));
    }
    if ended.is_some() || carrier(tx, task, &said)?.is_none() {
        return Ok(Some(Err(format!(
            "task {task} keeps no say as prompt {prompt}: its run read it, or it was never kept"
        ))));
    }
    cut(tx, task, &said)?;
    tx.execute(
        &format!("UPDATE say_news SET ended = {NOW} WHERE id = ?1"),
        [id],
    )?;
    Ok(Some(Ok(format!(
        "prompt {prompt} of task {task} taken back"
    ))))
}
