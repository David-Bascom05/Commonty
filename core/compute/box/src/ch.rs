// A computer on Cloud Hypervisor (docs/design/compute.md, VM engines): its
// command line (commonty_vmm::ch, the same rules as a CI job's), passt
// behind its internet NIC, a network namespace of its own holding the taps
// of its private networks, its disks on a ZFS dataset encrypted with its
// key, and the supervisor that runs it in its unit and carries its private
// networks' frames.
//
// The private networks: in the computer's namespace, for each network, a
// bridge joining two taps the box makes as the computer's user. The box
// opens both there; Cloud Hypervisor gets one (`pa<i>`, as a descriptor, so
// it opens no tap itself), the supervisor the other (`pb<i>`), and carries
// frames between it and the router's link (each after a 4-byte big-endian
// length, as the router speaks to QEMU). The namespace has no address,
// route or IPv6, so nothing on those links reaches any network stack.

use crate::computer::{Computer, OVERHEAD};
use crate::qemu::{Dirs, WAN_MAC};
use commonty_vmm::{ch, safe};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// The guest agent's vsock port (qemu-ga -m vsock-listen) and the game
/// runner's; the guest's CID, the same for every VM, as each VM's vsock is
/// its own Unix socket
pub const AGENT_PORT: u32 = 1024;
pub const GAME_PORT: u32 = 1025;
pub const GUEST_CID: u32 = 3;
/// a frame on a private network's link, at most
const FRAME_MAX: usize = 65535;

/// Cloud Hypervisor as the box's release installs it
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Installed {
    pub binary: PathBuf,
    /// its UEFI firmware (OVMF's CLOUDHV build)
    pub firmware: PathBuf,
    pub passt: PathBuf,
    pub ip: PathBuf,
    pub zfs: PathBuf,
}

/// The computer's network namespace
pub fn netns(id: &str) -> String {
    format!("commonty-{id}")
}

/// What runs in the computer's unit: the supervisor (`ch-run`), which
/// starts Cloud Hypervisor once it has its private networks' links, if any
pub fn launch(i: &Installed, c: &Computer, d: &Dirs, backing: &Path, nested_offered: bool) -> Result<Command, String> {
    c.check()?;
    if c.nested && !nested_offered {
        return Err("this box offers no nested virtualisation".into());
    }
    let (root, home, seed) = (d.root(), d.home(), d.seed());
    // each network's MAC is the network's (the attach socket's answer),
    // put in by the supervisor with the links: a placeholder here
    let taps: Vec<ch::Tap> = (0..c.networks.len()).map(|n| ch::Tap { fd: 3 + n as i32, mac: "02:00:00:00:00:00" }).collect();
    let (api, vsock, net, console) = (d.api(), d.vsock(), d.net(), d.console());
    let m = ch::Machine {
        firmware: &i.firmware,
        cpus: c.cpu_millis.div_ceil(1000),
        nested: c.nested,
        memory_mib: c.memory >> 20,
        disks: vec![
            ch::Disk { path: &root, format: ch::Format::Qcow2 { backing: true }, readonly: false, serial: None, id: Some("root") },
            ch::Disk { path: &home, format: ch::Format::Qcow2 { backing: false }, readonly: false, serial: None, id: Some("home") },
            ch::Disk { path: &seed, format: ch::Format::Raw, readonly: true, serial: None, id: Some("seed") },
        ],
        net: Some(ch::Net { socket: &net, mac: WAN_MAC }),
        taps,
        vsock: Some(ch::Vsock { cid: GUEST_CID, socket: &vsock }),
        serial: Some(&console),
        reads: vec![backing],
        api: Some(&api),
        balloon: true,
    };
    let args = m.args()?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(exe);
    cmd.env_clear().arg("ch-run").arg(safe(&d.links())?).arg(c.networks.len().to_string()).arg("--").arg(&i.binary).args(args);
    Ok(cmd)
}

