#[allow(dead_code)]
mod harness;

use herdr_bus::{Bus, Message};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

const WORKFLOW: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "done", failed = "stop" }
"#;

const AGENT: &str = "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\n+++\n";

/// A factory on a bus and a Priory home under the test's own directory. Dropping it stops the
/// gateway it started.
struct Setup {
    dir: PathBuf,
    gateway: Option<Child>,
}

impl Setup {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("gateway")
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        let files = [
            ("factory/factory.toml", "name = \"demo\"\n"),
            ("factory/agents/implementer/agent.md", AGENT),
            ("factory/workflows/implement.toml", WORKFLOW),
        ];
        for (path, content) in files {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        Setup { dir, gateway: None }
    }

    fn command(&self, now: &str) -> Command {
        let mut command = harness::priory();
        command
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join("home"))
            .env("PRIORY_NOW", now);
        command
    }

    fn factory(&self) -> String {
        self.dir.join("factory").to_str().unwrap().to_owned()
    }

    /// Makes a grant at `now` that lasts `span`, and returns its id and token.
    fn grant(&self, now: &str, span: &str) -> (String, String) {
        let output = self
            .command(now)
            .args(["gateway", "grant", &self.factory(), "--for", span])
            .output()
            .unwrap();
        let made: Value = serde_json::from_slice(&succeeded(&output).stdout).unwrap();
        (
            made["grant"].as_str().unwrap().to_owned(),
            made["token"].as_str().unwrap().to_owned(),
        )
    }

    fn revoke(&self, now: &str, grant: &str) {
        let output = self
            .command(now)
            .args(["gateway", "revoke", &self.factory(), grant])
            .output()
            .unwrap();
        succeeded(&output);
    }

    /// Starts the gateway with its clock at `now` and the cloud key `KEY`, and returns the address
    /// it listens on.
    fn start(&mut self, now: &str) -> String {
        self.start_with_key(now, KEY)
    }

    /// Starts the gateway as `start` does, with the cloud key `key`.
    fn start_with_key(&mut self, now: &str, key: &str) -> String {
        self.start_saying(now, Some(key)).0
    }

    /// Starts the gateway as `start` does, with the cloud key `key` or none, and returns the
    /// address it listens on and what it printed before.
    fn start_saying(&mut self, now: &str, key: Option<&str>) -> (String, String) {
        let mut command = self.command(now);
        if let Some(key) = key {
            command.env("PRIORY_CLOUD_KEY", key);
        }
        let mut child = command
            .args(["gateway", &self.factory(), "--listen", "127.0.0.1:0"])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stderr = BufReader::new(child.stderr.take().unwrap());
        self.gateway = Some(child);
        let mut said = String::new();
        loop {
            let mut line = String::new();
            assert!(
                stderr.read_line(&mut line).unwrap() > 0,
                "the gateway exited before it listened: {said}"
            );
            if let Some(address) = line.trim().strip_prefix("priory: serving on http://") {
                let mut log = fs::File::create(self.dir.join("gateway.log")).unwrap();
                std::thread::spawn(move || std::io::copy(&mut stderr, &mut log));
                return (address.to_owned(), said);
            }
            said.push_str(&line);
        }
    }

    fn audit(&self) -> Vec<Value> {
        fs::read_to_string(self.dir.join("home/diocese-gateway.audit.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        if let Some(mut gateway) = self.gateway.take() {
            let _ = gateway.kill();
            let _ = gateway.wait();
        }
        if std::thread::panicking() {
            let log = fs::read_to_string(self.dir.join("gateway.log")).unwrap_or_default();
            eprintln!("gateway stderr:\n{log}");
        }
    }
}

