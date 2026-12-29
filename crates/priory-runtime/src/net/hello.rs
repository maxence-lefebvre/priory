//! The server name a TLS client asks for in its first message, so the proxy can refuse a tunnel to
//! a listed host that asks for another one.

/// The most bytes the proxy reads for a client's first TLS message.
pub const MOST: usize = 64 << 10;

/// What a connection's first bytes say.
#[derive(Debug, PartialEq, Eq)]
pub enum Hello {
    /// The first message is not complete yet.
    Need,
    /// The bytes are not a TLS handshake.
    NotTls,
    /// A complete ClientHello, with the server name it asks for, if any.
    Name(Option<String>),
    /// A TLS handshake that is not a well-formed ClientHello.
    Bad,
}

/// Reads the ClientHello at the start of `bytes`, which may span several TLS records.
pub fn server_name(bytes: &[u8]) -> Hello {
    let mut handshake = Vec::new();
    let mut rest = bytes;
    loop {
        match rest {
            [] => return Hello::Need,
            [first, ..] if *first != 0x16 => {
                return match handshake.is_empty() {
                    true => Hello::NotTls,
                    false => Hello::Bad,
                };
            }
            [_, major, ..] if *major != 3 => return Hello::NotTls,
            [_, _, _, high, low, record @ ..] => {
                let length = usize::from(*high) << 8 | usize::from(*low);
                if record.len() < length {
                    return Hello::Need;
                }
                handshake.extend_from_slice(&record[..length]);
                rest = &record[length..];
            }
            _ => return Hello::Need,
        }
        match handshake.as_slice() {
            [kind, ..] if *kind != 1 => return Hello::Bad,
            [_, a, b, c, body @ ..] => {
                let length = usize::from(*a) << 16 | usize::from(*b) << 8 | usize::from(*c);
                if body.len() >= length {
                    return client_hello(&body[..length]).map_or(Hello::Bad, Hello::Name);
                }
            }
            _ => {}
        }
        if handshake.len() > MOST {
            return Hello::Bad;
        }
    }
}

/// A cursor over a message's bytes.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(count)?;
        self.0 = tail;
        Some(head)
    }

    fn number(&mut self, bytes: usize) -> Option<usize> {
        let head = self.take(bytes)?;
        Some(
            head.iter()
                .fold(0, |sum, byte| sum << 8 | usize::from(*byte)),
        )
    }

    /// A field led by its length in `bytes` bytes.
    fn field(&mut self, bytes: usize) -> Option<Reader<'a>> {
        let length = self.number(bytes)?;
        self.take(length).map(Reader)
    }
}

/// The server name of a ClientHello's body, or None when it is malformed.
fn client_hello(body: &[u8]) -> Option<Option<String>> {
    let mut reader = Reader(body);
    // The legacy version and the random.
    reader.take(2 + 32)?;
    reader.field(1)?;
    reader.field(2)?;
    reader.field(1)?;
    if reader.0.is_empty() {
        return Some(None);
    }
    let mut extensions = reader.field(2)?;
    let mut name = None;
    while !extensions.0.is_empty() {
        let kind = extensions.number(2)?;
        let mut data = extensions.field(2)?;
        if kind != 0 {
            continue;
        }
        if name.is_some() {
            return None;
        }
        let mut list = data.field(2)?;
        while !list.0.is_empty() {
            let kind = list.number(1)?;
            let host = list.field(2)?.0;
            if kind == 0 {
                if name.is_some() {
                    return None;
                }
                name = Some(String::from_utf8(host.to_vec()).ok()?);
            }
        }
    }
    Some(name)
}

/// A ClientHello with a server name extension for each of `names`, cut into records of at most
/// `record` bytes, for tests.
#[cfg(test)]
pub(crate) fn hello_for(names: &[&str], record: usize) -> Vec<u8> {
    let mut extensions = Vec::new();
    for name in names {
        let name = name.as_bytes();
        let mut entry = vec![0];
        entry.extend((name.len() as u16).to_be_bytes());
        entry.extend(name);
        let mut list = (entry.len() as u16).to_be_bytes().to_vec();
        list.extend(entry);
        extensions.extend(0u16.to_be_bytes());
        extensions.extend((list.len() as u16).to_be_bytes());
        extensions.extend(list);
    }
    // A supported_versions extension, so the name is not the only one.
    extensions.extend([0, 43, 0, 3, 2, 3, 4]);
    let mut body = vec![3, 3];
    body.extend([7; 32]);
    body.extend([0]);
    body.extend([0, 2, 0x13, 0x01]);
    body.extend([1, 0]);
    body.extend((extensions.len() as u16).to_be_bytes());
    body.extend(extensions);
    let mut handshake = vec![1];
    handshake.extend(&(body.len() as u32).to_be_bytes()[1..]);
    handshake.extend(body);
    handshake
        .chunks(record)
        .flat_map(|chunk| {
            let mut out = vec![0x16, 3, 1];
            out.extend((chunk.len() as u16).to_be_bytes());
            out.extend(chunk);
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn the_name_is_read_from_one_record_or_many() {
        let one = hello_for(&["github.com"], 1 << 14);
        assert_eq!(server_name(&one), Hello::Name(Some("github.com".into())));
        let many = hello_for(&["github.com"], 9);
        assert_eq!(server_name(&many), Hello::Name(Some("github.com".into())));
        assert_eq!(server_name(&hello_for(&[], 1 << 14)), Hello::Name(None));
    }

    #[test]
    fn a_short_start_waits_and_other_bytes_are_not_tls() {
        let one = hello_for(&["github.com"], 1 << 14);
        for end in 0..one.len() {
            assert_eq!(server_name(&one[..end]), Hello::Need, "{end}");
        }
        assert_eq!(server_name(b"SSH-2.0-OpenSSH_9.6\r\n"), Hello::NotTls);
        assert_eq!(server_name(b"GET / HTTP/1.1\r\n"), Hello::NotTls);
    }

    #[test]
    fn two_names_are_refused() {
        let twice = hello_for(&["github.com", "evil.example"], 1 << 14);
        assert_eq!(server_name(&twice), Hello::Bad);
    }

    proptest! {
        #[test]
        fn any_bytes_return_without_a_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            let _ = server_name(&bytes);
        }

        #[test]
        fn a_mutated_hello_returns_without_a_panic(at in 0usize..200, byte in any::<u8>(), cut in 0usize..200) {
            let mut hello = hello_for(&["api.anthropic.com"], 50);
            let at = at % hello.len();
            hello[at] = byte;
            hello.truncate(hello.len() - cut.min(hello.len()));
            let _ = server_name(&hello);
        }
    }
}
