#[allow(dead_code)]
mod harness;

mod conform;

use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn reference() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/reference")
}

fn examples() -> PathBuf {
    reference().join("examples")
}

/// Every file under `dir`, as a path relative to `root`.
fn files(root: &Path, dir: &Path) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(root, &path));
        } else {
            let relative = path.strip_prefix(root).unwrap();
            found.insert(relative.to_string_lossy().into_owned());
        }
    }
    found
}

/// Copies the example factory to `to`, with the `deliver` and `attach` scripts its `factory.toml`
/// names, which the reference pages do not show.
fn example_factory(to: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::remove_dir_all(to);
    copy(&examples().join("factory"), to);
    fs::create_dir_all(to.join("bin")).unwrap();
    for script in ["bin/deliver", "bin/attach"] {
        let script = to.join(script);
        fs::write(&script, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// The tutorial's files: each fenced block whose paragraph starts with the file's path.
fn tutorial_files(page: &str) -> Vec<(&str, &str)> {
    let fences = page.split("\n```").collect::<Vec<_>>();
    let mut found = Vec::new();
    for pair in fences.chunks_exact(2) {
        let intro = pair[0].trim_end().rsplit("\n\n").next().unwrap();
        let path = intro
            .strip_prefix('`')
            .and_then(|rest| rest.split_once('`'))
            .map(|(path, _)| path)
            .filter(|path| path.ends_with(".toml") || path.ends_with(".md"));
        if let (Some(path), Some((_, content))) = (path, pair[1].split_once('\n')) {
            found.push((path, content));
        }
    }
    found
}

#[test]
fn the_tutorials_factory_passes_check_and_prints_the_line_the_page_quotes() {
    let page = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../GETTING_STARTED.md");
    let page = fs::read_to_string(page).unwrap();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("tutorial");
    let _ = fs::remove_dir_all(&dir);
    let files = tutorial_files(&page);
    for (path, content) in &files {
        let file = dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, format!("{content}\n")).unwrap();
    }

    let output = harness::priory().arg("check").arg(&dir).output().unwrap();

    assert_eq!(
        files.iter().map(|(path, _)| *path).collect::<Vec<_>>(),
        [
            "factory.toml",
            "agents/implementer/agent.md",
            "workflows/implement.toml",
            "triggers/agent-label.toml"
        ]
    );
    let printed = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{printed}{stderr}");
    assert!(page.contains(&format!("`{}`", printed.trim())), "{printed}");
}

#[test]
fn the_example_factory_passes_check() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("reference-example");
    example_factory(&dir);
    let output = harness::priory().arg("check").arg(&dir).output().unwrap();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn every_starter_factory_passes_check_and_its_explanation() {
    let starters = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut checked = 0;
    for entry in fs::read_dir(&starters).unwrap() {
        let starter = entry.unwrap().path();
        if !starter.is_dir() {
            continue;
        }
        for flags in [&[][..], &["--explain"]] {
            let output = harness::priory()
                .arg("check")
                .args(flags)
                .arg(&starter)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{} {flags:?}: {}{}",
                starter.display(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        checked += 1;
    }
    assert!(checked > 0, "no starter under {}", starters.display());
}

#[test]
fn the_batches_starter_passes_check() {
    let starter = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/batches");

    let output = harness::priory()
        .arg("check")
        .arg(&starter)
        .output()
        .unwrap();

    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "ok: 2 agents, 1 trigger, 2 workflows, 1 runner\n"
    );
}

/// Values whose shape a config schema checks with a pattern, valid or not to the loader.
#[test]
fn the_config_schemas_accept_the_values_the_loader_accepts() {
    let schedule = "source = \"schedule\"\nrepo = \"owner/name\"\nworkflow = \"implement\"\n";
    let cases = [
        ("at", "09:00"),
        ("at", "9:00"),
        ("at", "23:59"),
        ("at", "24:00"),
        ("at", "29:00"),
        ("at", "09:00:00"),
        ("every", "90s"),
        ("every", "2h"),
        ("every", "0m"),
        ("every", "1.5h"),
        ("every", "60"),
        ("until", "18:00"),
        ("until", "9h"),
        ("until", "1d"),
        ("until", "6pm"),
    ]
    .map(|(key, value)| {
        let at = if key == "at" { "" } else { "at = \"08:00\"\n" };
        let text = format!("{schedule}{at}{key} = \"{value}\"\n");
        ("triggers/edge.toml", "trigger", text)
    });
    let shares = ["60%", "100%", "0.5%", "0%", "101%", "150%", "60", "sixty%"].map(|value| {
        let text = format!("platform = {{ os = \"linux\" }}\nagents = {{ cpu = \"{value}\" }}\n");
        ("runners/edge.toml", "runner", text)
    });
    let sizes = ["6GB", "1.5TB", ".5GB", "512MB", "0GB", "6G", "6 GB"].map(|value| {
        let text =
            format!("+++\ndescription = \"d\"\nharness = \"codex\"\nmemory = \"{value}\"\n+++\n");
        ("agents/edge/agent.md", "agent", text)
    });
    let review = "source = \"github\"\non = \"pull_request.review_requested\"\nreviewer = \"sam\"\nworkflow = \"implement\"\n";
    let scopes = [
        ("repos", "acme/widgets"),
        ("repos", "acme/.github"),
        ("repos", "acme/..x"),
        ("repos", "acme/."),
        ("repos", "acme/.."),
        ("repos", "acme/-x"),
        ("repos", "-acme/x"),
        ("repos", "acme"),
        ("teams", "acme/core"),
        ("teams", "acme/core_team"),
        ("teams", "acme/-core"),
        ("teams", "acme/co.re"),
        ("teams", "acme"),
    ]
    .map(|(key, value)| {
        let text = format!("{review}{key} = [\"{value}\"]\n");
        ("triggers/edge.toml", "trigger", text)
    });
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("reference-edge");
    let mut disagree = Vec::new();
    for (file, schema, text) in cases.into_iter().chain(scopes).chain(shares).chain(sizes) {
        example_factory(&dir);
        fs::create_dir_all(dir.join(file).parent().unwrap()).unwrap();
        fs::write(dir.join(file), &text).unwrap();
        let loads = harness::priory()
            .arg("check")
            .arg(&dir)
            .output()
            .unwrap()
            .status
            .success();
        let value = match file.ends_with(".md") {
            true => frontmatter(&text),
            false => toml::from_str(&text).unwrap(),
        };
        let validates = conform::errors(&format!("config/{schema}.json"), &value).is_empty();
        if loads != validates {
            disagree.push(format!(
                "{file}: {text:?} loads {loads}, validates {validates}"
            ));
        }
    }
    assert!(disagree.is_empty(), "{disagree:#?}");
}

fn copy(from: &Path, to: &Path) {
    for file in files(from, from) {
        let target = to.join(&file);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(from.join(&file), target).unwrap();
    }
}

#[test]
fn every_example_config_matches_its_schema() {
    let dir = examples().join("factory");
    for file in files(&dir, &dir) {
        let text = fs::read_to_string(dir.join(&file)).unwrap();
        let schema = match file.split('/').next().unwrap() {
            "factory.toml" => "factory",
            "lanes.toml" => "lanes",
            "keep-busy.toml" => "keep-busy",
            "agents" => "agent",
            "triggers" => "trigger",
            "workflows" => "workflow",
            "runners" => "runner",
            "views" => "view",
            "scorers" if file.ends_with(".eval.toml") => "judge-cases",
            "scorers" if file.ends_with(".md") => continue,
            "scorers" => "scorer",
            "benchmarks" => "benchmark",
            "memories" => "memory",
            // Neither has a schema: scripts are programs, and prices.toml's tables are model names.
            "scripts" | "prices.toml" => continue,
            other => panic!("no schema for {other}"),
        };
        let value: serde_json::Value = match file.rsplit_once('.').unwrap().1 {
            "toml" => toml::from_str(&text).unwrap(),
            "yaml" => serde_saphyr::from_str(&text).unwrap(),
            _ => frontmatter(&text),
        };
        conform::matches(&format!("config/{schema}.json"), &value);
    }
}

/// The TOML or YAML between an agent file's `+++` or `---` fences.
fn frontmatter(text: &str) -> serde_json::Value {
    let fence = &text[..3];
    let (inside, _) = text[4..].split_once(&format!("\n{fence}\n")).unwrap();
    match fence {
        "+++" => toml::from_str(inside).unwrap(),
        _ => serde_saphyr::from_str(inside).unwrap(),
    }
}

#[test]
fn every_event_type_has_an_example_that_matches_its_schema() {
    let dir = examples().join("events");
    let mut kinds = BTreeSet::new();
    for file in files(&dir, &dir) {
        let message: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(dir.join(&file)).unwrap()).unwrap();
        conform::conforms(&message);
        assert_eq!(format!("{}.json", message["type"].as_str().unwrap()), file);
        kinds.insert(file);
    }
    let schemas = reference().join("../schemas/events");
    assert_eq!(kinds, files(&schemas, &schemas));
}

#[test]
fn pull_request_feedback_from_an_intake_older_than_pull_state_still_matches_its_schema() {
    let dir = examples().join("events");
    for kind in [
        "github.pull_request.comment",
        "github.pull_request_review.submitted",
        "github.pull_request_review_comment",
    ] {
        let file = dir.join(format!("{kind}.json"));
        let mut message: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
        message["data"]
            .as_object_mut()
            .unwrap()
            .remove("pull_state");
        conform::conforms(&message);
    }
}

#[test]
fn an_alive_message_matches_its_schema_with_features_and_from_a_runner_older_than_them() {
    let file = examples().join("events/priory.runner.alive.json");
    let old: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    assert!(old["data"].get("features").is_none());
    conform::conforms(&old);
    let mut new = old.clone();
    new["data"]["features"] = json!(["wants"]);
    conform::conforms(&new);
}

/// One `` ### `<type>` `` entry of `events.md`.
struct EventEntry {
    kind: String,
    /// The fields its own tables list.
    own: BTreeSet<String>,
    /// The fields the envelope's shared `data` table lists.
    envelope: BTreeSet<String>,
    /// Those of `envelope` its table does not mark optional.
    envelope_required: BTreeSet<String>,
    /// The field names of each table of its section before its first entry.
    tables: Vec<BTreeSet<String>>,
    /// Its first JSON block.
    example: String,
}

/// The field names in a table row's first cell: each backticked word of lowercase letters, digits
/// and `_` that starts with a letter, such as `sha256`.
fn row_fields(row: &str) -> impl Iterator<Item = String> + '_ {
    let cell = row.split('|').nth(1).unwrap_or_default();
    cell.split('`')
        .skip(1)
        .step_by(2)
        .filter(|name| {
            name.starts_with(|char: char| char.is_ascii_lowercase())
                && name
                    .chars()
                    .all(|char| char.is_ascii_lowercase() || char.is_ascii_digit() || char == '_')
        })
        .map(str::to_owned)
}

fn event_entries() -> Vec<EventEntry> {
    let text = fs::read_to_string(reference().join("events.md")).unwrap();
    let mut entries: Vec<EventEntry> = Vec::new();
    let (mut envelope, mut envelope_required) = (BTreeSet::new(), BTreeSet::new());
    let mut tables = Vec::<BTreeSet<String>>::new();
    let (mut heading, mut in_entry, mut in_table) = ("", false, false);
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let row = line.starts_with("| `");
        if line.starts_with('|') && !in_table && !in_entry {
            tables.push(BTreeSet::new());
        }
        in_table = line.starts_with('|');
        if let Some(title) = line.strip_prefix("## ") {
            (heading, in_entry, tables) = (title, false, Vec::new());
        } else if let Some(kind) = line
            .strip_prefix("### `")
            .and_then(|rest| rest.strip_suffix('`'))
        {
            entries.push(EventEntry {
                kind: kind.to_owned(),
                own: BTreeSet::new(),
                envelope: envelope.clone(),
                envelope_required: envelope_required.clone(),
                tables: tables.clone(),
                example: String::new(),
            });
            in_entry = true;
        } else if row {
            match entries.last_mut() {
                Some(entry) if in_entry => entry.own.extend(row_fields(line)),
                // The envelope's first table lists the message's own fields; only its second,
                // the `data` fields the intake's sources share, can count for an entry.
                _ if heading == "Envelope" => {
                    if tables.len() == 2 {
                        envelope.extend(row_fields(line));
                        let kind = line.split('|').nth(2).unwrap_or_default();
                        if !kind.contains("optional") {
                            envelope_required.extend(row_fields(line));
                        }
                    }
                }
                _ => tables.last_mut().unwrap().extend(row_fields(line)),
            }
        } else if line == "```json" {
            let block: Vec<&str> = lines.by_ref().take_while(|line| *line != "```").collect();
            if let Some(entry) = entries.last_mut().filter(|entry| entry.example.is_empty()) {
                entry.example = block.join("\n");
            }
        }
    }
    entries
}

