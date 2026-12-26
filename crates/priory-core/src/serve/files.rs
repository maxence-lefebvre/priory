//! A web view file's reply: its Brotli form to a browser that takes it, an `ETag` for each form,
//! and `304` to a browser that holds that form already.

use priory_runtime::http::{Reply, Request};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

/// One web view file: the name its tag is kept under, its type, its bytes and its Brotli form.
pub(super) struct File {
    pub key: &'static str,
    pub kind: &'static str,
    pub plain: &'static [u8],
    pub brotli: Option<&'static [u8]>,
}

/// Each file's tag, hashed on its first request and kept until the server stops.
static TAGS: LazyLock<Mutex<HashMap<&'static str, Arc<str>>>> = LazyLock::new(Default::default);

fn tag(file: &File) -> Arc<str> {
    let mut tags = TAGS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let tag = tags.entry(file.key).or_insert_with(|| {
        let digest = Sha256::digest(file.plain);
        digest[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
            .into()
    });
    Arc::clone(tag)
}

/// The reply that serves `file` to `request`, with `headers` before its own.
pub(super) fn reply(request: &Request, file: &File, headers: &str) -> Reply {
    let brotli = file
        .brotli
        .filter(|_| request.header("accept-encoding").is_some_and(takes_brotli));
    let tag = match brotli {
        Some(_) => format!("\"{}-br\"", tag(file)),
        None => format!("\"{}\"", tag(file)),
    };
    let encoding = if brotli.is_some() {
        "Content-Encoding: br\r\n"
    } else {
        ""
    };
    let vary = if file.brotli.is_some() {
        "Vary: Accept-Encoding\r\n"
    } else {
        ""
    };
    let held = request
        .header("if-none-match")
        .is_some_and(|held| holds(held, &tag));
    Reply {
        status: if held { 304 } else { 200 },
        kind: file.kind,
        headers: format!("{headers}Cache-Control: no-cache\r\nETag: {tag}\r\n{vary}{encoding}")
            .into(),
        body: match held {
            true => Arc::new([]),
            false => brotli.unwrap_or(file.plain).into(),
        },
    }
}

/// Whether `accept`, an `Accept-Encoding` value, takes Brotli: `br`, or else `*`, with a `q`
/// above 0.
pub(crate) fn takes_brotli(accept: &[u8]) -> bool {
    let Ok(accept) = std::str::from_utf8(accept) else {
        return false;
    };
    let mut any = false;
    for item in accept.split(',') {
        let mut parts = item.split(';');
        let name = parts.next().unwrap_or_default().trim();
        let weight = parts
            .map(str::trim)
            .find_map(|part| part.strip_prefix("q=").or(part.strip_prefix("Q=")))
            .map_or(1.0, |q| q.trim().parse::<f32>().unwrap_or(0.0));
        if name.eq_ignore_ascii_case("br") {
            return weight > 0.0;
        }
        if name == "*" {
            any = weight > 0.0;
        }
    }
    any
}

/// Whether `held`, an `If-None-Match` value, names `tag`, by the weak comparison that header uses.
fn holds(held: &[u8], tag: &str) -> bool {
    let Ok(held) = std::str::from_utf8(held) else {
        return false;
    };
    held.split(',')
        .map(str::trim)
        .any(|one| one == "*" || one.strip_prefix("W/").unwrap_or(one) == tag)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn brotli_is_taken_when_named_or_starred_with_a_weight() {
        for (accept, taken) in [
            ("gzip, deflate, br, zstd", true),
            ("br;q=0.5", true),
            ("BR", true),
            ("gzip, br;q=0", false),
            ("br; q=0.0, *", false),
            ("*", true),
            ("*;q=0", false),
            ("gzip", false),
            ("zstd", false),
            ("identity", false),
            ("", false),
            ("br;q=nonsense", false),
        ] {
            assert_eq!(takes_brotli(accept.as_bytes()), taken, "{accept}");
        }
    }

    #[test]
    fn a_held_tag_matches_weakly_in_a_list_or_as_a_star() {
        assert!(holds(b"\"a\"", "\"a\""));
        assert!(holds(b"W/\"a\"", "\"a\""));
        assert!(holds(b"\"b\", \"a\"", "\"a\""));
        assert!(holds(b"*", "\"a\""));
        assert!(!holds(b"\"a-br\"", "\"a\""));
        assert!(!holds(b"a", "\"a\""));
    }

    proptest! {
        #[test]
        fn any_accept_encoding_value_returns_without_a_panic(bytes in proptest::collection::vec(any::<u8>(), 0..64)) {
            let _ = takes_brotli(&bytes);
            let _ = holds(&bytes, "\"a\"");
        }

        #[test]
        fn a_mutated_value_returns_without_a_panic(
            accept in "(br|gzip|\\*|zstd)(;\\s*q=[0-9.a-z-]{0,5})?(,\\s*(br|gzip|\\*)(;q=[01](\\.[0-9])?)?){0,4}",
        ) {
            let _ = takes_brotli(accept.as_bytes());
        }
    }
}
