//! The Claude accounts of this runner: the main one, the daemon's own, then each of its runner
//! file's `accounts`. See `docs/daemon/spend.md#several-accounts`.

use super::kept::Notes;
use super::{Reading, Snapshot, readings};
use jiff::Timestamp;
use priory_factory::factory::{Account as Entry, Factory, folder_path};
use priory_factory::usage::PlanWindow;
use serde::{Deserialize, Serialize};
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
    /// Its config folder, set as `CLAUDE_CONFIG_DIR` for it; none for a main account with no
    /// `CLAUDE_CONFIG_DIR`, whose `.claude.json` sits beside `~/.claude`.
    pub dir: Option<PathBuf>,
    /// The `oauthAccount.accountUuid` of its `.claude.json`. The main account's is `default` when
    /// it names none; another account's is none then, so it has no readings.
    pub id: Option<String>,
    /// The name of an earlier account signed in to the same account, whose readings it shares.
    pub same_as: Option<String>,
    /// Whether its folder is the main account's.
    pub main_folder: bool,
    /// Its own usage cap ceilings, from its runner file entry.
    pub ceiling: Option<priory_factory::factory::AccountCeiling>,
    /// Whether its `.claude.json` says Claude Code's first start finished. The main account's
    /// counts as finished: its runs start there today.
    pub onboarded: bool,
    /// The id of its own cloud environment, from its runner file entry: none for the main
    /// account, whose runs use the environment Claude Code picks.
    pub cloud_environment: Option<String>,
    /// The connectors its runner file entry says it shares with the main account: none for the
    /// main account, which has every connector its agents name.
    pub connectors: Vec<String>,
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

/// The other accounts the runner file of this machine names, in its order.
pub fn named(factory: &Factory) -> Vec<Entry> {
    priory_runtime::room::hostname()
        .and_then(|host| factory.runners.get(&host))
        .map(|runner| runner.value.accounts.clone())
        .unwrap_or_default()
}

/// What of the daemon's environment decides its accounts: its `CLAUDE_CONFIG_DIR`, the main
/// account's folder, and the first of `TOKENS` it has set. The daemon records it in Priory home,
/// so a command run from another shell names the daemon's main account and not its own.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Daemon {
    pub config_dir: Option<String>,
    pub token: Option<String>,
}

