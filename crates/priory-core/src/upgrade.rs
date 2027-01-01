//! The daemon's part of an upgrade: it finds a release, verifies and stages it, waits for a quiet
//! moment, rehearses it on copies of the databases, and starts the helper that swaps the binary.

use crate::swap::{self, Fault};
use crate::trace::{self, Trace};
use crate::{memory, post, reload, state};
use jiff::Timestamp;
use priory_factory::factory::{self, Channel, Factory, Upgrade};
use priory_runtime::room;
use priory_runtime::upgrade::{self as journal, Journal, Phase};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

mod person;
pub use person::{roll_back, stage_build, stage_release};

type Error = Box<dyn std::error::Error>;

pub(crate) const INSTALLED: &str = "factory.upgrade.installed";
pub(crate) const ROLLED_BACK: &str = "factory.upgrade.rolled_back";
pub(crate) const REFUSED: &str = "factory.upgrade.refused";
pub(crate) const PUT_OFF: &str = "factory.upgrade.put_off";

pub(crate) const REPOSITORY: &str = "maxence-lefebvre/priory";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const EVERY: Duration = Duration::from_secs(3600);
/// How often a staged release looks for a quiet moment.
const LOOK: Duration = Duration::from_secs(5);
/// How many hours a release waits after it was put off: twice as many each time, up to a day.
const PUT_OFF_HOURS: i64 = 24;
/// How long a release waits for a quiet moment before the desk says why.
const PATIENCE: jiff::SignedDuration = jiff::SignedDuration::from_hours(24);
const ANSWERS_WITHIN: u64 = 120;
const WATCH: u64 = 60;
/// How many seconds the helper has for its checks, while the daemon's loop waits.
const READY_WITHIN: u64 = 30;
/// The most lines `noted` remembers.
const NOTED: usize = 50;
const BINARY_MAX: u64 = 200 << 20;
const ANSWER_MAX: u64 = 8 << 20;

/// This machine's release target, where one exists.
fn target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("x86_64-unknown-linux-musl"),
        ("linux", "aarch64") => Some("aarch64-unknown-linux-musl"),
        _ => None,
    }
}

/// What outlives one upgrade, in `state.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Store {
    /// The versions never tried again, each with why.
    pub refused: BTreeMap<String, String>,
    /// The versions that wait after they were put off.
    pub put_off: BTreeMap<String, PutOff>,
    /// The lines the desk already got.
    pub noted: Vec<String>,
    pub kept: Vec<Kept>,
}

/// How often a version was put off, and until when it waits.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct PutOff {
    pub times: u32,
    pub until: Timestamp,
    /// The last upgrade that counted, which counts once.
    pub op: String,
}

/// The old binary and the backups one upgrade keeps.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Kept {
    pub op: String,
    pub files: Vec<PathBuf>,
    /// The journal of an upgrade that installed, which `priory upgrade --rollback` replays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed: Option<Journal>,
}

impl Store {
    fn path(home: &Path) -> PathBuf {
        journal::dir(home).join("state.json")
    }

    pub(crate) fn read(home: &Path) -> Result<Store, String> {
        Ok(read_json(&Self::path(home))?.unwrap_or_default())
    }

    /// Changes it, one process at a time: the daemon, the helper and `priory upgrade retry` do.
    pub(crate) fn update<T>(
        home: &Path,
        change: impl FnOnce(&mut Store) -> T,
    ) -> Result<T, String> {
        journal::private(home)?;
        let path = journal::dir(home).join("state.lock");
        let lock = fs::File::create(&path).and_then(|file| file.lock().map(|()| file));
        let _lock = lock.map_err(|error| format!("{}: {error}", path.display()))?;
        let mut store = Store::read(home)?;
        let changed = change(&mut store);
        write_json(&Self::path(home), &store)?;
        Ok(changed)
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| format!("{}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    journal::replace(
        path,
        &serde_json::to_vec_pretty(value).expect("it serializes"),
    )
}

/// How an upgrade ended, which the daemon records once.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Outcome {
    pub op: String,
    pub kind: String,
    pub from: String,
    pub to: String,
    pub schema_from: Option<i64>,
    pub schema_to: Option<i64>,
    pub reason: Option<String>,
    pub backups: Vec<PathBuf>,
    pub kept: Option<PathBuf>,
    /// A person installed their own build, which no attestation proves.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unverified: bool,
}

fn outcomes(home: &Path) -> PathBuf {
    journal::dir(home).join("outcomes")
}

fn outcome_file(home: &Path, op: &str) -> PathBuf {
    outcomes(home).join(format!("{op}.json"))
}

impl Outcome {
    pub(crate) fn write(&self, home: &Path) -> Result<(), String> {
        write_json(&outcome_file(home, &self.op), self)
    }

    /// Drops what an earlier end of `op` left unrecorded, which a rollback by hand of it undoes.
    pub(crate) fn forget(home: &Path, op: &str) -> Result<(), String> {
        let path = outcome_file(home, op);
        match fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("{}: {error}", path.display()))
            }
            _ => Ok(()),
        }
    }

    fn line(&self) -> String {
        let Outcome { from, to, .. } = self;
        let reason = self.reason.as_deref().unwrap_or("no reason");
        if self.kind == PUT_OFF {
            return put_off_line(to, reason);
        }
        if self.kind == INSTALLED {
            let kept = self.kept.as_ref().map_or(String::new(), |kept| {
                format!("; the old binary is {}", kept.display())
            });
            let but = self
                .reason
                .as_ref()
                .map_or(String::new(), |reason| format!(", but {reason}"));
            let build = match self.unverified {
                true => ", a build no attestation proves",
                false => "",
            };
            return format!("priory upgraded from {from} to {to}{build}{but}{kept}");
        }
        format!("priory went back from {to} to {from} and will not try {to} again: {reason}")
    }
}

