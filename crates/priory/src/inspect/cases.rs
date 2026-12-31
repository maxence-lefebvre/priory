//! `priory cases mine` and `priory cases seal`: cases from a repository's past commits, and the
//! sealed slice of them.

use crate::{exit, usage};
use priory_factory::case::{self, Case, Mined, MinedTests, Reference};
use priory_runtime::mine::{self, Miner, seal};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

const LOG: &str = "mined.jsonl";

/// Each flag's values, by the flag's name.
type Flags = BTreeMap<String, Vec<String>>;

/// The flags of a `cases` command, each by its name, and its other words.
fn flags(args: Vec<String>, repeats: &[&str]) -> Option<(Flags, Vec<String>)> {
    let (mut flags, mut words) = (Flags::new(), Vec::new());
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if !arg.starts_with("--") {
            words.push(arg);
            continue;
        }
        let values = flags.entry(arg.clone()).or_default();
        if !values.is_empty() && !repeats.contains(&arg.as_str()) {
            return None;
        }
        values.push(args.next()?);
    }
    Some((flags, words))
}

pub(crate) fn cases(args: Vec<String>) -> ExitCode {
    let Some((verb, args)) = args.split_first() else {
        return usage();
    };
    let Some((flags, words)) = flags(args.to_vec(), &["--commit"]) else {
        return usage();
    };
    match verb.as_str() {
        "mine" => mine_cases(flags, words),
        "seal" => seal_cases(flags, words),
        _ => usage(),
    }
}

/// The log's lines, by commit.
fn mined(state: &Path) -> Result<BTreeMap<String, Value>, String> {
    let text = match fs::read_to_string(state.join(LOG)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("{}: {error}", state.join(LOG).display())),
    };
    Ok(text
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|line| Some((line["commit"].as_str()?.to_owned(), line)))
        .collect())
}