/// Every key of every `properties` object in `schema`, at any depth.
fn schema_fields(schema: &Value, found: &mut BTreeSet<String>) {
    match schema {
        Value::Object(object) => {
            if let Some(Value::Object(properties)) = object.get("properties") {
                found.extend(properties.keys().cloned());
            }
            object
                .values()
                .for_each(|value| schema_fields(value, found));
        }
        Value::Array(values) => values.iter().for_each(|value| schema_fields(value, found)),
        _ => {}
    }
}

/// `events.md` has one entry per schema in `docs/schemas/events/`, and each entry lists every
/// `data` field its schema has and no other. A table of its section counts for it when its schema
/// has every field the table lists. The envelope's shared `data` table counts the same way, except
/// that its schema may lack the rows the table marks optional.
#[test]
fn the_events_page_lists_every_event_type_and_its_fields() {
    let entries = event_entries();
    let schemas = reference().join("../schemas/events");
    let kinds: Vec<String> = entries
        .iter()
        .map(|entry| format!("{}.json", entry.kind))
        .collect();
    assert_eq!(
        kinds.iter().cloned().collect::<BTreeSet<_>>(),
        files(&schemas, &schemas),
        "events.md's entries differ from docs/schemas/events/"
    );
    assert_eq!(
        kinds.iter().collect::<BTreeSet<_>>().len(),
        entries.len(),
        "events.md lists a type twice"
    );
    for entry in &entries {
        let schema: Value = serde_json::from_str(
            &fs::read_to_string(schemas.join(format!("{}.json", entry.kind))).unwrap(),
        )
        .unwrap();
        let data = &schema["properties"]["data"]["$ref"];
        let name = data.as_str().unwrap().trim_start_matches("#/definitions/");
        let properties = schema["definitions"][name]["properties"]
            .as_object()
            .unwrap();
        let envelope = entry
            .envelope_required
            .iter()
            .all(|field| properties.contains_key(field))
            .then_some(&entry.envelope);
        let shared: BTreeSet<&String> = entry
            .tables
            .iter()
            .filter(|table| table.iter().all(|field| properties.contains_key(field)))
            .flatten()
            .chain(envelope.into_iter().flatten())
            .collect();
        let missing: Vec<_> = properties
            .keys()
            .filter(|field| !entry.own.contains(*field) && !shared.contains(field))
            .collect();
        assert!(
            missing.is_empty(),
            "events.md: {} does not list {missing:?}",
            entry.kind
        );
        let mut known = BTreeSet::new();
        schema_fields(&schema, &mut known);
        let stale: Vec<_> = entry.own.difference(&known).collect();
        assert!(
            stale.is_empty(),
            "events.md: {} lists {stale:?}, which its schema does not have",
            entry.kind
        );
    }
}

