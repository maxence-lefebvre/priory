//! The Claude accounts of this runner: the main one, the daemon's own, then each of its runner
//! file's `accounts`. See `docs/daemon/spend.md#several-accounts`.

use super::kept::Notes;
use super::{Reading, Snapshot, readings};
use jiff::Timestamp;
use priory_factory::factory::{Factory, folder_path};
use priory_factory::usage::PlanWindow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The name of the account the daemon runs with.
pub const MAIN: &str = "main";

/// The variables that sign every config folder in to one credential.
pub const TOKENS: [&str; 2] = ["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"];

/// One account of this runner.
#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub name: String,
    /// Its config folder, as the person wrote it: `~/.claude-second`.
    pub folder: String,
    /// Its config folder, set as `CLAUDE_CONFIG_DIR` for it; none for the main account, which
    /// keeps the daemon's own.
    pub dir: Option<PathBuf>,
    /// The `oauthAccount.accountUuid` of its `.claude.json`. The main account's is `default` when
    /// it names none; another account's is none then, so it has no readings.
    pub id: Option<String>,
    /// The name of an earlier account signed in to the same account, whose readings it shares.
    pub same_as: Option<String>,
}

impl Account {
    pub fn main(&self) -> bool {
        self.name == MAIN
    }

    /// The id its readings are kept under, unless an earlier account keeps them or it has none.
    pub fn readings(&self) -> Option<&str> {
        self.same_as
            .is_none()
            .then_some(self.id.as_deref())
            .flatten()
    }
}

/// The other accounts the runner file of this machine names: each name with its folder.
pub fn named(factory: &Factory) -> BTreeMap<String, String> {
    priory_runtime::room::hostname()
        .and_then(|host| factory.runners.get(&host))
        .map(|runner| runner.value.accounts.clone())
        .unwrap_or_default()
}

/// The accounts of this machine's runner.
pub fn here(factory: &Factory) -> Vec<Account> {
    resolve(&named(factory))
}

/// The main account first, then each of `named` by name, with the account each is signed in to
/// now.
pub fn resolve(named: &BTreeMap<String, String>) -> Vec<Account> {
    let main = std::env::var("CLAUDE_CONFIG_DIR")
        .ok()
        .filter(|dir| !dir.is_empty())
        .unwrap_or_else(|| "~/.claude".to_owned());
    let mut accounts = vec![Account {
        name: MAIN.to_owned(),
        folder: main,
        dir: None,
        id: Some(readings::account()),
        same_as: None,
    }];
    for (name, folder) in named {
        let dir = folder_path(folder);
        let id = readings::identity(&dir.join(".claude.json"));
        let same_as = id.as_ref().and_then(|id| {
            accounts
                .iter()
                .find(|earlier| earlier.id.as_ref() == Some(id))
                .map(|earlier| earlier.name.clone())
        });
        accounts.push(Account {
            name: name.clone(),
            folder: folder.clone(),
            dir: Some(dir),
            id,
            same_as,
        });
    }
    accounts
}

/// The first of `TOKENS` set in this process's environment, if one is.
pub fn token() -> Option<&'static str> {
    TOKENS
        .into_iter()
        .find(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

/// Why only the main account is read, when a token in this process's environment would sign
/// every folder in to one account.
pub fn token_notice(token: &str) -> String {
    format!("{token} is set, so every config folder would read one account: only {MAIN} is probed")
}

/// What an account signed in to the same account as an earlier one shows.
pub fn same_notice(account: &Account) -> Option<String> {
    let first = account.same_as.as_ref()?;
    Some(format!(
        "{} is signed in to the same account as {first}: one set of readings shows for both",
        account.name
    ))
}

/// Each window's newest reading of `account` in Priory's `home`, with the time it was taken, as
/// the caps read it. None for an account whose readings another one keeps, or that has none.
pub fn windows(
    home: &Path,
    account: &Account,
    now: Timestamp,
) -> Vec<(PlanWindow, Reading, Timestamp)> {
    let Some(id) = account.readings() else {
        return Vec::new();
    };
    let (stored, notes) = match readings::stored(home, id) {
        Some((stored, notes)) => (Some(Ok(stored)), notes),
        None => (None, Notes::new()),
    };
    let snapshot = match account.main() {
        true => super::read(),
        false => Err(super::OTHER.to_owned()),
    };
    [PlanWindow::FiveHour, PlanWindow::SevenDay]
        .into_iter()
        .filter_map(|window| {
            let picked = readings::newest(window, stored.as_ref(), &notes, &snapshot, now);
            let Ok(Snapshot::Plan { at, windows }) = picked.source else {
                return None;
            };
            windows.get(&window).map(|reading| (window, *reading, at))
        })
        .collect()
}
