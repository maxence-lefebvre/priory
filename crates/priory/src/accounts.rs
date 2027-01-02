use jiff::Timestamp;
use jiff::tz::TimeZone;
use priory_core::plan_usage::accounts::{self, Account, MAIN};
use priory_core::plan_usage::{folders, skips};
use priory_factory::factory::{self, folder_path};
use priory_runtime::script::Env;
use priory_runtime::{room, runtime};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

/// How long `claude auth status` may take for one folder.
const TIMEOUT: Duration = Duration::from_secs(15);

/// `priory accounts [DIR] [--json]` lists each Claude account of this runner: its folder, whether
/// it is signed in, and its readings.
pub(crate) fn accounts(args: Vec<String>) -> ExitCode {
    if args.first().is_some_and(|arg| arg == "add") {
        return add(&args[1..]);
    }
    let (mut json, mut words) = (false, Vec::new());
    for arg in args {
        match arg.as_str() {
            "--json" if !json => json = true,
            _ if arg.starts_with("--") => return super::usage(),
            _ => words.push(arg),
        }
    }
    let dir = match &words[..] {
        [] => factory::folder(None),
        [dir] => PathBuf::from(dir),
        _ => return super::usage(),
    };
    let Some(factory) = super::load(&dir) else {
        return ExitCode::FAILURE;
    };
    let (home, now, zone) = (runtime::home(), Timestamp::now(), TimeZone::system());
    let (daemon, mut notices) = accounts::seen(&home);
    let all = accounts::resolve(&accounts::named(&factory), &daemon);
    notices.extend(all.iter().filter_map(accounts::same_notice));
    let main = folder_path(&daemon.main_folder());
    let others: Vec<&Account> = all
        .iter()
        .filter(|account| !account.main() && !account.main_folder)
        .collect();
    if let Some(other) = others.iter().find(|account| {
        account
            .dir
            .as_deref()
            .is_some_and(folders::runs_status_line)
    }) {
        notices.push(format!(
            "{} runs a status line too, so the snapshot file counts for {MAIN} only when it names {MAIN}'s folder in config_dir",
            other.name
        ));
    }
    let listed: Vec<Value> = all
        .iter()
        .map(|account| listed(account, &home, &main, now))
        .collect();
    if json {
        println!("{}", json!({ "accounts": listed, "notices": notices }));
        return ExitCode::SUCCESS;
    }
    let shown = |at: &str| {
        at.parse::<Timestamp>()
            .map(|at| at.to_zoned(zone.clone()).strftime("%a %H:%M").to_string())
            .unwrap_or_default()
    };
    println!("account\tfolder\tsigned in\treadings");
    for (account, entry) in all.iter().zip(&listed) {
        let signed = match (&entry["signed_in"], &entry["error"]) {
            (Value::Bool(true), _) => "yes".to_owned(),
            (Value::Bool(false), _) => "no".to_owned(),
            (_, error) => format!("unknown: {}", error.as_str().unwrap_or_default()),
        };
        let windows = entry["windows"].as_array().cloned().unwrap_or_default();
        let readings = match (&account.same_as, windows.as_slice()) {
            (Some(first), _) => format!("those of {first}"),
            (None, []) => "none".to_owned(),
            (None, windows) => windows
                .iter()
                .map(|window| {
                    format!(
                        "{} {}% at {}",
                        window["window"].as_str().unwrap_or_default(),
                        window["used"],
                        shown(window["at"].as_str().unwrap_or_default())
                    )
                })
                .collect::<Vec<_>>()
                .join(", "),
        };
        println!("{}\t{}\t{signed}\t{readings}", account.name, account.folder);
    }
    for (account, entry) in all.iter().zip(&listed) {
        if let Some(exposed) = entry["exposed"].as_str() {
            println!("{}: {exposed}", account.name);
        }
        if entry["onboarded"] == false {
            println!(
                "{}: {}",
                account.name,
                folders::first_start(&account.folder)
            );
        }
        for drift in entry["drift"].as_array().into_iter().flatten() {
            println!(
                "{} drifted: {}",
                account.name,
                drift.as_str().unwrap_or_default()
            );
        }
        for skip in entry["skips"].as_array().into_iter().flatten() {
            println!(
                "{} skips runs that name connector {} until {}: {}",
                account.name,
                skip["connector"].as_str().unwrap_or_default(),
                shown(skip["until"].as_str().unwrap_or_default()),
                skip["reason"].as_str().unwrap_or_default()
            );
        }
    }
    for notice in notices {
        println!("{notice}");
    }
    ExitCode::SUCCESS
}

