//! `priory journal`: a task's journal, its import, export and prune.

use crate::{exit, load, reply, usage};
use priory_core::{listing, state};
use priory_factory::factory;
use priory_intake::intake;
use priory_runtime::runtime;
use serde_json::{Value, json};
use std::path::Path;
use std::process::ExitCode;

/// `priory journal append|read|put|get`: a run's pane, where `PRIORY_SESSION` is set, reaches its
/// task's trigger's journal through the daemon, as the `journal_*` tools do. A person reads any
/// trigger's journal from the state file with `--trigger`, and writes it on the log.
pub(crate) fn journal(args: Vec<String>) -> ExitCode {
    let Some(verb) = args.first().map(String::as_str) else {
        return usage();
    };
    if verb == "import" {
        return journal_import(&args[1..]);
    }
    if verb == "prune" {
        return journal_prune(&args[1..]);
    }
    if verb == "export" {
        return journal_export(&args[1..]);
    }
    let (mut flags, mut positional, mut json) = (serde_json::Map::new(), Vec::new(), false);
    let mut rest = args[1..].iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--json" => json = true,
            flag @ ("--kind" | "--last" | "--since" | "--trigger" | "--from") => {
                match rest.next() {
                    Some(value) => {
                        flags.insert(flag[2..].to_owned(), Value::String(value.clone()));
                    }
                    None => return usage(),
                }
            }
            _ if !arg.starts_with("--") => positional.push(arg.clone()),
            _ => return usage(),
        }
    }
    let flag = |name: &str| flags.get(name).and_then(Value::as_str);
    let last = match flag("last").map(str::parse::<i64>) {
        Some(Ok(last)) => Some(last),
        Some(Err(_)) => return exit("journal read", Err("--last takes a number".to_owned())),
        None => None,
    };
    // A body that is not JSON is Markdown text.
    let body = |text: String| serde_json::from_str(&text).unwrap_or(Value::String(text));
    let stdin = || {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).map(|_| text)
    };
    let arguments = match (verb, &positional[..]) {
        ("append", [text]) if flag("kind").is_some() => {
            json!({ "kind": flag("kind"), "body": body(text.clone()) })
        }
        ("append", []) if flag("kind").is_some() => match stdin() {
            Ok(text) => json!({ "kind": flag("kind"), "body": body(text) }),
            Err(error) => return exit("journal append", Err(error.to_string())),
        },
        ("put", [name]) => match stdin() {
            Ok(text) => json!({ "name": name, "body": body(text) }),
            Err(error) => return exit("journal put", Err(error.to_string())),
        },
        ("read", []) => json!({
            "last": last, "since": flag("since"), "kind": flag("kind"), "trigger": flag("from"),
        }),
        ("get", []) => json!({ "trigger": flag("from") }),
        ("get", [name]) => json!({ "name": name, "trigger": flag("from") }),
        _ => return usage(),
    };
    // A run reads another trigger's journal through the daemon, which checks its `[journal] reads`.
    if flag("from").is_some() && (flag("trigger").is_some() || !matches!(verb, "read" | "get")) {
        return usage();
    }
    let verb_name = format!("journal {verb}");
    // `main` refuses `--trigger` in a run's pane, since only a person reaches any trigger's journal.
    let session = std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|id| !id.is_empty());
    let replied = match flag("trigger") {
        Some(trigger) if matches!(verb, "read" | "get") => state::read_only().and_then(|db| {
            let read = if verb == "read" {
                priory_core::journals::entries(&db, trigger, last, flag("since"), flag("kind"))
            } else {
                priory_core::journals::documents(&db, trigger, arguments["name"].as_str())
            };
            read.map_err(|error| error.to_string())?
                .map(|value| value.to_string())
        }),
        // A person writes as an import does: no task, their name, the trigger's keep and its checks.
        Some(trigger) => (|| {
            let factory = load(&factory::folder(None)).ok_or("the factory did not load")?;
            let person = std::env::var("USER").unwrap_or_else(|_| "person".to_owned());
            let db = state::read_only()?;
            let write = vec![(
                arguments[if verb == "append" { "kind" } else { "name" }]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                arguments["body"].clone(),
            )];
            let (entries, puts) = if verb == "append" {
                (write, Vec::new())
            } else {
                (Vec::new(), write)
            };
            priory_core::journals::import(&factory, &db, trigger, &person, &entries, &puts, true)?;
            Ok(if verb == "append" {
                format!("appended an entry to the journal of {trigger}")
            } else {
                format!("put document {} in the journal of {trigger}", puts[0].0)
            })
        })(),
        None => {
            let Some(session) = session else {
                return exit(
                    &verb_name,
                    Err("PRIORY_SESSION is unset: run it from a run's pane, or read a journal with --trigger NAME".to_owned()),
                );
            };
            let mut arguments = arguments.clone();
            if let Some(map) = arguments.as_object_mut() {
                map.retain(|_, value| !value.is_null());
            }
            let line = json!({ "tool": format!("journal_{verb}"), "session": session, "arguments": arguments });
            runtime::call_for_run(&runtime::home(), &line.to_string(), runtime::REPLY).and_then(
                |reply| {
                    serde_json::from_str::<Result<String, String>>(&reply)
                        .map_err(|error| format!("unreadable reply {reply:?}: {error}"))?
                },
            )
        }
    };
    let text = match replied {
        Ok(text) => text,
        Err(error) => return exit(&verb_name, Err(error)),
    };
    if json || matches!(verb, "append" | "put") {
        println!("{text}");
        return ExitCode::SUCCESS;
    }
    let read: Value = serde_json::from_str(&text).unwrap_or_default();
    let field = listing::shown;
    if let Some(entries) = read["entries"].as_array() {
        for entry in entries {
            println!(
                "{}\t{}\t{}",
                field(&entry["written"]),
                field(&entry["kind"]),
                listing::visible(&entry["body"].to_string())
            );
        }
    } else if let Some(documents) = read["documents"].as_array() {
        for document in documents {
            println!(
                "{}\t{}\t{}",
                field(&document["name"]),
                document["bytes"],
                field(&document["written"])
            );
        }
    } else {
        let body = match &read["body"] {
            Value::String(body) => body.clone(),
            body => body.to_string(),
        };
        print!("{}", listing::lines(&body));
    }
    ExitCode::SUCCESS
}

