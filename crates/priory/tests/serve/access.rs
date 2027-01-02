//! The access table: how each documented endpoint answers with no token, a wrong token and the
//! token, how each person's command answers in a run's shell and in a person's, and which MCP tools
//! each server lists. `access.md` holds today's answers.

use super::*;
use priory_factory::outside::{OutsideTool, SocketLine};
use std::collections::BTreeSet;

const TABLE: &str = "tests/serve/access.md";

/// Every hook on, so each hook path answers as a configured one does.
const SETTINGS: &str = "name = \"demo\"\n\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\nweb = true\n\n\
    [webhooks.github]\nsecret_env = \"TEST_SECRET\"\n\n[webhooks.linear]\nsecret_env = \"TEST_SECRET\"\n\n\
    [webhooks.sentry]\nsecret_env = \"TEST_SECRET\"\n\n[webhooks.figma]\nsecret_env = \"TEST_SECRET\"\n\n\
    [webhooks.cloudwatch]\nsecret_env = \"TEST_SECRET\"\n\n[webhooks.honeycomb]\nsecret_env = \"TEST_SECRET\"\n\n\
    [webhooks.intercom]\nsecret_env = \"TEST_SECRET\"\nworkspace = \"a86dr8yl\"\n";

/// The value each path placeholder of the serve pages takes. No task, ask or run exists.
const PLACES: &[(&str, &str)] = &[
    ("{id}", "99"),
    ("{runner}", "other"),
    ("{key}", "ENG-1"),
    ("{run}", "99"),
    ("{owner}", "owner"),
    ("{name}", "repo"),
    ("{number}", "7"),
    ("{call}", "0f8fad5b-d9cb-469f-a165-70867728950e"),
    ("{ask}", "99"),
    ("{n}", "0"),
    ("{trigger}", "nightly"),
    ("{task}", "99"),
    ("{comment}", "1"),
    ("{draft}", "1"),
    ("{seq}", "1"),
    ("{step}", "1"),
    ("{act}", "cancel"),
];

/// The arguments each person's command gets after its words, aimed at a task or ask that does not
/// exist, so a person's call reaches the daemon and changes nothing it holds.
const ARGUMENTS: &[(&str, &[&str])] = &[
    ("answer", &["--revision", "1", "99", "yes"]),
    ("dismiss", &["--revision", "1", "99"]),
    ("resume", &["99"]),
    ("cancel", &["99"]),
    ("revive", &["99"]),
    ("fresh", &["99"]),
    ("release", &["99"]),
    ("say", &["99", "hello"]),
    ("unsay", &["99", "1"]),
    ("hold", &["99", "--reason", "later"]),
    ("overturn", &["99", "no"]),
    ("move", &["99", "--top"]),
    ("preview", &["99"]),
    ("autopilot", &["off"]),
    ("seen", &[]),
    ("snooze", &["ask", "99", "--for", "1h"]),
    ("ack", &["ask", "99"]),
    ("report pick", &["1", "a", "--expected", "1"]),
    ("report resolve", &["1"]),
    ("report reopen", &["1"]),
    ("subscribe", &["99", "github:owner/repo#1"]),
    ("unsubscribe", &["99", "github:owner/repo#1"]),
    ("todo add", &["call the vendor"]),
    ("todo done", &["99"]),
    ("label", &["99", "wrong", "--clear"]),
    ("batch edit", &["99", "--expected", "1", "--drop", "e1"]),
    ("handover", &["99"]),
    ("deliver", &["99", "--clear"]),
    ("claim", &["github:owner/repo#1"]),
    ("hook SessionEnd", &["--outside"]),
];

/// Each `METHOD /path` the serve pages document, with `GET` where an endpoint table names none.
fn documented() -> BTreeSet<(String, String)> {
    let mut found = BTreeSet::new();
    for page in ["serve.md", "serve-writes.md"] {
        let text = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../docs/reference")
                .join(page),
        )
        .unwrap();
        let mut in_table = false;
        for line in text.lines() {
            in_table = line.starts_with("| Endpoint |") || (in_table && line.starts_with('|'));
            let spans: Vec<&str> = match line.strip_prefix("### `") {
                Some(heading) => heading.split('`').take(1).collect(),
                None if in_table => line
                    .split('|')
                    .nth(1)
                    .unwrap()
                    .split('`')
                    .skip(1)
                    .step_by(2)
                    .collect(),
                None => continue,
            };
            for span in spans {
                let (method, path) = match span.split_once(' ') {
                    Some((method, path)) => (method, path),
                    None => ("GET", span),
                };
                if path.starts_with("/api") || path.starts_with("/hooks") {
                    let path = path.trim_end_matches("...");
                    let path = path.split(['?', '[']).next().unwrap();
                    found.insert((method.to_owned(), path.to_owned()));
                }
            }
        }
    }
    found
}

