//! A person's `priory upgrade`: it stages a target, or the journal of a rollback, and the daemon's
//! helper does the rest, as in an automatic upgrade.

use super::{CURRENT, Origin, Staged, Store, fetch, parts, staged_binary, staged_file, write_json};
use crate::swap::{self, Fault};
use priory_runtime::runtime;
use priory_runtime::upgrade::{self as journal, Phase};
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

const LATER: &str =
    "the daemon installs it at its next quiet moment, and the desk says how it ended";

/// `priory upgrade PATH`: stages a person's own build, which no attestation proves.
pub fn stage_build(path: &Path) -> Result<(), String> {
    let said = swap::run(Command::new(path).arg("--version")).map_err(reason)?;
    let said = said.trim();
    let version = said
        .strip_prefix("priory ")
        .ok_or_else(|| format!("{} says {said}, which is no priory version", path.display()))?;
    let version = not_older(version)?;
    let home = runtime::home();
    prepare(&home)?;
    let copy = Origin::Build.file(&home, "download");
    journal::copy(path, &copy)?;
    fs::set_permissions(&copy, fs::Permissions::from_mode(0o755))
        .and_then(|()| fs::rename(&copy, staged_binary(&home)))
        .map_err(|error| format!("{}: {error}", copy.display()))?;
    let staged = Staged {
        sha256: swap::digest(&staged_binary(&home))?,
        version,
        since: priory_runtime::clock::wall(),
        origin: Origin::Build,
    };
    stage(&home, &staged)?;
    let version = staged.version;
    println!("staged priory {version}, a build no attestation proves: {LATER}");
    Ok(())
}

/// `priory upgrade --release VERSION`: downloads, verifies and stages a release of any channel.
pub fn stage_release(version: &str) -> Result<(), String> {
    let version = not_older(version.strip_prefix('v').unwrap_or(version))?;
    let home = runtime::home();
    prepare(&home)?;
    let staged = fetch(&home, version, Origin::Release)?;
    stage(&home, &staged)?;
    println!(
        "staged priory {}, a verified release: {LATER}",
        staged.version
    );
    Ok(())
}

/// Refuses a version that would take this one back: `--rollback` does that.
fn not_older(version: &str) -> Result<String, String> {
    let (Some(to), Some(from)) = (parts(version), parts(CURRENT)) else {
        return Err(format!("{version} is no release version, such as 1.2.3"));
    };
    if to < from {
        return Err(format!(
            "priory {version} is older than this priory, {CURRENT}: run priory upgrade --rollback"
        ));
    }
    Ok(version.to_owned())
}

/// Checks that a daemon can take the target, and drops what it had staged.
fn prepare(home: &Path) -> Result<(), String> {
    if journal::read(home)?.is_some() {
        return Err(journal::RUNS.to_owned());
    }
    journal::version(home).map_err(|error| {
        format!("no priory daemon answers, and the daemon installs the upgrade: {error}")
    })?;
    journal::private(home)?;
    match fs::remove_file(staged_file(home)) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.to_string()),
        _ => Ok(()),
    }
}

/// Hands `staged` to the daemon, which tries it at once even when it refused or put it off.
fn stage(home: &Path, staged: &Staged) -> Result<(), String> {
    Store::update(home, |store| {
        store.refused.remove(&staged.version);
        store.put_off.remove(&staged.version);
    })?;
    write_json(&staged_file(home), staged)
}

fn reason(fault: Fault) -> String {
    match fault {
        Fault::Release(reason) | Fault::Machine(reason) => reason,
    }
}

/// `priory upgrade --rollback`: puts back the binary the last upgrade to this version replaced,
/// and the backups of what it migrated. Without `yes` it only says what it would do.
pub fn roll_back(yes: bool) -> Result<(), String> {
    let home = runtime::home();
    if journal::read(&home)?.is_some() {
        return Err(journal::RUNS.to_owned());
    }
    let store = Store::read(&home)?;
    let found = store
        .kept
        .iter()
        .rev()
        .filter_map(|kept| kept.installed.clone());
    let Some(mut journal) = found.into_iter().find(|journal| journal.to == CURRENT) else {
        return Err(format!("priory keeps no upgrade to {CURRENT} to roll back"));
    };
    if !journal.kept.exists() {
        return Err(format!("{} is gone", journal.kept.display()));
    }
    let (from, to) = (&journal.from, &journal.to);
    let restored: Vec<&Path> = [
        (journal.migrates_state, &journal.state_backup),
        (journal.migrates_bus, &journal.bus_backup),
    ]
    .into_iter()
    .filter(|(migrated, _)| journal.opened && *migrated)
    .map(|(_, backup)| backup.as_path())
    .collect();
    let gone: Vec<String> = restored
        .iter()
        .filter(|backup| !backup.exists())
        .map(|backup| backup.display().to_string())
        .collect();
    if !gone.is_empty() {
        return Err(format!(
            "priory cannot roll back to {from}, so it restores nothing: {} is gone",
            gone.join(" and ")
        ));
    }
    println!(
        "this puts priory {from} back at {}, and refuses {to} from then on",
        journal.exe.display()
    );
    for backup in &restored {
        let backup = backup.display();
        println!("it restores {backup}, which loses every change since the upgrade to {to}");
    }
    if !yes {
        return Err("run priory upgrade --rollback --yes to roll back".to_owned());
    }
    let active =
        |unit: &String| journal::property(unit, "ActiveState").is_ok_and(|s| s == "active");
    journal.running = Some([active(&journal.units[0]), active(&journal.units[1])]);
    journal.phase = Phase::RollingBack;
    journal.reason = Some("a person rolled it back".to_owned());
    journal.refuse = true;
    // The old binary runs its own rollback, as it would have run the upgrade.
    let kept = journal.kept.clone();
    journal::claim(&home, &mut journal, &kept, None)?;
    if let Err(error) = journal::start(&home, &journal) {
        if journal::lock(&home, Duration::ZERO)?.is_some() {
            journal::remove(&home)?;
        }
        return Err(error);
    }
    let until = priory_runtime::clock::stopwatch()
        + Duration::from_secs(journal.answers_within + journal.watch + 60);
    while journal::read(&home)?.is_some() {
        if priory_runtime::clock::stopwatch() >= until {
            return Err("the rollback still runs: priory desk says how it ends".to_owned());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    println!("priory went back to {}", journal.from);
    Ok(())
}
