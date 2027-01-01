//! The relay inside a jail with no network of its own: it listens on the jail's loopback and
//! carries each connection to the proxy's unix socket, after a line that names what opened it.

use super::proxy::ASKER;
use std::fs;
use std::io::{self, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

/// The variables that point a run's programs at the relay, each set to its address. `NO_PROXY` is
/// set empty, so no host skips the proxy, though none would get through without it. Node, which
/// Claude Code, corepack and pnpm run on, reads the others only with `NODE_USE_ENV_PROXY` set.
pub const VARIABLES: [&str; 9] = [
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "ALL_PROXY",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
    "NODE_USE_ENV_PROXY",
];

/// The variables a run's programs get for the relay at `port`.
pub fn variables(port: u16) -> Vec<(&'static str, String)> {
    VARIABLES
        .iter()
        .map(|name| match *name {
            "NO_PROXY" | "no_proxy" => (*name, String::new()),
            "NODE_USE_ENV_PROXY" => (*name, "1".to_owned()),
            _ => (*name, format!("http://127.0.0.1:{port}")),
        })
        .collect()
}

/// Listens on a free port of the jail's loopback.
pub fn bind() -> io::Result<TcpListener> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
}

/// Carries each connection of `listener` to the proxy at `socket`, each on a thread of its own.
pub fn serve(listener: TcpListener, socket: PathBuf) {
    let Ok(local) = listener.local_addr() else {
        return;
    };
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let socket = socket.clone();
        crate::clock::spawn(move || carry(stream, &socket, local));
    }
}

fn carry(client: TcpStream, socket: &Path, local: SocketAddr) {
    let Ok(mut proxy) = UnixStream::connect(socket) else {
        let _ = client.shutdown(Shutdown::Both);
        return;
    };
    let asker = client
        .peer_addr()
        .ok()
        .and_then(|peer| asker(Path::new("/proc"), peer, local))
        .unwrap_or_default();
    if proxy
        .write_all(format!("{ASKER}{asker}\n").as_bytes())
        .is_err()
    {
        return;
    }
    let (Ok(mut client_in), Ok(mut proxy_out)) = (client.try_clone(), proxy.try_clone()) else {
        return;
    };
    let up = crate::clock::spawn(move || {
        let _ = io::copy(&mut client_in, &mut proxy_out);
        let _ = proxy_out.shutdown(Shutdown::Write);
    });
    let mut client_out = client;
    let _ = io::copy(&mut proxy, &mut client_out);
    let _ = client_out.shutdown(Shutdown::Write);
    let _ = up.join();
}

/// The command line of the process in `proc` that holds the TCP connection from `peer` to the
/// relay at `local`, cut to 200 characters.
pub fn asker(proc: &Path, peer: SocketAddr, local: SocketAddr) -> Option<String> {
    let table = fs::read_to_string(proc.join("net/tcp")).ok()?;
    let inode = inode_of(&table, peer, local)?;
    let wanted = format!("socket:[{inode}]");
    for entry in fs::read_dir(proc).ok()?.flatten() {
        let name = entry.file_name();
        if !name
            .to_string_lossy()
            .bytes()
            .all(|byte| byte.is_ascii_digit())
        {
            continue;
        }
        let Ok(fds) = fs::read_dir(entry.path().join("fd")) else {
            continue;
        };
        let holds = fds.flatten().any(|fd| {
            fs::read_link(fd.path()).is_ok_and(|link| link.as_os_str() == wanted.as_str())
        });
        if holds {
            let line = fs::read(entry.path().join("cmdline")).ok()?;
            let words: Vec<String> = line
                .split(|byte| *byte == 0)
                .filter(|word| !word.is_empty())
                .map(|word| String::from_utf8_lossy(word).into_owned())
                .collect();
            return Some(words.join(" ").chars().take(200).collect());
        }
    }
    None
}

/// The inode of the socket in `/proc/net/tcp`'s `table` whose local end is `peer` and whose remote
/// end is `local`.
fn inode_of(table: &str, peer: SocketAddr, local: SocketAddr) -> Option<String> {
    let (SocketAddr::V4(peer), SocketAddr::V4(local)) = (peer, local) else {
        return None;
    };
    table.lines().skip(1).find_map(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let (from, to, inode) = (fields.get(1)?, fields.get(2)?, fields.get(9)?);
        (end(from)? == peer && end(to)? == local).then(|| (*inode).to_owned())
    })
}

/// An IPv4 end of `/proc/net/tcp`: the address as the host's 32-bit word in hex, then the port.
fn end(field: &str) -> Option<SocketAddrV4> {
    let (address, port) = field.split_once(':')?;
    let word = u32::from_str_radix(address, 16).ok()?;
    let port = u16::from_str_radix(port, 16).ok()?;
    Some(SocketAddrV4::new(Ipv4Addr::from(word.to_ne_bytes()), port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_asker_is_the_process_that_holds_the_connection() {
        let listener = bind().unwrap();
        let local = listener.local_addr().unwrap();
        let client = TcpStream::connect(local).unwrap();
        let (_served, peer) = listener.accept().unwrap();

        let found = asker(Path::new("/proc"), peer, local).unwrap();

        // This test's own process holds the client's end.
        let own = fs::read("/proc/self/cmdline").unwrap();
        let first = String::from_utf8_lossy(own.split(|b| *b == 0).next().unwrap()).into_owned();
        assert!(found.starts_with(&first), "{found}");
        drop(client);
    }

    #[test]
    fn a_line_of_the_table_reads_its_ends() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:A1B2 0100007F:0C38 01 00000000:00000000 00:00000000 00000000  1000        0 4242 1 0 20 4 30 10 -1\n";
        let peer = "127.0.0.1:41394".parse().unwrap();
        let local = "127.0.0.1:3128".parse().unwrap();
        if cfg!(target_endian = "little") {
            assert_eq!(inode_of(table, peer, local), Some("4242".into()));
        }
        assert_eq!(inode_of(table, local, peer), None);
    }

    #[test]
    fn every_variable_points_at_the_relay_and_no_host_skips_it() {
        let set = variables(3128);
        assert!(set.contains(&("HTTPS_PROXY", "http://127.0.0.1:3128".into())));
        assert!(set.contains(&("no_proxy", String::new())));
        assert!(set.contains(&("NODE_USE_ENV_PROXY", "1".into())));
        assert_eq!(set.len(), VARIABLES.len());
    }
}
