//! The accounts other than main whose last check of a connector failed. For 10 minutes after,
//! no run that names that connector starts on that account, and no check asks it again. The
//! daemon records them in Priory's home, where the pick and `priory accounts` read them.

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How long a failed check keeps an account out of the runs that name the connector.
pub const SKIPPED_FOR: SignedDuration = SignedDuration::from_mins(10);

/// One failed check of `connector` on `account`, at `at`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skip {
    pub account: String,
    pub connector: String,
    /// What the check found, such as that the account has no such connector.
    pub reason: String,
    pub at: Timestamp,
}

impl Skip {
    /// When the account may be asked again.
    pub fn until(&self) -> Timestamp {
        self.at.saturating_add(SKIPPED_FOR).unwrap_or(self.at)
    }
}

fn path(home: &Path) -> PathBuf {
    home.join("usage/connectors.json")
}

/// The skips recorded in Priory's `home` that still hold at `now`.
pub fn current(home: &Path, now: Timestamp) -> Vec<Skip> {
    let recorded: Vec<Skip> = std::fs::read_to_string(path(home))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    recorded
        .into_iter()
        .filter(|skip| skip.at <= now && now < skip.until())
        .collect()
}

/// Records the outcome of a check of `connectors` on `account`: `failed` names the connector
/// whose check failed, with its reason. The others passed and lose any skip.
pub(crate) fn record(
    home: &Path,
    account: &str,
    connectors: &[String],
    failed: Option<(&str, &str)>,
) {
    let now = priory_runtime::clock::wall();
    let mut skips: Vec<Skip> = current(home, now)
        .into_iter()
        .filter(|skip| skip.account != account || !connectors.contains(&skip.connector))
        .collect();
    if let Some((connector, reason)) = failed {
        skips.push(Skip {
            account: account.to_owned(),
            connector: connector.to_owned(),
            reason: reason.to_owned(),
            at: now,
        });
    }
    let path = path(home);
    let written = std::fs::create_dir_all(path.parent().expect("a folder")).and_then(|()| {
        std::fs::write(&path, serde_json::to_string(&skips).unwrap_or_default())
    });
    if let Err(error) = written {
        eprintln!("priory daemon: {}: {error}", path.display());
    }
}

/// Why `account` takes no run that names `connectors` now, from `skips`: the first skip's.
pub(crate) fn holds(skips: &[Skip], account: &str, connectors: &[String]) -> Option<String> {
    skips
        .iter()
        .find(|skip| skip.account == account && connectors.contains(&skip.connector))
        .map(|skip| {
            format!(
                "connector {}: {}; asked again after {}",
                skip.connector,
                skip.reason,
                skip.until().strftime("%H:%M UTC")
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("priory-skips-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn a_skip_holds_its_account_for_ten_minutes_and_a_pass_clears_it() {
        let home = home("hold");
        record(
            &home,
            "second",
            &names(&["Linear"]),
            Some(("Linear", "has no such connector")),
        );
        let now = priory_runtime::clock::wall();
        let skips = current(&home, now);
        assert!(holds(&skips, "second", &names(&["Linear", "Sentry"])).is_some());
        assert_eq!(holds(&skips, "second", &names(&["Sentry"])), None);
        assert_eq!(holds(&skips, "third", &names(&["Linear"])), None);
        let later = now.saturating_add(SKIPPED_FOR).unwrap();
        assert!(current(&home, later).is_empty(), "it expires");

        record(&home, "second", &names(&["Linear"]), None);
        assert!(current(&home, now).is_empty(), "a passed check clears it");
        let _ = std::fs::remove_dir_all(&home);
    }
}