fn succeeded(output: &Output) -> &Output {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

/// Posts one JSON-RPC message to `/mcp` and returns the status and the body.
fn call(address: &str, token: Option<&str>, message: &Value) -> (u16, String) {
    let body = message.to_string();
    let (status, _, body) = send(address, "POST", token, body.len(), &body);
    (status, body)
}

/// Sends one request to `/mcp` that announces `length` body bytes and sends `body`, and returns
/// the status, the head and the body of the reply.
fn send(
    address: &str,
    method: &str,
    token: Option<&str>,
    length: usize,
    body: &str,
) -> (u16, String, String) {
    let auth = token.map_or(String::new(), |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    let length = match method {
        "POST" => format!("Content-Type: application/json\r\nContent-Length: {length}\r\n"),
        _ => String::new(),
    };
    let mut stream = TcpStream::connect(address).unwrap();
    write!(
        stream,
        "{method} /mcp HTTP/1.1\r\nHost: {address}\r\n{auth}{length}Connection: close\r\n\r\n{body}",
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let status = response[9..12].parse().unwrap();
    let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
    (status, head.to_owned(), body.to_owned())
}

/// The cloud key the gateway holds, as the cloud environment does.
const KEY: &str = "5e55105e55105e55105e55105e55105e";

/// Posts one JSON-RPC message to `/mcp` as a cloud session does, with `key` and its session's id
/// `session`, and returns the status and the body.
fn session_call(address: &str, key: &str, session: &str, message: &Value) -> (u16, String) {
    let body = message.to_string();
    let mut stream = TcpStream::connect(address).unwrap();
    write!(
        stream,
        "POST /mcp HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {key}\r\nX-Priory-Session: {session}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let status = response[9..12].parse().unwrap();
    let body = response.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    (status, body.to_owned())
}

/// Publishes grant `grant` of cloud run 1, bound to cloud session `session`, as its runner does.
fn grant_session(bus: &Bus, grant: &str, session: &str) {
    let data = json!({ "grant": grant, "session": session, "seconds": 3600, "task": null,
        "run": 1, "runner": null });
    bus.publish("factory.intake", &Message::new("priory.run.granted", data))
        .unwrap();
}

#[test]
fn gateway_takes_the_cloud_key_with_a_granted_session_refuses_a_wrong_key_and_an_unknown_session_and_stops_an_ended_run()
 {
    let mut setup = Setup::new("cloud-key");
    // A grant by hand declares the log's output.
    setup.grant("2026-11-26T12:00:00Z", "1h");
    let bus = Bus::open(&setup.dir.join("bus.db")).unwrap();
    grant_session(&bus, "live", "session_01Live");
    grant_session(&bus, "ended", "session_01Ended");
    setup.revoke("2026-11-26T12:00:00Z", "ended");
    let address = setup.start("2026-11-26T12:00:30Z");
    let initialize = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-11-25" } });

    let (status, body) = session_call(&address, KEY, "cse_01Live", &whoami());

    assert_eq!(status, 200, "{body}");
    assert!(body.contains("run grant live"), "{body}");
    let wrong = "0123456789abcdef0123456789abcdef";
    for (key, session, message) in [
        (wrong, "cse_01Live", whoami()),
        (wrong, "cse_01Live", initialize.clone()),
        (wrong, "cse_01Ended", whoami()),
        (KEY, "cse_01Unknown", whoami()),
        (KEY, "session_01Live", whoami()),
    ] {
        let (status, body) = session_call(&address, key, session, &message);
        assert_eq!(status, 401, "{key} {session}: {body}");
        assert!(!body.contains("last run ended"), "{body}");
    }
    // A session with the right key whose run ended reads that it should stop.
    assert_run_is_over(&address, "cse_01Ended", "ended");
    // A session connects before its runner's grant reaches the gateway, and lists the tools.
    let (status, body) = session_call(&address, KEY, "cse_01Unknown", &initialize);
    assert_eq!(status, 200, "{body}");
    // The key is no grant's token without a session.
    let (status, _) = call(&address, Some(KEY), &whoami());
    assert_eq!(status, 401);
    let refused = outcomes(&setup.audit(), 401).join("\n");
    for why in [
        "the cloud key is wrong",
        "no run grant names cloud session session_01Unknown",
        "X-Priory-Session: cse_<id>",
    ] {
        assert!(refused.contains(why), "{why}: {refused}");
    }
    assert!(!refused.contains("run grant ended"), "{refused}");
    assert!(!refused.contains(KEY), "{refused}");
    assert_eq!(
        outcomes(&setup.audit(), 200)
            .iter()
            .filter(|outcome| **outcome == "ended")
            .count(),
        1
    );

    // A grant the log took now has expired by a clock a day later.
    let mut later = Setup::new("cloud-key-expired");
    later.grant("2026-11-26T12:00:00Z", "1h");
    let bus = Bus::open(&later.dir.join("bus.db")).unwrap();
    let data = json!({ "grant": "expired", "session": "session_01Expired", "seconds": 60,
        "task": null, "run": 2, "runner": null });
    bus.publish("factory.intake", &Message::new("priory.run.granted", data))
        .unwrap();
    let tomorrow = (jiff::Timestamp::now() + jiff::SignedDuration::from_hours(24)).to_string();
    let address = later.start(&tomorrow);
    assert_run_is_over(&address, "cse_01Expired", "expired");
    let (status, body) = session_call(&address, wrong, "cse_01Expired", &whoami());
    assert_eq!(status, 401, "{body}");
    assert!(!body.contains("last run ended"), "{body}");
}

/// Asserts that a tool call of `session` with the right key reads that the run of `grant` is over.
fn assert_run_is_over(address: &str, session: &str, grant: &str) {
    let (status, body) = session_call(address, KEY, session, &whoami());
    assert_eq!(status, 200, "{session}: {body}");
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["id"], 3, "{body}");
    assert_eq!(reply["result"]["isError"], true, "{body}");
    assert_eq!(
        reply["result"]["content"][0]["text"],
        format!(
            "This cloud session's last run ended. If you were just given new work, wait a minute and call again. If it still says this, stop and push nothing more. (Run grant {grant} ended.)"
        ),
        "{body}"
    );
}

#[test]
fn gateway_takes_a_cloud_key_in_upper_case_as_the_cloud_environment_sends_it() {
    let mut setup = Setup::new("cloud-key-upper");
    setup.grant("2026-11-26T12:00:00Z", "1h");
    let bus = Bus::open(&setup.dir.join("bus.db")).unwrap();
    grant_session(&bus, "live", "session_01Live");
    let upper = KEY.to_ascii_uppercase();
    let address = setup.start_with_key("2026-11-26T12:00:30Z", &upper);
    let initialize = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-11-25" } });

    let (connected, connect) = session_call(&address, &upper, "cse_01Live", &initialize);
    let (called, body) = session_call(&address, &upper, "cse_01Live", &whoami());

    assert_eq!(connected, 200, "{connect}");
    assert_eq!(called, 200, "{body}");
    assert!(body.contains("run grant live"), "{body}");
}

fn outcomes(audit: &[Value], status: u16) -> Vec<&str> {
    audit
        .iter()
        .filter(|line| line["status"] == status)
        .map(|line| line["outcome"].as_str().unwrap())
        .collect()
}

/// The messages of type `kind` on the bus, oldest first.
fn on_bus(bus: &Bus, kind: &str) -> Vec<Value> {
    let query = herdr_bus::MessageQuery {
        output: None,
        connection: None,
        before: None,
        limit: 1000,
    };
    let mut found: Vec<Value> = bus
        .messages(&query)
        .unwrap()
        .into_iter()
        .filter(|stored| stored.message.kind == kind)
        .map(|stored| stored.message.data)
        .collect();
    found.reverse();
    found
}

/// Publishes a grant of cloud run 1 for `token`, as its runner does, and returns its id.
fn grant_run(bus: &Bus, token: &str) -> String {
    let hash: String = Sha256::digest(token.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let data = json!({ "grant": "run-grant", "hash": hash, "seconds": 3600, "task": null,
        "run": 1, "runner": null });
    bus.publish("factory.intake", &Message::new("priory.run.granted", data))
        .unwrap();
    "run-grant".to_owned()
}

/// A runner that replies "applied" to each call on the bus until `stop` is set.
fn reply_to_calls(path: PathBuf, stop: std::sync::Arc<std::sync::atomic::AtomicBool>) {
    let bus = Bus::open(&path).unwrap();
    let mut replied = std::collections::HashSet::new();
    while !stop.load(std::sync::atomic::Ordering::Relaxed) {
        for called in on_bus(&bus, "priory.run.called") {
            let call = called["call"].as_str().unwrap().to_owned();
            if replied.insert(call.clone()) {
                let data = json!({ "call": call, "grant": called["grant"], "text": "applied",
                    "error": false });
                bus.publish("factory.intake", &Message::new("priory.run.replied", data))
                    .unwrap();
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

fn tool_call(tool: &str, arguments: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/call",
        "params": { "name": tool, "arguments": arguments } })
}

/// The text of a tool call's reply, and whether it is an error.
fn called(address: &str, token: &str, message: &Value) -> (bool, String) {
    let (status, body) = call(address, Some(token), message);
    assert_eq!(status, 200, "{body}");
    let reply: Value = serde_json::from_str(&body).unwrap();
    let result = &reply["result"];
    (
        result["isError"] == true,
        result["content"][0]["text"].as_str().unwrap().to_owned(),
    )
}

fn whoami() -> Value {
    json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": { "name": "whoami", "arguments": {} } })
}

/// A request `method` of revision 2026-07-28, with the `_meta` every such request carries.
fn modern(method: &str, version: &str, mut params: Value) -> Value {
    params["_meta"] = json!({ "io.modelcontextprotocol/protocolVersion": version,
        "io.modelcontextprotocol/clientCapabilities": {} });
    json!({ "jsonrpc": "2.0", "id": 9, "method": method, "params": params })
}

/// Posts `message` with `token` and the header lines `headers`, and returns the status and the reply.
fn modern_call(address: &str, token: &str, headers: &[&str], message: &Value) -> (u16, Value) {
    let body = message.to_string();
    let headers: String = headers.iter().map(|line| format!("{line}\r\n")).collect();
    let mut stream = TcpStream::connect(address).unwrap();
    write!(
        stream,
        "POST /mcp HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {token}\r\n{headers}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let status = response[9..12].parse().unwrap();
    let body = response.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    (status, serde_json::from_str(body).unwrap())
}

#[test]
fn gateway_speaks_revision_2026_07_28_when_the_headers_repeat_the_message() {
    let mut setup = Setup::new("revision");
    let (_, token) = setup.grant("2026-11-26T12:00:00Z", "1h");
    let address = setup.start("2026-11-26T12:00:30Z");
    let version = "MCP-Protocol-Version: 2026-07-28";
    let discover = modern("server/discover", "2026-07-28", json!({}));
    let whoami = modern(
        "tools/call",
        "2026-07-28",
        json!({ "name": "whoami", "arguments": {} }),
    );

    let (status, reply) = modern_call(
        &address,
        &token,
        &[version, "Mcp-Method: server/discover"],
        &discover,
    );
    assert_eq!(status, 200, "{reply}");
    assert_eq!(reply["result"]["resultType"], "complete");
    assert_eq!(reply["result"]["supportedVersions"], json!(["2026-07-28"]));
    assert_eq!(reply["result"]["capabilities"], json!({ "tools": {} }));
    // A client may encode any header value, and the gateway decodes it before comparing.
    let call = [
        version,
        "Mcp-Method: tools/call",
        "Mcp-Name: =?base64?d2hvYW1p?=",
    ];
    let (status, reply) = modern_call(&address, &token, &call, &whoami);
    assert_eq!(status, 200, "{reply}");
    assert_eq!(reply["result"]["resultType"], "complete");
    assert!(
        reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("run grant")
    );

    let unknown = modern("tools/list", "2099-01-01", json!({}));
    let listed = modern("resources/list", "2026-07-28", json!({}));
    for (headers, message, status, code) in [
        (
            &[version, "Mcp-Method: tools/call", "Mcp-Name: ask"][..],
            &whoami,
            400,
            -32020,
        ),
        (
            &[version, "Mcp-Method: tools/call"][..],
            &whoami,
            400,
            -32020,
        ),
        (&["Mcp-Method: server/discover"][..], &discover, 400, -32020),
        (
            &["MCP-Protocol-Version: 2099-01-01", "Mcp-Method: tools/list"][..],
            &unknown,
            400,
            -32022,
        ),
        (
            &[version, "Mcp-Method: resources/list"][..],
            &listed,
            404,
            -32601,
        ),
    ] {
        let (answered, reply) = modern_call(&address, &token, headers, message);
        assert_eq!(
            (answered, &reply["error"]["code"]),
            (status, &json!(code)),
            "{headers:?}: {reply}"
        );
    }
}

#[test]
fn gateway_serves_whoami_to_a_live_grant_and_refuses_and_audits_every_other_token() {
    let mut setup = Setup::new("refuses");
    let (live, token) = setup.grant("2026-11-26T12:00:00Z", "1h");
    let (revoked, revoked_token) = setup.grant("2026-11-26T12:00:00Z", "1h");
    setup.revoke("2026-11-26T12:00:00Z", &revoked);
    let (_, expired_token) = setup.grant("2026-11-26T10:00:00Z", "1m");
    let address = setup.start("2026-11-26T12:00:30Z");

    let initialize = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-11-25" } });
    let (status, body) = call(&address, Some(&token), &initialize);
    assert_eq!(status, 200, "{body}");
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["result"]["protocolVersion"], "2025-11-25");

    let list = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
    let (_, body) = call(&address, Some(&token), &list);
    let tools: Value = serde_json::from_str(&body).unwrap();
    let names: Vec<_> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names[0], "whoami");
    let mut rest = names[1..].to_vec();
    rest.sort_unstable();
    assert_eq!(rest, ["ask", "result", "wait"]);

    let (status, body) = call(&address, Some(&token), &whoami());
    assert_eq!(status, 200, "{body}");
    let text: Value = serde_json::from_str(&body).unwrap();
    let text = text["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains(&live), "{text}");
    assert!(text.contains("2026-11-26T13:00:00Z"), "{text}");

    for (token, why) in [
        (None, "Authorization: Bearer"),
        (Some("0123456789abcdef0123456789abcdef"), "no run grant"),
        (Some(expired_token.as_str()), "has expired"),
        (Some(revoked_token.as_str()), "is revoked"),
    ] {
        let (status, body) = call(&address, token, &whoami());
        assert_eq!(status, 401, "{why}: {body}");
        assert!(body.contains(why), "{why}: {body}");
    }

    let unknown = json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call",
        "params": { "name": "rm", "arguments": {} } });
    assert_eq!(call(&address, Some(&token), &unknown).0, 200);
    let notification = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    assert_eq!(call(&address, Some(&token), &notification).0, 202);

    for method in ["GET", "DELETE"] {
        let (status, head, body) = send(&address, method, Some(&token), 0, "");
        assert_eq!(status, 405, "{method}: {body}");
        assert!(!head.contains("WWW-Authenticate"), "{method}: {head}");
    }

    let audit = setup.audit();
    let refused: Vec<_> = audit.iter().filter(|line| line["status"] == 401).collect();
    assert_eq!(refused.len(), 4, "{audit:#?}");
    assert_eq!(outcomes(&audit, 202), ["notification"]);
    let served = outcomes(&audit, 200);
    assert!(
        served
            .iter()
            .any(|outcome| outcome
                .starts_with("error: the gateway serves whoami, ask, wait and result")),
        "{served:?}"
    );
    assert!(
        audit
            .iter()
            .any(|line| line["grant"] == live.as_str() && line["tool"] == "whoami")
    );
    let written = fs::read_to_string(setup.dir.join("home/diocese-gateway.audit.jsonl")).unwrap();
    for secret in [&token, &revoked_token, &expired_token] {
        assert!(!written.contains(secret.as_str()));
    }
}

#[test]
fn gateway_answers_429_past_60_calls_of_a_grant_and_10_refusals_a_minute() {
    let mut setup = Setup::new("limits");
    let (_, token) = setup.grant("2026-11-26T12:00:00Z", "1h");
    let address = setup.start("2026-11-26T12:00:30Z");
    let ping = json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" });

    for n in 1..=60 {
        let (status, body) = call(&address, Some(&token), &ping);
        assert_eq!(status, 200, "call {n}: {body}");
    }
    let (status, body) = call(&address, Some(&token), &ping);
    assert_eq!(status, 429, "{body}");

    for n in 1..=10 {
        let (status, body) = call(&address, Some("wrong"), &ping);
        assert_eq!(status, 401, "refusal {n}: {body}");
    }
    for _ in 0..20 {
        let (status, body) = call(&address, Some("wrong"), &ping);
        assert_eq!(status, 429, "{body}");
    }
    let audit = setup.audit();
    assert_eq!(outcomes(&audit, 401).len(), 10);
    let over: Vec<_> = audit
        .iter()
        .filter(|line| line["status"] == 429 && line["grant"].is_null())
        .collect();
    assert_eq!(over.len(), 1, "{audit:#?}");

    let long = format!("x{}", "é".repeat(300));
    let tool = json!({ "jsonrpc": "2.0", "id": 1, "method": long });
    let (_, valid) = setup.grant("2026-11-26T12:00:00Z", "1h");
    // The new grant reaches the gateway on its next read of the log, within a second.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while call(&address, Some(&valid), &tool).0 != 200 {
        assert!(
            std::time::Instant::now() < deadline,
            "the grant never arrived"
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let audit = setup.audit();
    let tools: Vec<_> = audit
        .iter()
        .filter_map(|line| line["tool"].as_str())
        .collect();
    assert!(tools.iter().all(|tool| tool.len() <= 64), "{tools:?}");
    assert!(tools.iter().any(|tool| tool.starts_with("xééé")));
    let echoed: Vec<_> = audit
        .iter()
        .filter_map(|line| line["outcome"].as_str())
        .filter(|outcome| outcome.contains("unknown method"))
        .collect();
    assert!(!echoed.is_empty(), "{audit:#?}");
    assert!(
        echoed.iter().all(|outcome| outcome.len() <= 103),
        "{echoed:?}"
    );
}

#[test]
fn gateway_hands_over_only_schema_arguments_of_8_kib_6_new_calls_a_minute_and_prunes_them() {
    let mut setup = Setup::new("hands");
    // A grant by hand declares the log's output.
    setup.grant("2026-11-26T12:00:00Z", "1h");
    let bus = Bus::open(&setup.dir.join("bus.db")).unwrap();
    let token = "00112233445566778899aabbccddeeff";
    let grant = grant_run(&bus, token);
    let address = setup.start("2026-11-26T12:00:30Z");
    let ask = |question: &str| {
        json!({ "question": question, "options": ["yes", "no"], "recommendation": "yes",
            "tradeoff": "It adds a box.", "rationale": "The person knows the page." })
    };

    let mut command = ask("Run it?");
    command["command"] = json!({ "argv": ["touch", "owned"] });
    let (failed, text) = called(&address, token, &tool_call("ask", command));
    assert!(failed && text.contains("takes only"), "{text}");
    let (failed, text) = called(&address, token, &tool_call("ask", ask(&"x".repeat(9000))));
    assert!(failed && text.contains("over the gateway's 8192"), "{text}");
    assert!(on_bus(&bus, "priory.run.called").is_empty());

    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let runner = {
        let (path, stop) = (setup.dir.join("bus.db"), std::sync::Arc::clone(&stop));
        std::thread::spawn(move || reply_to_calls(path, stop))
    };
    for n in 1..=6 {
        let (failed, text) = called(&address, token, &tool_call("ask", ask(&format!("Q{n}?"))));
        assert!(!failed && text == "applied", "call {n}: {text}");
    }
    let (failed, text) = called(&address, token, &tool_call("ask", ask("Q7?")));
    assert!(
        failed && text.contains("over 6 new calls a minute"),
        "{text}"
    );
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    runner.join().unwrap();
    assert_eq!(on_bus(&bus, "priory.run.called").len(), 6);

    let state = rusqlite::Connection::open(setup.dir.join("home/diocese-gateway.db")).unwrap();
    let rows = |table: &str| -> i64 {
        state
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    };
    assert_eq!((rows("calls"), rows("replies")), (6, 6));
    setup.revoke("2026-11-26T12:00:30Z", &grant);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while (rows("calls"), rows("replies")) != (0, 0) {
        assert!(std::time::Instant::now() < deadline, "never pruned");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[test]
fn gateway_hands_a_sessions_grant_to_its_feedback_run_when_no_runner_is_named() {
    let mut setup = Setup::new("renews");
    // A grant by hand declares the log's output.
    setup.grant("2026-11-26T12:00:00Z", "1h");
    let bus = Bus::open(&setup.dir.join("bus.db")).unwrap();
    // A factory without runner files names no runner, on either run of the session.
    let granted = |grant: &str, run: i64| {
        json!({ "grant": grant, "session": "session_01Fake1", "seconds": 3600,
            "task": "cli:cloud", "run": run, "runner": null })
    };
    let messages = [
        Message::new("priory.run.granted", granted("first-run", 1)),
        Message::new("priory.run.revoked", json!({ "grant": "first-run" })),
        Message::new("priory.run.granted", granted("feedback-run", 2)),
    ];
    for message in &messages {
        bus.publish("factory.intake", message).unwrap();
    }
    let address = setup.start("2026-11-26T12:00:30Z");

    let (status, body) = session_call(&address, KEY, "cse_01Fake1", &whoami());
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("feedback-run"), "{body}");
    let skipped: Vec<_> = setup
        .audit()
        .into_iter()
        .filter(|line| line["status"].is_null())
        .collect();
    assert!(skipped.is_empty(), "{skipped:?}");
}

#[test]
fn a_session_whose_feedback_grant_the_gateway_has_not_read_waits_then_its_call_passes() {
    let mut setup = Setup::new("renew-gap");
    setup.grant("2026-11-26T12:00:00Z", "1h");
    let bus = Bus::open(&setup.dir.join("bus.db")).unwrap();
    let granted = |grant: &str, run: i64| {
        json!({ "grant": grant, "session": "session_01Gap", "seconds": 3600,
            "task": "cli:cloud", "run": run, "runner": null })
    };
    bus.publish(
        "factory.intake",
        &Message::new("priory.run.granted", granted("first-run", 1)),
    )
    .unwrap();
    bus.publish(
        "factory.intake",
        &Message::new("priory.run.revoked", json!({ "grant": "first-run" })),
    )
    .unwrap();
    let address = setup.start("2026-11-26T12:00:30Z");

    // The feedback run's grant is not on the log yet: the call reads to wait, then to stop.
    assert_run_is_over(&address, "cse_01Gap", "first-run");
    bus.publish(
        "factory.intake",
        &Message::new("priory.run.granted", granted("feedback-run", 2)),
    )
    .unwrap();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let (status, body) = session_call(&address, KEY, "cse_01Gap", &whoami());
        if status == 200 && body.contains("run grant feedback-run") {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{status} {body}");
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

#[test]
fn gateway_refuses_a_body_over_64_kib_before_reading_it() {
    let mut setup = Setup::new("body");
    let address = setup.start("2026-11-26T12:00:30Z");
    let (status, _, body) = send(&address, "POST", None, 900 * 1024, "");
    assert_eq!(status, 413, "{body}");
    assert!(body.contains("64 KiB"), "{body}");
}

#[test]
fn gateway_skips_a_grant_it_cannot_record_and_still_reads_the_revocation_after_it() {
    let mut setup = Setup::new("skips");
    let (live, token) = setup.grant("2026-11-26T12:00:00Z", "1h");
    let bus = Bus::open(&setup.dir.join("bus.db")).unwrap();
    let hash: String = Sha256::digest(token.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let same_hash = json!({ "grant": "other", "hash": hash, "seconds": 3600 });
    let no_hash = json!({ "grant": "bare", "seconds": 3600 });
    for data in [same_hash, no_hash] {
        bus.publish("factory.intake", &Message::new("priory.run.granted", data))
            .unwrap();
    }
    setup.revoke("2026-11-26T12:00:00Z", &live);
    let address = setup.start("2026-11-26T12:00:30Z");

    let (status, body) = call(&address, Some(&token), &whoami());
    assert_eq!(status, 401, "{body}");
    assert!(body.contains("is revoked"), "{body}");
    let skipped: Vec<_> = setup
        .audit()
        .into_iter()
        .filter(|line| line["status"].is_null())
        .map(|line| line["outcome"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(skipped.len(), 2, "{skipped:?}");
    assert!(skipped[0].contains("UNIQUE"), "{skipped:?}");
    assert!(skipped[1].contains("no SHA-256"), "{skipped:?}");
}

#[test]
fn log_gateway_role_prints_the_roles_sql() {
    let printed = harness::priory()
        .args(["log", "gateway-role", "priory_gateway"])
        .output()
        .unwrap();
    let sql = String::from_utf8(succeeded(&printed).stdout.clone()).unwrap();
    assert_eq!(
        sql.trim_end(),
        priory_intake::log::sql::gateway_role("priory_gateway")
            .unwrap()
            .trim_end()
    );
    assert!(sql.contains("ARRAY['priory.run.called']"), "{sql}");
    assert!(sql.contains("consumer = 'priory.gateway'"), "{sql}");
}

#[test]
fn gateway_refuses_to_listen_beyond_loopback() {
    let setup = Setup::new("loopback");
    let output = setup
        .command("2026-11-26T12:00:00Z")
        .args(["gateway", &setup.factory(), "--listen", "0.0.0.0:0"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("beyond this machine"), "{stderr}");
}

#[test]
fn gateway_of_a_factory_with_the_cloud_gateway_warns_at_start_when_it_has_no_cloud_key() {
    const WARNING: &str = "[cloud] gateway = true but PRIORY_CLOUD_KEY is unset";
    let settings =
        "name = \"demo\"\n[cloud]\ngateway = true\ngateway_url = \"https://diocese.example/mcp\"\n";
    for (name, gateway, key, warns) in [
        ("no-key", true, None, true),
        ("with-key", true, Some(KEY), false),
        ("no-setting", false, None, false),
    ] {
        let mut setup = Setup::new(&format!("start-{name}"));
        if gateway {
            fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
        }
        setup.grant("2026-11-26T12:00:00Z", "1h");

        let (_, said) = setup.start_saying("2026-11-26T12:00:30Z", key);

        assert_eq!(said.contains(WARNING), warns, "{name}: {said}");
        assert!(!said.contains(KEY), "{said}");
    }
}