fn put_off_line(version: &str, reason: &str) -> String {
    format!("priory put the upgrade to {version} off: {reason}")
}

/// A release or a person's build that waits for a quiet moment.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Staged {
    version: String,
    sha256: String,
    since: Timestamp,
    #[serde(default)]
    origin: Origin,
}

/// Who chose what is staged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Origin {
    /// The daemon found a verified release of its channel.
    #[default]
    Look,
    /// A person named a verified release.
    Release,
    /// A person gave their own build, which no attestation proves.
    Build,
}

impl Origin {
    /// The file in the upgrade folder that its download of `what` writes, so a person's fetch and
    /// the daemon's look never write the same one.
    fn file(self, home: &Path, what: &str) -> PathBuf {
        let name = match self {
            Origin::Look => what.to_owned(),
            Origin::Release | Origin::Build => format!("person-{what}"),
        };
        journal::dir(home).join(name)
    }
}

/// Whether a person chose what is staged, so the daemon looks for no other release meanwhile.
fn chosen(home: &Path) -> Result<bool, String> {
    let staged = read_json::<Staged>(&staged_file(home))?;
    Ok(staged.is_some_and(|staged| staged.origin != Origin::Look))
}

pub(crate) fn staged_file(home: &Path) -> PathBuf {
    journal::dir(home).join("staged.json")
}

fn staged_binary(home: &Path) -> PathBuf {
    journal::dir(home).join("staged")
}

/// GitHub's attestations of the staged binary, and of the one it replaces.
fn attestations(home: &Path) -> PathBuf {
    journal::dir(home).join("attestations.json")
}

fn own_attestations(home: &Path) -> PathBuf {
    journal::dir(home).join("own.json")
}

/// Whether the release only adds to a state of schema `from`, left at schema `to` with the oldest
/// schema `floor` that may open it. The running binary then reads it too, so nothing needs to wait for
/// the live runs. A release that sets no floor is not additive.
fn additive(own: i64, from: i64, to: i64, floor: i64) -> bool {
    to > from && floor > 0 && floor <= own.min(from)
}

/// What the new binary does to copies of the databases.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rehearsal {
    schema_from: i64,
    schema_to: i64,
    migrates_state: bool,
    migrates_bus: bool,
}

impl Rehearsal {
    fn migrates(&self) -> bool {
        self.migrates_state || self.migrates_bus
    }
}

enum Work {
    Looking(Receiver<Result<Option<Staged>, String>>),
    Rehearsing(Receiver<Result<Rehearsal, Fault>>),
}

/// The daemon's upgrades: what it looks for, has staged and rehearsed.
pub(crate) struct Upgrader<'a> {
    /// The factory the daemon started with.
    start: &'a Factory,
    work: Option<Work>,
    looked: Option<Instant>,
    checked: Option<Instant>,
    /// The running binary is no release, which no look changes.
    not_a_release: bool,
    rehearsed: Option<(String, Rehearsal)>,
    error: Option<String>,
}

impl<'a> Upgrader<'a> {
    pub(crate) fn new(start: &'a Factory) -> Self {
        Upgrader {
            start,
            work: None,
            looked: None,
            checked: None,
            not_a_release: false,
            rehearsed: None,
            error: None,
        }
    }

    /// Moves an upgrade on. Once its helper runs, it stops this process from here.
    pub(crate) fn tick(&mut self, db: &mut Connection, trace: &Trace, home: &Path, working: bool) {
        // An upgrade that cannot go on never stops the daemon.
        if let Err(error) = self.moved(db, trace, home, working) {
            let error = error.to_string();
            if self.error.as_ref() != Some(&error) {
                eprintln!("priory daemon: upgrade: {error}");
                self.error = Some(error);
            }
        }
    }

    fn moved(
        &mut self,
        db: &mut Connection,
        trace: &Trace,
        home: &Path,
        working: bool,
    ) -> Result<(), Error> {
        self.import(db, trace, home)?;
        let runner = trace
            .machine
            .as_deref()
            .and_then(|machine| trace.factory.runners.get(machine));
        // Without it the daemon looks for nothing, but still installs what a person staged.
        let upgrade = trace
            .factory
            .upgrade()
            .filter(|_| !runner.is_some_and(|runner| !runner.value.upgrade));
        self.landed(db, trace, home)?;
        if self.work.is_some() || journal::read(home)?.is_some() {
            return Ok(());
        }
        if let Some(upgrade) = upgrade
            && self
                .looked
                .is_none_or(|at| priory_runtime::clock::since(at) >= upgrade.every.unwrap_or(EVERY))
            && !chosen(home)?
        {
            self.looked = Some(priory_runtime::clock::instant());
            match host(&upgrade.units) {
                Ok(_) if self.not_a_release => {}
                Ok(_) => self.look(upgrade, home)?,
                Err(reason) => {
                    let line = format!("priory cannot upgrade itself here: {reason}");
                    note(db, trace, home, &line, json!({ "reason": reason }))?;
                }
            }
            return Ok(());
        }
        if self
            .checked
            .is_some_and(|at| priory_runtime::clock::since(at) < LOOK)
        {
            return Ok(());
        }
        self.checked = Some(priory_runtime::clock::instant());
        let Some(staged) = read_json::<Staged>(&staged_file(home))? else {
            return Ok(());
        };
        if upgrade.is_none() && staged.origin == Origin::Look {
            return Ok(());
        }
        self.attempt(db, trace, home, upgrade, &staged, working)
    }

