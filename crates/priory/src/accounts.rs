use jiff::Timestamp;
use jiff::tz::TimeZone;
use priory_core::plan_usage::accounts::{self, Account};
use priory_factory::factory;
use priory_runtime::runtime;
use priory_runtime::script::Env;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

/// How long `claude auth status` may take for one folder.
const TIMEOUT: Duration = Duration::from_secs(15);

/// `priory accounts [DIR] [--json]` lists each Claude account of this runner: its folder, whether
/// it is signed in, and its readings.
pub(crate) fn accounts(args: Vec<String>) -> ExitCode {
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
    let listed: Vec<Value> = all
        .iter()
        .map(|account| listed(account, &home, now))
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
    for notice in notices {
        println!("{notice}");
    }
    ExitCode::SUCCESS
}

/// `account` as `--json` lists it. `signed_in` is null, with `error`, when `claude auth status`
/// gave no answer or the folder is missing.
fn listed(account: &Account, home: &std::path::Path, now: Timestamp) -> Value {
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
    json!({
        "name": account.name,
        "folder": account.folder,
        "account": account.id,
        "same_as": account.same_as,
        "signed_in": signed_in.as_ref().ok(),
        "error": signed_in.err(),
        "windows": windows,
    })
}
