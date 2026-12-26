//! A pull request's description as GitHub holds it now, for the web view's review page: the intake
//! stores a body only when a pull request closes.

use priory_factory::factory::Factory;
use serde::Deserialize;
use std::time::Duration;

/// How long the page waits for GitHub: a hung GitHub must not hold the server's lane for diffs.
pub const WITHIN: Duration = Duration::from_secs(10);

/// What GitHub says of a pull request: its body, its head and when it last changed.
#[derive(Debug, Deserialize)]
pub struct PullBody {
    #[serde(default)]
    pub body: Option<String>,
    pub head: Head,
    pub updated_at: String,
}

#[derive(Debug, Deserialize)]
pub struct Head {
    pub sha: String,
}

/// Sets the GitHub tokens of `factory`, which a read below takes as the intake's own reads do.
pub fn configure(factory: &Factory) {
    super::gh::configure(factory);
}

/// Pull request `number` of `repo`, an `owner/name`, read once within [`WITHIN`], with no retry: a
/// page waits on it.
pub fn read(repo: &str, number: u64) -> Result<PullBody, String> {
    super::gh::gh_once(&format!("repos/{repo}/pulls/{number}"), WITHIN)
        .map_err(super::gh::Failed::text)
}
