//! Who is on the other end of a loopback connection (passwords.md, The
//! in-app server): the server closes connections from another user of the
//! computer. Linux reads the kernel's socket table; Windows and macOS come
//! with step 8, Android cannot tell (the secret alone separates apps there)

use std::net::SocketAddr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// the same user as this app
    Me,
    /// another user: closed
    Other,
    /// this system cannot tell: the secret is the only wall
    Unknown,
}

/// The owner of the client end `peer` of a connection to our `local`
pub fn owner(peer: SocketAddr, local: SocketAddr) -> Owner {
    imp::owner(peer, local)
}

/// Whether this system tells the server who is connecting
pub fn checked_here() -> bool {
    cfg!(target_os = "linux")
}

#[cfg(target_os = "linux")]
mod imp {
    use super::Owner;
    use std::net::SocketAddr;

    pub fn owner(peer: SocketAddr, local: SocketAddr) -> Owner {
        let table = if peer.is_ipv4() { "/proc/net/tcp" } else { "/proc/net/tcp6" };
        let Ok(text) = std::fs::read_to_string(table) else { return Owner::Other };
        // SAFETY: getuid has no preconditions and cannot fail
        let me = unsafe { libc::getuid() };
        match super::uid_in(&text, peer, local) {
            Some(uid) if uid == me => Owner::Me,
            // not found is not the same user: closed
            _ => Owner::Other,
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::Owner;
    use std::net::SocketAddr;

    pub fn owner(_peer: SocketAddr, _local: SocketAddr) -> Owner {
        Owner::Unknown
    }
}

// an address as the kernel's table writes it: the address in 32-bit words of
// the machine's order, then the port, both in hex
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn table_addr(a: SocketAddr) -> String {
    let words: Vec<u32> = match a {
        SocketAddr::V4(v) => vec![u32::from_ne_bytes(v.ip().octets())],
        SocketAddr::V6(v) => v.ip().octets().chunks(4).map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect(),
    };
    let ip: String = words.iter().map(|w| format!("{w:08X}")).collect();
    format!("{ip}:{:04X}", a.port())
}

/// The uid of the socket whose own end is `peer` and other end `local`, in
/// a `/proc/net/tcp`-format table
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn uid_in(table: &str, peer: SocketAddr, local: SocketAddr) -> Option<u32> {
    let (want_local, want_remote) = (table_addr(peer), table_addr(local));
    table.lines().skip(1).find_map(|line| {
        let f: Vec<&str> = line.split_whitespace().collect();
        // sl local rem st queues timer retrnsmt uid ...
        (f.len() > 7 && f[1].eq_ignore_ascii_case(&want_local) && f[2].eq_ignore_ascii_case(&want_remote))
            .then(|| f[7].parse().ok())
            .flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_table() {
        let peer: SocketAddr = "127.0.0.1:41000".parse().unwrap();
        let local: SocketAddr = "127.0.0.1:8443".parse().unwrap();
        let p = table_addr(peer);
        let l = table_addr(local);
        assert!(p.ends_with(":A028") && l.ends_with(":20FB"));
        let table = format!(
            "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
             0: {l} {p} 01 00000000:00000000 00:00000000 00000000  1000        0 1 1\n\
             1: {p} {l} 01 00000000:00000000 00:00000000 00000000  1001        0 2 1\n"
        );
        assert_eq!(uid_in(&table, peer, local), Some(1001), "the client's own end, not ours");
        let other: SocketAddr = "127.0.0.1:41001".parse().unwrap();
        assert_eq!(uid_in(&table, other, local), None);
        let v6: SocketAddr = "[::1]:41000".parse().unwrap();
        assert_eq!(table_addr(v6).len(), 32 + 5);
    }

    // passwords.md, Threats: another person on the same computer
    // (`other_user_refused`, the same-user half; the other user is in
    // tests/other_user.rs): a connection from this user is ours
    #[cfg(target_os = "linux")]
    #[test]
    fn my_own_connection_is_mine() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let c = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (s, peer) = l.accept().unwrap();
        assert_eq!(owner(peer, s.local_addr().unwrap()), Owner::Me);
        drop(c);
    }
}