    /// Takes a staged release through its quiet moment, its rehearsal and the start of its helper.
    fn attempt(
        &mut self,
        db: &mut Connection,
        trace: &Trace,
        home: &Path,
        upgrade: Option<&Upgrade>,
        staged: &Staged,
        working: bool,
    ) -> Result<(), Error> {
        let now = priory_runtime::clock::wall();
        // A person may have installed it, or narrowed the channel, since it was staged.
        let store = Store::read(home)?;
        let accepted =
            upgrade.is_some_and(|upgrade| store.accepts(upgrade.channel, &staged.version));
        if staged.origin == Origin::Look && !accepted {
            fs::remove_file(staged_file(home))?;
            return Ok(());
        }
        let put_off = store.put_off.get(&staged.version);
        if put_off.is_some_and(|put_off| now < put_off.until) {
            return Ok(());
        }
        let not_during = upgrade.and_then(|upgrade| upgrade.not_during.as_ref());
        if not_during.is_some_and(|hours| hours.hold(now)) {
            return Ok(());
        }
        // The running daemon never proved that one starts with these.
        let changed = reload::restart_only(self.start, trace.factory);
        if !changed.is_empty() {
            let reason = format!(
                "{} changed: restart the daemon and the intake first",
                changed.join(", ")
            );
            return self.put_off(db, trace, home, &staged.version, &reason);
        }
        let rehearsed = self
            .rehearsed
            .as_ref()
            .filter(|(version, _)| *version == staged.version)
            .map(|(_, rehearsal)| *rehearsal);
        memory::reclaim(db)?;
        let busy = match working {
            true => Some("the daemon runs a command".to_owned()),
            false => busy(db, rehearsed.is_some_and(|rehearsal| rehearsal.migrates()))?,
        };
        if let Some(busy) = busy {
            if now.duration_since(staged.since) >= PATIENCE {
                let version = &staged.version;
                let line = format!("priory {version} waits for a quiet moment for a day: {busy}");
                note_once(db, home, &format!("waits {version}"), &line)?;
            }
            return Ok(());
        }
        let units = upgrade.map_or_else(factory::units, |upgrade| upgrade.units.clone());
        let host = match host(&units) {
            Ok(host) => host,
            // A person learns from the desk why what they staged waits.
            Err(reason) if staged.origin != Origin::Look => {
                return self.put_off(db, trace, home, &staged.version, &reason);
            }
            Err(reason) => return Err(reason.into()),
        };
        if let Err(short) = room_for(home, &host, &staged_binary(home)) {
            return self.put_off(db, trace, home, &staged.version, &short);
        }
        let Some(rehearsal) = rehearsed else {
            self.rehearse(home, staged, &host, &trace.factory.dir);
            return Ok(());
        };
        let mut journal = plan(home, staged, rehearsal, host, units, trace.factory)?;
        let exe = journal.exe.clone();
        let started = journal::claim(home, &mut journal, &exe, Some(READY_WITHIN))
            .and_then(|()| {
                println!("priory daemon: upgrading to {}", journal.to);
                journal::start(home, &journal)
            })
            // Nothing starts meanwhile: the helper stops this process, or puts the upgrade off.
            .and_then(|()| journal::wait(home));
        if let Err(error) = started {
            return self.put_off(db, trace, home, &staged.version, &error);
        }
        Ok(())
    }

    /// Records why the daemon put `version` off, and when it tries again.
    fn put_off(
        &mut self,
        db: &mut Connection,
        trace: &Trace,
        home: &Path,
        version: &str,
        reason: &str,
    ) -> Result<(), Error> {
        self.rehearsed = None;
        let now = priory_runtime::clock::wall();
        let outcome = Outcome {
            op: format!("{}-{}", now.as_millisecond(), std::process::id()),
            kind: PUT_OFF.to_owned(),
            from: CURRENT.to_owned(),
            to: version.to_owned(),
            schema_from: None,
            schema_to: None,
            reason: Some(reason.to_owned()),
            backups: Vec::new(),
            kept: None,
            unverified: false,
        };
        // As the helper leaves it, so a state that takes no record yet gets it later.
        outcome.write(home)?;
        self.import(db, trace, home)
    }

    /// Records what the helpers of ended upgrades left, each once.
    fn import(&mut self, db: &mut Connection, trace: &Trace, home: &Path) -> Result<(), Error> {
        let Ok(entries) = fs::read_dir(outcomes(home)) else {
            return Ok(());
        };
        for entry in entries {
            let path = entry?.path();
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            let Some(outcome) = read_json::<Outcome>(&path)? else {
                continue;
            };
            match &*outcome.kind {
                PUT_OFF => {
                    self.rehearsed = None;
                    delay(home, &outcome)?;
                }
                // The helper may have found no room to write it.
                ROLLED_BACK => Store::update(home, |store| {
                    let reason = outcome.reason.clone().unwrap_or_default();
                    store.refused.entry(outcome.to.clone()).or_insert(reason);
                })?,
                _ => {}
            }
            record(db, trace, home, &outcome)?;
            fs::remove_file(&path)?;
        }
        Ok(())
    }