/// passt for the computer, in a unit of its own in the box's namespace
pub fn passt(i: &Installed, d: &Dirs) -> Result<Command, String> {
    commonty_vmm::passt::command(&i.passt, &d.net())
}

/// The commands that make the computer's namespace and, for each private
/// network, a bridge and its two taps, the computer's user's. IPv6 is put
/// off in it first (`quiet_netns`), before any interface is made
pub fn netns_up(i: &Installed, id: &str, uid: u32, networks: usize) -> Vec<Command> {
    let ns = netns(id);
    let ip = |args: &[&str]| {
        let mut c = Command::new(&i.ip);
        c.env_clear().args(args);
        c
    };
    let user = uid.to_string();
    let mut out = Vec::new();
    for n in 0..networks {
        let (pa, pb, br) = (format!("pa{n}"), format!("pb{n}"), format!("br{n}"));
        out.push(ip(&["-n", &ns, "tuntap", "add", "dev", &pa, "mode", "tap", "user", &user, "group", &user, "vnet_hdr"]));
        out.push(ip(&["-n", &ns, "tuntap", "add", "dev", &pb, "mode", "tap", "user", &user, "group", &user]));
        out.push(ip(&["-n", &ns, "link", "add", &br, "type", "bridge"]));
        for dev in [&pa, &pb] {
            out.push(ip(&["-n", &ns, "link", "set", dev, "master", &br]));
        }
        for dev in [&pa, &pb, &br] {
            out.push(ip(&["-n", &ns, "link", "set", dev, "up"]));
        }
    }
    out
}

/// The namespace itself
pub fn netns_add(i: &Installed, id: &str) -> Command {
    let mut c = Command::new(&i.ip);
    c.env_clear().args(["netns", "add", &netns(id)]);
    c
}

/// Runs `f` on a thread of its own inside the computer's namespace
fn in_netns<T: Send + 'static>(id: &str, f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let path = format!("/run/netns/{}", netns(id));
    std::thread::spawn(move || {
        let ns = std::fs::File::open(&path).map_err(|e| format!("{path}: {e}"))?;
        // SAFETY: setns on this thread only, with a namespace descriptor
        if unsafe { libc::setns(ns.as_raw_fd(), libc::CLONE_NEWNET) } != 0 {
            return Err(format!("entering {path}: {}", std::io::Error::last_os_error()));
        }
        f()
    })
    .join()
    .map_err(|_| "the namespace's thread failed".to_string())?
}

/// IPv6 off in the namespace, for every interface made in it after
pub fn quiet_netns(id: &str) -> Result<(), String> {
    in_netns(id, || {
        for key in ["all", "default"] {
            let p = format!("/proc/sys/net/ipv6/conf/{key}/disable_ipv6");
            std::fs::write(&p, b"1").map_err(|e| format!("{p}: {e}"))?;
        }
        Ok(())
    })
}

pub fn netns_down(i: &Installed, id: &str) -> Command {
    let mut c = Command::new(&i.ip);
    c.env_clear().args(["netns", "delete", &netns(id)]);
    c
}

const TUNSETIFF: libc::c_ulong = 0x400454ca;
const IFF_TAP: libc::c_short = 0x0002;
const IFF_NO_PI: libc::c_short = 0x1000;
const IFF_VNET_HDR: libc::c_short = 0x4000;