/// `priory journal import [DIR] TRIGGER [--entries FILE [--kind KIND] [--skip N]]
/// [--document NAME FILE]... [--again]`: a person moves an automation's local files onto its trigger's journal.
fn journal_import(args: &[String]) -> ExitCode {
    let (mut positional, mut entries, mut kind, mut documents, mut again, mut skip) =
        (Vec::new(), None, None, Vec::new(), false, 0);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--again" => again = true,
            "--skip" => match rest.next().map(|n| n.parse::<usize>()) {
                Some(Ok(n)) => skip = n,
                _ => return usage(),
            },
            "--entries" => entries = rest.next(),
            "--kind" => kind = rest.next(),
            "--document" => match (rest.next(), rest.next()) {
                (Some(name), Some(file)) => documents.push((name.clone(), file)),
                _ => return usage(),
            },
            _ if !arg.starts_with("--") => positional.push(arg.as_str()),
            _ => return usage(),
        }
    }
    let (dir, trigger) = match positional[..] {
        [trigger] => (None, trigger),
        [dir, trigger] => (Some(dir), trigger),
        _ => return usage(),
    };
    if (kind.is_some() && entries.is_none()) || (entries.is_none() && documents.is_empty()) {
        return usage();
    }
    let read = |file: &String| {
        std::fs::read_to_string(file).map_err(|error| format!("read {file}: {error}"))
    };
    let imported = (|| {
        let mut lines = Vec::new();
        if let Some(file) = entries {
            for (n, line) in read(file)?.lines().enumerate() {
                if line.trim().is_empty() {
                    continue;
                }
                let line = serde_json::from_str::<Value>(line);
                match (kind, line) {
                    (Some(kind), Ok(object @ Value::Object(_))) => {
                        lines.push((kind.clone(), object))
                    }
                    (None, Ok(Value::Object(mut line))) => {
                        match (line.remove("kind"), line.remove("body")) {
                            (Some(Value::String(kind)), Some(body))
                                if !body.is_null() && line.is_empty() =>
                            {
                                lines.push((kind, body));
                            }
                            _ => {
                                return Err(format!(
                                    "{file}:{}: without --kind, a line holds {{\"kind\": KIND, \"body\": BODY}}, as `priory journal export` writes it",
                                    n + 1
                                ));
                            }
                        }
                    }
                    _ => return Err(format!("{file}:{}: a line holds one JSON object", n + 1)),
                }
            }
            // After an import the log cut short, the entries that reached it.
            lines.drain(..skip.min(lines.len()));
        }
        let mut bodies = Vec::new();
        for (name, file) in &documents {
            // A body that is not JSON is Markdown text, as `put` reads it.
            let text = read(file)?;
            bodies.push((
                name.clone(),
                serde_json::from_str(&text).unwrap_or(Value::String(text)),
            ));
        }
        let factory = load(&factory::folder(dir)).ok_or("the factory did not load")?;
        let person = std::env::var("USER").unwrap_or_else(|_| "person".to_owned());
        let db = state::read_only()?;
        priory_core::journals::import(&factory, &db, trigger, &person, &lines, &bodies, again)
    })();
    reply("journal import", imported)
}

