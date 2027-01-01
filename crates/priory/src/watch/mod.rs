//! The watch commands: wait, post, seen, snooze, ack, quiet, todo, search and one task's page.

pub(super) mod attach;
pub(super) mod lists;

use crate::answer::ask_id;
use crate::{exit, send, usage};
use priory_core::{
    ack, autopilot, embed, listing, post, runners, search, snooze, spend, state, todo,
};
use priory_factory::plural;
use priory_intake::intake;
use priory_runtime::runtime;
use serde_json::Value;
use std::process::ExitCode;
use std::time::Duration;

/// `priory seen [--person NAME] [--at TIME] [--task ID]` records a visit to the desk, or to one
/// task, now by default.
pub(crate) fn seen(args: Vec<String>) -> ExitCode {
    let (mut person, mut at, mut task) = (None, None, None);
    for pair in args.chunks(2) {
        match pair {
            [flag, value] if flag == "--person" && person.is_none() => person = Some(value),
            [flag, value] if flag == "--task" && task.is_none() => match value.parse() {
                Ok(id) => task = Some(id),
                Err(error) => return exit("seen", Err(format!("{value}: {error}"))),
            },
            [flag, value] if flag == "--at" && at.is_none() => match value.parse() {
                Ok(time) => at = Some(time),
                Err(error) => return exit("seen", Err(format!("{value}: {error}"))),
            },
            _ => return usage(),
        }
    }
    let at = at.unwrap_or_else(jiff::Timestamp::now);
    let visit = state::Visit {
        person: person.map_or(listing::ME, String::as_str).to_owned(),
        at,
        task,
        // A person typed it.
        active: true,
    };
    let done =
        state::open().and_then(|db| state::seen(&db, &visit).map_err(|error| error.to_string()));
    exit("seen", done.map(|text| println!("{text}")))
}

/// `priory todo add TEXT [--band B] [--due TIME]` and `priory todo done ID` go to the daemon;
/// `priory todo list [--json]` reads the state.
pub(crate) fn todo(args: Vec<String>) -> ExitCode {
    let change = match &args[..] {
        [verb, rest @ ..] if verb == "add" => {
            let (mut text, mut band, mut due) = (None, None, None);
            let mut rest = rest.iter();
            while let Some(arg) = rest.next() {
                let slot = match arg.as_str() {
                    "--band" => &mut band,
                    "--due" => &mut due,
                    _ if text.is_none() => {
                        text = Some(arg.clone());
                        continue;
                    }
                    _ => return usage(),
                };
                match rest.next() {
                    Some(value) if slot.is_none() => *slot = Some(value.clone()),
                    _ => return usage(),
                }
            }
            let Some(text) = text else {
                return usage();
            };
            todo::Change::Add(todo::Add { text, band, due })
        }
        [verb, id] if verb == "done" => match id.parse() {
            Ok(id) => todo::Change::Done(id),
            Err(_) => return usage(),
        },
        [verb, flags @ ..] if verb == "list" => {
            let json = match flags {
                [] => false,
                [flag] if flag == "--json" => true,
                _ => return usage(),
            };
            let listed =
                state::open().and_then(|db| todo::list(&db).map_err(|error| error.to_string()));
            return exit(
                "todo",
                listed.map(|rows| match json {
                    true => println!("{rows}"),
                    false => {
                        listing::print(&["id", "text", "band", "due", "created", "done"], &rows)
                    }
                }),
            );
        }
        _ => return usage(),
    };
    let line = serde_json::to_string(&todo::Line { todo: change }).expect("a to-do serializes");
    send("todo", &line)
}

