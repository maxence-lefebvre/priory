//! `priory sandbox proxy` and `priory sandbox relay`: the two ends of a jailed run's network. The
//! proxy runs on the host as the jail's parent; the relay runs inside the jail as its first process.

use priory_runtime::net::{Allow, proxy, relay};
use priory_runtime::runtime;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::os::unix::net::UnixListener;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::sync::{Arc, Mutex};

/// The most refused hosts a proxy sends: the daemon records 100 a run, then one that says more came.
const TOLD: usize = 101;

pub(crate) fn sandbox(args: Vec<OsString>) -> ExitCode {
    let mut args = args.into_iter();
    let (Some(verb), Some(socket)) = (args.next(), args.next()) else {
        return crate::usage();
    };
    let socket = PathBuf::from(socket);
    let mut hosts = Vec::new();
    let mut command = Vec::new();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--allow") if verb == "proxy" => match args.next() {
                Some(host) => hosts.push(host.to_string_lossy().into_owned()),
                None => return crate::usage(),
            },
            Some("--") => {
                command.extend(args.by_ref());
                break;
            }
            _ => return crate::usage(),
        }
    }
    if command.is_empty() {
        return crate::usage();
    }
    let started = match verb.to_str() {
        Some("proxy") => proxy_for(socket, &hosts, command),
        Some("relay") => relay_to(socket, command),
        _ => return crate::usage(),
    };
    match started {
        Ok(code) => code,
        Err(error) => {
            eprintln!("priory sandbox: {error}");
            ExitCode::from(70)
        }
    }
}

/// Serves the proxy on `socket` for `hosts`, runs `command`, and ends with it.
fn proxy_for(
    socket: PathBuf,
    hosts: &[String],
    command: Vec<OsString>,
) -> Result<ExitCode, String> {
    let allow = Allow::parse(hosts)?;
    let _ = std::fs::remove_file(&socket);
    let listener =
        UnixListener::bind(&socket).map_err(|error| format!("{}: {error}", socket.display()))?;
    let home = runtime::home();
    let session = std::env::var("PRIORY_SESSION").unwrap_or_default();
    let told = Mutex::new(BTreeSet::new());
    // Each host once per run, so a client that retries does not flood the daemon, and at most
    // `TOLD` hosts, past which the daemon records nothing more.
    let refused = move |refusal: proxy::Refusal| {
        let fresh = told
            .lock()
            .map(|mut told| told.len() < TOLD && told.insert((refusal.host.clone(), refusal.port)))
            .unwrap_or(false);
        if !fresh {
            return;
        }
        let mut line = serde_json::json!({ "sandbox_refused": refusal });
        line["sandbox_refused"]["session"] = session.clone().into();
        let _ = runtime::send(&home, &line.to_string());
    };
    let served = Arc::new(proxy::Proxy {
        allow,
        net: Arc::new(proxy::Internet),
        refused: Box::new(refused),
    });
    std::thread::spawn(move || proxy::serve(listener, served));
    let ended = run(command);
    let _ = std::fs::remove_file(&socket);
    ended
}

/// Relays the jail's loopback to the proxy on `socket`, runs `command` with the variables that
/// point at it, and ends with it.
fn relay_to(socket: PathBuf, command: Vec<OsString>) -> Result<ExitCode, String> {
    let listener = relay::bind().map_err(|error| format!("the jail's loopback: {error}"))?;
    let port = listener
        .local_addr()
        .map_err(|error| error.to_string())?
        .port();
    std::thread::spawn(move || relay::serve(listener, socket));
    let mut child = Command::new(&command[0]);
    child.args(&command[1..]).envs(relay::variables(port));
    ended(child.status())
}

fn run(command: Vec<OsString>) -> Result<ExitCode, String> {
    ended(Command::new(&command[0]).args(&command[1..]).status())
}

/// The exit code of a child, or 128 and its signal's number when a signal ended it, as a shell
/// gives.
fn ended(status: std::io::Result<std::process::ExitStatus>) -> Result<ExitCode, String> {
    let status = status.map_err(|error| error.to_string())?;
    let code = status
        .code()
        .or_else(|| status.signal().map(|signal| 128 + signal))
        .unwrap_or(1);
    Ok(ExitCode::from(u8::try_from(code).unwrap_or(1)))
}
