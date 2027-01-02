//! Which Claude account each `claude` call for a cloud session runs on: the one its session started
//! on. See `docs/daemon/cloud.md#on-another-account`.

use priory_factory::factory::Factory;
use priory_runtime::script::Env;
use rusqlite::Connection;
use std::path::Path;

/// The environment of a `claude` call on the account whose config folder is `dir`, else on the
/// main account, which keeps the daemon's own.
pub(crate) fn account_env(factory: &Factory, dir: Option<&Path>) -> Env {
    let env = crate::secrets::daemon_env(factory);
    match dir {
        Some(dir) => env.set("CLAUDE_CONFIG_DIR", dir),
        None => env,
    }
}

/// The environment of a message to cloud session `thread`, on the account it started on, or why
/// none may go: that account is never swapped for another.
pub(super) fn session_env(
    db: &Connection,
    factory: &Factory,
    thread: &str,
) -> rusqlite::Result<Result<Env, String>> {
    let account = crate::state::thread_account(db, thread)?;
    let usage = crate::plan_usage::pick::Usage::of(factory);
    Ok(usage
        .session_folder(&account)
        .map(|dir| account_env(factory, dir.as_deref())))
}
