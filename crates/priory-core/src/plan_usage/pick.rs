//! Which of a runner's Claude accounts a run starts on, or why it waits for every one it may use.
//! See `docs/daemon/spend.md#several-accounts`.

use super::accounts::{self, Account, Daemon, MAIN};
use super::{Status, Verdict};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use priory_factory::factory::{Agent, Factory, Harness, Pick};
use priory_factory::usage::PlanWindow;
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// How long the daemon trusts an account's `claude auth status`.
const SIGNED_IN_FOR: Duration = Duration::from_secs(60);

/// How long `claude auth status` may take.
const SIGNED_IN_TIMEOUT: Duration = Duration::from_secs(10);

type Answer = Result<bool, String>;

static SIGNED_IN: Mutex<BTreeMap<PathBuf, (std::time::Instant, Answer)>> =
    Mutex::new(BTreeMap::new());

/// The account a run starts on.
#[derive(Debug, Clone, PartialEq)]
pub struct Chosen {
    pub name: String,
    /// Its config folder, set as the run's `CLAUDE_CONFIG_DIR`; none for the main account, whose
    /// run keeps the daemon's.
    pub dir: Option<PathBuf>,
    /// The account's `oauthAccount.accountUuid`, if its folder names one.
    pub identity: Option<String>,
}

impl Chosen {
    pub fn main(&self) -> bool {
        self.name == MAIN
    }
}

/// One account with its caps' statuses now.
struct Candidate {
    account: Account,
    statuses: Vec<Status>,
    env: priory_runtime::script::Env,
    signed_in: OnceCell<Answer>,
}

impl Candidate {
    /// Why no run starts on it now, if none does: a usage cap's reason, or for another account a
    /// login, a reading or an id it lacks.
    fn held(&self) -> Option<String> {
        let capped = self
            .statuses
            .iter()
            .find_map(|status| match &status.verdict {
                Verdict::Holds { reason, .. } => Some(reason.clone()),
                _ => None,
            });
        if self.account.main() {
            return capped;
        }
        if let Some(first) = &self.account.same_as {
            return Some(format!("signed in to the same account as {first}"));
        }
        if self.account.id.is_none() {
            return Some(format!("{} names no account", self.account.folder));
        }
        let signed_in = self
            .signed_in
            .get_or_init(|| signed_in(self.account.dir.as_deref(), &self.env));
        match signed_in {
            Ok(true) => {}
            Ok(false) => return Some("signed out".to_owned()),
            Err(why) => return Some(format!("cannot tell whether it is signed in: {why}")),
        }
        capped.or_else(|| {
            self.statuses
                .iter()
                .find_map(|status| match &status.reading {
                    Err(why) if !matches!(status.verdict, Verdict::Unbilled { .. }) => {
                        Some(format!("no fresh {} reading: {why}", status.window))
                    }
                    _ => None,
                })
        })
    }

    fn chosen(&self) -> Chosen {
        Chosen {
            name: self.account.name.clone(),
            dir: self.account.dir.clone().filter(|_| !self.account.main()),
            identity: self.account.id.clone(),
        }
    }
}

/// `loggedIn` of `claude auth status` for the folder `dir`, read at most once a minute.
fn signed_in(dir: Option<&Path>, env: &priory_runtime::script::Env) -> Answer {
    let Some(dir) = dir else {
        return Ok(true);
    };
    if !dir.is_dir() {
        return Err(format!("{} is missing", dir.display()));
    }
    let mut cache = SIGNED_IN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((at, answer)) = cache.get(dir)
        && priory_runtime::clock::since(*at) < SIGNED_IN_FOR
    {
        return answer.clone();
    }
    let answer = priory_runtime::runtime::claude_signed_in(
        &env.clone().set("CLAUDE_CONFIG_DIR", dir),
        SIGNED_IN_TIMEOUT,
    );
    cache.insert(
        dir.to_path_buf(),
        (priory_runtime::clock::instant(), answer.clone()),
    );
    answer
}

