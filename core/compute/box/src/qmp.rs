// Talking to a running VM: QEMU's QMP socket and the guest agent's, one JSON
// message a line each way. The sockets are in a
// directory the computer's own user owns, so the box never opens them as
// root: `commonty-compute-box pipe` connects as that user (a planted link
// reaches only what the user could reach anyway), and its stdin and stdout
// are the line. Every exchange has a deadline, after which the pipe is
// killed, so a guest cannot hold the box's work up.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// events or stale answers passed over before an answer, at most
const SKIPPED_MAX: usize = 256;

pub struct Line {
    child: Arc<Mutex<Child>>,
    out: ChildStdin,
    lines: BufReader<ChildStdout>,
}

impl Drop for Line {
    fn drop(&mut self) {
        let mut c = self.child.lock().unwrap_or_else(|p| p.into_inner());
        let _ = c.kill();
        let _ = c.wait();
    }
}

/// `pipe` to `socket`, as `uid`, killed after `limit` whatever it is doing
pub fn pipe(socket: &Path, uid: u32, limit: Duration) -> Result<Line, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut c = Command::new(exe);
    c.env_clear().arg("pipe").arg(socket);
    let mut child = c
        .uid(uid)
        .gid(uid)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("pipe: {e}"))?;
    let out = child.stdin.take().ok_or("pipe: no stdin")?;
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
    Ok(Line { child, out, lines })
}

impl Line {
    fn send(&mut self, msg: &[u8]) -> Result<(), String> {
        self.out.write_all(msg).and_then(|_| self.out.write_all(b"\n")).and_then(|_| self.out.flush()).map_err(|_| "the VM is not answering".to_string())
    }

    fn read(&mut self) -> Result<Vec<u8>, String> {
        let mut buf = Vec::new();
        // a line never longer than this: the answers here are small
        (&mut self.lines).take(1 << 20).read_until(b'\n', &mut buf).map_err(|_| "the VM is not answering".to_string())?;
        if buf.is_empty() {
            return Err("the VM is not answering".into());
        }
        Ok(buf)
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
        let line = l.read().map_err(|_| "the guest agent is not answering: is qemu-guest-agent running in the computer?".to_string())?;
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
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut to);
        let _ = to.shutdown(std::net::Shutdown::Write);
    });
    // stdout unbuffered: Rust's own holds bytes until a newline, which
    // stalls a binary protocol such as SSH
    // SAFETY: fd 1 is this process's stdout, open for its whole life; the
    // File is never dropped, so it is never closed twice
    let mut out = std::mem::ManuallyDrop::new(unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(1) });
    std::io::copy(&mut s, &mut *out).map_err(|e| e.to_string())?;
    Ok(())
}

fn connect(socket: &Path) -> Result<std::os::unix::net::UnixStream, String> {
    use std::os::unix::fs::FileTypeExt;
    let meta = std::fs::symlink_metadata(socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    if !meta.file_type().is_socket() {
        return Err("not a socket".into());
    }
    std::os::unix::net::UnixStream::connect(socket).map_err(|e| e.to_string())
}

/// A private network's NIC put into a waiting VM (`qemu::nic`): QEMU's end
/// of the link, `link`, handed over its QMP socket as the computer's user,
/// within `limit`
pub fn nic(socket: &Path, uid: u32, i: usize, mac: &str, link: std::os::fd::OwnedFd, limit: Duration) -> Result<(), String> {
    crate::qemu::nic(i, mac)?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new(exe)
        .env_clear()
        .arg("nic")
        .arg(socket)
        .arg(i.to_string())
        .arg(mac)
        .uid(uid)
        .gid(uid)
        .stdin(Stdio::from(link))
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("nic: {e}"))?;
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
            return Err(format!("a private network's NIC: {}", why.trim()));
        }
        if Instant::now() > until {
            let _ = child.kill();
            let _ = child.wait();
            return Err("a private network's NIC: QEMU is not answering".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `nic SOCKET I MAC`, run as the computer's user with QEMU's end of the
/// link as stdin: handed to QEMU as `pn<I>` (getfd, in the same session the
/// netdev takes it), then the netdev and its NIC added
pub fn nic_main(socket: &Path, i: usize, mac: &str) -> Result<(), String> {
    use std::os::fd::AsRawFd;
    let steps = crate::qemu::nic(i, mac)?;
    let s = connect(socket)?;
    s.set_read_timeout(Some(Duration::from_secs(20))).map_err(|e| e.to_string())?;
    let mut lines = BufReader::new(s.try_clone().map_err(|e| e.to_string())?);
    let mut w = s;
    let answer = |lines: &mut BufReader<std::os::unix::net::UnixStream>| -> Result<(), String> {
        for _ in 0..SKIPPED_MAX {
            let mut buf = Vec::new();
            (&mut *lines).take(1 << 20).read_until(b'\n', &mut buf).map_err(|e| e.to_string())?;
            if buf.is_empty() {
                return Err("QEMU closed its monitor".into());
            }
            let v: Value = serde_json::from_slice(&buf).map_err(|_| "not QEMU's monitor".to_string())?;
            if v.get("return").is_some() || v.get("QMP").is_some() {
                return Ok(());
            }
            if let Some(e) = v.get("error") {
                return Err(e["desc"].as_str().unwrap_or("QEMU refused").chars().take(200).collect());
            }
        }
        Err("QEMU sent too much".into())
    };
    answer(&mut lines)?;
    w.write_all(b"{\"execute\":\"qmp_capabilities\"}\n").map_err(|e| e.to_string())?;
    answer(&mut lines)?;
    let getfd = format!("{{\"execute\":\"getfd\",\"arguments\":{{\"fdname\":\"pn{i}\"}}}}\n");
    send_fd(w.as_raw_fd(), getfd.as_bytes(), 0)?;
    answer(&mut lines)?;
    for step in steps {
        w.write_all(step.as_bytes()).and_then(|_| w.write_all(b"\n")).map_err(|e| e.to_string())?;
        answer(&mut lines)?;
    }
    Ok(())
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