/// `priory journal export TRIGGER --into FOLDER`: a person writes trigger `TRIGGER`'s entries to
/// `FOLDER/entries.jsonl` and each document to a file of `FOLDER/documents`, and prints the
/// `priory journal import` that reads them back.
fn journal_export(args: &[String]) -> ExitCode {
    let (trigger, into) = match args {
        [trigger, flag, into] if flag == "--into" && !trigger.starts_with("--") => {
            (trigger, Path::new(into))
        }
        _ => return usage(),
    };
    let exported = (|| {
        let db = state::read_only()?;
        let (entries, documents) =
            priory_core::journals::export(&db, trigger).map_err(|error| error.to_string())?;
        if entries.is_empty() && documents.is_empty() {
            return Err(format!(
                "the journal of {trigger} holds no entry and no document"
            ));
        }
        let write = |path: &Path, text: &str| {
            use std::io::Write as _;
            std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))
                .and_then(|()| std::fs::File::create_new(path))
                .and_then(|mut file| file.write_all(text.as_bytes()))
                .map_err(|error| format!("write {}: {error}", path.display()))
        };
        let quoted = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
        let mut import = format!("priory journal import {}", quoted(trigger));
        if !entries.is_empty() {
            let lines: String = entries
                .iter()
                .map(|(kind, body)| format!("{}\n", json!({ "kind": kind, "body": body })))
                .collect();
            let file = into.join("entries.jsonl");
            write(&file, &lines)?;
            import += &format!(" --entries {}", quoted(&file.to_string_lossy()));
        }
        // A document's name is agent text, so its file takes a number, never the name.
        for (n, (name, body)) in documents.iter().enumerate() {
            let file = into.join("documents").join((n + 1).to_string());
            // Markdown text goes as written, unless it would read back as other JSON.
            let text = match body {
                Value::String(text) if serde_json::from_str::<Value>(text).is_err() => text.clone(),
                body => body.to_string(),
            };
            write(&file, &text)?;
            import += &format!(
                " --document {} {}",
                quoted(name),
                quoted(&file.to_string_lossy())
            );
        }
        Ok(format!(
            "exported {} entries and {} documents of {trigger}. To import them into an empty journal:\n{import}",
            entries.len(),
            documents.len()
        ))
    })();
    reply("journal export", exported)
}

/// `priory journal prune [DIR] --trigger NAME`: a person applies trigger `NAME`'s `keep` on every
/// runner at once.
fn journal_prune(args: &[String]) -> ExitCode {
    let (dir, trigger) = match args {
        [flag, trigger] if flag == "--trigger" => (None, trigger),
        [dir, flag, trigger] if flag == "--trigger" => (Some(dir.as_str()), trigger),
        _ => return usage(),
    };
    let pruned = (|| {
        let factory = load(&factory::folder(dir)).ok_or("the factory did not load")?;
        let person = std::env::var("USER").unwrap_or_else(|_| "person".to_owned());
        let now = intake::now().map_err(|error| error.to_string())?;
        priory_core::journals::prune_now(&factory, trigger, &person, now)
    })();
    reply("journal prune", pruned)
}
