//! Revision 2026-07-28 of MCP, which a request picks by naming its version in `params._meta`. It
//! has no `initialize` or `ping`: each request carries the version and the client's capabilities.

use super::Call;
use serde_json::{Value, json};

/// The revision a request picks with its `_meta`.
pub const REVISION: &str = "2026-07-28";

/// The `_meta` key that names a request's protocol version.
pub const VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

/// How long a client may keep the answer to `server/discover` or `tools/list`.
const TTL_MS: u64 = 300_000;

/// Whether the request with `params` speaks this revision rather than an older one.
pub fn modern(params: &Value) -> bool {
    params["_meta"].get(VERSION).is_some()
}

/// The reply to request `id` of `method`, on this revision.
pub(super) fn respond(
    id: Value,
    method: &str,
    params: &Value,
    tools: &Value,
    instructions: &str,
    call: &Call,
) -> Value {
    match answer(method, params, tools, instructions, call) {
        Ok(mut result) => {
            result["resultType"] = json!("complete");
            result["_meta"][SERVER_INFO] =
                json!({ "name": "priory", "version": env!("CARGO_PKG_VERSION") });
            json!({ "jsonrpc": "2.0", "id": id, "result": result })
        }
        Err((code, message, data)) => {
            let mut error = json!({ "code": code, "message": message });
            if let Some(data) = data {
                error["data"] = data;
            }
            json!({ "jsonrpc": "2.0", "id": id, "error": error })
        }
    }
}

type Refusal = (i64, String, Option<Value>);

fn answer(
    method: &str,
    params: &Value,
    tools: &Value,
    instructions: &str,
    call: &Call,
) -> Result<Value, Refusal> {
    let meta = &params["_meta"];
    let Some(version) = meta[VERSION].as_str() else {
        return Err((
            -32602,
            format!("params._meta lacks the string {VERSION}"),
            None,
        ));
    };
    if version != REVISION {
        let data = json!({ "supported": [REVISION], "requested": version });
        return Err((
            -32022,
            "Unsupported protocol version".to_owned(),
            Some(data),
        ));
    }
    if !meta[CAPABILITIES].is_object() {
        return Err((
            -32602,
            format!("params._meta lacks the object {CAPABILITIES}"),
            None,
        ));
    }
    match method {
        "server/discover" => Ok(json!({
            "supportedVersions": [REVISION],
            "capabilities": { "tools": {} },
            "instructions": instructions,
            "ttlMs": TTL_MS,
            "cacheScope": "private",
        })),
        "tools/list" => Ok(json!({ "tools": tools, "ttlMs": TTL_MS, "cacheScope": "private" })),
        "tools/call" => call(params).map_err(|message| (-32602, message, None)),
        method => Err((-32601, format!("unknown method {method}"), None)),
    }
}

#[cfg(test)]
mod tests {
    use super::super::respond;
    use serde_json::{Value, json};

    fn reply(line: &str) -> Option<String> {
        let tools = json!([{ "name": "echo", "inputSchema": { "type": "object" } }]);
        let call = |params: &Value| match params["name"].as_str() {
            Some("echo") => Ok(json!({ "content": [{ "type": "text", "text": "hi" }] })),
            _ => Err("unknown tool".to_owned()),
        };
        respond(line, &tools, "Use the tools.", &call).map(|reply| reply.to_string())
    }