    /// Takes what the background thread found.
    fn landed(&mut self, db: &mut Connection, trace: &Trace, home: &Path) -> Result<(), Error> {
        match self.work.take() {
            Some(Work::Looking(receiver)) => match receiver.try_recv() {
                Ok(Ok(Some(staged))) => {
                    write_json(&staged_file(home), &staged)?;
                    self.error = None;
                }
                Ok(Ok(None)) => self.error = None,
                Ok(Err(error))
                    if error.starts_with(UNVERIFIED) || error.starts_with(NOT_A_RELEASE) =>
                {
                    self.not_a_release = error.starts_with(NOT_A_RELEASE);
                    note(db, trace, home, &error, json!({ "reason": error }))?;
                }
                Ok(Err(error)) => return Err(error.into()),
                Err(TryRecvError::Empty) => self.work = Some(Work::Looking(receiver)),
                Err(TryRecvError::Disconnected) => {}
            },
            Some(Work::Rehearsing(receiver)) => match receiver.try_recv() {
                Ok(Ok(rehearsal)) => {
                    if let Some(staged) = read_json::<Staged>(&staged_file(home))? {
                        self.rehearsed = Some((staged.version, rehearsal));
                        self.checked = None;
                    }
                }
                Ok(Err(Fault::Machine(reason))) => {
                    if let Some(staged) = read_json::<Staged>(&staged_file(home))? {
                        self.put_off(db, trace, home, &staged.version, &reason)?;
                    }
                }
                Ok(Err(Fault::Release(reason))) => {
                    let Some(staged) = read_json::<Staged>(&staged_file(home))? else {
                        return Ok(());
                    };
                    Store::update(home, |store| {
                        store.refused.insert(staged.version.clone(), reason.clone());
                    })?;
                    fs::remove_file(staged_file(home))?;
                    let version = staged.version;
                    let line = format!("priory refuses {version} and will not try it: {reason}");
                    note(
                        db,
                        trace,
                        home,
                        &line,
                        json!({ "to": version, "reason": reason }),
                    )?;
                }
                Err(TryRecvError::Empty) => self.work = Some(Work::Rehearsing(receiver)),
                Err(TryRecvError::Disconnected) => {}
            },
            None => {}
        }
        Ok(())
    }

    fn look(&mut self, upgrade: &Upgrade, home: &Path) -> Result<(), Error> {
        let store = Store::read(home)?;
        let staged = read_json::<Staged>(&staged_file(home))?;
        let (home, channel) = (home.to_path_buf(), upgrade.channel);
        let (sender, receiver) = mpsc::channel();
        priory_runtime::clock::spawn(move || {
            let _ = sender.send(find(&home, channel, &store, staged));
        });
        self.work = Some(Work::Looking(receiver));
        Ok(())
    }

    fn rehearse(&mut self, home: &Path, staged: &Staged, host: &Host, factory: &Path) {
        let (home, staged, host) = (home.to_path_buf(), staged.clone(), host.clone());
        let factory = factory.to_path_buf();
        let (sender, receiver) = mpsc::channel();
        priory_runtime::clock::spawn(move || {
            let _ = sender.send(rehearse(&home, &staged, &host, &factory));
        });
        self.work = Some(Work::Rehearsing(receiver));
    }
}

/// Makes the version that `outcome` put off wait, longer each time.
fn delay(home: &Path, outcome: &Outcome) -> Result<(), String> {
    Store::update(home, |store| {
        // A rollback whose old daemon failed too refused it too soon.
        store.refused.remove(&outcome.to);
        let before = store.put_off.get(&outcome.to);
        if before.is_some_and(|before| before.op == outcome.op) {
            return;
        }
        let times = before.map_or(0, |before| before.times);
        let hours = 2_i64.saturating_pow(times).min(PUT_OFF_HOURS);
        let put_off = PutOff {
            times: times.saturating_add(1),
            until: priory_runtime::clock::wall() + jiff::SignedDuration::from_hours(hours),
            op: outcome.op.clone(),
        };
        store.put_off.insert(outcome.to.clone(), put_off);
    })
}

/// `priory upgrade retry`: forgets that `version` was refused or put off.
pub fn retry(version: &str) -> Result<(), String> {
    let known = Store::update(&priory_runtime::runtime::home(), |store| {
        store.noted.retain(|line| !line.contains(version));
        let refused = store.refused.remove(version).is_some();
        store.put_off.remove(version).is_some() || refused
    })?;
    if !known {
        return Err(format!("{version} is neither refused nor put off"));
    }
    println!("the daemon tries {version} again");
    Ok(())
}

impl Store {
    /// Whether `channel` takes `version` over the running one, and no upgrade to it failed.
    fn accepts(&self, channel: Channel, version: &str) -> bool {
        newer(channel, CURRENT, version) && !self.refused.contains_key(version)
    }
}

/// Whether `channel` takes `to` over `from`. Both are plain `X.Y.Z`: a pre-release never parses.
fn newer(channel: Channel, from: &str, to: &str) -> bool {
    let (Some(from), Some(to)) = (parts(from), parts(to)) else {
        return false;
    };
    let same = match channel {
        Channel::Patch => from[..2] == to[..2],
        Channel::Minor => from[0] == to[0],
    };
    same && to > from
}