/// The web view's files that `serve-web.md` lists by a whole path, and two pages. A file under a
/// hash, such as `/chart.<hash>.js`, passes the same rule.
fn web_files() -> Vec<String> {
    let text = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/reference/serve-web.md"),
    )
    .unwrap();
    let mut in_table = false;
    let mut files: Vec<String> = text
        .lines()
        .filter(|line| {
            in_table = line.starts_with("| Path |") || (in_table && line.starts_with('|'));
            in_table
        })
        .filter_map(|line| line.strip_prefix("| `/"))
        .filter_map(|rest| rest.split('`').next())
        .filter(|path| !path.contains('<'))
        .map(|path| format!("/{path}"))
        .collect();
    files.extend(["/".to_owned(), "/asks/42".to_owned()]);
    files
}

fn concrete(template: &str) -> String {
    let path = PLACES
        .iter()
        .fold(template.to_owned(), |path, (place, value)| {
            path.replace(place, value)
        });
    assert!(
        !path.contains(['{', '<']),
        "no value for a placeholder of {template}"
    );
    path
}

/// The status of `method` on `path`, sent with `token`, with an empty JSON body on a write.
fn status(address: &str, method: &str, path: &str, token: Option<&str>) -> u16 {
    let auth = token.map_or(String::new(), |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    let body = match method {
        "POST" => "Content-Type: application/json\r\nContent-Length: 2\r\n\r\n{}",
        _ => "\r\n",
    };
    let head =
        format!("{method} {path} HTTP/1.1\r\nHost: {address}\r\n{auth}Connection: close\r\n{body}");
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    stream.write_all(head.as_bytes()).unwrap();
    // A font or an icon is not UTF-8.
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    String::from_utf8_lossy(&response[9..12]).parse().unwrap()
}

fn endpoint_rows(address: &str) -> Vec<String> {
    let mut requests: Vec<(String, String)> = documented().into_iter().collect();
    let hooks: Vec<_> = requests
        .iter()
        .filter(|(_, path)| path.starts_with("/hooks"))
        .map(|(_, path)| ("HEAD".to_owned(), path.clone()))
        .collect();
    requests.extend(hooks);
    requests.extend(web_files().into_iter().map(|path| ("GET".to_owned(), path)));
    requests
        .iter()
        .map(|(method, template)| {
            let path = concrete(template);
            let [none, wrong, token] = [None, Some("wrong-token"), Some(TOKEN)]
                .map(|token| status(address, method, &path, token));
            format!("| `{method} {template}` | {none} | {wrong} | {token} |")
        })
        .collect()
}

/// Every person's command: the words of each line only a person sends, and of each outside tool
/// only a person calls.
fn person_commands() -> BTreeSet<String> {
    let lines = SocketLine::ALL
        .into_iter()
        .flat_map(|line| line.words().iter().map(|words| words.join(" ")));
    let tools = OutsideTool::ALL
        .into_iter()
        .filter_map(OutsideTool::person)
        .map(|words| words.join(" "));
    lines.chain(tools).collect()
}

/// How `priory <command>` ends: `refused` when it names a run's shell, else its exit code.
fn ended(setup: &Setup, command: &str, in_run: bool) -> String {
    let arguments = ARGUMENTS
        .iter()
        .find(|(words, _)| *words == command)
        .unwrap_or_else(|| panic!("give `{command}` its arguments in ARGUMENTS"))
        .1;
    let mut priory = setup.command();
    priory.env_remove("TEST_TOKEN");
    priory
        .args(command.split(' '))
        .args(arguments)
        .stdin(Stdio::null());
    if in_run {
        priory.env("PRIORY_SESSION", "run-session");
    }
    let output = within(priory, Duration::from_secs(60));
    let stderr = String::from_utf8_lossy(&output.stderr);
    if stderr.contains("only a person runs it") || stderr.contains("this call comes from a run") {
        return "refused".to_owned();
    }
    output
        .status
        .code()
        .map_or("killed".to_owned(), |code| format!("exit {code}"))
}

/// The tools `priory mcp <args>` lists to a process that holds no token.
fn tools(setup: &Setup, args: &[&str]) -> BTreeSet<String> {
    let mut mcp = setup.command();
    mcp.arg("mcp")
        .args(args)
        .env_remove("TEST_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    let mut child = mcp.spawn().unwrap();
    let requests = concat!(
        r#"{"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}}"#,
        "\n",
        r#"{"jsonrpc": "2.0", "id": 1, "method": "tools/list"}"#,
        "\n",
    );
    child
        .stdin
        .take()
        .unwrap()
        .write_all(requests.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let reply = String::from_utf8(output.stdout).unwrap();
    let reply: Value = serde_json::from_str(reply.lines().last().unwrap()).unwrap();
    reply["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn every_endpoint_command_and_tool_answers_as_the_access_table_says() {
    let mut setup = Setup::new("access", SETTINGS);
    let address = setup.start(&["daemon", &setup.factory()]);

    let mut table = vec![
        "# Access table".to_owned(),
        String::new(),
        "How today's build answers each request. `access.rs` writes this file: run".to_owned(),
        "`PRIORY_UPDATE_ACCESS=1 cargo test -p priory --test serve -- access` after an intended change.".to_owned(),
        String::new(),
        "## Endpoints".to_owned(),
        String::new(),
        "Each endpoint of the serve pages, sent to `priory daemon` with no task, ask or run, and".to_owned(),
        "an empty JSON body on a write. Every hook is configured, and no request is signed.".to_owned(),
        String::new(),
        "| Request | No token | Wrong token | Token |".to_owned(),
        "| ------- | -------- | ----------- | ----- |".to_owned(),
    ];
    let rows = endpoint_rows(&address);
    let open: Vec<_> = rows
        .iter()
        .filter(|row| row.contains(" /api") && !row.contains("| 401 | 401 |"))
        .collect();
    assert!(open.is_empty(), "these answer without the token: {open:#?}");
    table.extend(rows);
    table.extend([
        String::new(),
        "## Person's commands".to_owned(),
        String::new(),
        "Each command whose line only a person sends, with no token in its environment, run where"
            .to_owned(),
        "`PRIORY_SESSION` is set, as in a run's shell, and where it is not, as in a person's."
            .to_owned(),
        String::new(),
        "| Command | Run's shell | Person's shell |".to_owned(),
        "| ------- | ----------- | -------------- |".to_owned(),
    ]);
    for command in person_commands() {
        let run = ended(&setup, &command, true);
        let person = ended(&setup, &command, false);
        assert_ne!(person, "refused", "priory {command} refuses a person");
        table.push(format!("| `priory {command}` | {run} | {person} |"));
    }
    let session = tools(&setup, &["--session", "run-session"]);
    let outside = tools(&setup, &["--outside"]);
    table.extend([
        String::new(),
        "## MCP tools".to_owned(),
        String::new(),
        "The tools each server lists to a process that holds no token. `--session` names the run"
            .to_owned(),
        "the calls act for.".to_owned(),
        String::new(),
        "| Tool | `priory mcp --session ID` | `priory mcp --outside` |".to_owned(),
        "| ---- | ------------------------ | ---------------------- |".to_owned(),
    ]);
    for tool in session.union(&outside) {
        let mark = |listed: &BTreeSet<String>| if listed.contains(tool) { "listed" } else { "-" };
        table.push(format!(
            "| `{tool}` | {} | {} |",
            mark(&session),
            mark(&outside)
        ));
    }
    let text = table.join("\n") + "\n";

    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(TABLE);
    if std::env::var_os("PRIORY_UPDATE_ACCESS").is_some() {
        fs::write(&file, &text).unwrap();
    }
    let kept = fs::read_to_string(&file).unwrap_or_default();
    assert!(
        kept == text,
        "{TABLE} differs from today's answers: run \
         `PRIORY_UPDATE_ACCESS=1 cargo test -p priory --test serve -- access` and read the diff.\n{}",
        server_log_tail(&mut setup)
    );
}

fn server_log_tail(setup: &mut Setup) -> String {
    let log = setup.server_log();
    log.lines().rev().take(20).collect::<Vec<_>>().join("\n")
}