impl Daemon {
    /// This process's own.
    pub fn own() -> Daemon {
        Daemon {
            config_dir: std::env::var("CLAUDE_CONFIG_DIR")
                .ok()
                .filter(|dir| !dir.is_empty()),
            token: TOKENS
                .into_iter()
                .find(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
                .map(str::to_owned),
        }
    }

    /// The main account's config folder, as `priory accounts` shows it.
    pub fn main_folder(&self) -> String {
        self.config_dir
            .clone()
            .unwrap_or_else(|| "~/.claude".to_owned())
    }

    /// The main account's `.claude.json`, which sits beside `~/.claude` and not in it by default.
    fn config_file(&self) -> PathBuf {
        match &self.config_dir {
            Some(dir) => folder_path(dir).join(".claude.json"),
            None => folder_path("~/.claude.json"),
        }
    }
}

fn record_path(home: &Path) -> PathBuf {
    home.join("usage/daemon.json")
}

/// Records this process's `Daemon` in Priory's `home`, when it differs from the one recorded.
pub fn record(home: &Path) {
    let own = Daemon::own();
    if recorded(home).as_ref() == Some(&own) {
        return;
    }
    let path = record_path(home);
    let written = std::fs::create_dir_all(path.parent().expect("a folder"))
        .and_then(|()| std::fs::write(&path, serde_json::to_string(&own).unwrap_or_default()));
    if let Err(error) = written {
        eprintln!("priory daemon: {}: {error}", path.display());
    }
}

/// The `Daemon` the daemon last recorded in Priory's `home`, if it did.
pub fn recorded(home: &Path) -> Option<Daemon> {
    serde_json::from_str(&std::fs::read_to_string(record_path(home)).ok()?).ok()
}

/// The daemon's environment as a command reads it: the one the daemon recorded, else this
/// shell's, with what the command should say when this shell differs or stands in for it.
pub fn seen(home: &Path) -> (Daemon, Vec<String>) {
    let own = Daemon::own();
    let Some(daemon) = recorded(home) else {
        let mut notices = Vec::new();
        if let Some(dir) = &own.config_dir {
            notices.push(format!(
                "the daemon recorded no main account yet, so {MAIN} is this shell's CLAUDE_CONFIG_DIR, {dir}"
            ));
        }
        if let Some(token) = &own.token {
            notices.push(format!(
                "{token} is set in this shell, so every config folder would read one account: only {MAIN} is probed"
            ));
        }
        return (own, notices);
    };
    let mut notices = Vec::new();
    if own.config_dir != daemon.config_dir {
        let here = own.config_dir.as_deref().map_or_else(
            || "this shell sets no CLAUDE_CONFIG_DIR".to_owned(),
            |dir| format!("this shell sets CLAUDE_CONFIG_DIR to {dir}"),
        );
        notices.push(format!(
            "{here}, but {MAIN} is the daemon's folder, {}",
            daemon.main_folder()
        ));
    }
    if let Some(token) = &daemon.token {
        notices.push(token_notice(token));
    }
    (daemon, notices)
}

fn folders_path(home: &Path) -> PathBuf {
    home.join("usage/folders.json")
}

/// Records in Priory's `home` the config folders of `named` other than the main account's, when
/// they differ from the ones recorded. The snapshot file may come from any of them.
pub fn record_folders(home: &Path, named: &[Entry]) {
    let main = folder_path(&Daemon::own().main_folder());
    let folders: Vec<PathBuf> = named
        .iter()
        .map(|entry| folder_path(&entry.dir))
        .filter(|dir| *dir != main)
        .collect();
    if recorded_folders(home) == folders {
        return;
    }
    let path = folders_path(home);
    let written = std::fs::create_dir_all(path.parent().expect("a folder"))
        .and_then(|()| std::fs::write(&path, serde_json::to_string(&folders).unwrap_or_default()));
    if let Err(error) = written {
        eprintln!("priory daemon: {}: {error}", path.display());
    }
}

/// The other config folders the daemon last recorded in Priory's `home`.
pub fn recorded_folders(home: &Path) -> Vec<PathBuf> {
    std::fs::read_to_string(folders_path(home))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The accounts of this machine's runner, as the daemon sees them.
pub fn here(factory: &Factory) -> Vec<Account> {
    resolve(&named(factory), &Daemon::own())
}

/// The main account of `daemon` first, then each of `named` in its order, with the account each
/// is signed in to now. With a token, the main account alone.
pub fn resolve(named: &[Entry], daemon: &Daemon) -> Vec<Account> {
    let main_dir = daemon.config_dir.as_deref().map(folder_path);
    let main_path = folder_path(&daemon.main_folder());
    let main_id = readings::identity(&daemon.config_file()).unwrap_or_else(|| "default".to_owned());
    let mut accounts = vec![Account {
        name: MAIN.to_owned(),
        folder: daemon.main_folder(),
        dir: main_dir,
        id: Some(main_id.clone()),
        same_as: None,
        main_folder: false,
        ceiling: None,
        onboarded: true,
        cloud_environment: None,
        connectors: Vec::new(),
    }];
    if daemon.token.is_some() {
        return accounts;
    }
    for Entry {
        name,
        dir: folder,
        ceiling,
        cloud_environment,
        connectors,
    } in named
    {
        let dir = folder_path(folder);
        let main_folder = dir == main_path;
        let id = match main_folder {
            true => Some(main_id.clone()),
            false => readings::identity(&dir.join(".claude.json")),
        };
        let onboarded = main_folder || readings::onboarded(&dir.join(".claude.json"));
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
            main_folder,
            ceiling: *ceiling,
            onboarded,
            cloud_environment: cloud_environment.clone(),
            connectors: connectors.clone(),
        });
    }
    accounts
}

/// Why only the main account is read, when a token in the daemon's environment would sign every
/// folder in to one account.
pub fn token_notice(token: &str) -> String {
    format!(
        "{token} is set in the daemon's environment, so every config folder would read one account: only {MAIN} is probed"
    )
}

/// What an account that shares an earlier one's readings shows.
pub fn same_notice(account: &Account) -> Option<String> {
    let first = account.same_as.as_ref()?;
    if account.main_folder {
        return Some(format!(
            "{} names the main account's folder, {}: it shows {first}'s readings, and {first} needs no entry",
            account.name, account.folder
        ));
    }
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