fn parts(version: &str) -> Option<[u64; 3]> {
    let parts: Vec<u64> = version
        .split('.')
        .map(|part| {
            let digits = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
            part.parse().ok().filter(|_| digits)
        })
        .collect::<Option<_>>()?;
    parts.try_into().ok()
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

/// The newest release `channel` takes, from GitHub's list.
fn newest(releases: &[u8], channel: Channel, store: &Store) -> Result<Option<String>, String> {
    let releases: Vec<Release> = serde_json::from_slice(releases)
        .map_err(|error| format!("GitHub's releases do not parse: {error}"))?;
    Ok(releases
        .iter()
        .filter(|release| !release.draft && !release.prerelease)
        .filter_map(|release| release.tag_name.strip_prefix('v'))
        .filter(|version| store.accepts(channel, version))
        .max_by_key(|version| parts(version))
        .map(str::to_owned))
}

/// How the error of a release that fails its checks starts.
const UNVERIFIED: &str = "priory refuses a release it cannot verify";

/// How the error of a running binary that no release holds starts.
const NOT_A_RELEASE: &str = "priory cannot upgrade itself here: its binary is not a release";

/// Looks for a release, downloads it and checks it. `None` without one newer than `staged`.
fn find(
    home: &Path,
    channel: Channel,
    store: &Store,
    staged: Option<Staged>,
) -> Result<Option<Staged>, String> {
    if target().is_none() {
        return Ok(None);
    }
    journal::private(home)?;
    let releases = get(
        home,
        Origin::Look,
        &format!("{}/releases?per_page=100", api()),
    )?;
    let Some(version) = newest(&releases, channel, store)? else {
        return Ok(None);
    };
    if staged.is_some_and(|staged| staged.version == version) {
        return Ok(None);
    }
    fetch(home, version, Origin::Look).map(Some)
}

fn api() -> String {
    format!("https://api.github.com/repos/{REPOSITORY}")
}

/// Downloads a small answer of GitHub's.
fn get(home: &Path, origin: Origin, url: &str) -> Result<Vec<u8>, String> {
    let answer = origin.file(home, "answer");
    download(url, &answer, ANSWER_MAX)?;
    fs::read(&answer).map_err(|error| error.to_string())
}

/// Downloads the release `version` for this machine, checks it and the running binary, and stages it.
fn fetch(home: &Path, version: String, origin: Origin) -> Result<Staged, String> {
    let target = target().ok_or("no Linux release is built for this machine")?;
    let get = |url: &str| get(home, origin, url);
    let name = format!("priory-{target}");
    let asset = format!("https://github.com/{REPOSITORY}/releases/download/v{version}/{name}");
    let binary = origin.file(home, "download");
    download(&asset, &binary, BINARY_MAX)?;
    let sha256 = swap::digest(&binary)?;
    let refused = |reason: &str| format!("{UNVERIFIED}, v{version}: {reason}");
    let sum = get(&format!("{asset}.sha256"))?;
    if String::from_utf8_lossy(&sum).split_whitespace().next() != Some(&sha256) {
        return Err(refused("its checksum differs from its .sha256"));
    }
    let attested = get(&format!("{}/attestations/sha256:{sha256}", api()))?;
    swap::genuine(&attested, &version, &name, &sha256).map_err(|error| refused(&error))?;
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let running = swap::digest(&exe)?;
    let not_a_release = |error: &str| format!("{NOT_A_RELEASE}: {error}");
    let own = get(&format!("{}/attestations/sha256:{running}", api())).map_err(|error| {
        // GitHub's answer for a file it never attested.
        match error.contains("error: 404") {
            true => not_a_release("GitHub holds no attestation of it"),
            false => error,
        }
    })?;
    swap::genuine(&own, CURRENT, &name, &running).map_err(|error| not_a_release(&error))?;
    journal::replace(&own_attestations(home), &own)?;
    journal::replace(&attestations(home), &attested)?;
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))
        .and_then(|()| fs::rename(&binary, staged_binary(home)))
        .map_err(|error| format!("{}: {error}", binary.display()))?;
    Ok(Staged {
        version,
        sha256,
        since: priory_runtime::clock::wall(),
        origin,
    })
}

/// Downloads `url` to `path` with curl, over HTTPS alone, refusing more than `most` bytes.
fn download(url: &str, path: &Path, most: u64) -> Result<(), String> {
    let output = Command::new("curl")
        .args([
            "--disable",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
        ])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args([
            "--connect-timeout",
            "10",
            "--max-time",
            "600",
            "--max-filesize",
        ])
        .arg(most.to_string())
        .args(["--user-agent", "priory", "--output"])
        .arg(path)
        .arg(url)
        .output()
        .map_err(|error| format!("curl: {error}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(format!("cannot download {url}: {}", error.trim()));
    }
    let size = fs::metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    match size.len() <= most {
        true => Ok(()),
        false => Err(format!("{url} is over {most} bytes")),
    }
}

/// Where this daemon's binary and databases are.
#[derive(Debug, Clone)]
struct Host {
    exe: PathBuf,
    state: PathBuf,
    bus: PathBuf,
}

/// Where this daemon runs from, or why it cannot replace itself.
fn host(units: &[String; 2]) -> Result<Host, String> {
    if target().is_none() {
        return Err("no Linux release is built for this machine".to_owned());
    }
    if cfg!(feature = "model") {
        return Err("it is built with the model feature, which releases leave out".to_owned());
    }
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    for unit in units {
        let start = journal::property(unit, "ExecStart")?;
        let path = start
            .split_once("path=")
            .and_then(|(_, rest)| rest.split_once(" ;"))
            .map(|(path, _)| PathBuf::from(path))
            .ok_or_else(|| format!("the user unit {unit} is not installed"))?;
        if path != exe {
            return Err(format!(
                "the unit {unit} runs {}, but this daemon is {}",
                path.display(),
                exe.display()
            ));
        }
    }
    let pid = journal::property(&units[0], "MainPID")?;
    if pid != std::process::id().to_string() {
        return Err(format!("this daemon is not the one {} runs", units[0]));
    }
    // Such a daemon stays down after its first failure, and no helper can tell why.
    let restart = journal::property(&units[0], "Restart")?;
    if !matches!(&*restart, "always" | "on-failure") {
        return Err(format!(
            "the unit {} needs Restart=on-failure, and has Restart={restart}",
            units[0]
        ));
    }
    let probe = journal::beside(&exe, "probe");
    fs::write(&probe, "")
        .and_then(|()| fs::remove_file(&probe))
        .map_err(|error| format!("{} is not writable: {error}", probe.display()))?;
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            // A rollback renames over it, which must not replace a link.
            .and_then(|path| path.canonicalize().ok())
            .ok_or_else(|| format!("{name} does not name a file by its absolute path"))
    };
    Ok(Host {
        exe,
        state: absolute("PRIORY_DB")?,
        bus: absolute("HERDR_BUS_DB")?,
    })
}

