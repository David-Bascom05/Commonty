// A computer's place on a private network, asked of the box's network service
// on its attach socket (commonty_network::vm, `serve_attach` and `request`):
// one JSON line naming the network and the node, answered with the VM's
// settings as a JSON line and QEMU's end of a new link as a file descriptor.
// The same exchange as `commonty_network::vm::request`, kept here so the
// compute service does not carry the network's transport; the compute-boot
// VM test holds the two to each other.

use crate::computer::Nic;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

/// What the guest sets on that network's NIC, from its cloud-init network
/// config: static, on-link, no gateway
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub mac: String,
    /// `100.B.x.y/16`, when the network gives this node one
    pub v4: Option<String>,
    /// `fdXX:...:iid/48`
    pub v6: String,
    pub dns: Vec<String>,
    /// the search domain routed to `dns` only
    pub domain: String,
    pub mtu: usize,
}

impl Settings {
    /// Only what the seed may write: the network service is the box's own,
    /// but nothing it says shapes more than these fields
    pub fn check(&self) -> Result<(), String> {
        let mac_ok = self.mac.len() == 17 && self.mac.split(':').all(|b| b.len() == 2 && b.bytes().all(|c| c.is_ascii_hexdigit()));
        let addr = |a: &str, v6: bool| {
            a.split_once('/').is_some_and(|(ip, len)| {
                let ip: Option<std::net::IpAddr> = ip.parse().ok();
                ip.is_some_and(|ip| ip.is_ipv6() == v6) && len.parse::<u8>().is_ok_and(|l| l <= if v6 { 128 } else { 32 })
            })
        };
        let dns_ok = !self.dns.is_empty() && self.dns.len() <= 4 && self.dns.iter().all(|d| d.parse::<std::net::IpAddr>().is_ok());
        let domain_ok = !self.domain.is_empty() && self.domain.len() <= 63 && self.domain.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !mac_ok || !addr(&self.v6, true) || !self.v4.as_deref().is_none_or(|a| addr(a, false)) || !dns_ok || !domain_ok || !(576..=9000).contains(&self.mtu) {
            return Err("odd settings from the network service".into());
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct Ask<'a> {
    network: &'a str,
    node: &'a str,
}

/// The VM's settings on `nic`'s network and QEMU's end of its link, or why
/// not (a node the records do not place on this box is refused)
pub fn request(attach: &Path, nic: &Nic) -> Result<(Settings, OwnedFd), String> {
    let mut s = UnixStream::connect(attach).map_err(|e| format!("the box's private network: {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(10))).map_err(|e| e.to_string())?;
    let mut line = serde_json::to_vec(&Ask { network: &nic.network, node: &nic.node }).map_err(|e| e.to_string())?;
    line.push(b'\n');
    s.write_all(&line).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 4096];
    let (n, fd) = recv_fd(s.as_raw_fd(), &mut buf)?;
    let text = String::from_utf8_lossy(&buf[..n]);
    match (serde_json::from_str::<Settings>(text.trim()), fd) {
        (Ok(set), Some(fd)) => {
            set.check()?;
            Ok((set, fd))
        }
        _ => Err(format!("not on {} here: {}", nic.node, text.trim().chars().take(200).collect::<String>())),
    }
}

fn open_line(nic: &Nic, tcp: &[u16], udp: &[u16]) -> String {
    serde_json::json!({ "open": { "network": nic.network, "node": nic.node, "ports": { "tcp": tcp, "udp": udp } } }).to_string()
}

/// Which ports of a game server its guests reach, said to the network
/// service (commonty_network::vm, `Opens`). False: it does not carry that
/// node as a server on that network
pub fn open(attach: &Path, nic: &Nic, tcp: &[u16], udp: &[u16]) -> Result<bool, String> {
    let mut s = UnixStream::connect(attach).map_err(|e| format!("the box's private network: {e}"))?;
    s.set_read_timeout(Some(Duration::from_secs(10))).map_err(|e| e.to_string())?;
    let line = open_line(nic, tcp, udp);
    s.write_all(format!("{line}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut said = String::new();
    s.take(256).read_to_string(&mut said).map_err(|e| e.to_string())?;
    serde_json::from_str::<serde_json::Value>(said.trim())
        .ok()
        .and_then(|v| v["open"].as_bool())
        .ok_or_else(|| "the box's private network does not know guests' ports yet".into())
}

fn recv_fd(sock: RawFd, buf: &mut [u8]) -> Result<(usize, Option<OwnedFd>), String> {
    // SAFETY: the message points at `buf` and a control buffer that live
    // through the call; a descriptor in it is taken once, as an OwnedFd
    unsafe {
        let mut iov = libc::iovec { iov_base: buf.as_mut_ptr() as *mut _, iov_len: buf.len() };
        let space = libc::CMSG_SPACE(std::mem::size_of::<libc::c_int>() as u32) as usize;
        let mut cbuf = vec![0u8; space];
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = cbuf.as_mut_ptr() as *mut _;
        msg.msg_controllen = space as _;
        let n = libc::recvmsg(sock, &mut msg, libc::MSG_CMSG_CLOEXEC);
        if n < 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let c = libc::CMSG_FIRSTHDR(&msg);
        let fd = (!c.is_null() && (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS)
            .then(|| OwnedFd::from_raw_fd(std::ptr::read_unaligned(libc::CMSG_DATA(c) as *const libc::c_int)));
        Ok((n as usize, fd))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> Settings {
        Settings {
            mac: "02:5e:00:11:22:33".into(),
            v4: Some("100.70.1.2/16".into()),
            v6: "fd12:3456:789a::1:2/48".into(),
            dns: vec!["fd12:3456:789a::53".into(), "100.70.0.53".into()],
            domain: "internal".into(),
            mtu: 1280,
        }
    }

    #[test]
    fn only_plain_settings_reach_the_seed() {
        good().check().unwrap();
        Settings { v4: None, ..good() }.check().unwrap();
        for bad in [
            Settings { mac: "02:5e:00:11:22:33\nx".into(), ..good() },
            Settings { v6: "100.70.1.2/16".into(), ..good() },
            Settings { v4: Some("fd12::1/48".into()), ..good() },
            Settings { dns: vec!["1.1.1.1\n".into()], ..good() },
            Settings { dns: vec![], ..good() },
            Settings { domain: "internal\"".into(), ..good() },
            Settings { mtu: 70000, ..good() },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }

    // the same line as core/network's test `the_ports_line` takes
    #[test]
    fn the_ports_line() {
        let nic = Nic { network: "ab".repeat(32), node: "craft.alice".into() };
        let line = open_line(&nic, &[25565], &[25565, 2457]);
        assert_eq!(line, format!(r#"{{"open":{{"network":"{}","node":"craft.alice","ports":{{"tcp":[25565],"udp":[25565,2457]}}}}}}"#, "ab".repeat(32)));
        let at = std::env::temp_dir().join(format!("commonty-ports-line-{}", std::process::id()));
        for (answer, want) in [("{\"open\":true}\n", Ok(true)), ("{\"open\":false}\n", Ok(false)), ("", Err(()))] {
            let _ = std::fs::remove_file(&at);
            let l = std::os::unix::net::UnixListener::bind(&at).unwrap();
            let t = std::thread::spawn(move || {
                let (mut s, _) = l.accept().unwrap();
                let mut got = String::new();
                std::io::BufRead::read_line(&mut std::io::BufReader::new(&s), &mut got).unwrap();
                s.write_all(answer.as_bytes()).unwrap();
                got
            });
            assert_eq!(open(&at, &nic, &[25565], &[25565, 2457]).map_err(|_| ()), want);
            assert_eq!(t.join().unwrap(), line.clone() + "\n");
        }
        std::fs::remove_file(&at).unwrap();
    }

    #[test]
    fn a_settings_line_and_a_descriptor() {
        let (a, b) = UnixStream::pair().unwrap();
        let (link, _keep) = UnixStream::pair().unwrap();
        let line = serde_json::to_string(&good()).unwrap() + "\n";
        let t = std::thread::spawn(move || {
            // SAFETY: the test's own message and control buffers
            unsafe {
                let mut iov = libc::iovec { iov_base: line.as_ptr() as *mut _, iov_len: line.len() };
                let space = libc::CMSG_SPACE(std::mem::size_of::<libc::c_int>() as u32) as usize;
                let mut cbuf = vec![0u8; space];
                let mut msg: libc::msghdr = std::mem::zeroed();
                msg.msg_iov = &mut iov;
                msg.msg_iovlen = 1;
                msg.msg_control = cbuf.as_mut_ptr() as *mut _;
                msg.msg_controllen = space as _;
                let c = libc::CMSG_FIRSTHDR(&msg);
                (*c).cmsg_level = libc::SOL_SOCKET;
                (*c).cmsg_type = libc::SCM_RIGHTS;
                (*c).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<libc::c_int>() as u32) as _;
                std::ptr::write_unaligned(libc::CMSG_DATA(c) as *mut libc::c_int, link.as_raw_fd());
                assert!(libc::sendmsg(b.as_raw_fd(), &msg, 0) > 0);
            }
        });
        t.join().unwrap();
        let mut buf = vec![0u8; 4096];
        let (n, fd) = recv_fd(a.as_raw_fd(), &mut buf).unwrap();
        assert!(fd.is_some());
        let set: Settings = serde_json::from_slice(&buf[..n]).unwrap();
        assert_eq!(set, good());
    }
}
