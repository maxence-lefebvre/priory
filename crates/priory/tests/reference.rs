#[allow(dead_code)]
mod harness;

mod conform;

use serde_json::Value;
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
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("reference-edge");
    let mut disagree = Vec::new();
    for (file, schema, text) in cases.into_iter().chain(shares).chain(sizes) {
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

/// The field names in a table row's first cell: each backticked word of lowercase letters and `_`.
fn row_fields(row: &str) -> impl Iterator<Item = String> + '_ {
    let cell = row.split('|').nth(1).unwrap_or_default();
    cell.split('`')
        .skip(1)
        .step_by(2)
        .filter(|name| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|char| char.is_ascii_lowercase() || char == '_')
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
