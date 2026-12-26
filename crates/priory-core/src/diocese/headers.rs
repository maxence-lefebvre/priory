//! The HTTP side of MCP revision 2026-07-28: its headers must repeat the message, and its errors
//! carry an HTTP status.

use base64ct::Encoding as _;
use priory_runtime::http::Request;
use priory_runtime::mcp;
use serde_json::Value;

/// Why a request of revision 2026-07-28 is refused with `-32020`: a header that does not repeat
/// its message. A notification is never refused, since the revision sets no header for one.
pub(super) fn mismatch(request: &Request, message: &Value) -> Option<String> {
    message.get("id")?;
    let params = &message["params"];
    let name = match message["method"].as_str() {
        Some("tools/call") => params["name"].as_str(),
        _ => None,
    };
    let expected = [
        (
            "MCP-Protocol-Version",
            params["_meta"][mcp::VERSION].as_str(),
        ),
        ("Mcp-Method", message["method"].as_str()),
        ("Mcp-Name", name),
    ];
    expected.into_iter().find_map(|(header, value)| {
        let value = value?;
        let sent = request.header(header).and_then(decode);
        (sent.as_deref() != Some(value))
            .then(|| format!("the {header} header must be {value:?}, as in the message"))
    })
}

/// A header's text, decoded when the client wrote it as `=?base64?...?=`.
fn decode(value: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(value).ok()?;
    let Some(encoded) = text
        .strip_prefix("=?base64?")
        .and_then(|rest| rest.strip_suffix("?="))
    else {
        return Some(text.to_owned());
    };
    let bytes = base64ct::Base64::decode_vec(encoded).ok()?;
    String::from_utf8(bytes).ok()
}

/// The HTTP status of a JSON-RPC error on revision 2026-07-28.
pub(super) fn status(code: i64) -> u16 {
    match code {
        -32601 => 404,
        -32602 | -32020 | -32021 | -32022 => 400,
        _ => 200,
    }
}
