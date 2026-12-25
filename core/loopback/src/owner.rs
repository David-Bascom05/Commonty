//! Who is on the other end of a loopback connection (passwords.md, The
//! in-app server): the server closes connections from another user of the
//! computer. Linux reads the kernel's socket table, Windows the connection
//! table with its owning process and that process's user, macOS each process's
//! sockets by libproc,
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
    cfg!(any(target_os = "linux", windows, target_os = "macos"))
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

#[cfg(target_os = "macos")]
mod imp {
    use super::Owner;
    use std::net::SocketAddr;

    // `PROC_PIDLISTFDS`, `PROC_PIDTBSDINFO` and `PROX_FDTYPE_SOCKET` are libc's; its `socket_fdinfo` is
    // not there: what is read of it is at the offsets of <sys/proc_info.h> (super::mac_socket)
    const PROC_PIDFDSOCKETINFO: libc::c_int = 3;

    fn pids() -> Vec<libc::c_int> {
        // SAFETY: a null buffer asks only for the size
        let bytes = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
        if bytes <= 0 {
            return vec![];
        }
        // room for processes that start meanwhile
        let mut pids = vec![0 as libc::c_int; bytes as usize / 4 + 64];
        // SAFETY: the buffer is as many bytes as said
        let got = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), (pids.len() * 4) as libc::c_int) };
        pids.truncate((got.max(0) as usize) / 4);
        pids.retain(|&p| p > 0);
        pids
    }

    fn sockets(pid: libc::c_int) -> Vec<libc::c_int> {
        // SAFETY: a null buffer asks only for the size
        let bytes = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
        if bytes <= 0 {
            return vec![];
        }
        let size = std::mem::size_of::<libc::proc_fdinfo>();
        let mut fds: Vec<libc::proc_fdinfo> = (0..bytes as usize / size + 16).map(|_| libc::proc_fdinfo { proc_fd: 0, proc_fdtype: 0 }).collect();
        // SAFETY: the buffer is as many bytes as said
        let got = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, fds.as_mut_ptr().cast(), (fds.len() * size) as libc::c_int) };
        fds.truncate((got.max(0) as usize) / size);
        fds.into_iter().filter(|f| f.proc_fdtype == libc::PROX_FDTYPE_SOCKET as u32).map(|f| f.proc_fd).collect()
    }

    /// The process that has a socket with its own end `peer` and other end `local`
    fn pid_of(peer: SocketAddr, local: SocketAddr) -> Option<libc::c_int> {
        let mut buf = vec![0u8; super::MAC_SOCKET_FDINFO];
        for pid in pids() {
            for fd in sockets(pid) {
                // SAFETY: the buffer is as many bytes as said
                let got = unsafe { libc::proc_pidfdinfo(pid, fd, PROC_PIDFDSOCKETINFO, buf.as_mut_ptr().cast(), buf.len() as libc::c_int) };
                if got as usize == buf.len() && super::mac_socket(&buf) == Some((peer, local)) {
                    return Some(pid);
                }
            }
        }
        None
    }

    /// Whether the process belongs to the user this app runs as; one that cannot be looked at is not ours
    fn mine(pid: libc::c_int) -> bool {
        // SAFETY: all zero is a valid value of this plain struct
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        // SAFETY: the buffer is `size` bytes
        let got = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast(), size) };
        // SAFETY: getuid has no preconditions and cannot fail
        got == size && info.pbi_ruid == unsafe { libc::getuid() }
    }

    pub fn owner(peer: SocketAddr, local: SocketAddr) -> Owner {
        match pid_of(peer, local) {
            Some(pid) if mine(pid) => Owner::Me,
            // not found (other users' processes cannot be looked into), or another's: closed
            _ => Owner::Other,
        }
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod imp {
    use super::Owner;
    use std::net::SocketAddr;

    pub fn owner(_peer: SocketAddr, _local: SocketAddr) -> Owner {
        Owner::Unknown
    }
}

// `struct socket_fdinfo` of <sys/proc_info.h>: a `proc_fileinfo` of 24 bytes, then a `socket_info` of
// 768: a `vinfo_stat` of 136, `soi_so` and `soi_pcb` (8 each), `soi_type`, `soi_protocol` and
// `soi_family` (4 each, the family at 160), then flags and states to 184, two socket buffers of 24 each,
// `soi_kind` at 232, and the protocol's union at 240
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAC_SOCKET_FDINFO: usize = 24 + 768;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAC_SOI_FAMILY: usize = 24 + 160; // after soi_stat 136, soi_so, soi_pcb, soi_type, soi_protocol
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAC_SOI_KIND: usize = 24 + 232;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAC_SOI_PROTO: usize = 24 + 240;
// `in_sockinfo`, first in a TCP socket's union: foreign and local port (the port's two bytes in
// network order first), then the foreign and the local address in
// 16 bytes each (an IPv4 one in the last four)
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const IN_FPORT: usize = 0;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const IN_LPORT: usize = 4;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const IN_FADDR: usize = 32;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const IN_LADDR: usize = 48;

/// The two ends, own then other, of a TCP socket in a `socket_fdinfo`; None for any other kind
/// of socket or a buffer of another size
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn mac_socket(b: &[u8]) -> Option<(SocketAddr, SocketAddr)> {
    if b.len() != MAC_SOCKET_FDINFO {
        return None;
    }
    let int = |at: usize| i32::from_ne_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    const AF_INET: i32 = 2;
    const AF_INET6: i32 = 30;
    const SOCKINFO_TCP: i32 = 2;
    if int(MAC_SOI_KIND) != SOCKINFO_TCP {
        return None;
    }
    let p = MAC_SOI_PROTO;
    let end = |addr: usize, port: usize| {
        let port = u16::from_be_bytes([b[p + port], b[p + port + 1]]);
        let a = &b[p + addr..p + addr + 16];
        match int(MAC_SOI_FAMILY) {
            AF_INET => Some(SocketAddr::new(std::net::IpAddr::from([a[12], a[13], a[14], a[15]]), port)),
            AF_INET6 => Some(SocketAddr::new(std::net::IpAddr::from(<[u8; 16]>::try_from(a).ok()?), port)),
            _ => None,
        }
    };
    Some((end(IN_LADDR, IN_LPORT)?, end(IN_FADDR, IN_FPORT)?))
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

    // The offsets above, from memory, proved by the Mac itself: a C file prints sizeof and offsetof
    // from the real <sys/proc_info.h> and each is compared with its constant
    #[cfg(target_os = "macos")]
    #[test]
    fn the_macos_offsets_are_the_headers() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("proc_info");
        let src = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/macos/proc_info.c");
        let built = std::process::Command::new("cc").args([src, "-o"]).arg(&exe).status().unwrap();
        assert!(built.success(), "the C file did not compile");
        let out = std::process::Command::new(&exe).output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let got = |k: &str| -> usize { text.lines().find_map(|l| l.strip_prefix(&format!("{k}="))).unwrap_or_else(|| panic!("{k} not printed: {text}")).parse().unwrap() };
        assert_eq!(got("socket_fdinfo"), MAC_SOCKET_FDINFO);
        assert_eq!(got("soi_family"), MAC_SOI_FAMILY);
        assert_eq!(got("soi_kind"), MAC_SOI_KIND);
        assert_eq!(got("soi_proto"), MAC_SOI_PROTO);
        assert_eq!(got("tcp_ini"), 0, "the in_sockinfo is first in the TCP view");
        assert_eq!((got("fport"), got("lport"), got("faddr"), got("laddr")), (IN_FPORT, IN_LPORT, IN_FADDR, IN_LADDR));
        assert_eq!(got("v4_in_addr"), 12, "an IPv4 address is the last four of the 16");
        assert_eq!((got("kind_tcp"), got("af_inet")), (2, 2));
    }

    // a macOS TCP `socket_fdinfo` as <sys/proc_info.h> lays it out, built here: its own end then the
    // other, a v4 address in the last four bytes of its 16, ports in network order
    #[test]
    fn reads_macos_socket_info() {
        let mut b = vec![0u8; MAC_SOCKET_FDINFO];
        let put = |b: &mut Vec<u8>, at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
        put(&mut b, MAC_SOI_FAMILY, &2i32.to_ne_bytes());
        put(&mut b, MAC_SOI_KIND, &2i32.to_ne_bytes());
        let p = MAC_SOI_PROTO;
        put(&mut b, p + IN_LPORT, &41000u16.to_be_bytes());
        put(&mut b, p + IN_FPORT, &8443u16.to_be_bytes());
        put(&mut b, p + IN_LADDR + 12, &[127, 0, 0, 1]);
        put(&mut b, p + IN_FADDR + 12, &[127, 0, 0, 1]);
        let (own, other): (SocketAddr, SocketAddr) = ("127.0.0.1:41000".parse().unwrap(), "127.0.0.1:8443".parse().unwrap());
        assert_eq!(mac_socket(&b), Some((own, other)));
        // not a TCP socket, a buffer of another size, a family that is neither
        let mut udp = b.clone();
        put(&mut udp, MAC_SOI_KIND, &1i32.to_ne_bytes());
        assert_eq!(mac_socket(&udp), None);
        assert_eq!(mac_socket(&b[..b.len() - 1]), None);
        let mut unix = b.clone();
        put(&mut unix, MAC_SOI_FAMILY, &1i32.to_ne_bytes());
        assert_eq!(mac_socket(&unix), None);
        let mut v6 = b.clone();
        put(&mut v6, MAC_SOI_FAMILY, &30i32.to_ne_bytes());
        let mut lo6 = [0u8; 16];
        lo6[15] = 1;
        put(&mut v6, p + IN_LADDR, &lo6);
        put(&mut v6, p + IN_FADDR, &lo6);
        assert_eq!(mac_socket(&v6), Some(("[::1]:41000".parse().unwrap(), "[::1]:8443".parse().unwrap())));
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
    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    #[test]
    fn my_own_connection_is_mine() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let c = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (s, peer) = l.accept().unwrap();
        assert_eq!(owner(peer, s.local_addr().unwrap()), Owner::Me);
        drop(c);
    }
}