/// The text of every `.rs` file under `dir`, up to its `#[cfg(test)]` module.
fn sources(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(sources(&path));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let text = fs::read_to_string(&path).unwrap();
            let code = text.split("#[cfg(test)]").next().unwrap_or_default();
            found.push(code.to_owned());
        }
    }
    found
}

/// Each text between `quote`s in `text` that starts with one of `prefixes`, read from the opening
/// `quote` to the next.
fn quoted<'a>(text: &'a str, quote: char, prefixes: &[&str]) -> Vec<&'a str> {
    let mut found = Vec::new();
    for prefix in prefixes {
        let opening = format!("{quote}{prefix}");
        for (start, _) in text.match_indices(&opening) {
            let rest = &text[start + 1..];
            if let Some(end) = rest.find(quote) {
                found.push(&rest[..end]);
            }
        }
    }
    found
}

/// The record types the daemon and the intake write: each `"factory.<a>.<b>"` literal.
fn written_kinds() -> BTreeSet<String> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    ["priory-core/src", "priory-intake/src"]
        .iter()
        .flat_map(|dir| sources(&crates.join(dir)))
        .flat_map(|text| {
            quoted(&text, '"', &["factory."])
                .into_iter()
                .filter(|literal| {
                    let parts: Vec<&str> = literal.split('.').collect();
                    parts.len() == 3
                        && parts.iter().all(|part| {
                            !part.is_empty()
                                && part.chars().all(|char| {
                                    char.is_ascii_lowercase()
                                        || char.is_ascii_digit()
                                        || char == '_'
                                })
                        })
                })
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Every record type the code writes has an entry in `trace-schema.md` or `events.md`, and every
/// entry of `trace-schema.md` names a type the code still writes.
#[test]
fn the_trace_schema_lists_every_record_type_the_code_writes() {
    let page = fs::read_to_string(reference().join("../trace-schema.md")).unwrap();
    let traced: BTreeSet<String> = page
        .lines()
        .filter(|line| line.starts_with("## "))
        .flat_map(|line| quoted(line, '`', &["factory."]))
        .map(str::to_owned)
        .collect();
    let published: BTreeSet<String> = event_entries()
        .into_iter()
        .map(|entry| entry.kind)
        .collect();
    let written = written_kinds();
    let unlisted: Vec<_> = written
        .iter()
        .filter(|kind| !traced.contains(*kind) && !published.contains(*kind))
        .collect();
    assert!(
        unlisted.is_empty(),
        "the code writes {unlisted:?}, which neither docs/trace-schema.md nor events.md lists"
    );
    let stale: Vec<_> = traced.difference(&written).collect();
    assert!(
        stale.is_empty(),
        "docs/trace-schema.md lists {stale:?}, which the code no longer writes"
    );
}

/// Every attribute the OpenTelemetry exporter sets on a span or its resource is in the daemon's
/// trace page.
#[test]
fn the_trace_page_lists_every_span_attribute() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let exporter = fs::read_to_string(crates.join("priory-core/src/otlp.rs")).unwrap();
    let exporter = exporter.split("#[cfg(test)]").next().unwrap_or_default();
    let page = fs::read_to_string(reference().join("../daemon/trace.md")).unwrap();
    let unlisted: BTreeSet<&str> = quoted(
        exporter,
        '"',
        &["priory.", "gen_ai.", "service.name", "host.name"],
    )
    .into_iter()
    .filter(|attribute| {
        !page.contains(&format!("`{attribute}`")) && !page.contains(&format!("`{attribute} "))
    })
    .collect();
    assert!(
        unlisted.is_empty(),
        "docs/daemon/trace.md does not list the span attributes {unlisted:?}"
    );
}

/// Each `<!-- example: <path> -->` line is followed by a code block that holds that file of
/// `docs/reference/examples/` exactly, each `events.md` entry shows its example file or that file's
/// `data` without `baseline` and `triggers`, and every example file is shown somewhere.
#[test]
fn the_reference_pages_show_every_example_file_as_it_is() {
    let mut shown = BTreeSet::new();
    for entry in fs::read_dir(reference()).unwrap() {
        let page = entry.unwrap().path();
        if page.extension().is_none_or(|extension| extension != "md") {
            continue;
        }
        let text = fs::read_to_string(&page).unwrap();
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            let Some(path) = line
                .strip_prefix("<!-- example: ")
                .and_then(|rest| rest.strip_suffix(" -->"))
            else {
                continue;
            };
            let fence = lines.next().unwrap_or_default();
            assert!(
                fence.starts_with("```"),
                "{}: no code block after {line}",
                page.display()
            );
            let block: Vec<&str> = lines.by_ref().take_while(|line| *line != "```").collect();
            let file = fs::read_to_string(examples().join(path))
                .unwrap_or_else(|_| panic!("{}: no example file {path}", page.display()));
            assert_eq!(
                block.join("\n") + "\n",
                file,
                "{}: the block for {path} differs from the file",
                page.display()
            );
            shown.insert(path.to_owned());
        }
    }
    for entry in event_entries() {
        let path = format!("events/{}.json", entry.kind);
        let file: Value =
            serde_json::from_str(&fs::read_to_string(examples().join(&path)).unwrap()).unwrap();
        let block: Value = serde_json::from_str(&entry.example).unwrap_or_else(|error| {
            panic!(
                "events.md: the example of {} is no JSON: {error}",
                entry.kind
            )
        });
        let mut data = file["data"].clone();
        for field in ["baseline", "triggers"] {
            data.as_object_mut().unwrap().remove(field);
        }
        assert!(
            block == file || block == data,
            "events.md: the example of {} is neither {path} nor its `data` without the shared fields",
            entry.kind
        );
        shown.insert(path);
    }
    let unshown: Vec<_> = files(&examples(), &examples())
        .difference(&shown)
        .cloned()
        .collect();
    assert!(unshown.is_empty(), "no reference page shows {unshown:?}");
}

