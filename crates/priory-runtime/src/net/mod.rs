//! A sandbox's network: the hosts it lists, the proxy on the host that allows only them, and the
//! relay inside the jail that carries a run's connections to it over a unix socket.

pub mod hello;
pub mod proxy;
pub mod relay;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// The port a listed host is allowed on when its entry names none: HTTPS.
pub const HTTPS: u16 = 443;

/// One entry of a sandbox's `network`: a host name, or `*.` and a name for every name under it,
/// with an optional port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// The name in lower case, without a final dot.
    pub host: String,
    /// Whether the rule allows the names under `host`, and not `host` itself.
    pub under: bool,
    pub port: u16,
}

impl Rule {
    /// Reads `api.example.com`, `*.example.com` or either with `:port`. It refuses an address in
    /// place of a name, since a name is what the proxy checks.
    pub fn parse(entry: &str) -> Result<Rule, String> {
        let (name, port) = match entry.rsplit_once(':') {
            Some((name, port)) => {
                let port = port
                    .parse::<u16>()
                    .ok()
                    .filter(|port| *port > 0)
                    .ok_or_else(|| format!("a port `{port}` outside 1 to 65535"))?;
                (name, port)
            }
            None => (entry, HTTPS),
        };
        let (under, name) = match name.strip_prefix("*.") {
            Some(rest) => (true, rest),
            None => (false, name),
        };
        let host = name.strip_suffix('.').unwrap_or(name).to_ascii_lowercase();
        if host.parse::<IpAddr>().is_ok() || host.starts_with('[') {
            return Err("an address, and the proxy allows names only".to_owned());
        }
        let labels: Vec<&str> = host.split('.').collect();
        let valid = host.len() <= 253
            && labels.iter().all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            });
        if !valid {
            return Err("not a host name".to_owned());
        }
        // The resolver reads `127.1`, `2130706433` and `0x7f.1` as addresses.
        if !labels
            .last()
            .is_some_and(|last| last.starts_with(|c: char| c.is_ascii_alphabetic()))
        {
            return Err("an address, and the proxy allows names only".to_owned());
        }
        if under && labels.len() < 2 {
            return Err("`*.` and a top-level domain, which allows too much".to_owned());
        }
        Ok(Rule { host, under, port })
    }

    /// Whether the rule allows `host`, already in lower case without a final dot, on `port`.
    pub fn allows(&self, host: &str, port: u16) -> bool {
        port == self.port
            && match self.under {
                false => host == self.host,
                true => host
                    .strip_suffix(self.host.as_str())
                    .is_some_and(|head| head.len() > 1 && head.ends_with('.')),
            }
    }
}

/// A sandbox's whole list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Allow(pub Vec<Rule>);

impl Allow {
    /// Reads every entry, or names the first that is wrong.
    pub fn parse(entries: &[String]) -> Result<Allow, String> {
        entries
            .iter()
            .map(|entry| Rule::parse(entry).map_err(|why| format!("`{entry}` is {why}")))
            .collect::<Result<_, _>>()
            .map(Allow)
    }

    pub fn allows(&self, host: &str, port: u16) -> bool {
        let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
        self.0.iter().any(|rule| rule.allows(&host, port))
    }
}

/// Whether `address` is on the public internet: not loopback, private, link-local, shared,
/// multicast, reserved or a documentation range, and not an IPv6 form of one of those.
pub fn public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => public_v6(v6),
    }
}

fn public_v4(v4: Ipv4Addr) -> bool {
    let [a, b, c, _] = v4.octets();
    !(v4.is_unspecified()
        || v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_multicast()
        || v4.is_broadcast()
        || v4.is_documentation()
        || a == 0
        // Shared address space, carrier-grade NAT.
        || (a == 100 && (64..128).contains(&b))
        // IETF protocol assignments.
        || (a == 192 && b == 0 && c == 0)
        // Benchmarking.
        || (a == 198 && (b == 18 || b == 19))
        // The 6to4 relays' anycast.
        || (a == 192 && b == 88 && c == 99)
        // Reserved, which includes the broadcast address.
        || a >= 240)
}