/// `account` as `--json` lists it. `signed_in` is null, with `error`, when `claude auth status`
/// gave no answer or the folder is missing.
fn listed(account: &Account, home: &Path, main: &Path, now: Timestamp) -> Value {
    let signed_in = match &account.dir {
        Some(dir) if !dir.is_dir() => Err(format!("{} is missing", account.folder)),
        Some(dir) => {
            runtime::claude_signed_in(&Env::persons().set("CLAUDE_CONFIG_DIR", dir), TIMEOUT)
        }
        None => runtime::claude_signed_in(
            &Env::scrubbed(vec!["CLAUDE_CONFIG_DIR".to_owned()]),
            TIMEOUT,
        ),
    };
    let windows: Vec<Value> = accounts::windows(home, account, now)
        .into_iter()
        .map(|(window, reading, at)| {
            json!({
                "window": window.name(),
                "used": reading.used,
                "at": at.to_string(),
                "resets_at": reading.resets_at.map(|reset| reset.to_string()),
            })
        })
        .collect();
    let skips: Vec<Value> = skips::current(home, now)
        .into_iter()
        .filter(|skip| skip.account == account.name)
        .map(|skip| {
            json!({
                "connector": skip.connector,
                "reason": skip.reason,
                "until": skip.until().to_string(),
            })
        })
        .collect();
    let (drift, exposed) = match &account.dir {
        Some(dir) if !account.main() && !account.main_folder && dir.is_dir() => {
            (folders::drift(main, dir), folders::exposed(dir))
        }
        _ => (Vec::new(), None),
    };
    json!({
        "name": account.name,
        "folder": account.folder,
        "account": account.id,
        "same_as": account.same_as,
        "signed_in": signed_in.as_ref().ok(),
        "error": signed_in.err(),
        "windows": windows,
        "drift": drift,
        "exposed": exposed,
        "onboarded": account.onboarded,
        "connectors": account.connectors,
        "skips": skips,
    })
}

/// `priory accounts add NAME FOLDER [DIR]` sets up `FOLDER` as the config folder of the account
/// `NAME`, and adds it to this machine's runner file. It signs in to nothing.
fn add(args: &[String]) -> ExitCode {
    let (name, folder, dir) = match args {
        [name, folder] => (name, folder, factory::folder(None)),
        [name, folder, dir] => (name, folder, PathBuf::from(dir)),
        _ => return super::usage(),
    };
    if name.starts_with("--") || folder.starts_with("--") {
        return super::usage();
    }
    let Some(factory) = super::load(&dir) else {
        return ExitCode::FAILURE;
    };
    super::reply("accounts add", added(&factory, name, folder))
}

fn added(factory: &factory::Factory, name: &str, folder: &str) -> Result<String, String> {
    let host = room::hostname().ok_or("cannot read this machine's hostname")?;
    let runner = factory.runners.get(&host).ok_or_else(|| {
        format!(
            "this machine has no runner file: create runners/{host}.toml with its platform first"
        )
    })?;
    let file = &factory.dir.join(&runner.file);
    if file.extension().and_then(|ext| ext.to_str()) != Some("toml") {
        return Err(format!(
            "{}: add the entry by hand, since priory accounts add writes TOML only",
            file.display()
        ));
    }
    let folder = match folder.starts_with("~/") || folder.starts_with('/') {
        true => folder.to_owned(),
        false => std::env::current_dir()
            .map_err(|error| format!("cannot read the current folder: {error}"))?
            .join(folder)
            .display()
            .to_string(),
    };
    let entry = factory::Account {
        name: name.to_owned(),
        dir: folder.clone(),
        ceiling: None,
        cloud_environment: None,
        connectors: Vec::new(),
    };
    let mut all = runner.value.accounts.clone();
    all.push(entry.clone());
    let problems = factory::account_problems(&all);
    if !problems.is_empty() {
        return Err(problems.join("; "));
    }
    let (daemon, _) = accounts::seen(&runtime::home());
    let main = folder_path(&daemon.main_folder());
    let path = folder_path(&folder);
    if path == main {
        return Err(format!(
            "{folder} is the main account's folder, which needs no entry"
        ));
    }
    let text = std::fs::read_to_string(file)
        .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    let text = factory::with_account(&text, &entry)
        .map_err(|error| format!("{}: {error}", file.display()))?;
    let made = folders::set_up(&main, &path)?;
    let temporary = file.with_extension("toml.adding");
    let written =
        std::fs::write(&temporary, &text).and_then(|()| std::fs::rename(&temporary, file));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temporary);
        made.undo();
        return Err(format!("cannot write {}: {error}", file.display()));
    }
    let linked = match made.linked.is_empty() {
        true => "nothing to link".to_owned(),
        false => format!("linked {}", made.linked.join(", ")),
    };
    let shown = match folder.strip_prefix("~/") {
        Some(rest) if super::quoted(rest) == rest => folder.clone(),
        _ => super::quoted(&path.display().to_string()),
    };
    Ok(format!(
        "{name}: {folder}, {linked} to {}\nadded {name} to {}\nsign it in with: CLAUDE_CONFIG_DIR={shown} claude auth login",
        main.display(),
        file.display()
    ))
}
