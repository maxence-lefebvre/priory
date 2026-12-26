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
}