fn open_tap(name: &str, flags: libc::c_short) -> Result<OwnedFd, String> {
    #[repr(C)]
    struct IfReq {
        name: [u8; 16],
        flags: libc::c_short,
        pad: [u8; 22],
    }
    let mut req = IfReq { name: [0; 16], flags, pad: [0; 22] };
    if name.len() >= 16 {
        return Err("an odd tap name".into());
    }
    req.name[..name.len()].copy_from_slice(name.as_bytes());
    // SAFETY: open and ioctl with a request of the size TUNSETIFF reads;
    // the descriptor is owned at once
    unsafe {
        let fd = libc::open(c"/dev/net/tun".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
        if fd < 0 {
            return Err(format!("/dev/net/tun: {}", std::io::Error::last_os_error()));
        }
        let fd = OwnedFd::from_raw_fd(fd);
        if libc::ioctl(fd.as_raw_fd(), TUNSETIFF, &mut req) < 0 {
            return Err(format!("tap {name}: {}", std::io::Error::last_os_error()));
        }
        Ok(fd)
    }
}

/// Both taps of each private network, opened in the computer's namespace:
/// Cloud Hypervisor's (with the virtio-net header) and the supervisor's
pub fn open_taps(id: &str, networks: usize) -> Result<Vec<(OwnedFd, OwnedFd)>, String> {
    in_netns(id, move || {
        (0..networks)
            .map(|n| Ok((open_tap(&format!("pa{n}"), IFF_TAP | IFF_NO_PI | IFF_VNET_HDR)?, open_tap(&format!("pb{n}"), IFF_TAP | IFF_NO_PI)?)))
            .collect()
    })
}

/// The computer's dataset: a child of the one holding the computers'
/// directory, its own encryption root under the computer's key
pub fn dataset(i: &Installed, computers: &Path, id: &str) -> Result<String, String> {
    if id.len() != 16 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("an odd computer id".into());
    }
    let out = Command::new(&i.zfs).env_clear().args(["list", "-H", "-o", "name"]).arg(computers).output().map_err(|e| e.to_string())?;
    let parent = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || parent.is_empty() {
        return Err("the computers' directory is not on ZFS".into());
    }
    // a dataset of a computer already is never a parent
    let parent = parent.rsplit_once("/commonty-computer-").map_or(parent.clone(), |(p, _)| p.to_string());
    Ok(format!("{parent}/commonty-computer-{id}"))
}

/// The commands that make it: AES-256-GCM, the key from the root-only key
/// file, mounted at the computer's disks directory
pub fn make_dataset(i: &Installed, name: &str, key: &Path, at: &Path) -> Command {
    let mut c = Command::new(&i.zfs);
    c.env_clear()
        .arg("create")
        .args(["-o", "encryption=aes-256-gcm", "-o", "keyformat=hex", "-o", "compression=off", "-o", "atime=off"])
        .args(["-o", "setuid=off", "-o", "devices=off", "-o", "exec=off"])
        .arg("-o")
        .arg(format!("keylocation=file://{}", key.display()))
        .arg("-o")
        .arg(format!("mountpoint={}", at.display()))
        .arg(name);
    c
}

/// The scope's memory cap: the guest's, Cloud Hypervisor's and passt's
pub fn memory_max(c: &Computer) -> u64 {
    c.memory + OVERHEAD
}

/// What the supervisor is told with the links: each network's MAC
#[derive(Serialize, Deserialize)]
struct Links {
    macs: Vec<String>,
}

/// As the computer's user, with each network's Cloud Hypervisor tap,
/// supervisor tap and router link at 3, 4, 5, then 6, 7, 8...: all handed to
/// the supervisor on its links socket, with the MACs
pub fn links_main(socket: &Path, macs: &[&str]) -> Result<(), String> {
    for m in macs {
        if m.len() != 17 || !m.split(':').all(|b| b.len() == 2 && b.bytes().all(|c| c.is_ascii_hexdigit())) {
            return Err("an odd MAC".into());
        }
    }
    let until = Instant::now() + Duration::from_secs(20);
    let s = loop {
        match crate::qmp::connect(socket) {
            Ok(s) => break s,
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(format!("the VM's supervisor: {e}")),
        }
    };
    let fds: Vec<RawFd> = (0..macs.len() as i32 * 3).map(|n| 3 + n).collect();
    let msg = serde_json::to_vec(&Links { macs: macs.iter().map(|m| m.to_string()).collect() }).map_err(|e| e.to_string())?;
    send_fds(s.as_raw_fd(), &msg, &fds)?;
    let mut ok = [0u8; 2];
    (&s).read_exact(&mut ok).map_err(|e| format!("the VM's supervisor: {e}"))?;
    if &ok != b"ok" {
        return Err("the VM's supervisor refused the links".into());
    }
    Ok(())
}