/// Sends `priory snooze KIND ID (--for DURATION | --until TIME | --clear)` to the daemon, with the
/// time in UTC to the second.
pub(crate) fn snooze(args: Vec<String>) -> ExitCode {
    let [kind, id, rest @ ..] = &args[..] else {
        return usage();
    };
    let id = match kind.as_str() {
        "ask" => match ask_id(id) {
            Ok(id) => id,
            Err(error) => return exit("snooze", Err(error)),
        },
        _ => match id.parse() {
            Ok(id) => id,
            Err(_) => return usage(),
        },
    };
    let until = match rest {
        [flag] if flag == "--clear" => snooze::until(None, None),
        [flag, span] if flag == "--for" => snooze::until(Some(span), None),
        [flag, time] if flag == "--until" => snooze::until(None, Some(time)),
        _ => return usage(),
    };
    let until = match until {
        Ok(until) => until,
        Err(error) => return exit("snooze", Err(error)),
    };
    let line = serde_json::to_string(&snooze::Snooze {
        snooze: snooze::Item {
            kind: kind.clone(),
            id,
        },
        until,
    })
    .expect("a snooze serializes");
    send("snooze", &line)
}

/// Sends `priory ack KIND ID [--person NAME]` to the daemon: `NAME`, `me` by default, saw the
/// desk item. ID is a number, or a name the desk lists, such as an outside ask's.
pub(crate) fn ack(args: Vec<String>) -> ExitCode {
    let (kind, id, person) = match &args[..] {
        [kind, id] => (kind, id, listing::ME),
        [kind, id, flag, person] if flag == "--person" => (kind, id, person.as_str()),
        _ => return usage(),
    };
    let id = id
        .parse::<i64>()
        .map_or_else(|_| Value::from(id.as_str()), Value::from);
    let line = serde_json::to_string(&ack::Ack {
        ack: ack::Item {
            kind: kind.clone(),
            id,
            mark: None,
        },
        person: person.to_owned(),
    })
    .expect("an acknowledgement serializes");
    send("ack", &line)
}