/// The summary line groups: tried, valid by kind, invalid by reason.
fn summary(log: &BTreeMap<String, Value>) -> String {
    let mut valid = BTreeMap::<String, u64>::new();
    let mut invalid = BTreeMap::<String, u64>::new();
    for line in log.values() {
        match line["kind"].as_str() {
            Some(kind) => *valid.entry(kind.to_owned()).or_default() += 1,
            None => {
                let why = line["why"].as_str().unwrap_or("unknown").to_owned();
                *invalid.entry(why).or_default() += 1
            }
        }
    }
    let list = |counts: &BTreeMap<String, u64>| {
        let mut counts: Vec<_> = counts.iter().collect();
        counts.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        counts
            .iter()
            .map(|(name, count)| format!("{name} {count}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let total = |counts: &BTreeMap<String, u64>| counts.values().sum::<u64>();
    format!(
        "tried {}\nvalid {}: {}\ninvalid {}: {}",
        log.len(),
        total(&valid),
        list(&valid),
        total(&invalid),
        list(&invalid)
    )
}

fn one(flags: &Flags, name: &str) -> Option<String> {
    flags.get(name).and_then(|values| values.first()).cloned()
}

/// Writes the final `line` of `commit` to the log, with its tries when it took more than one.
fn record(
    file: &mut fs::File,
    log: &mut BTreeMap<String, Value>,
    commit: String,
    mut line: Value,
    tries: u32,
) -> Result<(), String> {
    if tries > 1 {
        line["tries"] = json!(tries);
    }
    eprintln!("{line}");
    writeln!(file, "{line}").map_err(|error| error.to_string())?;
    log.insert(commit, line);
    Ok(())
}

/// The case folders in `folder`: those that hold a `case.toml`.
fn cases_in(folder: &Path) -> Result<u64, String> {
    match fs::read_dir(folder) {
        Ok(entries) => Ok(entries
            .filter_map(Result::ok)
            .filter(|entry| entry.path().join("case.toml").is_file())
            .count() as u64),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(format!("{}: {error}", folder.display())),
    }
}

/// The folder of the case mined from `commit`, under the bank or the sealed folder.
fn case_folder(under: &Path, commit: &str) -> PathBuf {
    under.join(&commit[..12.min(commit.len())])
}

/// The exit of a run that left a commit to try again, as `priory memory acquire` exits when its
/// wait gives up: run it again.
const AGAIN: u8 = 75;

fn mine_cases(flags: Flags, words: Vec<String>) -> ExitCode {
    let known = [
        "--out",
        "--state",
        "--work",
        "--target",
        "--commit",
        "--since",
        "--stop-at",
        "--minutes",
        "--tries",
        "--sealed",
        "--workflow",
        "--ends-at",
        "--repo",
    ];
    if flags.keys().any(|flag| !known.contains(&flag.as_str())) {
        return usage();
    }
    let (Some(out), Some(state)) = (
        one(&flags, "--out").map(PathBuf::from),
        one(&flags, "--state").map(PathBuf::from),
    ) else {
        return usage();
    };
    let repo = match &words[..] {
        [] => PathBuf::from("."),
        [repo] => PathBuf::from(repo),
        _ => return usage(),
    };
    let number = |name: &str, default: u64| match one(&flags, name) {
        Some(value) => value.parse::<u64>().ok().filter(|value| *value > 0),
        None => Some(default),
    };
    let (Some(stop_at), Some(minutes), Some(tries)) = (
        number("--stop-at", u64::MAX),
        number("--minutes", 9),
        number("--tries", 3).and_then(|tries| u32::try_from(tries).ok()),
    ) else {
        return usage();
    };
    let sealed = one(&flags, "--sealed").map(PathBuf::from);
    let began = std::time::Instant::now();
    let done = (|| {
        fs::create_dir_all(&out).map_err(|error| format!("{}: {error}", out.display()))?;
        let out = fs::canonicalize(&out).map_err(|error| error.to_string())?;
        let state = std::path::absolute(&state).map_err(|error| error.to_string())?;
        let path = |name: &str, default: &str| {
            one(&flags, name).map_or(state.join(default), |path| {
                std::path::absolute(path).unwrap_or_default()
            })
        };
        let repo =
            fs::canonicalize(&repo).map_err(|error| format!("{}: {error}", repo.display()))?;
        let miner = Miner {
            repo,
            work: path("--work", "work"),
            target: path("--target", "target"),
            state: state.clone(),
            began,
            limit: Duration::from_secs(minutes.saturating_mul(60)),
            tries,
            runs: 3,
            stop: mine::stop_on_signals()?,
            worked: Default::default(),
            held: Default::default(),
        };
        let commits = match flags.get("--commit") {
            Some(commits) => commits
                .iter()
                .map(|commit| miner.resolve(commit))
                .collect::<Result<_, _>>()?,
            None => miner.candidates(one(&flags, "--since").as_deref())?,
        };
        mine::state(&state, &out, &[&miner.work, &miner.target])?;
        miner.claim()?;
        let mut log = mined(&state)?;
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(state.join(LOG))
            .map_err(|error| error.to_string())?;
        let mut left = false;
        let mut faults = Vec::new();
        for commit in commits {
            let valid = cases_in(&out)? + sealed.as_deref().map_or(Ok(0), cases_in)?;
            if valid >= stop_at {
                break;
            }
            if log.contains_key(&commit)
                || sealed
                    .as_deref()
                    .is_some_and(|sealed| case_folder(sealed, &commit).join("case.toml").is_file())
            {
                continue;
            }
            let (line, tries) = match miner.mine(&commit)? {
                mine::Mined::Case { found, tries } => {
                    write_case(&out, &found, &flags)?;
                    (json!({ "commit": commit, "kind": found.kind }), tries)
                }
                mine::Mined::Not { why, tries } => (json!({ "commit": commit, "why": why }), tries),
                mine::Mined::Fault { why } => {
                    eprintln!("{}", json!({ "commit": commit, "again": why }));
                    faults.push((commit, why));
                    continue;
                }
                mine::Mined::Again { why, tries } => {
                    eprintln!(
                        "{}",
                        json!({ "commit": commit, "again": why, "tries": tries })
                    );
                    left = true;
                    if why == mine::CUT {
                        break;
                    }
                    continue;
                }
            };
            record(&mut file, &mut log, commit, line, tries)?;
        }
        // An outage fails every step: a fault counts as a try only when another step worked.
        if !faults.is_empty() && !miner.worked() {
            println!("{}", summary(&log));
            return Err(format!(
                "cargo or the machine failed every step of this run ({}), so no commit's try was \
                 counted: fix that, then run again",
                faults[0].1
            ));
        }
        for (commit, why) in faults {
            match miner.settle(&commit, &why)? {
                mine::Mined::Not { why, tries } => {
                    let line = json!({ "commit": commit, "why": why });
                    record(&mut file, &mut log, commit, line, tries)?;
                }
                _ => left = true,
            }
        }
        println!("{}", summary(&log));
        Ok(left)
    })();
    match done {
        Ok(true) => ExitCode::from(AGAIN),
        Ok(false) => ExitCode::SUCCESS,
        Err(error) => exit("cases mine", Err(error)),
    }
}

fn write_case(out: &Path, found: &mine::Found, flags: &Flags) -> Result<(), String> {
    let case = Case {
        workflow: one(flags, "--workflow").unwrap_or_else(|| "implement".to_owned()),
        key: format!("commit:{}", found.commit),
        repo: one(flags, "--repo"),
        start: found.parent.clone(),
        ends_at: one(flags, "--ends-at").unwrap_or_else(|| "open-pr".to_owned()),
        partial: true,
        gaps: vec!["mined from a commit: no request, no spent and no gh answers".to_owned()],
        request: None,
        reference: Reference {
            path: vec![],
            labels: vec![],
        },
        spent: vec![],
        mined: Some(Mined {
            commit: found.commit.clone(),
            kind: found.kind.to_owned(),
            tests: found
                .targets
                .iter()
                .map(|target| MinedTests {
                    package: target.package.clone(),
                    target: target.flags.clone(),
                    names: target.names.clone(),
                })
                .collect(),
        }),
    };
    let folder = case_folder(out, &found.commit);
    fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    for (name, text) in case::mined_files(&case, &found.patch)? {
        fs::write(folder.join(name), text).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn seal_cases(flags: Flags, words: Vec<String>) -> ExitCode {
    if flags
        .keys()
        .any(|flag| !["--sealed", "--salt", "--share"].contains(&flag.as_str()))
    {
        return usage();
    }
    let ([bank], Some(sealed), Some(salt)) =
        (&words[..], one(&flags, "--sealed"), one(&flags, "--salt"))
    else {
        return usage();
    };
    let share = match one(&flags, "--share").map(|share| share.parse::<f64>()) {
        None => 0.3,
        Some(Ok(share)) if (0.0..1.0).contains(&share) => share,
        Some(_) => return usage(),
    };
    let done = (|| {
        let bank = Path::new(bank);
        let sealed = seal::folder(Path::new(&sealed), bank)?;
        let salt = seal::salt(Path::new(&salt), &sealed, bank)?;
        let (mut moved, mut open, mut dropped) = (0, 0, 0);
        let mut entries: Vec<_> = fs::read_dir(bank)
            .map_err(|error| format!("{}: {error}", bank.display()))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        entries.sort();
        for folder in entries {
            if !folder.join("case.toml").is_file() {
                continue;
            }
            let case = priory_factory::case::load(&folder)?.case;
            if !seal::sealed(&salt, &case.key, share) {
                open += 1;
                continue;
            }
            let name = folder.file_name().unwrap_or_default();
            // A case mined again, as after a lost --state, is already sealed: drop its copy.
            let there = sealed.join(name);
            if there.join("case.toml").is_file()
                && priory_factory::case::load(&there)?.case.key == case.key
            {
                fs::remove_dir_all(&folder)
                    .map_err(|error| format!("{}: {error}", folder.display()))?;
                dropped += 1;
                continue;
            }
            fs::rename(&folder, there).map_err(|error| {
                match error.kind() == std::io::ErrorKind::CrossesDevices {
                    true => format!(
                        "{}: the sealed folder must be on the bank's file system",
                        folder.display()
                    ),
                    false => format!("{}: {error}", folder.display()),
                }
            })?;
            moved += 1;
        }
        let total = fs::read_dir(&sealed)
            .map_err(|error| error.to_string())?
            .filter(|entry| {
                entry
                    .as_ref()
                    .is_ok_and(|entry| entry.path().join("case.toml").exists())
            })
            .count();
        match dropped {
            0 => println!("sealed {moved} now, {total} in all; {open} open"),
            _ => println!(
                "sealed {moved} now, {total} in all; {open} open; dropped {dropped} already sealed"
            ),
        }
        Ok(())
    })();
    exit("cases seal", done)
}
