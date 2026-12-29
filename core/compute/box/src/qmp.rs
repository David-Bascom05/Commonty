// Talking to a running VM: QEMU's QMP socket and the guest agent's, one JSON
// message a line each way. The sockets are in a
// directory the computer's own user owns, so the box never opens them as
// root: `commonty-compute-box pipe` connects as that user (a planted link
// reaches only what the user could reach anyway), and its stdin and stdout
// are the line. Every exchange has a deadline, after which the pipe is
// killed, so a guest cannot hold the box's work up.

use crate::host::own_uid;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

// events or stale answers passed over before an answer, at most
const SKIPPED_MAX: usize = 256;

pub struct Line {
    child: Arc<Mutex<Child>>,
    out: ChildStdin,
    lines: BufReader<ChildStdout>,
    why: Option<std::process::ChildStderr>,
}

impl Drop for Line {
    fn drop(&mut self) {
        let mut c = self.child.lock().unwrap_or_else(|p| p.into_inner());
        let _ = c.kill();
        let _ = c.wait();
    }
}

/// Ends its line when dropped: a read waiting on it ends too
pub struct Ends(Weak<Mutex<Child>>);

impl Drop for Ends {
    fn drop(&mut self) {
        if let Some(c) = self.0.upgrade() {
            let _ = c.lock().unwrap_or_else(|p| p.into_inner()).kill();
        }
    }
}

/// `c` to run as the computer's user, or not at all: never as root, and as
/// anyone else only where the kernel lets it. A service that is that user
/// itself (a test's) changes nothing: naming its uid as its group is refused
/// where its group is another
fn run_as(c: &mut Command, uid: u32) -> Result<&mut Command, String> {
    if uid == 0 {
        return Err("nothing talks to a VM as root".into());
    }
    if uid != own_uid() {
        c.uid(uid).gid(uid);
    }
    Ok(c)
}

/// `pipe` to `socket`, as `uid`, killed after `limit` whatever it is doing
pub fn pipe(socket: &Path, uid: u32, limit: Duration) -> Result<Line, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut c = Command::new(exe);
    c.env_clear().arg("pipe").arg(socket);
    let mut child = run_as(&mut c, uid)?
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("pipe: {e}"))?;
    let out = child.stdin.take().ok_or("pipe: no stdin")?;
    let why = child.stderr.take();
    let lines = BufReader::new(child.stdout.take().ok_or("pipe: no stdout")?);
    let child = Arc::new(Mutex::new(child));
    let watched = Arc::downgrade(&child);
    std::thread::spawn(move || {
        let until = Instant::now() + limit;
        while Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
            if watched.strong_count() == 0 {
                return;
            }
        }
        if let Some(c) = watched.upgrade() {
            let _ = c.lock().unwrap_or_else(|p| p.into_inner()).kill();
        }
    });
    Ok(Line { child, out, lines, why })
}

impl Line {
    /// What ends this line from another thread
    pub fn ends(&self) -> Ends {
        Ends(Arc::downgrade(&self.child))
    }

    /// Why the line went quiet: what the pipe said when it ended (a
    /// refused connection, say), else that the VM did not answer in time
    fn quiet(&mut self) -> String {
        let mut why = String::new();
        if let Some(mut e) = self.why.take() {
            let _ = (&mut e).take(300).read_to_string(&mut why);
        }
        match why.trim().trim_start_matches("commonty-compute-box: ") {
            "" => "the VM is not answering".into(),
            w => format!("the VM is not answering: {w}"),
        }
    }

    fn send(&mut self, msg: &[u8]) -> Result<(), String> {
        let sent = self.out.write_all(msg).and_then(|_| self.out.write_all(b"\n")).and_then(|_| self.out.flush());
        sent.map_err(|_| self.quiet())
    }

    fn read(&mut self) -> Result<Vec<u8>, String> {
        // a line never longer than this: the answers here are small
        self.read_capped(1 << 20)
    }

    /// One line from the VM, at most `cap` bytes: a longer one is refused
    pub fn read_capped(&mut self, cap: u64) -> Result<Vec<u8>, String> {
        let mut buf = Vec::new();
        let got = (&mut self.lines).take(cap + 1).read_until(b'\n', &mut buf);
        if got.is_err() || buf.is_empty() {
            return Err(self.quiet());
        }
        if buf.len() as u64 > cap {
            return Err("the VM's answer is too long".into());
        }
        Ok(buf)
    }