    #[test]
    fn a_client_of_an_older_revision_gets_the_same_bytes_as_before() {
        let server = format!(
            r#""serverInfo":{{"name":"priory","version":"{}"}}"#,
            env!("CARGO_PKG_VERSION")
        );
        for (asked, answered) in [
            ("2025-11-25", "2025-11-25"),
            ("2025-06-18", "2025-06-18"),
            ("2025-03-26", "2025-03-26"),
            ("2024-11-05", "2024-11-05"),
            ("1999-01-01", "2025-11-25"),
        ] {
            let line = format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"{asked}"}}}}"#
            );
            assert_eq!(
                reply(&line).unwrap(),
                format!(
                    r#"{{"id":1,"jsonrpc":"2.0","result":{{"capabilities":{{"tools":{{}}}},"instructions":"Use the tools.","protocolVersion":"{answered}",{server}}}}}"#
                )
            );
        }
        for (line, expected) in [
            (
                r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
                r#"{"id":2,"jsonrpc":"2.0","result":{}}"#,
            ),
            (
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/list","params":{}}"#,
                r#"{"id":3,"jsonrpc":"2.0","result":{"tools":[{"inputSchema":{"type":"object"},"name":"echo"}]}}"#,
            ),
            (
                r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"echo"}}"#,
                r#"{"id":4,"jsonrpc":"2.0","result":{"content":[{"text":"hi","type":"text"}]}}"#,
            ),
            (
                r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"nope"}}"#,
                r#"{"error":{"code":-32602,"message":"unknown tool"},"id":5,"jsonrpc":"2.0"}"#,
            ),
            (
                r#"{"jsonrpc":"2.0","id":6,"method":"resources/list"}"#,
                r#"{"error":{"code":-32601,"message":"unknown method resources/list"},"id":6,"jsonrpc":"2.0"}"#,
            ),
            (
                "not json",
                r#"{"error":{"code":-32700,"message":"parse error"},"id":null,"jsonrpc":"2.0"}"#,
            ),
        ] {
            assert_eq!(reply(line).unwrap(), expected, "{line}");
        }
        assert_eq!(
            reply(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
            None
        );
    }

    fn modern(id: u32, method: &str, version: &str, extra: &str) -> Value {
        let line = format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{{{extra}"_meta":{{"io.modelcontextprotocol/protocolVersion":"{version}","io.modelcontextprotocol/clientCapabilities":{{}}}}}}}}"#
        );
        serde_json::from_str(&reply(&line).unwrap()).unwrap()
    }

    #[test]
    fn a_client_of_2026_07_28_discovers_the_server_lists_its_tools_and_calls_one() {
        let server = json!({ "io.modelcontextprotocol/serverInfo":
            { "name": "priory", "version": env!("CARGO_PKG_VERSION") } });
        assert_eq!(
            modern(1, "server/discover", "2026-07-28", ""),
            json!({ "jsonrpc": "2.0", "id": 1, "result": {
                "resultType": "complete",
                "supportedVersions": ["2026-07-28"],
                "capabilities": { "tools": {} },
                "instructions": "Use the tools.",
                "ttlMs": 300_000,
                "cacheScope": "private",
                "_meta": server,
            } })
        );
        assert_eq!(
            modern(2, "tools/list", "2026-07-28", ""),
            json!({ "jsonrpc": "2.0", "id": 2, "result": {
                "resultType": "complete",
                "tools": [{ "name": "echo", "inputSchema": { "type": "object" } }],
                "ttlMs": 300_000,
                "cacheScope": "private",
                "_meta": server,
            } })
        );
        assert_eq!(
            modern(3, "tools/call", "2026-07-28", r#""name":"echo","#),
            json!({ "jsonrpc": "2.0", "id": 3, "result": {
                "resultType": "complete",
                "content": [{ "type": "text", "text": "hi" }],
                "_meta": server,
            } })
        );
    }

    #[test]
    fn a_request_on_2026_07_28_without_its_version_or_capabilities_or_on_an_unknown_version_is_refused()
     {
        assert_eq!(
            modern(1, "tools/list", "2099-01-01", "")["error"],
            json!({ "code": -32022, "message": "Unsupported protocol version",
                "data": { "supported": ["2026-07-28"], "requested": "2099-01-01" } })
        );
        let error = |line: &str| -> Value {
            serde_json::from_str::<Value>(&reply(line).unwrap()).unwrap()["error"]["code"].clone()
        };
        assert_eq!(
            error(r#"{"jsonrpc":"2.0","id":1,"method":"server/discover"}"#),
            -32602
        );
        assert_eq!(
            error(
                r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28"}}}"#
            ),
            -32602
        );
        for method in ["initialize", "ping"] {
            assert_eq!(modern(1, method, "2026-07-28", "")["error"]["code"], -32601);
        }
        assert_eq!(
            modern(1, "tools/call", "2026-07-28", r#""name":"nope","#)["error"]["code"],
            -32602
        );
    }

    proptest::proptest! {
        #[test]
        fn any_request_gets_a_reply_with_its_id_or_none(
            meta in proptest::collection::vec(("[a-z./]{0,40}", "[ -~]{0,20}"), 0..4),
            method in "server/discover|tools/list|tools/call|ping|initialize|[ -~]{0,12}",
            version in "2026-07-28|2025-11-25|[ -~]{0,12}",
        ) {
            let mut meta: serde_json::Map<String, Value> = meta
                .into_iter()
                .map(|(key, value)| (key, Value::from(value)))
                .collect();
            meta.insert("io.modelcontextprotocol/protocolVersion".to_owned(), Value::from(version));
            let line = json!({ "jsonrpc": "2.0", "id": 7, "method": method,
                "params": { "name": "echo", "_meta": meta } })
            .to_string();
            let reply: Value = serde_json::from_str(&reply(&line).unwrap()).unwrap();
            proptest::prop_assert_eq!(&reply["id"], &json!(7));
            proptest::prop_assert!(reply["result"].is_object() != reply["error"].is_object());
        }
    }
}
