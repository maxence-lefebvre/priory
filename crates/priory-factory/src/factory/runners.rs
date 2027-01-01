//! `runners/<name>.toml`: a runner's platform, share and price.

use super::{MemoryGate, on};
use schemars::JsonSchema;
use serde::Deserialize;
use serde::de::{Deserializer, Error as _};

/// `runners/<tailscale-hostname>.toml` or `.yaml`: a machine that runs agents. Capacity is
/// measured live, so the file holds the platform and the share its agents may take.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "runner")]
pub struct Runner {
    pub platform: Platform,
    /// The share of the machine its agents may take together; 90% of each when unset.
    pub agents: Option<Share>,
    /// Whether the factory's `[upgrade]` applies to this machine.
    #[serde(default = "on")]
    pub upgrade: bool,
    /// The tasks it claims and starts: only those every filter whose window is open accepts.
    #[serde(default)]
    pub filters: Vec<crate::filters::Filter>,
    #[serde(default)]
    pub memory: MemoryGate,
    /// This machine's `[moves]`, in place of the factory's.
    pub moves: Option<super::Moves>,
    /// This machine's other Claude accounts, in the order the daemon tries them after the main
    /// account, the daemon's own, which needs no entry.
    #[serde(default)]
    pub accounts: Vec<Account>,
}

/// One of a runner's other Claude accounts.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Account {
    /// The account's name, such as `second`, the same on every runner that has the account.
    pub name: String,
    /// The account's config folder, such as `"~/.claude-second"`: `~/` and a path, or an absolute
    /// path.
    pub dir: String,
}

impl Runner {
    /// Why `accounts` is refused, if it is: an entry named `main`, two entries with one name or
    /// one folder, or a folder that is empty or relative.
    pub fn account_problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let mut names = std::collections::BTreeSet::new();
        let mut dirs: std::collections::BTreeMap<std::path::PathBuf, &str> = Default::default();
        for Account { name, dir } in &self.accounts {
            if name == "main" {
                problems.push(
                    "`accounts` names `main`, which is the daemon's own account and needs no entry"
                        .to_owned(),
                );
            }
            if !names.insert(name) {
                problems.push(format!(
                    "`accounts` names `{name}` twice: give each account its own name"
                ));
            }
            if !(dir.starts_with("~/") || dir.starts_with('/')) {
                problems.push(format!(
                    "`accounts` gives `{name}` the folder {dir:?}: give `~/` and a path, or an absolute path"
                ));
                continue;
            }
            if let Some(first) = dirs.insert(folder_path(dir), name) {
                problems.push(format!(
                    "`accounts` gives `{first}` and `{name}` one folder, {dir}: give each account its own"
                ));
            }
        }
        problems
    }

    /// The names of the entries of `accounts` whose folder is `main`, the main account's.
    pub fn main_folder_entries(&self, main: &std::path::Path) -> Vec<&str> {
        self.accounts
            .iter()
            .filter(|account| folder_path(&account.dir) == main)
            .map(|account| account.name.as_str())
            .collect()
    }
}

/// The main account's config folder in this process: `$CLAUDE_CONFIG_DIR`, else `~/.claude`.
pub fn main_folder() -> String {
    std::env::var("CLAUDE_CONFIG_DIR")
        .ok()
        .filter(|dir| !dir.is_empty())
        .unwrap_or_else(|| "~/.claude".to_owned())
}

/// An account's folder as a path: `~/` stands for `$HOME`, and a trailing `/` is dropped.
pub fn folder_path(folder: &str) -> std::path::PathBuf {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    let path = match (folder.strip_prefix("~/"), home) {
        (Some(rest), Some(home)) => std::path::PathBuf::from(home).join(rest),
        _ => std::path::PathBuf::from(folder),
    };
    path.components().collect()
}

/// The machine's operating system and CPU architecture.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Platform {
    pub os: Os,
    /// The CPU architecture, such as `x86_64` or `aarch64`.
    pub arch: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Os {
    Linux,
    Macos,
    Windows,
}

/// Shares such as `60%`, above 0 and at most 100%.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Share {
    /// The fraction of the machine's CPUs the runner's agents may load together.
    #[serde(default, deserialize_with = "percent")]
    #[schemars(
        with = "String",
        regex(pattern = r"^(?=[^%]*[1-9])(0*100(\.0*)?|0*[0-9]{1,2}(\.[0-9]*)?|\.[0-9]+)%$")
    )]
    pub cpu: Option<f64>,
    /// The fraction of the machine's memory the runner's agents may take together.
    #[serde(default, deserialize_with = "percent")]
    #[schemars(
        with = "String",
        regex(pattern = r"^(?=[^%]*[1-9])(0*100(\.0*)?|0*[0-9]{1,2}(\.[0-9]*)?|\.[0-9]+)%$")
    )]
    pub memory: Option<f64>,
}

/// A share such as `60%`, as a fraction above 0 and at most 1.
fn percent<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<f64>, D::Error> {
    let text = String::deserialize(input)?;
    text.strip_suffix('%')
        .and_then(|number| number.parse::<f64>().ok())
        .filter(|number| *number > 0.0 && *number <= 100.0)
        .map(|number| Some(number / 100.0))
        .ok_or_else(|| {
            serde::de::Error::custom(format!("{text:?} is not a share such as 60% or 90%"))
        })
}

/// Dollars per million tokens of each kind, for one model.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Price {
    #[serde(deserialize_with = "dollars")]
    pub input: f64,
    #[serde(deserialize_with = "dollars")]
    pub output: f64,
    #[serde(deserialize_with = "dollars")]
    pub cache_read: f64,
    #[serde(deserialize_with = "dollars")]
    pub cache_write: f64,
    /// The price of a cache write the cache keeps for 1 hour; `cache_write` when unset.
    #[serde(default, deserialize_with = "some_dollars")]
    pub cache_write_1h: Option<f64>,
}

impl Price {
    /// The dollars of `input`, `output`, `cache_read` and `cache_write` tokens, of which
    /// `cache_write_1h` were 1 hour cache writes.
    pub fn dollars(&self, [input, output, read, write, write_1h]: [i64; 5]) -> f64 {
        let hour = self.cache_write_1h.unwrap_or(self.cache_write);
        (input as f64 * self.input
            + output as f64 * self.output
            + read as f64 * self.cache_read
            + (write - write_1h) as f64 * self.cache_write
            + write_1h as f64 * hour)
            / 1_000_000.0
    }
}

fn some_dollars<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
    dollars(deserializer).map(Some)
}

fn dollars<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    let rate = f64::deserialize(deserializer)?;
    if rate.is_finite() && rate >= 0.0 {
        return Ok(rate);
    }
    Err(D::Error::custom(format!(
        "{rate} is not a price: give dollars per million tokens, zero or more"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_price_without_a_1_hour_write_prices_those_writes_as_any_other() {
        let old_text = "input = 4.0\noutput = 20.0\ncache_read = 0.2\ncache_write = 5.0\n";
        let old: Price = toml::from_str(old_text).unwrap();
        let new: Price = toml::from_str(&format!("{old_text}cache_write_1h = 8.0\n")).unwrap();
        let tokens = [1_000_000, 0, 0, 3_000_000, 1_000_000];

        assert_eq!(old.dollars(tokens), 4.0 + 15.0);
        assert_eq!(new.dollars(tokens), 4.0 + 10.0 + 8.0);
        assert!(toml::from_str::<Price>("input = 1.0\noutput = 1.0\ncache_read = 1.0\ncache_write = 1.0\ncache_write_1h = -1.0\n").is_err());
    }
}