/// What a run asks of the accounts.
pub enum Wanted<'a> {
    /// A new session of `agent`: the first account it may use with room.
    Fresh(&'a Agent),
    /// A resumed, woken or kept session, which stays on the account it started on: its name.
    Session(&'a str),
}

/// This runner's accounts and their caps, read once per pass.
pub struct Usage {
    pick: Pick,
    /// The token in the daemon's environment that signs every folder in to one account, if any.
    token: Option<String>,
    /// The main account first, then the runner file's order; the main one alone with `pick =
    /// "main"`.
    candidates: Vec<Candidate>,
    /// The names of the runner file's accounts, which a session's account must still be one of.
    named: Vec<String>,
}

impl Usage {
    /// The accounts of this machine's runner now.
    pub fn of(factory: &Factory) -> Usage {
        let home = priory_runtime::runtime::home();
        let named = accounts::named(factory);
        accounts::record_folders(&home, &named);
        let pick = factory
            .settings
            .as_ref()
            .map(|settings| settings.value.accounts.pick)
            .unwrap_or_default();
        let daemon = Daemon::own();
        let caps = super::caps(factory);
        let now = priory_runtime::clock::wall();
        let zone = TimeZone::system();
        let env = crate::secrets::daemon_env(factory);
        let mut candidates = Vec::new();
        let listed = match pick {
            Pick::Main => Vec::new(),
            Pick::Room => named.clone(),
        };
        for account in accounts::resolve(&listed, &daemon) {
            let statuses = match account.main() {
                true => super::statuses(&caps, &home, now, &zone),
                false => Self::statuses(&caps, &home, &account, now, &zone),
            };
            candidates.push(Candidate {
                account,
                statuses,
                env: env.clone(),
                signed_in: OnceCell::new(),
            });
        }
        Usage {
            pick,
            token: daemon.token,
            candidates,
            named: named.into_iter().map(|entry| entry.name).collect(),
        }
    }

    fn statuses(
        caps: &BTreeMap<PlanWindow, priory_factory::usage::UsageCap>,
        home: &Path,
        account: &Account,
        now: Timestamp,
        zone: &TimeZone,
    ) -> Vec<Status> {
        match account.readings() {
            Some(id) => super::statuses_of(caps, home, id, false, account.ceiling, now, zone),
            None => Vec::new(),
        }
    }

    fn main(&self) -> &Candidate {
        &self.candidates[0]
    }

    /// The main account's caps with their verdicts.
    pub fn main_verdicts(&self) -> impl Iterator<Item = (PlanWindow, &Verdict)> {
        self.main()
            .statuses
            .iter()
            .map(|status| (status.window, &status.verdict))
    }

    /// The accounts a new session of `agent` may use, in order: the main one alone for an agent
    /// with connectors or a cloud one, whose runs need what belongs to it.
    fn allowed(&self, agent: Option<&Agent>) -> Vec<&Candidate> {
        let main_only = self.pick == Pick::Main
            || agent.is_none_or(|agent| {
                !agent.connectors.is_empty()
                    || matches!(agent.harness, Harness::ClaudeCloud)
                    || agent
                        .accounts
                        .as_ref()
                        .is_some_and(|allowed| allowed.main_only())
            });
        self.candidates
            .iter()
            .filter(|candidate| candidate.account.main() || !main_only)
            .filter(|candidate| {
                agent
                    .and_then(|agent| agent.accounts.as_ref())
                    .is_none_or(|allowed| allowed.allows(&candidate.account.name))
            })
            .collect()
    }

    /// Why a new run of `agent` on `harness` waits for the usage caps, if it does: no account it
    /// may use has room. Only Claude runs use the plan.
    pub fn waits(&self, harness: Option<&Harness>, agent: Option<&Agent>) -> Option<String> {
        if !matches!(harness, Some(Harness::ClaudeCode | Harness::ClaudeCloud)) {
            return None;
        }
        self.pick_of(&self.allowed(agent)).err()
    }

    /// Why a new run waits whatever its agent, as the picker asks: no account has room.
    pub fn holds_every_run(&self) -> Option<String> {
        self.pick_of(&self.candidates.iter().collect::<Vec<_>>())
            .err()
    }

    /// The account a run starts on, or why it waits.
    pub fn choose(&self, wanted: Wanted) -> Result<Chosen, String> {
        let name = match wanted {
            Wanted::Fresh(agent) => return self.pick_of(&self.allowed(Some(agent))),
            Wanted::Session(name) => name,
        };
        let candidate = self.session(name)?;
        match candidate.held() {
            None => Ok(candidate.chosen()),
            Some(reason) if candidate.account.main() || reason.starts_with("usage cap: ") => {
                Err(reason)
            }
            Some(reason) => Err(format!("its session's account {name} is {reason}")),
        }
    }

    /// The config folder a session of the account `name` resumes in, whatever its caps say: none
    /// for the main account. An account the factory no longer lets a run use is refused, never
    /// swapped for another.
    pub fn session_folder(&self, name: &str) -> Result<Option<PathBuf>, String> {
        self.session(name).map(|candidate| candidate.chosen().dir)
    }

    fn session(&self, name: &str) -> Result<&Candidate, String> {
        if name == MAIN {
            return Ok(self.main());
        }
        let gone = || format!("its session runs on account {name}, which");
        if self.pick == Pick::Main {
            return Err(format!(
                "{} `[accounts] pick = \"main\"` no longer uses: set `pick = \"room\"` again, or revive the task to start a new session on {MAIN}",
                gone()
            ));
        }
        if let Some(token) = &self.token {
            return Err(format!(
                "{} no run uses while {token} is set in the daemon's environment: unset it, or revive the task to start a new session on {MAIN}",
                gone()
            ));
        }
        self.candidates
            .iter()
            .find(|candidate| candidate.account.name == name)
            .filter(|_| self.named.iter().any(|named| named == name))
            .ok_or_else(|| {
                format!(
                    "{} this runner's file no longer names: add it back, or revive the task to start a new session",
                    gone()
                )
            })
    }

    /// The first of `allowed` with room, or why none has. One account alone keeps its own reason.
    fn pick_of(&self, allowed: &[&Candidate]) -> Result<Chosen, String> {
        let mut held = Vec::new();
        for candidate in allowed {
            match candidate.held() {
                None => return Ok(candidate.chosen()),
                Some(reason) => held.push((candidate.account.name.as_str(), reason)),
            }
        }
        if let [(_, reason)] = held.as_slice() {
            let reason = reason.clone();
            return Err(match (&self.token, self.pick) {
                (Some(token), Pick::Room) => format!(
                    "{reason}; {token} is set in the daemon's environment, so no run starts on another account"
                ),
                _ => reason,
            });
        }
        let each: Vec<String> = held
            .iter()
            .map(|(name, reason)| format!("{name}: {}", reason.trim_start_matches("usage cap: ")))
            .collect();
        Err(format!(
            "usage cap: no account this run may use has room: {}",
            each.join("; ")
        ))
    }

    /// The desk's usage lines, each with its `spend_reached` id: each cap that holds the main
    /// account, unless another account takes the new runs, which one line then says.
    pub fn desk(&self) -> Vec<(String, String)> {
        let main = self.main();
        let holding: Vec<(&Status, &str)> = main
            .statuses
            .iter()
            .filter_map(|status| match &status.verdict {
                Verdict::Holds { desk, .. } => Some((status, desk.as_str())),
                _ => None,
            })
            .collect();
        let taken = self
            .candidates
            .iter()
            .skip(1)
            .find(|candidate| candidate.held().is_none());
        match (holding.first(), taken) {
            (Some((status, _)), Some(taken)) => {
                let window = status.window;
                let why = match status.reading {
                    Ok(_) => format!("is at its {window} ceiling"),
                    Err(_) => format!("has no fresh {window} reading"),
                };
                let line = format!("new runs use {}: {MAIN} {why}", taken.account.name);
                vec![(format!("usage.{window}"), line)]
            }
            _ => holding
                .into_iter()
                .map(|(status, desk)| (format!("usage.{}", status.window), desk.to_owned()))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan_usage::{Reading, Today};

    fn status(used: f64, ceiling: f64) -> Status {
        let at: Timestamp = "2027-01-02T10:00:00Z".parse().unwrap();
        let verdict = match used >= ceiling {
            true => Verdict::Holds {
                reason: format!("usage cap: seven_day at {used}% of its ceiling of {ceiling}%"),
                desk: "held".to_owned(),
                stale: false,
            },
            false => Verdict::Open,
        };
        Status {
            window: PlanWindow::SevenDay,
            today: Today {
                ceiling,
                set_until: None,
                next_day: at,
            },
            reading: Ok((
                at,
                Reading {
                    used,
                    resets_at: None,
                },
            )),
            verdict,
            starts: None,
            shown: None,
        }
    }

    fn candidate(name: &str, used: f64, signed_in: bool) -> Candidate {
        Candidate {
            account: Account {
                name: name.to_owned(),
                folder: format!("/c/{name}"),
                dir: Some(PathBuf::from(format!("/c/{name}"))),
                id: Some(format!("id-{name}")),
                same_as: None,
                main_folder: false,
                ceiling: None,
            },
            statuses: vec![status(used, 40.0)],
            env: priory_runtime::script::Env::persons(),
            signed_in: OnceCell::from(Ok(signed_in)),
        }
    }

    fn usage(pick: Pick, main: f64, second: f64) -> Usage {
        Usage {
            pick,
            token: None,
            candidates: vec![
                candidate(MAIN, main, true),
                candidate("third", 0.0, false),
                candidate("second", second, true),
            ],
            named: vec!["third".to_owned(), "second".to_owned()],
        }
    }

    fn agent(json: serde_json::Value) -> Agent {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn a_new_session_takes_the_first_signed_in_account_with_room_main_first() {
        let claude = agent(serde_json::json!({"description": "d", "harness": "claude-code"}));
        let room = usage(Pick::Room, 50.0, 10.0);
        assert_eq!(room.choose(Wanted::Fresh(&claude)).unwrap().name, "second");
        assert_eq!(
            room.choose(Wanted::Fresh(&claude)).unwrap().dir,
            Some(PathBuf::from("/c/second"))
        );
        let main = usage(Pick::Room, 10.0, 10.0)
            .choose(Wanted::Fresh(&claude))
            .unwrap();
        assert_eq!((main.name.as_str(), main.dir), (MAIN, None));
        let listed = agent(
            serde_json::json!({"description": "d", "harness": "claude-code", "accounts": ["main"]}),
        );
        assert_eq!(
            room.choose(Wanted::Fresh(&listed)).unwrap_err(),
            "usage cap: seven_day at 50% of its ceiling of 40%"
        );
    }

    #[test]
    fn connector_and_cloud_runs_never_leave_main() {
        let room = usage(Pick::Room, 50.0, 10.0);
        for json in [
            serde_json::json!({"description": "d", "harness": "claude-code", "connectors": ["Linear"]}),
            serde_json::json!({"description": "d", "harness": "claude-cloud"}),
            serde_json::json!({"description": "d", "harness": "claude-cloud", "accounts": "any"}),
        ] {
            let agent = agent(json);
            assert_eq!(
                room.choose(Wanted::Fresh(&agent)).unwrap_err(),
                "usage cap: seven_day at 50% of its ceiling of 40%"
            );
            assert!(room.waits(Some(&agent.harness), Some(&agent)).is_some());
        }
    }

    #[test]
    fn a_session_stays_on_its_account_or_waits_and_never_moves() {
        let room = usage(Pick::Room, 10.0, 50.0);
        assert_eq!(
            room.choose(Wanted::Session("second")).unwrap_err(),
            "usage cap: seven_day at 50% of its ceiling of 40%"
        );
        assert_eq!(
            room.session_folder("second").unwrap(),
            Some(PathBuf::from("/c/second"))
        );
        assert_eq!(
            room.choose(Wanted::Session("third")).unwrap_err(),
            "its session's account third is signed out"
        );
        assert!(
            room.choose(Wanted::Session("gone"))
                .unwrap_err()
                .contains("this runner's file no longer names")
        );
        let off = usage(Pick::Main, 10.0, 10.0);
        assert!(
            off.session_folder("second")
                .unwrap_err()
                .contains("`[accounts] pick = \"main\"` no longer uses")
        );
        assert_eq!(off.choose(Wanted::Session(MAIN)).unwrap().dir, None);
    }

    #[test]
    fn the_desk_says_once_which_account_takes_the_new_runs() {
        assert_eq!(
            usage(Pick::Room, 50.0, 10.0).desk(),
            [(
                "usage.seven_day".to_owned(),
                "new runs use second: main is at its seven_day ceiling".to_owned()
            )]
        );
        assert_eq!(
            usage(Pick::Room, 50.0, 50.0).desk(),
            [("usage.seven_day".to_owned(), "held".to_owned())]
        );
    }
}
