#[allow(dead_code)]
mod harness;

mod conform;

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

/// Each `<!-- example: <path> -->` line is followed by a code block that holds that file of
/// `docs/reference/examples/` exactly, and every example file is shown somewhere.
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

/// Each path literal under `/api` or `/hooks` in the server's source, outside its tests.
fn served_paths() -> BTreeSet<String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../priory-core/src/serve.rs");
    let source = fs::read_to_string(source).unwrap();
    let source = source.split("#[cfg(test)]").next().unwrap();
    ["\"/api", "\"/hooks"]
        .iter()
        .flat_map(|start| source.match_indices(start))
        .map(|(at, _)| source[at + 1..].split('"').next().unwrap().to_owned())
        .collect()
}

/// The paths of `serve.md`'s endpoint table, each without its method, its query and anything
/// from its first `{` placeholder on.
fn documented_paths(page: &str) -> BTreeSet<String> {
    page.lines()
        .skip_while(|line| !line.starts_with("| Endpoint |"))
        .take_while(|line| line.starts_with('|'))
        .flat_map(|line| {
            line.split('|')
                .nth(1)
                .unwrap()
                .split('`')
                .skip(1)
                .step_by(2)
        })
        .map(|span| span.trim_start_matches("POST "))
        .map(|path| path.split(['?', '{']).next().unwrap().to_owned())
        .collect()
}

#[test]
fn the_serve_page_lists_every_endpoint_and_nothing_else() {
    let page = fs::read_to_string(reference().join("serve.md")).unwrap();
    let documented = documented_paths(&page);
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
        "serve.md misses these paths: {missing:#?}"
    );
    let unknown: Vec<_> = documented.difference(&served).collect();
    assert!(
        unknown.is_empty(),
        "serve.md lists paths the server does not serve: {unknown:#?}"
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
const KEY_PAGES: [(&str, &str); 16] = [
    ("factory", "factory.md"),
    ("triage-cases", "factory.md"),
    ("workflow", "workflows.md"),
    ("agent", "agents.md"),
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

/// A key as a page writes it, without brackets and placeholders: `spent[].model` and
/// `[caps.usage.<window>]` become `spent.model` and `caps.usage`.
fn bare_key(span: &str) -> String {
    let mut bare = String::new();
    let mut placeholder = false;
    for c in span.chars() {
        match c {
            '<' => placeholder = true,
            '>' => placeholder = false,
            '[' | ']' => {}
            _ if !placeholder => bare.push(c),
            _ => {}
        }
    }
    bare.replace("..", ".").trim_matches('.').to_owned()
}

/// A page's entries: each table row's first-cell keys with its other cells, and each heading's
/// keys with the text of its section.
fn key_entries(page: &str) -> Vec<(Vec<String>, String)> {
    let spans = |text: &str| text.split('`').skip(1).step_by(2).map(bare_key).collect();
    let mut entries: Vec<(Vec<String>, String)> = Vec::new();
    let mut section = None;
    for line in page.lines() {
        if line.starts_with('#') {
            entries.push((spans(line), String::new()));
            section = Some(entries.len() - 1);
        } else if let Some(row) = line.strip_prefix("| `") {
            let (first, rest) = row.split_once('|').unwrap_or((row, ""));
            entries.push((spans(&format!("`{first}")), rest.to_owned()));
        } else if let Some(index) = section {
            entries[index].1.push_str(line);
            entries[index].1.push('\n');
        }
    }
    entries
}

/// Whether `page` gives the key at `path`: as a row or heading of its own, as a dotted row
/// under it, or named in its parent's row or section.
fn gives_key(page: &str, entries: &[(Vec<String>, String)], path: &[String]) -> bool {
    let key = path.last().unwrap();
    let full = path.join(".");
    let names = |name: &str, key: &str| name == key || name.ends_with(&format!(".{key}"));
    let own = entries.iter().flat_map(|(keys, _)| keys).any(|name| {
        names(name, key)
            || name == &full
            || name.starts_with(&format!("{key}."))
            || name.starts_with(&format!("{full}."))
    });
    let quoted = format!("`{key}`");
    match path {
        [.., parent, _] => {
            own || entries.iter().any(|(keys, rest)| {
                keys.iter().any(|name| names(name, parent)) && rest.contains(&quoted)
            })
        }
        _ => own || page.contains(&format!("`[{key}]`")) || page.contains(&format!("`[[{key}]]`")),
    }
}

#[test]
fn each_reference_page_gives_every_key_its_schema_accepts() {
    let mut missing = Vec::new();
    for (schema, page) in KEY_PAGES {
        let path = reference().join(format!("../schemas/config/{schema}.json"));
        let schema_value: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        let text = fs::read_to_string(reference().join(page)).unwrap();
        let entries = key_entries(&text);
        for key in key_paths(&schema_value) {
            if !gives_key(&text, &entries, &key) {
                missing.push(format!(
                    "{page} misses `{}` of {schema}.json",
                    key.join(".")
                ));
            }
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}