/// What an upgrade must wait for, if anything: a pause, a compaction, a cloud session that starts,
/// or with `none_live` any live run. A run between or inside tool calls is no reason: its calls and
/// hooks wait for the restart. A cloud run whose session started outlives the daemon.
pub(crate) fn busy(db: &Connection, none_live: bool) -> rusqlite::Result<Option<String>> {
    let count = |query: &str| db.query_row(query, [], |row| row.get::<_, i64>(0));
    if crate::state::is_paused(db)? {
        return Ok(Some("priory is paused".to_owned()));
    }
    if count("SELECT count(*) FROM idle_compactions WHERE ended IS NULL")? > 0 {
        return Ok(Some("a shared session is compacted".to_owned()));
    }
    // A stop while a thread makes a worktree makes it again: the release waits for it.
    let making: Option<i64> = db
        .query_row(
            &format!(
                "SELECT task FROM starts WHERE {} ORDER BY task LIMIT 1",
                state::LIVE_START
            ),
            [],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(task) = making {
        return Ok(Some(format!("task {task} makes its worktree")));
    }
    let mut statement = db.prepare(
        "SELECT id, harness IS 'claude-cloud', thread IS NOT NULL FROM runs
         WHERE ended IS NULL ORDER BY id",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let run: i64 = row.get(0)?;
        if none_live {
            return Ok(Some(format!("run {run} is live and the release migrates")));
        }
        if row.get(1)? && !row.get::<_, bool>(2)? {
            return Ok(Some(format!("run {run} starts its cloud session")));
        }
    }
    Ok(None)
}

/// Runs the staged binary on copies of the databases, so a migration that fails, or a factory the
/// release refuses, shows before anything stops.
fn rehearse(home: &Path, staged: &Staged, host: &Host, factory: &Path) -> Result<Rehearsal, Fault> {
    let dir = journal::dir(home).join("rehearsal");
    let ran = match rehearse_in(&dir, &staged_binary(home), staged, host, factory) {
        Err(Fault::Release(reason)) if swap::short(home) => Err(Fault::Machine(format!(
            "{reason} (the disk is almost full)"
        ))),
        ran => ran,
    };
    let _ = fs::remove_dir_all(&dir);
    ran
}

fn rehearse_in(
    dir: &Path,
    binary: &Path,
    staged: &Staged,
    host: &Host,
    factory: &Path,
) -> Result<Rehearsal, Fault> {
    let machine = Fault::Machine;
    let _ = fs::remove_dir_all(dir);
    fs::create_dir_all(dir).map_err(|error| machine(format!("{}: {error}", dir.display())))?;
    if swap::digest(binary).map_err(machine)? != staged.sha256 {
        let _ = fs::remove_file(staged_file_of(dir));
        return Err(machine(
            "the staged binary changed after its check".to_owned(),
        ));
    }
    let (state, bus) = (dir.join("state.db"), dir.join("bus.db"));
    swap::backup(&host.state, &state).map_err(machine)?;
    swap::backup(&host.bus, &bus).map_err(machine)?;
    swap::version_is(binary, &staged.version)?;
    swap::check(&host.exe, binary, factory)?;
    let probe = |exe: &Path| {
        swap::run(
            Command::new(exe)
                .args(["upgrade", "probe"])
                .arg(factory)
                .env("PRIORY_HOME", dir)
                .env("PRIORY_DB", &state)
                .env("HERDR_BUS_DB", &bus)
                .env_remove("PRIORY_SESSION"),
        )
        .map(drop)
        .map_err(|fault| fault.because("it cannot open a copy of the databases"))
    };
    probe(&host.exe).map_err(|fault| match fault {
        Fault::Release(error) | Fault::Machine(error) => {
            machine(format!("the running version: {error}"))
        }
    })?;
    let before = (
        schema(&state).map_err(machine)?,
        schema(&bus).map_err(machine)?,
    );
    probe(binary)?;
    let after = (
        schema(&state).map_err(machine)?,
        schema(&bus).map_err(machine)?,
    );
    Ok(Rehearsal {
        schema_from: before.0.0,
        schema_to: after.0.0,
        migrates_state: before.0 != after.0
            && !additive(
                state::VERSION,
                before.0.0,
                after.0.0,
                floor(&state).map_err(machine)?,
            ),
        migrates_bus: before.1 != after.1,
    })
}

/// `staged.json` beside the rehearsal's folder.
fn staged_file_of(rehearsal: &Path) -> PathBuf {
    rehearsal.with_file_name("staged.json")
}

/// The oldest schema whose binaries may open the state `path`, or 0.
fn floor(path: &Path) -> Result<i64, String> {
    swap::read_only(path)?
        .pragma_query_value(None, "application_id", |row| row.get(0))
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// A database's version, and its floor with every table, index and trigger it holds.
fn schema(path: &Path) -> Result<(i64, Vec<String>), String> {
    let db = swap::read_only(path)?;
    let read = || -> rusqlite::Result<_> {
        let version = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let floor: i64 = db.pragma_query_value(None, "application_id", |row| row.get(0))?;
        let mut statement =
            db.prepare("SELECT coalesce(sql, name) FROM sqlite_schema ORDER BY type, name")?;
        let mut objects: Vec<String> = statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        // Older binaries read a new floor as a change of schema, so it migrates too.
        objects.push(format!("application_id {floor}"));
        Ok((version, objects))
    };
    read().map_err(|error| format!("{}: {error}", path.display()))
}

fn plan(
    home: &Path,
    staged: &Staged,
    rehearsal: Rehearsal,
    host: Host,
    units: [String; 2],
    factory: &Factory,
) -> Result<Journal, String> {
    let bound = factory.serve().map(|serve| serve.listen);
    let factory = factory
        .dir
        .canonicalize()
        .map_err(|error| format!("{}: {error}", factory.dir.display()))?;
    let op = format!(
        "{}-{}",
        priory_runtime::clock::wall().as_second(),
        std::process::id()
    );
    let backup = |path: &Path| journal::beside(path, &format!("upgrade-{CURRENT}-{op}"));
    // A file a person kept under the plain name stays theirs.
    let plain = journal::beside(&host.exe, CURRENT);
    let kept = match plain.exists() {
        true => backup(&host.exe),
        false => plain,
    };
    Ok(Journal {
        phase: Phase::Stopping,
        from: CURRENT.to_owned(),
        to: staged.version.clone(),
        schema_from: rehearsal.schema_from,
        schema_to: rehearsal.schema_to,
        migrates_state: rehearsal.migrates_state,
        migrates_bus: rehearsal.migrates_bus,
        opened: false,
        staged: staged_binary(home),
        sha256: staged.sha256.clone(),
        asset: format!("priory-{}", target().unwrap_or_default()),
        attestations: attestations(home),
        own: own_attestations(home),
        kept,
        factory,
        state_backup: backup(&host.state),
        bus_backup: backup(&host.bus),
        exe: host.exe,
        state: host.state,
        bus: host.bus,
        units,
        answers_within: ANSWERS_WITHIN,
        watch: WATCH,
        // `claim` sets it once the helper is in place.
        ready_by: None,
        bound,
        intake_stable: false,
        reason: None,
        refuse: false,
        running: None,
        unverified: staged.origin == Origin::Build,
        op,
    })
}

/// Refuses an upgrade whose copies could fill a disk, each measured for what goes there.
fn room_for(home: &Path, host: &Host, staged: &Path) -> Result<(), String> {
    let size = |path: &Path| {
        let mut wal = path.as_os_str().to_owned();
        wal.push("-wal");
        let files = [path.to_owned(), PathBuf::from(wal)];
        let sizes = files.map(|file| fs::metadata(file).map_or(0, |file| file.len()));
        sizes.iter().sum::<u64>()
    };
    let (state, bus) = (size(&host.state), size(&host.bus));
    let mut needs: BTreeMap<u64, (&Path, u64)> = BTreeMap::new();
    for (place, bytes) in [
        // The rehearsal's copies and the helper.
        (home, state + bus + size(&host.exe)),
        (&host.state, state),
        (&host.bus, bus),
        (&host.exe, size(staged)),
    ] {
        let folder = swap::folder(place);
        let found =
            fs::metadata(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        needs.entry(found.dev()).or_insert((folder, 0)).1 += 2 * bytes;
    }
    for (folder, needed) in needs.into_values() {
        let free = room::free(folder)?;
        if free < needed {
            let folder = folder.display();
            return Err(format!(
                "{free} bytes are free on the disk of {folder} and it needs {needed}"
            ));
        }
    }
    Ok(())
}

/// Appends the trace record and the desk line of `outcome`, unless an earlier try did.
fn record(db: &mut Connection, trace: &Trace, home: &Path, outcome: &Outcome) -> Result<(), Error> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let recorded = tx
        .query_row(
            "SELECT 1 FROM trace WHERE json_extract(event, '$.data.op') = ?1",
            [&outcome.op],
            |_| Ok(()),
        )
        .optional()?;
    if recorded.is_none() {
        let mut data = serde_json::to_value(outcome)?;
        if let Some(fields) = data.as_object_mut() {
            fields.remove("kind");
        }
        append(&tx, trace, &outcome.kind, data)?;
        let line = outcome.line();
        match &*outcome.kind {
            // The same reason comes back with each try, and shows once.
            PUT_OFF => note_once(&tx, home, &line, &line)?,
            _ => post::report(&tx, "upgrade", &line)?,
        }
    }
    tx.commit()?;
    Ok(())
}

fn append(
    tx: &rusqlite::Transaction,
    trace: &Trace,
    kind: &str,
    mut data: serde_json::Value,
) -> rusqlite::Result<()> {
    data["factory"] = json!(trace.factory.name);
    data["factory_revision"] = json!(trace.revision);
    data["machine"] = json!(trace.machine);
    if let Some(fields) = data.as_object_mut() {
        fields.retain(|_, value| !value.is_null());
    }
    trace::record(tx, trace, kind, data)
}

/// Records that the daemon refused an upgrade, and says so on the desk, once per `line`.
fn note(
    db: &mut Connection,
    trace: &Trace,
    home: &Path,
    line: &str,
    mut data: serde_json::Value,
) -> Result<(), Error> {
    if noted(&Store::read(home)?, line) {
        return Ok(());
    }
    data["from"] = json!(CURRENT);
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    append(&tx, trace, REFUSED, data)?;
    note_once(&tx, home, line, line)?;
    tx.commit()?;
    Ok(())
}

fn noted(store: &Store, key: &str) -> bool {
    store.noted.iter().any(|noted| noted == key)
}

/// Says `line` on the desk unless `key` already did.
fn note_once(db: &Connection, home: &Path, key: &str, line: &str) -> Result<(), Error> {
    if noted(&Store::read(home)?, key) {
        return Ok(());
    }
    post::report(db, "upgrade", line)?;
    Store::update(home, |store| {
        store.noted.push(key.to_owned());
        if store.noted.len() > NOTED {
            store.noted.remove(0);
        }
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ended_tasks_kept_start_row_holds_no_upgrade() {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'k', 'w', 's', 'dropped', 't', 's');
             INSERT INTO starts (task, agent, repo, folder) VALUES (1, 'a', 'o/n', '1');",
        )
        .unwrap();

        assert_eq!(busy(&db, false).unwrap(), None);
    }

    #[test]
    fn a_new_floor_alone_changes_the_schema() {
        let dir = std::env::temp_dir().join(format!("priory-floor-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.db");
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE t (a); PRAGMA user_version = 3;")
            .unwrap();
        let before = schema(&path).unwrap();
        rusqlite::Connection::open(&path)
            .unwrap()
            .pragma_update(None, "application_id", 2)
            .unwrap();

        assert_ne!(schema(&path).unwrap(), before);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_channel_takes_only_its_own_newer_releases() {
        use Channel::{Minor, Patch};
        for (to, patch, minor) in [
            ("1.3.4", true, true),
            ("1.3.10", true, true),
            ("1.4.0", false, true),
            ("2.0.0", false, false),
            ("1.3.3", false, false),
            ("1.3.2", false, false),
            ("1.4.0-rc1", false, false),
            ("1.4", false, false),
            ("1.+3.9", false, false),
            ("1.3.4.0", false, false),
        ] {
            assert_eq!(newer(Patch, "1.3.3", to), patch, "patch {to}");
            assert_eq!(newer(Minor, "1.3.3", to), minor, "minor {to}");
        }
    }

    #[test]
    fn the_newest_release_leaves_out_drafts_pre_releases_and_refused_versions() {
        let [major, minor, patch] = parts(CURRENT).unwrap();
        let version = |more: u64| format!("{major}.{minor}.{}", patch + more);
        let release = |more: u64, draft: bool, prerelease: bool| {
            json!({
                "tag_name": format!("v{}", version(more)), "draft": draft, "prerelease": prerelease,
            })
        };
        let list = json!([
            release(1, false, false),
            release(2, false, false),
            release(3, false, false),
            release(4, true, false),
            release(5, false, true),
            { "tag_name": "nightly", "draft": false, "prerelease": false },
        ])
        .to_string();
        let mut store = Store::default();
        let newest = |store: &Store| newest(list.as_bytes(), Channel::Patch, store).unwrap();
        assert_eq!(newest(&store), Some(version(3)));
        store.refused.insert(version(3), "it failed".to_owned());
        assert_eq!(newest(&store), Some(version(2)));
    }

    #[test]
    fn any_release_list_parses_or_is_refused() {
        proptest::proptest!(|(text in ".{0,200}")| {
            let _ = newest(text.as_bytes(), Channel::Minor, &Store::default());
        });
    }

    #[test]
    fn a_release_is_additive_only_from_a_floor_the_running_binary_reaches() {
        for (own, from, to, floor, expected) in [
            (124, 124, 125, 124, true),
            (124, 124, 126, 123, true),
            (124, 124, 125, 125, false),
            (124, 124, 125, 0, false),
            (124, 124, 124, 124, false),
            // After a rollback the file is newer than the binary.
            (124, 125, 126, 125, false),
            (124, 125, 126, 124, true),
        ] {
            let found = additive(own, from, to, floor);
            assert_eq!(found, expected, "{own} {from} {to} {floor}");
        }
    }

    #[test]
    fn a_live_run_or_a_grant_is_quiet_unless_the_release_migrates() {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'k', 'w', 's', 'running', 't', 's');
             INSERT INTO runs (id, task, step, tmux, session) VALUES (7, 1, 's', 'm', 'n');
             INSERT INTO grants (bytes, pid, started, command, state) VALUES (1, 1, 1, 'x', 'held');",
        )
        .unwrap();

        assert_eq!(busy(&db, false).unwrap(), None);
        assert_eq!(
            busy(&db, true).unwrap().as_deref(),
            Some("run 7 is live and the release migrates")
        );
        db.execute("INSERT INTO pause (id, since) VALUES (1, 'now')", [])
            .unwrap();
        assert_eq!(
            busy(&db, false).unwrap().as_deref(),
            Some("priory is paused")
        );
    }

    #[test]
    fn a_worktree_a_thread_makes_holds_the_upgrade() {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'k', 'w', 's', 'queued', 't', 's');
             INSERT INTO starts (task, agent, repo, folder) VALUES (1, 'a', 'o/n', '1');",
        )
        .unwrap();

        assert_eq!(
            busy(&db, false).unwrap().as_deref(),
            Some("task 1 makes its worktree")
        );
        db.execute("DELETE FROM starts", []).unwrap();
        assert_eq!(busy(&db, false).unwrap(), None);
    }

    #[test]
    fn a_cloud_run_is_quiet_once_its_session_started_and_never_for_a_migration() {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'k', 'w', 's', 'running', 't', 's');
             INSERT INTO runs (id, task, step, tmux, session, harness)
               VALUES (7, 1, 's', 'm', 'n', 'claude-cloud');",
        )
        .unwrap();
        assert_eq!(
            busy(&db, false).unwrap().as_deref(),
            Some("run 7 starts its cloud session")
        );
        db.execute("UPDATE runs SET thread = 'session_1'", [])
            .unwrap();
        assert_eq!(busy(&db, false).unwrap(), None);
        assert_eq!(
            busy(&db, true).unwrap().as_deref(),
            Some("run 7 is live and the release migrates")
        );
    }
}
