//! A jailed run's refused connections: its proxy on the host sends each refused host once, and
//! the daemon records it on the run's task, where a person can read it and add the host.

use rusqlite::{Connection, TransactionBehavior};
use serde::Deserialize;

/// `{"sandbox_refused": {...}}`, which a jailed run's proxy sends.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Line {
    pub(crate) sandbox_refused: Refused,
}

/// One refused connection of the run `session`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Refused {
    pub(crate) session: String,
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) reason: String,
    #[serde(default)]
    pub(crate) asker: Option<String>,
}

/// The most bytes of a field the record keeps, since the run chooses the host it asks for.
const MOST: usize = 300;

/// Records `refused` on the task of its live run, and nothing for a session with no live run.
pub(crate) fn record(
    db: &mut Connection,
    refused: &Refused,
    trace: &crate::trace::Trace,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(run) = crate::tools::live_run(&tx, &refused.session)? else {
        return Ok(Ok(String::new()));
    };
    let cut = |text: &str| text.chars().take(MOST).collect::<String>();
    let kept = Refused {
        session: refused.session.clone(),
        host: cut(&refused.host),
        port: refused.port,
        reason: cut(&refused.reason),
        asker: refused.asker.as_deref().map(cut),
    };
    crate::trace::sandbox_refused(&tx, trace, run.id, &kept)?;
    tx.commit()?;
    Ok(Ok(String::new()))
}