    /// One line to the VM
    pub fn send_line(&mut self, msg: &[u8]) -> Result<(), String> {
        self.send(msg)
    }

    /// The answer to `msg`: its "return", or its "error" as Err; events
    /// between are passed over, a bounded number of them
    pub fn ask(&mut self, msg: &str) -> Result<Value, String> {
        self.send(msg.as_bytes())?;
        for _ in 0..SKIPPED_MAX {
            let v: Value = serde_json::from_slice(&self.read()?).map_err(|_| "not JSON from the VM".to_string())?;
            if let Some(r) = v.get("return") {
                return Ok(r.clone());
            }
            if let Some(e) = v.get("error") {
                return Err(e["desc"].as_str().unwrap_or("the VM refused").chars().take(200).collect());
            }
        }
        Err("the VM sent too much".into())
    }
}

// standard base64 with padding, as the guest agent takes a file's bytes
pub fn b64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The bytes of such base64, None for what is not
pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let s = s.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    for chunk in s.chunks(4) {
        if chunk.len() == 1 {
            return None;
        }
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * i);
        }
        out.extend_from_slice(&n.to_be_bytes()[1..chunk.len()]);
    }
    Some(out)
}

/// A file written in the guest through its agent: opened, written whole,
/// closed (closed even when the write fails)
pub fn write_guest_file(line: &mut Line, path: &str, bytes: &[u8]) -> Result<(), String> {
    let h = line.ask(&json!({"execute": "guest-file-open", "arguments": {"path": path, "mode": "w"}}).to_string())?;
    let h = h.as_i64().ok_or("the guest agent gave no handle")?;
    let wrote = line.ask(&json!({"execute": "guest-file-write", "arguments": {"handle": h,
        "buf-b64": b64(bytes)}}).to_string());
    let closed = line.ask(&json!({"execute": "guest-file-close", "arguments": {"handle": h}}).to_string());
    wrote?;
    closed.map(|_| ())
}

/// A small file read in the guest through its agent, its first 4 KiB;
/// closed even when the read fails
pub fn read_guest_file(line: &mut Line, path: &str) -> Result<Vec<u8>, String> {
    let h = line.ask(&json!({"execute": "guest-file-open", "arguments": {"path": path, "mode": "r"}}).to_string())?;
    let h = h.as_i64().ok_or("the guest agent gave no handle")?;
    let read = line.ask(&json!({"execute": "guest-file-read", "arguments": {"handle": h, "count": 4096}}).to_string());
    let _ = line.ask(&json!({"execute": "guest-file-close", "arguments": {"handle": h}}).to_string());
    read?["buf-b64"].as_str().and_then(b64_decode).ok_or_else(|| "the guest agent gave no bytes".into())
}

/// QEMU's monitor, past its greeting and capabilities handshake
pub fn qmp(socket: &Path, uid: u32, limit: Duration) -> Result<Line, String> {
    let mut l = pipe(socket, uid, limit)?;
    let hello: Value = serde_json::from_slice(&l.read()?).map_err(|_| "not QEMU's monitor".to_string())?;
    if hello.get("QMP").is_none() {
        return Err("not QEMU's monitor".into());
    }
    l.ask(r#"{"execute":"qmp_capabilities"}"#)?;
    Ok(l)
}

/// The guest agent, after a sync: anything an earlier client left unread is
/// passed over until the agent echoes this sync's number
pub fn agent(socket: &Path, uid: u32, limit: Duration) -> Result<Line, String> {
    let mut l = pipe(socket, uid, limit)?;
    let id = u64::from(std::process::id()) << 20 | u64::from(Instant::now().elapsed().subsec_micros());
    // 0xFF first: the agent drops a half-read message and starts afresh
    l.out.write_all(&[0xff]).map_err(|e| e.to_string())?;
    l.send(json!({"execute": "guest-sync-delimited", "arguments": {"id": id}}).to_string().as_bytes())?;
    for _ in 0..SKIPPED_MAX {
        let line = l.read().map_err(|e| format!("the guest agent: {e}: is qemu-guest-agent running in the computer?"))?;
        let text: Vec<u8> = line.into_iter().filter(|&b| b != 0xff).collect();
        if serde_json::from_slice::<Value>(&text).is_ok_and(|v| v["return"].as_u64() == Some(id)) {
            return Ok(l);
        }
    }
    Err("the guest agent sent too much".into())
}

/// `pipe SOCKET`, run as the computer's user: SOCKET must be a socket, not a
/// link to one. Then bytes both ways until either side closes.
pub fn pipe_main(socket: &Path) -> Result<(), String> {
    let mut s = connect(socket)?;
    let mut to = s.try_clone().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let _ = pass(&mut std::io::stdin().lock(), &mut to);
        let _ = to.shutdown(std::net::Shutdown::Write);
    });
    // stdout unbuffered: Rust's own holds bytes until a newline, which
    // stalls a binary protocol such as SSH
    // SAFETY: fd 1 is this process's stdout, open for its whole life; the
    // File is never dropped, so it is never closed twice
    let mut out = std::mem::ManuallyDrop::new(unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(1) });
    let n = pass(&mut s, &mut *out).map_err(|e| e.to_string())?;
    // said on stderr, so the box's error names it
    Err(format!("the VM closed the line after {n} bytes"))
}