fn send_fds(sock: RawFd, data: &[u8], fds: &[RawFd]) -> Result<(), String> {
    // SAFETY: the message and its one SCM_RIGHTS header point at buffers
    // that live through the call
    unsafe {
        let mut iov = libc::iovec { iov_base: data.as_ptr() as *mut _, iov_len: data.len() };
        let bytes = std::mem::size_of_val(fds) as u32;
        let space = libc::CMSG_SPACE(bytes.max(1)) as usize;
        let mut cbuf = vec![0u8; space];
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        if !fds.is_empty() {
            msg.msg_control = cbuf.as_mut_ptr() as *mut _;
            msg.msg_controllen = space as _;
            let c = libc::CMSG_FIRSTHDR(&msg);
            (*c).cmsg_level = libc::SOL_SOCKET;
            (*c).cmsg_type = libc::SCM_RIGHTS;
            (*c).cmsg_len = libc::CMSG_LEN(bytes) as _;
            std::ptr::copy_nonoverlapping(fds.as_ptr() as *const u8, libc::CMSG_DATA(c), bytes as usize);
        }
        if libc::sendmsg(sock, &msg, 0) != data.len() as isize {
            return Err(std::io::Error::last_os_error().to_string());
        }
    }
    Ok(())
}

/// One message and the descriptors with it, at most `max`; any more than
/// that is refused (and closed)
fn recv_fds(sock: RawFd, max: usize) -> Result<(Vec<u8>, Vec<OwnedFd>), String> {
    let mut data = vec![0u8; 4096];
    let space = unsafe { libc::CMSG_SPACE((max.max(1) * std::mem::size_of::<RawFd>()) as u32) } as usize;
    let mut cbuf = vec![0u8; space];
    let mut fds = Vec::new();
    // SAFETY: buffers live through the call; each descriptor received is
    // owned at once
    unsafe {
        let mut iov = libc::iovec { iov_base: data.as_mut_ptr() as *mut _, iov_len: data.len() };
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = cbuf.as_mut_ptr() as *mut _;
        msg.msg_controllen = space as _;
        let n = libc::recvmsg(sock, &mut msg, libc::MSG_CMSG_CLOEXEC);
        if n < 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let mut c = libc::CMSG_FIRSTHDR(&msg);
        while !c.is_null() {
            if (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                let count = ((*c).cmsg_len as usize - libc::CMSG_LEN(0) as usize) / std::mem::size_of::<RawFd>();
                for k in 0..count {
                    let fd = std::ptr::read_unaligned((libc::CMSG_DATA(c) as *const RawFd).add(k));
                    fds.push(OwnedFd::from_raw_fd(fd));
                }
            }
            c = libc::CMSG_NXTHDR(&msg, c);
        }
        if msg.msg_flags & libc::MSG_CTRUNC != 0 {
            return Err("more descriptors than links".into());
        }
        data.truncate(n as usize);
    }
    Ok((data, fds))
}