/// The commands `priory` prints with no arguments, one per line, without the leading `usage:`
/// and any trailing note.
fn usage_lines() -> Vec<String> {
    let output = harness::priory().output().unwrap();
    String::from_utf8(output.stderr)
        .unwrap()
        .lines()
        .map(|line| {
            let line = line.trim_start_matches("usage:").trim();
            line.split("    ").next().unwrap().to_string()
        })
        .collect()
}

/// Every `priory ...` code span of `text`.
fn commands(text: &str) -> Vec<&str> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .filter(|span| span.starts_with("priory "))
        .collect()
}

#[test]
fn the_cli_page_lists_every_usage_line_and_nothing_else() {
    let page = fs::read_to_string(reference().join("cli.md")).unwrap();
    let usage = usage_lines();
    let documented = commands(&page);
    let missing: Vec<_> = usage
        .iter()
        .filter(|line| !documented.contains(&line.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "cli.md misses these usage lines: {missing:#?}"
    );

    for command in documented {
        let verb = words(command).nth(1).unwrap();
        let lines: Vec<_> = usage
            .iter()
            .filter(|line| verbs(line).any(|word| word == verb))
            .collect();
        assert!(
            !lines.is_empty(),
            "cli.md names `{command}`, whose verb `priory` does not have"
        );
        for flag in words(command).filter(|word| word.starts_with("--")) {
            assert!(
                lines
                    .iter()
                    .any(|line| words(line).any(|word| word == flag)),
                "cli.md names `{command}`, whose verb {verb} takes no {flag}"
            );
        }
    }
}

/// The verbs a usage line is for: its first word, or each word of a leading `(a | b)` group.
fn verbs(line: &str) -> impl Iterator<Item = &str> {
    let rest = line.trim_start_matches("priory ");
    let verbs = match rest.strip_prefix('(') {
        Some(group) => group.split(')').next().unwrap(),
        None => rest.split(' ').next().unwrap(),
    };
    words(verbs)
}

/// The words of a command, without its brackets, bars and placeholders' punctuation.
fn words(command: &str) -> impl Iterator<Item = &str> {
    command
        .split(|c: char| !(c.is_alphanumeric() || c == '-'))
        .filter(|word| !word.is_empty())
}

/// The server's source, `serve.rs` and each file of `serve/`, each without its tests.
fn server_source() -> String {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../priory-core/src");
    let mut files = vec![src.join("serve.rs")];
    let mut topics: Vec<_> = fs::read_dir(src.join("serve"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    topics.sort();
    files.extend(topics);
    files
        .iter()
        .map(|file| {
            let source = fs::read_to_string(file).unwrap();
            source.split("#[cfg(test)]").next().unwrap().to_owned()
        })
        .collect()
}

/// Each path literal under `/api` or `/hooks` in the server's source, outside its tests.
fn served_paths() -> BTreeSet<String> {
    let source = server_source();
    ["\"/api", "\"/hooks"]
        .iter()
        .flat_map(|start| source.match_indices(start))
        .map(|(at, _)| source[at + 1..].split('"').next().unwrap().to_owned())
        .collect()
}

/// The three `serve` pages: the reads, the writes and the web view files.
const SERVE_PAGES: [&str; 3] = ["serve.md", "serve-writes.md", "serve-web.md"];

/// The paths of every endpoint table on `page`, each without its method, its query and anything
/// from its first `{` placeholder on.
fn documented_paths(page: &str) -> BTreeSet<String> {
    let mut in_table = false;
    page.lines()
        .filter(|line| {
            in_table = line.starts_with("| Endpoint |") || (in_table && line.starts_with('|'));
            in_table
        })
        .flat_map(|line| {
            line.split('|')
                .nth(1)
                .unwrap()
                .split('`')
                .skip(1)
                .step_by(2)
        })
        .map(|span| {
            span.trim_start_matches("GET ")
                .trim_start_matches("POST ")
                .trim_start_matches("DELETE ")
        })
        .map(|path| path.split(['?', '{']).next().unwrap().to_owned())
        .collect()
}

#[test]
fn the_serve_pages_list_every_endpoint_and_nothing_else() {
    let documented: BTreeSet<String> = SERVE_PAGES
        .iter()
        .flat_map(|page| documented_paths(&fs::read_to_string(reference().join(page)).unwrap()))
        .collect();
    let served = served_paths();
    let covers = |literal: &str, path: &str| {
        path == literal
            || (literal.ends_with('/') && path.starts_with(literal))
            || path.starts_with(&format!("{literal}/"))
    };
    let missing: Vec<_> = served
        .iter()
        .filter(|literal| !documented.iter().any(|path| covers(literal, path)))
        .collect();
    assert!(
        missing.is_empty(),
        "the serve pages miss these paths: {missing:#?}"
    );
    // `/api/runbooks/{key}/steps` cuts to `/api/runbooks/`, which the server strips as `/api/runbooks`.
    let unknown: Vec<_> = documented
        .iter()
        .filter(|path| !served.contains(*path) && !served.contains(path.trim_end_matches('/')))
        .collect();
    assert!(
        unknown.is_empty(),
        "the serve pages list paths the server does not serve: {unknown:#?}"
    );
}

/// The path of each `asset!` in the server's web view table, outside its tests.
fn served_web_files() -> BTreeSet<String> {
    let source = server_source();
    let paths = |text: &str| -> Vec<String> {
        text.split("asset!(")
            .skip(1)
            .map(|call| call.split('"').nth(1).unwrap().to_owned())
            .collect()
    };
    // The review page's files are served under /diff.<hash>/ alone.
    let (before, rest) = source
        .split_once("const DIFF: &[files::File] = &[")
        .unwrap();
    let (diff, after) = rest.split_once("];").unwrap();
    let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../priory-core/web/dist");
    let diff_hash = fs::read_to_string(dist.join("diff.hash")).unwrap();
    let mut files: BTreeSet<String> = paths(before).into_iter().chain(paths(after)).collect();
    files.extend(
        paths(diff)
            .iter()
            .map(|name| format!("/diff.{diff_hash}{name}")),
    );
    // chart.js is served under the hash of its bytes alone, and the page under every other path.
    files.remove("/chart.js");
    files.remove("/index.html");
    files.insert(format!(
        "/chart.{}.js",
        fs::read_to_string(dist.join("chart.hash")).unwrap()
    ));
    files
}

/// The paths of `serve-web.md`'s web view files table, from each row but the page's fallback.
fn documented_web_files(page: &str) -> BTreeSet<String> {
    page.lines()
        .skip_while(|line| *line != "## Web view files")
        .skip_while(|line| !line.starts_with("| Path |"))
        .skip(2)
        .take_while(|line| line.starts_with('|'))
        .map(|line| line.split('|').nth(1).unwrap().trim())
        .filter(|cell| !cell.starts_with("any other path"))
        .flat_map(|cell| cell.split('`').skip(1).step_by(2))
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_serve_web_page_lists_every_web_view_file_and_nothing_else() {
    let page = fs::read_to_string(reference().join("serve-web.md")).unwrap();
    let documented = documented_web_files(&page);
    let served = served_web_files();
    // A path with `<placeholder>`s covers every served path with its literal parts in order.
    let covers = |path: &str, file: &str| {
        let parts: Vec<&str> = path
            .split('<')
            .enumerate()
            .map(|(at, part)| {
                if at == 0 {
                    part
                } else {
                    part.split_once('>').unwrap().1
                }
            })
            .collect();
        let Some((first, rest)) = parts.split_first() else {
            return false;
        };
        let Some(mut left) = file.strip_prefix(first) else {
            return false;
        };
        if rest.is_empty() {
            return left.is_empty();
        }
        let (last, middle) = rest.split_last().unwrap();
        for part in middle {
            match left.find(part) {
                Some(at) => left = &left[at + part.len()..],
                None => return false,
            }
        }
        left.ends_with(last)
    };
    let missing: Vec<_> = served
        .iter()
        .filter(|file| !documented.iter().any(|path| covers(path, file)))
        .collect();
    assert!(
        missing.is_empty(),
        "serve-web.md's web view files miss: {missing:#?}"
    );
    let unknown: Vec<_> = documented
        .iter()
        .filter(|path| !served.iter().any(|file| covers(path, file)))
        .collect();
    assert!(
        unknown.is_empty(),
        "serve-web.md lists web view files the server does not serve: {unknown:#?}"
    );
}

/// The tools `priory mcp` lists with `args`.
fn listed_tools(args: &[&str]) -> Vec<serde_json::Value> {
    use std::io::Write;
    use std::process::Stdio;
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("reference-mcp");
    fs::create_dir_all(&home).unwrap();
    let mut mcp = harness::priory()
        .arg("mcp")
        .args(args)
        .env("PRIORY_HOME", &home)
        .env("PRIORY_DB", home.join("state.db"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let requests = concat!(
        r#"{"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}}"#,
        "\n",
        r#"{"jsonrpc": "2.0", "id": 1, "method": "tools/list"}"#,
        "\n",
    );
    mcp.stdin
        .take()
        .unwrap()
        .write_all(requests.as_bytes())
        .unwrap();
    let output = mcp.wait_with_output().unwrap();
    let reply = String::from_utf8(output.stdout).unwrap();
    let reply: serde_json::Value = serde_json::from_str(reply.lines().last().unwrap()).unwrap();
    reply["result"]["tools"].as_array().unwrap().clone()
}

/// A tool's arguments, each with whether it is optional.
type Arguments = BTreeSet<(String, bool)>;

/// Every `name(a, b?)` code span of `text`, by name.
fn signatures(text: &str) -> Vec<(&str, Arguments)> {
    text.split('`')
        .skip(1)
        .step_by(2)
        .filter_map(|span| {
            let (name, rest) = span.split_once('(')?;
            let arguments = rest.strip_suffix(')')?;
            let named =
                !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '_');
            named.then(|| {
                let arguments = arguments
                    .split(',')
                    .map(str::trim)
                    .filter(|argument| !argument.is_empty())
                    .map(|argument| match argument.strip_suffix('?') {
                        Some(optional) => (optional.to_owned(), true),
                        None => (argument.to_owned(), false),
                    })
                    .collect();
                (name, arguments)
            })
        })
        .collect()
}

#[test]
fn the_tools_page_gives_every_tool_with_its_arguments_and_nothing_else() {
    let page = fs::read_to_string(reference().join("tools.md")).unwrap();
    let documented = signatures(&page);
    let mut served = BTreeSet::new();
    let mut missing = Vec::new();
    for args in [
        &["--session", "s", "--consult", "--debate"][..],
        &["--session", "s", "--jam"],
        &["--outside"],
    ] {
        for tool in listed_tools(args) {
            let name = tool["name"].as_str().unwrap().to_owned();
            let schema = &tool["inputSchema"];
            let required: Vec<_> = schema["required"].as_array().cloned().unwrap_or_default();
            let arguments: Arguments = schema["properties"]
                .as_object()
                .unwrap()
                .keys()
                .map(|key| (key.clone(), !required.contains(&serde_json::json!(key))))
                .collect();
            if !documented.contains(&(name.as_str(), arguments.clone())) {
                let shown: Vec<_> = arguments
                    .iter()
                    .map(|(key, optional)| format!("{key}{}", if *optional { "?" } else { "" }))
                    .collect();
                missing.push(format!(
                    "`{name}({})` of `priory mcp {}`",
                    shown.join(", "),
                    args.join(" ")
                ));
            }
            served.insert(name);
        }
    }
    assert!(missing.is_empty(), "tools.md misses {missing:#?}");
    let unknown: Vec<_> = documented
        .iter()
        .filter(|(name, _)| !served.contains(*name))
        .collect();
    assert!(
        unknown.is_empty(),
        "tools.md gives tools no server lists: {unknown:#?}"
    );
}

/// Each config schema, under `docs/schemas/config/`, and the reference page that gives its keys.
const KEY_PAGES: [(&str, &str); 20] = [
    ("factory", "factory.md"),
    ("triage-cases", "factory.md"),
    ("intake-cases", "factory.md"),
    ("asks-cases", "factory.md"),
    ("workflow", "workflows.md"),
    ("agent", "agents.md"),
    ("abbot", "abbots.md"),
    ("count", "counts.md"),
    ("trigger", "triggers.md"),
    ("runner", "runners.md"),
    ("lanes", "lanes.md"),
    ("keep-busy", "keep-busy.md"),
    ("view", "views.md"),
    ("scorer", "scorers.md"),
    ("judge-cases", "scorers.md"),
    ("benchmark", "benchmarks.md"),
    ("memory", "memories.md"),
    ("case", "cases.md"),
    ("case-gh", "cases.md"),
    ("case-answers", "cases.md"),
];

/// Every key path `schema` accepts, each as its keys from the root. An array's or a map's items
/// add no key of their own.
fn key_paths(schema: &serde_json::Value) -> BTreeSet<Vec<String>> {
    fn walk(
        node: &serde_json::Value,
        definitions: &serde_json::Value,
        path: &[String],
        seen: &[&str],
        found: &mut BTreeSet<Vec<String>>,
    ) {
        if let Some(reference) = node["$ref"].as_str() {
            let name = reference.rsplit('/').next().unwrap();
            if !seen.contains(&name) {
                let seen = [seen, &[name]].concat();
                walk(&definitions[name], definitions, path, &seen, found);
            }
            return;
        }
        for branch in ["anyOf", "oneOf", "allOf"]
            .iter()
            .filter_map(|key| node[key].as_array())
            .flatten()
        {
            walk(branch, definitions, path, seen, found);
        }
        for (key, value) in node["properties"].as_object().into_iter().flatten() {
            let path = [path, std::slice::from_ref(key)].concat();
            found.insert(path.clone());
            walk(value, definitions, &path, seen, found);
        }
        for items in ["items", "additionalProperties"].map(|key| &node[key]) {
            if items.is_object() {
                walk(items, definitions, path, seen, found);
            }
        }
    }
    let mut found = BTreeSet::new();
    walk(schema, &schema["definitions"], &[], &[], &mut found);
    found
}

/// A key as a page writes it, split at its dots, with `*` for a placeholder: `spent[].model` and
/// `[caps.usage.<window>]` become `spent.model` and `caps.usage.*`.
fn key_pattern(span: &str) -> Vec<String> {
    span.split('.')
        .map(|part| part.replace(['[', ']'], ""))
        .filter(|part| !part.is_empty())
        .map(|part| {
            if part.contains('<') {
                "*".to_owned()
            } else {
                part
            }
        })
        .collect()
}

/// Whether `pattern` names the key at `path`. A `*` stands for one key or, over a map, none.
fn names_key(pattern: &[String], path: &[String]) -> bool {
    match (pattern.split_first(), path.split_first()) {
        (None, None) => true,
        (Some((star, rest)), _) if star == "*" => {
            names_key(rest, path)
                || path
                    .split_first()
                    .is_some_and(|(_, tail)| names_key(rest, tail))
        }
        (Some((part, rest)), Some((key, tail))) => part == key && names_key(rest, tail),
        _ => false,
    }
}

/// Whether `pattern`, or a key above it, names the key at `path`.
fn names_key_or_under(pattern: &[String], path: &[String]) -> bool {
    (1..=pattern.len()).any(|end| names_key(&pattern[..end], path))
}

/// A heading's anchor, as the docs website writes it: `[sandboxes.<name>]` gives `sandboxesname`.
fn anchor(heading: &str) -> String {
    heading
        .trim_start_matches('#')
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        .map(|c| if c == ' ' { '-' } else { c })
        .collect()
}

/// A row of a key table: the keys of its first cell and its other cells.
struct Row {
    keys: Vec<Vec<String>>,
    text: String,
}

/// A key table, with the heading it sits under and the paragraph and header row just before it.
struct Table {
    section: usize,
    intro: String,
    rows: Vec<Row>,
}

/// A heading's keys, its anchor and the text of its section outside tables.
struct Section {
    keys: Vec<Vec<String>>,
    anchor: String,
    text: String,
}

fn spans(text: &str) -> impl Iterator<Item = &str> {
    text.split('`').skip(1).step_by(2)
}

/// The sections and key tables of `page`, outside fenced code. A key table's header starts with
/// `Key`; other tables, such as error messages, count as their section's text.
fn page_parts(page: &str) -> (Vec<Section>, Vec<Table>) {
    let mut sections = vec![Section {
        keys: Vec::new(),
        anchor: String::new(),
        text: String::new(),
    }];
    let mut tables: Vec<Table> = Vec::new();
    let (mut fenced, mut in_table, mut key_table, mut paragraph_ended) =
        (false, false, false, false);
    let mut paragraph = String::new();
    for line in page.lines() {
        if line.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        // A `<!-- keys: NAME -->` marker of site/reference.py keeps the paragraph before its table.
        if fenced || line.starts_with("<!--") {
            continue;
        }
        if line.starts_with('#') {
            sections.push(Section {
                keys: spans(line).map(key_pattern).collect(),
                anchor: anchor(line),
                text: String::new(),
            });
            (in_table, paragraph) = (false, String::new());
            continue;
        }
        let section = sections.last_mut().unwrap();
        if !line.starts_with('|') {
            section.text.push_str(line);
            section.text.push('\n');
            if line.trim().is_empty() {
                paragraph_ended = true;
            } else {
                if in_table || paragraph_ended {
                    paragraph.clear();
                }
                (in_table, paragraph_ended) = (false, false);
                paragraph.push_str(line);
                paragraph.push('\n');
            }
        } else if !in_table {
            in_table = true;
            key_table = line.trim_start_matches(['|', ' ']).starts_with("Key");
            if key_table {
                tables.push(Table {
                    section: sections.len() - 1,
                    intro: format!("{paragraph}{line}"),
                    rows: Vec::new(),
                });
            }
        } else if let Some(row) = line.strip_prefix("| `").filter(|_| key_table) {
            let (first, rest) = row.split_once('|').unwrap_or((row, ""));
            tables.last_mut().unwrap().rows.push(Row {
                keys: spans(&format!("`{first}")).map(key_pattern).collect(),
                text: rest.to_owned(),
            });
        } else if !key_table {
            section.text.push_str(line);
            section.text.push('\n');
        }
    }
    (sections, tables)
}

/// Each table's scopes, the keys its bare rows sit under. The first rule that names a key with keys
/// under it wins: the keys on the paragraph or header row before the table, under the heading's
/// key; the heading's key; the key of a row that links to the table's section or says "see below"
/// just before it; the root.
fn scopes(
    sections: &[Section],
    tables: &[Table],
    paths: &BTreeSet<Vec<String>>,
) -> Vec<Vec<Vec<String>>> {
    let holds_keys = |pattern: &[String]| {
        paths
            .iter()
            .any(|path| (1..path.len()).any(|end| names_key(pattern, &path[..end])))
    };
    let fixed: Vec<Option<Vec<Vec<String>>>> = tables
        .iter()
        .map(|table| {
            let heading = sections[table.section]
                .keys
                .iter()
                .find(|key| holds_keys(key))
                .cloned();
            let base = heading.clone().unwrap_or_default();
            let named: Vec<_> = spans(&table.intro)
                .map(|span| [base.clone(), key_pattern(span)].concat())
                .filter(|key| key.len() > base.len() && holds_keys(key))
                .collect();
            if named.is_empty() {
                heading.map(|key| vec![key])
            } else {
                Some(named)
            }
        })
        .collect();
    let root = vec![Vec::new()];
    let mut scopes: Vec<_> = fixed
        .iter()
        .map(|scope| scope.clone().unwrap_or_else(|| root.clone()))
        .collect();
    for _ in 0..tables.len() {
        let mut next = scopes.clone();
        for (target, table) in tables
            .iter()
            .enumerate()
            .filter(|(at, _)| fixed[*at].is_none())
        {
            let link = &format!("(#{})", sections[table.section].anchor);
            let parents: Vec<_> = tables
                .iter()
                .enumerate()
                .filter(|(at, _)| *at != target)
                .flat_map(|(at, above)| {
                    let below = (at + 1..tables.len()).find(|later| fixed[*later].is_none());
                    let scopes = &scopes[at];
                    above
                        .rows
                        .iter()
                        .filter(move |row| {
                            row.text.contains(link)
                                || (below == Some(target)
                                    && row.text.to_lowercase().contains("see below"))
                        })
                        .flat_map(move |row| {
                            scopes.iter().map(|scope| qualify(scope, &row.keys[0]))
                        })
                })
                .collect();
            next[target] = if parents.is_empty() {
                root.clone()
            } else {
                parents
            };
        }
        if next == scopes {
            break;
        }
        scopes = next;
    }
    scopes
}

/// The key `name` names in a table scoped to `scope`.
fn qualify(scope: &[String], name: &[String]) -> Vec<String> {
    if name.starts_with(scope) {
        name.to_vec()
    } else {
        [scope, name].concat()
    }
}

/// A page's entries: each row's keys, qualified by its table's scope, with its other cells, and
/// each heading's keys with the text of its section.
fn key_entries(page: &str, paths: &BTreeSet<Vec<String>>) -> Vec<(Vec<Vec<String>>, String)> {
    let (sections, tables) = page_parts(page);
    let scopes = scopes(&sections, &tables, paths);
    let rows = tables.iter().zip(&scopes).flat_map(|(table, scopes)| {
        table.rows.iter().map(|row| {
            let keys = scopes
                .iter()
                .flat_map(|scope| row.keys.iter().map(|key| qualify(scope, key)))
                .collect();
            (keys, row.text.clone())
        })
    });
    let headings = sections
        .iter()
        .map(|section| (section.keys.clone(), section.text.clone()));
    rows.chain(headings).collect()
}

/// Whether `page` gives the key at `path`: as a row or heading of its own, as a dotted row
/// under it, or named in its parent's row or section.
fn gives_key(page: &str, entries: &[(Vec<Vec<String>>, String)], path: &[String]) -> bool {
    let key = path.last().unwrap();
    let own = entries
        .iter()
        .flat_map(|(keys, _)| keys)
        .any(|name| names_key_or_under(name, path));
    let quoted = format!("`{key}`");
    match path {
        [parent @ .., _] if !parent.is_empty() => {
            own || entries.iter().any(|(keys, text)| {
                keys.iter().any(|name| names_key(name, parent)) && text.contains(&quoted)
            })
        }
        _ => own || page.contains(&format!("`[{key}]`")) || page.contains(&format!("`[[{key}]]`")),
    }
}

#[test]
fn every_config_schema_has_a_reference_page() {
    let folder = reference().join("../schemas/config");
    let found: BTreeSet<String> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    let listed: BTreeSet<String> = KEY_PAGES
        .iter()
        .map(|(schema, _)| schema.to_string())
        .collect();
    assert_eq!(
        found, listed,
        "KEY_PAGES must name each schema in docs/schemas/config/ with its reference page"
    );
}

#[test]
fn each_reference_page_gives_every_key_its_schema_accepts() {
    let read_schema = |schema: &str| -> serde_json::Value {
        let path = reference().join(format!("../schemas/config/{schema}.json"));
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    };
    let mut missing = Vec::new();
    for (schema, page) in KEY_PAGES {
        let on_page: BTreeSet<Vec<String>> = KEY_PAGES
            .iter()
            .filter(|(_, other)| *other == page)
            .flat_map(|(other, _)| key_paths(&read_schema(other)))
            .collect();
        let text = fs::read_to_string(reference().join(page)).unwrap();
        let entries = key_entries(&text, &on_page);
        for key in key_paths(&read_schema(schema)) {
            if !gives_key(&text, &entries, &key) {
                missing.push(format!(
                    "{page} misses `{}` of {schema}.json",
                    key.join(".")
                ));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "{missing:#?}\nA bare row counts under its table's key: the heading's, one on the line \
         before the table, or that of a row that links to the table's section or says see below."
    );
}