/// Bytes from `from` to `to` as they come, until `from` ends. Not
/// `io::copy`, which splices between a socket and a pipe: on the box an
/// answer then sat unread until the line closed.
fn pass(from: &mut impl Read, to: &mut impl Write) -> std::io::Result<u64> {
    let mut buf = [0u8; 16384];
    let mut n = 0u64;
    loop {
        let got = match from.read(&mut buf) {
            Ok(0) => return Ok(n),
            Ok(got) => got,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        to.write_all(&buf[..got])?;
        to.flush()?;
        n += got as u64;
    }
}

fn connect(socket: &Path) -> Result<std::os::unix::net::UnixStream, String> {
    use std::os::unix::fs::FileTypeExt;
    let meta = std::fs::symlink_metadata(socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    if !meta.file_type().is_socket() {
        return Err("not a socket".into());
    }
    std::os::unix::net::UnixStream::connect(socket).map_err(|e| e.to_string())
}

/// The waiting VM started (`qemu::nic`): QEMU's end of each private
/// network's link, `links` in the order of its NICs, handed over its QMP
/// socket as the computer's user, each NIC added, then the guest let run,
/// all in one QMP session, within `limit`. One session: QEMU's monitor
/// takes one client at a time, and a second one made just after the first
/// closed was at times never greeted.
pub fn start(socket: &Path, uid: u32, links: Vec<(String, std::os::fd::OwnedFd)>, limit: Duration) -> Result<(), String> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut c = Command::new(exe);
    c.env_clear().arg("start").arg(socket);
    // each link moved high first, so putting it at 3, 4... in the child
    // never lands on another one still to be moved
    let mut high = Vec::new();
    for (i, (mac, fd)) in links.iter().enumerate() {
        crate::qemu::nic(i, mac)?;
        c.arg(mac);
        // SAFETY: fcntl on a descriptor this function owns; the result is
        // a new descriptor, owned below
        let h = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 100) };
        if h < 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        high.push(unsafe { OwnedFd::from_raw_fd(h) });
    }
    drop(links);
    let raw: Vec<i32> = high.iter().map(|f| f.as_raw_fd()).collect();
    // SAFETY: only dup2, async-signal-safe, between fork and exec
    unsafe {
        c.pre_exec(move || {
            for (i, &f) in raw.iter().enumerate() {
                if libc::dup2(f, 3 + i as i32) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let mut child = run_as(&mut c, uid)?
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("start: {e}"))?;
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
            return Err(format!("starting the guest: {}", why.trim().trim_start_matches("commonty-compute-box: ")));
        }
        if Instant::now() > until {
            let _ = child.kill();
            let _ = child.wait();
            return Err("starting the guest: QEMU is not answering".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `start SOCKET MAC...`, run as the computer's user with QEMU's end of
/// each link at 3, 4...: each handed to QEMU as `pn<I>` (getfd, in the same
/// session the netdev takes it), its netdev and NIC added, then `cont`
pub fn start_main(socket: &Path, macs: &[&str]) -> Result<(), String> {
    use std::os::fd::AsRawFd;
    let s = connect(socket)?;
    s.set_read_timeout(Some(Duration::from_secs(20))).map_err(|e| e.to_string())?;
    let mut lines = BufReader::new(s.try_clone().map_err(|e| e.to_string())?);
    let mut w = s;
    let answer = |lines: &mut BufReader<std::os::unix::net::UnixStream>, step: &str| -> Result<(), String> {
        for _ in 0..SKIPPED_MAX {
            let mut buf = Vec::new();
            (&mut *lines).take(1 << 20).read_until(b'\n', &mut buf).map_err(|e| format!("{step}: {e}"))?;
            if buf.is_empty() {
                return Err(format!("{step}: QEMU closed its monitor"));
            }
            let v: Value = serde_json::from_slice(&buf).map_err(|_| "not QEMU's monitor".to_string())?;
            if v.get("return").is_some() || v.get("QMP").is_some() {
                return Ok(());
            }
            if let Some(e) = v.get("error") {
                return Err(format!("{step}: {}", e["desc"].as_str().unwrap_or("QEMU refused").chars().take(200).collect::<String>()));
            }
        }
        Err("QEMU sent too much".into())
    };
    answer(&mut lines, "greeting")?;
    w.write_all(b"{\"execute\":\"qmp_capabilities\"}\n").map_err(|e| e.to_string())?;
    answer(&mut lines, "capabilities")?;
    for (i, mac) in macs.iter().enumerate() {
        let steps = crate::qemu::nic(i, mac)?;
        let getfd = format!("{{\"execute\":\"getfd\",\"arguments\":{{\"fdname\":\"pn{i}\"}}}}\n");
        send_fd(w.as_raw_fd(), getfd.as_bytes(), 3 + i as i32)?;
        answer(&mut lines, "a private network's link")?;
        for step in steps {
            w.write_all(step.as_bytes()).and_then(|_| w.write_all(b"\n")).map_err(|e| e.to_string())?;
            answer(&mut lines, "a private network's NIC")?;
        }
    }
    w.write_all(b"{\"execute\":\"cont\"}\n").map_err(|e| e.to_string())?;
    answer(&mut lines, "cont")
}

fn send_fd(sock: std::os::fd::RawFd, data: &[u8], fd: std::os::fd::RawFd) -> Result<(), String> {
    // SAFETY: the message and its one SCM_RIGHTS header point at buffers that
    // live through the call
    unsafe {
        let mut iov = libc::iovec { iov_base: data.as_ptr() as *mut _, iov_len: data.len() };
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
        std::ptr::write_unaligned(libc::CMSG_DATA(c) as *mut libc::c_int, fd);
        if libc::sendmsg(sock, &msg, 0) != data.len() as isize {
            return Err(std::io::Error::last_os_error().to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
mod run_as_tests {
    use super::*;

    // the user, the group and the other groups a program asked to run as
    // `uid` runs with, or None when it does not run
    fn ran(uid: u32) -> Option<(Vec<u32>, Vec<u32>, Vec<u32>)> {
        let cat = std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join("cat")).find(|p| p.is_file())?;
        let mut c = Command::new(cat);
        c.arg("/proc/self/status");
        let out = run_as(&mut c, uid).ok()?.output().ok()?;
        let text = String::from_utf8(out.stdout).unwrap();
        let line = |name: &str| text.lines().find_map(|l| l.strip_prefix(name)).unwrap().split_whitespace().map(|n| n.parse().unwrap()).collect();
        Some((line("Uid:"), line("Gid:"), line("Groups:")))
    }

    #[test]
    fn as_the_computers_user_or_not_at_all() {
        let own = own_uid();
        assert_eq!(ran(0), None, "never as root, whoever asks");
        let other = own + 100;
        if own == 0 {
            // a box: the user, its group, and none of root's
            assert_eq!(ran(other), Some((vec![other; 4], vec![other; 4], vec![])));
        } else {
            assert_eq!(ran(own).unwrap().0, [own; 4]);
            assert_eq!(ran(other), None, "refused, and not run as this one instead");
        }
    }
}

#[cfg(test)]
mod b64_tests {
    #[test]
    fn base64_as_the_agent_reads_it() {
        for (raw, enc) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("{\"a\":1}", "eyJhIjoxfQ==")] {
            assert_eq!(super::b64(raw.as_bytes()), enc);
        }
    }
}