/// `priory quiet --for DURATION`: no notification or repeat goes out for DURATION, such as `1h`.
/// `priory quiet --off` ends it early.
pub(crate) fn quiet(args: Vec<String>) -> ExitCode {
    if let [flag] = &args[..]
        && flag == "--off"
    {
        let ended = (|| {
            let db = state::open()?;
            priory_core::quiet::off(&db, intake::now()?).map_err(|error| error.to_string())
        })();
        return exit("quiet", ended.map(|text| println!("{text}")));
    }
    let [flag, span] = &args[..] else {
        return usage();
    };
    if flag != "--for" {
        return usage();
    }
    let quieted = (|| {
        let end = autopilot::until(
            Some(span),
            None,
            intake::now()?,
            jiff::tz::TimeZone::system(),
        )?;
        let db = state::open()?;
        priory_core::quiet::set(&db, &end.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
            .map_err(|error| error.to_string())
    })();
    exit("quiet", quieted.map(|text| println!("{text}")))
}

/// How long `priory wait` waits without `--timeout`, as long as `serve`'s `/api/events`.
const WAIT_TIMEOUT: Duration = Duration::from_secs(25);

/// Prints the state's revision once it differs from `--since`, or the same one after the timeout:
/// `priory wait --since REV [--timeout D]`.
pub(crate) fn wait(args: Vec<String>) -> ExitCode {
    let (mut since, mut timeout) = (None, WAIT_TIMEOUT);
    for pair in args.chunks(2) {
        match pair {
            [flag, value] if flag == "--since" && since.is_none() => match value.parse::<i64>() {
                Ok(value) => since = Some(value),
                Err(_) => return usage(),
            },
            [flag, value] if flag == "--timeout" => {
                let Some(value) = value
                    .parse::<jiff::SignedDuration>()
                    .ok()
                    .and_then(|value| Duration::try_from(value).ok())
                else {
                    return usage();
                };
                timeout = value;
            }
            _ => return usage(),
        }
    }
    let Some(since) = since else {
        return usage();
    };
    let waited = state::open().and_then(|db| {
        state::wait(&db, since, timeout)
            .map(|revision| state::emit(&revision.to_string()))
            .map_err(|error| error.to_string())
    });
    exit("wait", waited)
}

/// Stores one report line on the inbox and prints its sequence number:
/// `priory post [--title TITLE] SOURCE LINE`.
pub(crate) fn post(args: Vec<String>) -> ExitCode {
    let (title, rest) = match &args[..] {
        [flag, title, rest @ ..] if flag == "--title" => (Some(title.as_str()), rest),
        rest => (None, rest),
    };
    let [source, line] = rest else {
        return usage();
    };
    let posted = state::open()
        .and_then(|db| post::post(&db, source, line, title))
        .map(|seq| state::emit(&seq.to_string()));
    exit("post", posted)
}

/// Sets a task's TL;DR by hand.
/// Prints `priory task TASK --json`: the body `/api/tasks/TASK` returns.
/// Prints `priory inbox --unrouted`: each group of a resource a task owned, with that task, its
/// events and the command that routes the next one, then each request a `pre` script dropped, then
/// each task that kept events no agent read, then one count per source for the rest.
pub(crate) fn print_unrouted(unrouted: &serde_json::Value) {
    let events = |count: u64, what: &str| {
        priory_factory::plural(
            count as usize,
            &format!("{what}event"),
            &format!("{what}events"),
        )
    };
    for group in unrouted["owned"].as_array().into_iter().flatten() {
        let task = &group["task"];
        println!(
            "{}: {}, task {} {}",
            listing::visible(group["resource"].as_str().unwrap_or_default()),
            events(group["events"].as_array().map_or(0, Vec::len) as u64, ""),
            task["id"],
            task["state"].as_str().unwrap_or_default()
        );
        for event in group["events"].as_array().into_iter().flatten() {
            println!(
                "  {}  {}  {}  {}",
                event["seq"],
                listing::visible(event["type"].as_str().unwrap_or_default()),
                listing::visible(event["subject"].as_str().unwrap_or("-")),
                listing::visible(event["line"].as_str().unwrap_or(""))
            );
        }
        println!(
            "  {}",
            listing::visible(
                group["follow_up"]
                    .as_str()
                    .unwrap_or("no command can key a new task by it: start one from its thread")
            )
        );
    }
    let dropped = unrouted["dropped"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if !dropped.is_empty() {
        println!("Dropped by a pre script, each judged once:");
    }
    for drop in dropped {
        let why = drop["reason"].as_str().or(drop["failed"].as_str());
        println!(
            "  {}  {}  {}  dropped by {}{}",
            drop["seq"],
            listing::visible(drop["trigger"].as_str().unwrap_or_default()),
            listing::visible(drop["key"].as_str().unwrap_or("-")),
            listing::visible(drop["script"].as_str().unwrap_or_default()),
            why.map(|why| format!(": {}", listing::visible(why)))
                .unwrap_or_default()
        );
    }
    for group in unrouted["unheard"].as_array().into_iter().flatten() {
        let task = &group["task"];
        println!(
            "task {} {} kept {} no agent read:",
            task["id"],
            task["state"].as_str().unwrap_or_default(),
            events(group["events"].as_array().map_or(0, Vec::len) as u64, ""),
        );
        for event in group["events"].as_array().into_iter().flatten() {
            println!(
                "  {}  {}  {}  {}",
                event["seq"],
                listing::visible(event["type"].as_str().unwrap_or_default()),
                listing::visible(event["subject"].as_str().unwrap_or("-")),
                listing::visible(event["line"].as_str().unwrap_or(""))
            );
        }
        println!(
            "  {}",
            listing::visible(
                group["follow_up"]
                    .as_str()
                    .unwrap_or("its next run reads them")
            )
        );
    }
    let other: Vec<String> = unrouted["other"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|source| {
            let source_name = format!("{} ", source["source"].as_str().unwrap_or_default());
            events(source["events"].as_u64().unwrap_or(0), &source_name)
        })
        .collect();
    if !other.is_empty() {
        println!("No task ever owned: {}.", other.join(", "));
    }
}

/// Another runner's task as the log knows it: its name, owner, state and hold, and where to read
/// its events and runs.
fn print_remote_task(task: &serde_json::Value) {
    let text =
        |value: &serde_json::Value| listing::visible(value.as_str().unwrap_or("-")).into_owned();
    let (runner, key) = (text(&task["runner"]), text(&task["key"]));
    println!(
        "task {runner}:{key}  owned by runner {runner}, last seen {}",
        text(&task["last_seen"])
    );
    println!(
        "workflow {}, step {}, {}, hold {}",
        text(&task["workflow"]),
        text(&task["step"]),
        text(&task["state"]),
        text(&task["hold"])
    );
    if let Some(reason) = task["reason"].as_str() {
        println!("{}", listing::visible(reason));
    }
    println!("its events and runs are on runner {runner}: run `priory task {key}` there");
}

/// `priory task TASK`: the task's key, workflow, step and state, then its Inbox section. Another
/// runner's task prints what the log knows of it.
pub(crate) fn task_text(task: &str) -> ExitCode {
    let shown = state::open().and_then(|db| {
        let named = runners::named(&db, task).map_err(|error| error.to_string())?;
        let id = match named.ok_or_else(|| format!("no task {task}"))? {
            runners::Named::Local(id) => id,
            runners::Named::Remote(task) => {
                print_remote_task(&task);
                return Ok(());
            }
        };
        let task = listing::revised(&db, "task", |db| listing::task(db, id))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("no task {id}"))?;
        let text = |value: &serde_json::Value| {
            listing::visible(value.as_str().unwrap_or("-")).into_owned()
        };
        println!("task {id}  {}", text(&task["key"]));
        println!(
            "workflow {}, step {}, {}",
            text(&task["workflow"]),
            text(&task["step"]),
            text(&task["state"])
        );
        let kept = task["cloud_branches"].as_array().into_iter().flatten();
        for branch in kept {
            println!(
                "kept on origin: {}: {}",
                text(&branch["branch"]),
                text(&branch["why"])
            );
        }
        for carried in task["plan_carried"].as_array().into_iter().flatten() {
            println!(
                "{}: /asks/{}",
                text(&carried["line"]),
                text(&carried["ask_id"])
            );
        }
        for stop in task["kept_stops"].as_array().into_iter().flatten() {
            println!(
                "kept process of run {} stopped at {}: {}",
                text(&stop["run"]),
                text(&stop["time"]),
                text(&stop["why"])
            );
        }
        for refused in task["sandbox_refused"].as_array().into_iter().flatten() {
            let asker = match refused["asker"].as_str() {
                Some(asker) if !asker.is_empty() => {
                    format!(", asked by {}", listing::visible(asker))
                }
                _ => String::new(),
            };
            println!(
                "sandbox refused {}:{} for run {}: {}{asker}",
                text(&refused["host"]),
                refused["port"],
                text(&refused["run"]),
                text(&refused["reason"]),
            );
        }
        println!("\nInbox");
        for event in task["inbox"].as_array().into_iter().flatten() {
            println!(
                "  {}  {}  {}  {}  {}",
                event["seq"],
                text(&event["time"]),
                text(&event["type"]),
                text(&event["subject"]),
                handled(event, id)
            );
        }
        Ok(())
    });
    exit("task", shown)
}

/// What one event of a task's inbox did: its outcome, what became of its prompt, the wait it fired
/// and the task routing gave it to when that is another task.
fn handled(event: &serde_json::Value, task: i64) -> String {
    let mut text = listing::visible(event["outcome"].as_str().unwrap_or("-")).into_owned();
    let prompt = match event["prompt"].as_str() {
        Some("confirmed") => "delivered as prompt",
        Some("queued") => "still queued",
        Some("attempted") => "being typed",
        Some("uncertain") => "typed, unconfirmed",
        Some("withdrawn") => "prompt withdrawn",
        _ if text == "kept" && event["task"].as_i64() == Some(task) => "for its next run",
        _ => "",
    };
    if !prompt.is_empty() {
        text = format!("{text}, {prompt}");
    }
    if let Some(wait) = event["wait"].as_i64() {
        text = format!("{text}, fired wait {wait}");
    }
    if let Some(other) = event["task"].as_i64().filter(|other| *other != task) {
        text = format!("{text} (routed to task {other})");
    }
    text
}

/// Prints the comments and reviews from outside the repository as a group of their own: its count
/// and one line per event, with who wrote it. No command routes them: they reach no task.
pub(crate) fn print_outsider(events: &serde_json::Value) {
    let Some(events) = events.as_array().filter(|events| !events.is_empty()) else {
        return;
    };
    println!(
        "from outside the repository: {}",
        plural(events.len(), "event", "events")
    );
    for event in events {
        println!(
            "  {}  {}  {}  {}",
            event["seq"],
            listing::visible(event["type"].as_str().unwrap_or_default()),
            listing::visible(event["subject"].as_str().unwrap_or("-")),
            listing::visible(event["actor"].as_str().unwrap_or("-"))
        );
    }
}

pub(crate) fn task_json(task: &str) -> ExitCode {
    let shown = state::open().and_then(|db| {
        let named = runners::named(&db, task).map_err(|error| error.to_string())?;
        let id = match named.ok_or_else(|| format!("no task {task}"))? {
            runners::Named::Local(id) => id,
            runners::Named::Remote(task) => {
                state::emit(&task.to_string());
                return Ok(());
            }
        };
        // Priced as serve prices it, from the factory PRIORY_FACTORY names, else from no prices.
        let factory = priory_factory::factory::named_folder(None).and_then(|dir| crate::load(&dir));
        let unnamed = priory_factory::factory::Factory::default();
        let book = spend::Book::new(factory.as_ref().unwrap_or(&unnamed));
        match listing::revised(&db, "task", |db| {
            let Some(mut task) = listing::task(db, id)? else {
                return Ok(None);
            };
            task["spent_usd"] = spend::spent_usd(db, &book, id)?.into();
            // Without a factory no step's agent is known, so it refuses nothing.
            let refused = factory
                .as_ref()
                .map(|factory| priory_core::tools::say_refusal(db, &factory.workflows, id));
            task["say_refusal"] = refused.transpose()?.flatten().into();
            Ok(Some(task))
        })
        .and_then(|task| priory_core::diff::attach(&db, &runtime::home(), id, task))
        .map_err(|error| error.to_string())?
        {
            Some(task) => {
                state::emit(&task.to_string());
                Ok(())
            }
            None => Err(format!("no task {id}")),
        }
    });
    exit("task", shown)
}

/// Prints the tasks that match a query, best first.
pub(crate) fn search(args: Vec<String>) -> ExitCode {
    let (mut query, mut states, mut limit) = (None, Vec::new(), search::LIMIT);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match (arg.as_str(), query.is_some()) {
            ("--state", _) => match args.next() {
                Some(value) => states.extend(value.split(',').map(str::to_owned)),
                None => return usage(),
            },
            ("--limit", _) => match args.next().map(|value| value.parse()) {
                Some(Ok(value)) => limit = value,
                _ => return usage(),
            },
            (flag, _) if flag.starts_with("--") => return usage(),
            (_, true) => return usage(),
            (_, false) => query = Some(arg),
        }
    }
    let Some(query) = query else {
        return usage();
    };
    let mut embedder = embed::Lazy::new(
        &runtime::home(),
        false,
        priory_runtime::script::Env::persons(),
    );
    let printed = state::open()
        .and_then(|db| search::search(&db, &query, &states, limit, &mut embedder))
        .map(|found| {
            if let Some(why) = found.unavailable {
                eprintln!("priory search: embeddings are unavailable, so this matched keywords only: {why}");
            }
            print!("{}", found.table);
        });
    exit("search", printed)
}