/// `ch-run LINKS N -- CLOUD-HYPERVISOR ARGS...`, the computer's unit, as
/// its user: with N private networks, waits on LINKS for their taps and
/// links (`links_main`), starts Cloud Hypervisor with each network's tap at
/// 3, 4... (its MAC put in its NIC), carries each network's frames, and
/// ends with Cloud Hypervisor
pub fn ch_run_main(links: &Path, n: usize, vmm: &str, args: &[String]) -> Result<(), String> {
    if n > 4 {
        return Err("more than four private networks".into());
    }
    let mut args = args.to_vec();
    let mut held: Vec<OwnedFd> = Vec::new();
    let mut relays = Vec::new();
    if n > 0 {
        let _ = std::fs::remove_file(links);
        let listener = std::os::unix::net::UnixListener::bind(links).map_err(|e| format!("{}: {e}", links.display()))?;
        let (s, _) = listener.accept().map_err(|e| e.to_string())?;
        drop(listener);
        let _ = std::fs::remove_file(links);
        let (msg, fds) = recv_fds(s.as_raw_fd(), n * 3)?;
        let told: Links = serde_json::from_slice(&msg).map_err(|_| "odd links".to_string())?;
        if fds.len() != n * 3 || told.macs.len() != n {
            return Err("the links do not match the networks".into());
        }
        let mut fds = fds.into_iter();
        for (k, mac) in told.macs.iter().enumerate() {
            let (pa, pb, link) = (fds.next().unwrap(), fds.next().unwrap(), fds.next().unwrap());
            // the network's MAC in its NIC: only the placeholder of
            // `launch` is replaced, and the result checked again
            let want = format!("fd=[{}],mac=02:00:00:00:00:00,id=pn{k}", 3 + k);
            let at = args.iter().position(|a| *a == want).ok_or("the private network's NIC is not where it was put")?;
            args[at] = format!("fd=[{}],mac={mac},id=pn{k}", 3 + k);
            held.push(pa);
            relays.push((pb, link));
        }
        ch::check(&args, true, true, n)?;
        (&s).write_all(b"ok").map_err(|e| e.to_string())?;
    }
    for (tap, link) in relays {
        relay(tap, link)?;
    }
    let raw: Vec<RawFd> = held.iter().map(|f| f.as_raw_fd()).collect();
    let mut c = Command::new(vmm);
    c.env_clear().args(&args);
    use std::os::unix::process::CommandExt;
    // SAFETY: only dup2, async-signal-safe, between fork and exec; each
    // source is moved above 100 first, so no target overwrites a source
    unsafe {
        c.pre_exec(move || {
            let mut high = Vec::new();
            for &f in &raw {
                let h = libc::fcntl(f, libc::F_DUPFD, 100);
                if h < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                high.push(h);
            }
            for (k, &h) in high.iter().enumerate() {
                if libc::dup2(h, 3 + k as i32) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let status = c.status().map_err(|e| format!("{vmm}: {e}"))?;
    drop(held);
    if status.success() {
        Ok(())
    } else {
        Err(format!("Cloud Hypervisor ended: {status}"))
    }
}

/// A private network's frames, both ways: the tap gives and takes one frame
/// a read or write; the router's link, each after its 4-byte length
fn relay(tap: OwnedFd, link: OwnedFd) -> Result<(), String> {
    let tap = std::fs::File::from(tap);
    let link = std::os::unix::net::UnixStream::from(link);
    let (mut tap_in, mut tap_out) = (tap.try_clone().map_err(|e| e.to_string())?, tap);
    let (mut link_in, mut link_out) = (link.try_clone().map_err(|e| e.to_string())?, link);
    std::thread::spawn(move || {
        let mut buf = vec![0u8; FRAME_MAX];
        loop {
            let n = match tap_in.read(&mut buf) {
                Ok(0) => return,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return,
            };
            let mut framed = (n as u32).to_be_bytes().to_vec();
            framed.extend_from_slice(&buf[..n]);
            if link_out.write_all(&framed).is_err() {
                return;
            }
        }
    });
    std::thread::spawn(move || {
        let mut buf = vec![0u8; FRAME_MAX];
        loop {
            let mut len = [0u8; 4];
            if link_in.read_exact(&mut len).is_err() {
                return;
            }
            let n = u32::from_be_bytes(len) as usize;
            if n == 0 || n > FRAME_MAX {
                return;
            }
            if link_in.read_exact(&mut buf[..n]).is_err() {
                return;
            }
            // a frame the tap refuses (too large for it) is dropped, as a
            // switch drops one
            let _ = tap_out.write(&buf[..n]);
        }
    });
    Ok(())
}

/// The computer's links handed to its supervisor: as the computer's user,
/// each network's two taps and its router link at 3, 4, 5... (`links_main`)
pub fn hand_links(links: &Path, uid: u32, nets: Vec<(String, OwnedFd, OwnedFd, OwnedFd)>, limit: Duration) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut c = Command::new(exe);
    c.env_clear().arg("ch-links").arg(links);
    let mut high = Vec::new();
    for (mac, a, b, l) in &nets {
        c.arg(mac);
        for fd in [a, b, l] {
            // SAFETY: fcntl on a descriptor this function owns; the new one
            // is owned below
            let h = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 100) };
            if h < 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            high.push(unsafe { OwnedFd::from_raw_fd(h) });
        }
    }
    drop(nets);
    let raw: Vec<i32> = high.iter().map(|f| f.as_raw_fd()).collect();
    use std::os::unix::process::CommandExt;
    // SAFETY: only dup2, async-signal-safe, between fork and exec
    unsafe {
        c.pre_exec(move || {
            for (k, &f) in raw.iter().enumerate() {
                if libc::dup2(f, 3 + k as i32) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let mut child = c
        .uid(uid)
        .gid(uid)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("ch-links: {e}"))?;
    drop(high);
    let until = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if status.success() {
                return Ok(());
            }
            let mut why = String::new();
            if let Some(mut e) = child.stderr.take() {
                let _ = (&mut e).take(500).read_to_string(&mut why);
            }
            return Err(format!("the private networks' links: {}", why.trim().trim_start_matches("commonty-compute-box: ")));
        }
        if Instant::now() > until {
            let _ = child.kill();
            let _ = child.wait();
            return Err("the private networks' links: the VM's supervisor is not answering".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// An API request to the running VM, through a pipe running as its user
pub fn api(d: &Dirs, uid: u32, method: &str, path: &str, body: Option<&str>, limit: Duration) -> Result<Vec<u8>, String> {
    let mut line = crate::qmp::pipe(&crate::qemu::Chan { socket: d.api(), port: None }, uid, limit)?;
    commonty_vmm::api::ok(commonty_vmm::api::request(line.stream(), method, path, body)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::computer::{Os, Where, GIB};

    fn computer(networks: usize) -> Computer {
        let nic = |n: usize| crate::computer::Nic { network: format!("{n:064x}"), node: "dev.dana".into() };
        Computer {
            id: "0123456789abcdef".into(),
            name: "dev".into(),
            os: Os::Debian,
            cpu_millis: 1500,
            memory: 2 * GIB,
            root_bytes: 16 * GIB,
            home_bytes: 4 * GIB,
            place: Where::MyHardwareOnly,
            nested: false,
            networks: (0..networks).map(nic).collect(),
        }
    }
    fn installed() -> Installed {
        Installed { binary: "/ch".into(), firmware: "/CLOUDHV.fd".into(), passt: "/passt".into(), ip: "/ip".into(), zfs: "/zfs".into() }
    }
    fn dirs() -> Dirs {
        Dirs { disks: "/data/compute/0123456789abcdef".into(), run: "/run/commonty-compute/0123456789abcdef".into() }
    }
    fn args(c: &Command) -> Vec<String> {
        c.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    // the same rules as QEMU's computer: no console file or display, its
    // internet behind passt, its disks encrypted (by ZFS here), nested only
    // where offered, the rescue console a socket, an API socket in its own
    // directory, vsock for the agent and nothing host-wide
    #[test]
    fn the_vm_keeps_the_rules() {
        let a = args(&launch(&installed(), &computer(0), &dirs(), Path::new("/images/debian-x.qcow2"), false).unwrap());
        assert_eq!(&a[..4], ["ch-run", "/run/commonty-compute/0123456789abcdef/vm/links.sock", "0", "--"]);
        let vm = &a[5..];
        ch::check(vm, true, true, 0).unwrap();
        let all = vm.join(" ");
        assert!(all.contains("--serial socket=/run/commonty-compute/0123456789abcdef/vm/console.sock"), "{all}");
        assert!(all.contains("--api-socket path=/run/commonty-compute/0123456789abcdef/vm/api.sock"), "{all}");
        assert!(all.contains("--vsock cid=3,socket=/run/commonty-compute/0123456789abcdef/vm/vsock.sock"), "{all}");
        assert!(all.contains(&format!("vhost_user=true,socket=/run/commonty-compute/0123456789abcdef/vm/net.sock,vhost_mode=client,mac={WAN_MAC}")), "{all}");
        assert!(all.contains("nested=off") && all.contains("boot=2,") && all.contains("size=2048M,shared=on"), "{all}");
        assert!(all.contains("--landlock-rules path=/images/debian-x.qcow2,access=r") && all.contains("free_page_reporting=on"), "{all}");
        assert!(all.contains("root.qcow2,image_type=qcow2,backing_files=on,id=root") && all.contains("seed.img,image_type=raw,readonly=on"), "{all}");
        assert!(!all.contains("encrypt") && !all.contains("tap=") && !all.contains("file="), "{all}");
        assert!(launch(&installed(), &Computer { nested: true, ..computer(0) }, &dirs(), Path::new("/i"), false).is_err());
        assert!(args(&launch(&installed(), &Computer { nested: true, ..computer(0) }, &dirs(), Path::new("/i"), true).unwrap()).join(" ").contains("nested=on"));
    }

    #[test]
    fn a_nic_for_each_network_on_a_handed_tap() {
        let a = args(&launch(&installed(), &computer(2), &dirs(), Path::new("/i"), false).unwrap());
        let all = a.join(" ");
        assert!(all.contains("--net fd=[3],mac=02:00:00:00:00:00,id=pn0") && all.contains("--net fd=[4],mac=02:00:00:00:00:00,id=pn1"), "{all}");
        let up: Vec<String> = netns_up(&installed(), "0123456789abcdef", 62500, 1).iter().map(|c| args(c).join(" ")).collect();
        assert_eq!(args(&netns_add(&installed(), "0123456789abcdef")).join(" "), "netns add commonty-0123456789abcdef");
        assert!(up.iter().any(|c| c.ends_with("tuntap add dev pa0 mode tap user 62500 group 62500 vnet_hdr")), "{up:?}");
        assert!(!up.iter().any(|c| c.contains(" addr ") || c.contains(" route ")), "no address or route: {up:?}");
    }

    #[test]
    fn the_dataset_is_encrypted_with_the_computers_key() {
        let a = args(&make_dataset(&installed(), "tank/enc/system/var/commonty-computer-0123456789abcdef", Path::new("/var/lib/commonty-compute/keys/0123456789abcdef"), Path::new("/var/lib/commonty-compute/computers/0123456789abcdef"))).join(" ");
        assert!(a.contains("encryption=aes-256-gcm") && a.contains("keyformat=hex") && a.contains("keylocation=file:///var/lib/commonty-compute/keys/0123456789abcdef"), "{a}");
        assert!(a.contains("devices=off") && a.contains("setuid=off") && a.contains("exec=off"), "{a}");
        assert!(dataset(&installed(), Path::new("/x"), "../etc").is_err());
    }

    // frames cross the relay both ways, each after its length on the link
    #[test]
    fn the_relay_carries_frames() {
        let (tap_box, tap_relay) = std::os::unix::net::UnixDatagram::pair().unwrap();
        let (mut router, link) = std::os::unix::net::UnixStream::pair().unwrap();
        relay(OwnedFd::from(tap_relay), OwnedFd::from(link)).unwrap();
        tap_box.send(b"from the guest").unwrap();
        let mut len = [0u8; 4];
        router.read_exact(&mut len).unwrap();
        let mut frame = vec![0u8; u32::from_be_bytes(len) as usize];
        router.read_exact(&mut frame).unwrap();
        assert_eq!(frame, b"from the guest");
        router.write_all(&[0, 0, 0, 9]).unwrap();
        router.write_all(b"to guest!").unwrap();
        let mut got = [0u8; 64];
        let n = tap_box.recv(&mut got).unwrap();
        assert_eq!(&got[..n], b"to guest!");
    }
}
