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
        // SAFETY: getuid has no preconditions and cannot fail
        let me = unsafe { libc::getuid() };
        // The server listens on 127.0.0.1, so the peer is an IPv4 address; see `find_uid`
        let read = |t: &str| std::fs::read_to_string(t).unwrap_or_default();
        match super::find_uid(peer, local, &read("/proc/net/tcp"), &read("/proc/net/tcp6")) {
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

/// An IPv4 address as the IPv6 table writes the end of a socket that reached it over IPv6: ::ffff:a.b.c.d
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn mapped(a: std::net::SocketAddrV4) -> SocketAddr {
    SocketAddr::V6(std::net::SocketAddrV6::new(a.ip().to_ipv6_mapped(), a.port(), 0, 0))
}

/// The uid of the client's socket, in the IPv4 table or the IPv6 one. A program that reached 127.0.0.1 over an
/// IPv6 socket (Java programs usually do) is in the IPv6 table as ::ffff:127.0.0.1, both ends written so
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn find_uid(peer: SocketAddr, local: SocketAddr, tcp: &str, tcp6: &str) -> Option<u32> {
    match (peer, local) {
        (SocketAddr::V4(p), SocketAddr::V4(l)) => uid_in(tcp, peer, local).or_else(|| uid_in(tcp6, mapped(p), mapped(l))),
        _ => uid_in(tcp6, peer, local),
    }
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

    #[test]
    fn a_mapped_address_is_written_as_the_ipv6_table_writes_it() {
        let a: std::net::SocketAddrV4 = "127.0.0.1:41000".parse().unwrap();
        assert_eq!(table_addr(mapped(a)), "0000000000000000FFFF00000100007F:A028");
    }

    #[test]
    fn the_ipv6_table_holds_a_program_that_reached_127_0_0_1_over_ipv6() {
        let peer: std::net::SocketAddrV4 = "127.0.0.1:41000".parse().unwrap();
        let local: std::net::SocketAddrV4 = "127.0.0.1:8443".parse().unwrap();
        let (p, l) = (table_addr(mapped(peer)), table_addr(mapped(local)));
        let table = format!(
            "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
             0: {p} {l} 01 00000000:00000000 00:00000000 00000000  1001        0 2 1\n"
        );
        // the IPv4 table does not have it, the IPv6 one does: found there, the user it names
        let empty = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";
        assert_eq!(find_uid(SocketAddr::V4(peer), SocketAddr::V4(local), empty, &table), Some(1001));
        assert_eq!(find_uid(SocketAddr::V4(peer), SocketAddr::V4(local), empty, empty), None, "in neither: not found");
        // another user's is found as another user's, the same strictness as in the IPv4 table
        let other = table.replace("1001", "1002");
        assert_eq!(find_uid(SocketAddr::V4(peer), SocketAddr::V4(local), empty, &other), Some(1002));
    }

    // a program that reaches 127.0.0.1 through an IPv6 socket (as Java programs usually do) is this user too: the
    // listener is on 127.0.0.1, the client's socket is in /proc/net/tcp6 as ::ffff:127.0.0.1
    #[cfg(target_os = "linux")]
    #[test]
    fn my_own_connection_over_an_ipv6_socket_is_mine() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let c = match std::net::TcpStream::connect(format!("[::ffff:127.0.0.1]:{port}")) {
            Ok(c) => c,
            Err(_) => return, // this machine has no IPv6 sockets: nothing to try
        };
        let (s, peer) = l.accept().unwrap();
        assert!(peer.is_ipv4(), "the listener sees an IPv4 peer");
        assert_eq!(owner(peer, s.local_addr().unwrap()), Owner::Me);
        drop(c);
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
