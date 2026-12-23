//! Who is on the other end of a loopback connection (passwords.md, The
//! in-app server): the server closes connections from another user of the
//! computer. Linux reads the kernel's socket table, Windows the connection
//! table with its owning process and that process's user; macOS comes later,
//! Android cannot tell (the secret alone separates apps there)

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
    cfg!(any(target_os = "linux", windows))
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

#[cfg(windows)]
mod imp {
    use super::Owner;
    use std::net::SocketAddr;
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, HANDLE, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL};
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    use windows_sys::Win32::Security::{EqualSid, GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};

    // the layouts `super::rows` reads, as Windows declares them
    const _: () = assert!(std::mem::size_of::<MIB_TCPROW_OWNER_PID>() == super::ROW4);
    const _: () = assert!(std::mem::size_of::<MIB_TCP6ROW_OWNER_PID>() == super::ROW6);

    /// The connection table: the whole of it, as bytes (a count, then rows), made again if it grew
    fn table(family: u32) -> Option<Vec<u8>> {
        // 8-byte aligned, as the table's own structures are
        let mut words: Vec<u64> = vec![0; 1024];
        for _ in 0..8 {
            let mut size = (words.len() * 8) as u32;
            // SAFETY: the buffer is `size` bytes, and the call writes at most that
            let got = unsafe { GetExtendedTcpTable(words.as_mut_ptr().cast(), &mut size, 0, family, TCP_TABLE_OWNER_PID_ALL, 0) };
            match got {
                NO_ERROR => {
                    let bytes = unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), words.len() * 8) };
                    return Some(bytes.to_vec());
                }
                ERROR_INSUFFICIENT_BUFFER => words = vec![0; (size as usize).div_ceil(8) + 64],
                _ => return None,
            }
        }
        None
    }

    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: a handle this value opened, closed once
            unsafe { CloseHandle(self.0) };
        }
    }

    /// The user (a SID) a token belongs to, in memory kept aligned for it
    fn user_of(token: HANDLE) -> Option<Vec<u64>> {
        let mut need = 0u32;
        // SAFETY: asking for the size only
        unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut need) };
        if need == 0 || need > 4096 {
            return None;
        }
        let mut buf = vec![0u64; (need as usize).div_ceil(8)];
        // SAFETY: `buf` is at least `need` bytes
        let ok = unsafe { GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), need, &mut need) };
        (ok != 0).then_some(buf)
    }

    fn token_of(process: HANDLE) -> Option<Handle> {
        let mut t: HANDLE = std::ptr::null_mut();
        // SAFETY: `t` is where the handle is written
        (unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut t) } != 0).then_some(Handle(t))
    }

    /// Whether the process `pid` belongs to the user this app runs as. A process that cannot be
    /// looked at (another user's, or a higher privilege's) is not ours: closed
    fn mine(pid: u32) -> bool {
        // SAFETY: the pseudo handle of this process needs no closing
        let Some(me) = token_of(unsafe { GetCurrentProcess() }) else { return false };
        let Some(mine) = user_of(me.0) else { return false };
        // SAFETY: a handle opened for what is asked, closed by its guard
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return false;
        }
        let process = Handle(process);
        let Some(theirs) = token_of(process.0).and_then(|t| user_of(t.0)) else { return false };
        // SAFETY: both buffers hold a TOKEN_USER the call wrote, and live through it
        unsafe {
            let (a, b) = (&*(mine.as_ptr().cast::<TOKEN_USER>()), &*(theirs.as_ptr().cast::<TOKEN_USER>()));
            EqualSid(a.User.Sid, b.User.Sid) != 0
        }
    }

    pub fn owner(peer: SocketAddr, local: SocketAddr) -> Owner {
        let (family, v4) = if peer.is_ipv4() { (AF_INET as u32, true) } else { (AF_INET6 as u32, false) };
        let Some(bytes) = table(family) else { return Owner::Other };
        let rows = if v4 { super::rows4(&bytes) } else { super::rows6(&bytes) };
        match super::pid_in(&rows, peer, local) {
            Some(pid) if pid != 0 && mine(pid) => Owner::Me,
            // not found, or another's, is not ours: closed
            _ => Owner::Other,
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    use super::Owner;
    use std::net::SocketAddr;

    pub fn owner(_peer: SocketAddr, _local: SocketAddr) -> Owner {
        Owner::Unknown
    }
}

/// One connection of Windows' table: its two ends, and the process that owns this end
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Row {
    local: SocketAddr,
    remote: SocketAddr,
    pid: u32,
}

// the sizes of `MIB_TCPROW_OWNER_PID` and `MIB_TCP6ROW_OWNER_PID`
#[cfg_attr(not(windows), allow(dead_code))]
const ROW4: usize = 24;
#[cfg_attr(not(windows), allow(dead_code))]
const ROW6: usize = 56;

// a DWORD that holds a port: the port's two bytes in network order come first
#[cfg_attr(not(windows), allow(dead_code))]
fn port_at(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

#[cfg_attr(not(windows), allow(dead_code))]
fn dword(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// The rows of a `MIB_TCPTABLE_OWNER_PID`: a count, then rows of state, local address and port,
/// remote address and port, owning process. Rows that do not fit the buffer are not read
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn rows4(table: &[u8]) -> Vec<Row> {
    let Some(n) = table.get(..4).map(dword) else { return vec![] };
    let room = (table.len().saturating_sub(4)) / ROW4;
    (0..(n as usize).min(room))
        .map(|i| {
            let r = &table[4 + i * ROW4..4 + (i + 1) * ROW4];
            let ip = |b: &[u8]| std::net::IpAddr::from([b[0], b[1], b[2], b[3]]);
            Row { local: SocketAddr::new(ip(&r[4..8]), port_at(&r[8..12])), remote: SocketAddr::new(ip(&r[12..16]), port_at(&r[16..20])), pid: dword(&r[20..24]) }
        })
        .collect()
}

/// The rows of a `MIB_TCP6TABLE_OWNER_PID`: a count, then rows of local address, scope and port,
/// remote address, scope and port, state, owning process
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn rows6(table: &[u8]) -> Vec<Row> {
    let Some(n) = table.get(..4).map(dword) else { return vec![] };
    let room = (table.len().saturating_sub(4)) / ROW6;
    (0..(n as usize).min(room))
        .map(|i| {
            let r = &table[4 + i * ROW6..4 + (i + 1) * ROW6];
            let ip = |b: &[u8]| std::net::IpAddr::from(<[u8; 16]>::try_from(b).expect("16"));
            Row { local: SocketAddr::new(ip(&r[0..16]), port_at(&r[20..24])), remote: SocketAddr::new(ip(&r[24..40]), port_at(&r[44..48])), pid: dword(&r[52..56]) }
        })
        .collect()
}

/// The process whose socket has its own end `peer` and other end `local`: the client's row of
/// the two a connection on this computer has, not the server's
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn pid_in(rows: &[Row], peer: SocketAddr, local: SocketAddr) -> Option<u32> {
    rows.iter().find(|r| r.local == peer && r.remote == local).map(|r| r.pid)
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

    // Windows' table as the system writes it, built here: what is read is the client's own row, by the
    // layouts of `MIB_TCPTABLE_OWNER_PID` and `MIB_TCP6TABLE_OWNER_PID`, ports in network order
    #[test]
    fn reads_windows_connection_tables() {
        let dword = |v: u32| v.to_le_bytes().to_vec();
        let port = |p: u16| {
            let mut b = p.to_be_bytes().to_vec();
            b.extend([0, 0]);
            b
        };
        let row4 = |local: ([u8; 4], u16), remote: ([u8; 4], u16), pid: u32| {
            let mut r = dword(5);
            r.extend(local.0);
            r.extend(port(local.1));
            r.extend(remote.0);
            r.extend(port(remote.1));
            r.extend(dword(pid));
            r
        };
        let (peer, local): (SocketAddr, SocketAddr) = ("127.0.0.1:41000".parse().unwrap(), "127.0.0.1:8443".parse().unwrap());
        let lo = [127, 0, 0, 1];
        let mut t = dword(3);
        t.extend(row4((lo, 8443), (lo, 41000), 100)); // the server's end
        t.extend(row4((lo, 41000), (lo, 8443), 4242)); // the client's end
        t.extend(row4((lo, 41001), (lo, 8443), 7)); // another client
        assert_eq!(t.len(), 4 + 3 * ROW4);
        let rows = rows4(&t);
        assert_eq!(rows.len(), 3);
        assert_eq!(pid_in(&rows, peer, local), Some(4242), "the client's own end, not ours");
        assert_eq!(pid_in(&rows, "127.0.0.1:41002".parse().unwrap(), local), None);
        // a count that says more than the buffer holds reads no further than the buffer
        let mut cut = t.clone();
        cut.truncate(4 + 2 * ROW4 + 5);
        assert_eq!(rows4(&cut).len(), 2);
        assert!(rows4(&[]).is_empty() && rows4(&[1, 0]).is_empty());
        // the same for IPv6
        let row6 = |local: ([u8; 16], u16), remote: ([u8; 16], u16), pid: u32| {
            let mut r = local.0.to_vec();
            r.extend(dword(0));
            r.extend(port(local.1));
            r.extend(remote.0);
            r.extend(dword(0));
            r.extend(port(remote.1));
            r.extend(dword(5));
            r.extend(dword(pid));
            r
        };
        let mut lo6 = [0u8; 16];
        lo6[15] = 1;
        let mut t6 = dword(2);
        t6.extend(row6((lo6, 8443), (lo6, 41000), 100));
        t6.extend(row6((lo6, 41000), (lo6, 8443), 4243));
        let (p6, l6): (SocketAddr, SocketAddr) = ("[::1]:41000".parse().unwrap(), "[::1]:8443".parse().unwrap());
        assert_eq!(t6.len(), 4 + 2 * ROW6);
        assert_eq!(pid_in(&rows6(&t6), p6, l6), Some(4243));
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