fn public_v6(v6: Ipv6Addr) -> bool {
    let segments = v6.segments();
    let embedded = |high: usize| {
        let [x, y] = [segments[high], segments[high + 1]];
        Ipv4Addr::new((x >> 8) as u8, x as u8, (y >> 8) as u8, y as u8)
    };
    if let Some(v4) = v6.to_ipv4_mapped() {
        return public_v4(v4);
    }
    match segments {
        // The deprecated IPv4-compatible form, which `::` and `::1` are part of.
        [0, 0, 0, 0, 0, 0, _, _] => false,
        // NAT64 leads to the IPv4 address it holds.
        [0x64, 0xff9b, 0, 0, 0, 0, _, _] => public_v4(embedded(6)),
        // Local NAT64, which leads where the network chooses.
        [0x64, 0xff9b, 1, ..] => false,
        // Teredo.
        [0x2001, 0, ..] => false,
        // Discard only.
        [0x100, 0, 0, 0, ..] => false,
        // Documentation.
        [0x3fff, second, ..] if second & 0xf000 == 0 => false,
        // 6to4 leads to the IPv4 address it holds.
        [0x2002, _, _, _, _, _, _, _] => public_v4(embedded(1)),
        // Documentation.
        [0x2001, 0xdb8, ..] => false,
        [first, ..] => {
            // Unique local, link-local, site-local and multicast.
            first & 0xfe00 != 0xfc00
                && first & 0xffc0 != 0xfe80
                && first & 0xffc0 != 0xfec0
                && first & 0xff00 != 0xff00
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(entry: &str) -> Result<Rule, String> {
        Rule::parse(entry)
    }

    #[test]
    fn an_entry_reads_a_name_a_name_and_its_port_and_the_names_under_one() {
        let exact = rule("API.Anthropic.com.").unwrap();
        assert_eq!(
            exact,
            Rule {
                host: "api.anthropic.com".into(),
                under: false,
                port: 443
            }
        );
        assert!(exact.allows("api.anthropic.com", 443));
        assert!(!exact.allows("api.anthropic.com", 80));
        assert!(!exact.allows("x.api.anthropic.com", 443));
        let under = rule("*.github.com:22").unwrap();
        assert!(under.allows("api.github.com", 22));
        assert!(!under.allows("github.com", 22));
        assert!(!under.allows("evilgithub.com", 22));
        assert!(!under.allows("api.github.com", 443));
    }

    #[test]
    fn an_entry_that_is_an_address_or_no_name_is_refused() {
        for entry in [
            "1.2.3.4",
            "127.1",
            "2130706433",
            "0x7f.1",
            "::1",
            "[::1]:443",
            "*",
            "*.com",
            "a..b",
            "-a.com",
            "a_b.com",
            "a.com:0",
            "a.com:70000",
            "",
        ] {
            assert!(rule(entry).is_err(), "{entry}");
        }
    }

    #[test]
    fn the_list_matches_any_case_and_a_final_dot() {
        let allow = Allow::parse(&["github.com".into()]).unwrap();
        assert!(allow.allows("GitHub.com.", 443));
        assert!(!allow.allows("github.com.evil", 443));
        assert_eq!(
            Allow::parse(&["github.com".into(), "10.0.0.1".into()]),
            Err("`10.0.0.1` is an address, and the proxy allows names only".into())
        );
    }

    #[test]
    fn only_a_public_address_passes() {
        for refused in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "203.0.113.9",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "::127.0.0.1",
            "64:ff9b::a9fe:a9fe",
            "2002:7f00:1::",
            "fd00::1",
            "fe80::1",
            "ff02::1",
            "2001:db8::1",
            "192.88.99.1",
            "64:ff9b:1::a9fe:a9fe",
            "2001:0:4136:e378::1",
            "100::1",
            "3fff:fff::1",
        ] {
            assert!(!public(refused.parse().unwrap()), "{refused}");
        }
        for allowed in [
            "140.82.112.3",
            "8.8.8.8",
            "2606:4700::1111",
            "64:ff9b::808:808",
            "2001:4860::8888",
            "3fff:1000::1",
            "100:0:0:1::1",
        ] {
            assert!(public(allowed.parse().unwrap()), "{allowed}");
        }
    }
}
