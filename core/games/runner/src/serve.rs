//! Where the host reaches the runner: the VM's game channel (a virtio-serial
//! port, `commonty.game.0`, whose other end is the box's) and a unix socket
//! for the VM's own use. Both carry the same JSON lines: a request a line, an
//! answer a line, each answer carrying the request's `id` when it had one, so
//! the box can pass over an answer left from a line it closed early.
//!
//! The server waits for its spec: from a file already there (a restart of
//! the runner within the same boot, or a test), or from the box's first
//! `{"do":"spec"}` on the channel, which is then kept in that file. Nothing
//! is installed before it.
use crate::confined::Folder;
use crate::control::{Control, Request};
use crate::game::{Layout, Server, Spec};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// One request is at most this: a mod is sent whole
pub const REQUEST_MAX: u64 = 300 << 20;

pub struct Runner {
    layout: Layout,
    // where a spec is kept for the rest of the boot
    spec_file: Option<PathBuf>,
    control: OnceLock<Arc<Control>>,
    taking: Mutex<()>,
}

impl Runner {
    pub fn new(layout: Layout, spec_file: Option<PathBuf>) -> Arc<Runner> {
        Arc::new(Runner { layout, spec_file, control: OnceLock::new(), taking: Mutex::new(()) })
    }

    /// A spec already in its file, taken at once.
    pub fn begin(self: &Arc<Self>) -> Result<(), String> {
        let Some(f) = &self.spec_file else { return Ok(()) };
        match std::fs::read(f) {
            Ok(b) => {
                let spec: Spec = serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", f.display()))?;
                self.take(spec, false).map(|_| ())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("{}: {e}", f.display())),
        }
    }

    pub fn control(&self) -> Option<&Arc<Control>> {
        self.control.get()
    }

    /// The server's spec: the first one of the boot is taken, and its life
    /// begins; a later one changes nothing (the box's next start brings it).
    fn take(self: &Arc<Self>, spec: Spec, keep: bool) -> Result<Value, String> {
        commonty_games_core::catalogue::check_game(&spec.game).map_err(|e| format!("the spec's game: {e}"))?;
        let _one = self.taking.lock().unwrap_or_else(|p| p.into_inner());
        if self.control.get().is_some() {
            return Ok(json!({"held": true}));
        }
        if let (true, Some(f)) = (keep, &self.spec_file) {
            let bytes = serde_json::to_vec(&spec).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_file(f);
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(f)
                .and_then(|mut w| w.write_all(&bytes))
                .map_err(|e| format!("{}: {e}", f.display()))?;
        }
        let every = Duration::from_secs(spec.backup_every_secs.max(60));
        let saves = Folder::open(&self.layout.state.join("saves")).map_err(|e| format!("the saves folder: {e}"))?;
        let server = Arc::new(Server::new(spec, self.layout.clone()).map_err(|e| format!("the server's folders: {e}"))?);
        let control = Arc::new(Control::new(server, saves).map_err(|e| format!("the runner's folders: {e}"))?);
        let _ = self.control.set(control.clone());
        std::thread::spawn(move || control.run(every));
        Ok(json!({"taken": true}))
    }

    /// One line in, its answer out.
    pub fn answer(self: &Arc<Self>, line: &str) -> Value {
        let v: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => return json!({"error": format!("not a request: {e}")}),
        };
        let id = v.get("id").filter(|i| i.is_u64()).cloned();
        let r = match serde_json::from_value::<Request>(v) {
            Err(e) => Err(format!("not a request: {e}")),
            Ok(Request::Spec { spec }) => self.take(*spec, true),
            Ok(req) => match (self.control.get(), req) {
                (Some(c), req) => c.handle(req),
                (None, Request::Status) => Ok(json!({"spec": false, "status": null, "want_running": true, "asleep": false})),
                (None, _) => Err("the server has no spec yet".into()),
            },
        };
        let mut a = match r {
            Ok(v) => json!({"ok": v}),
            Err(e) => json!({"error": e}),
        };
        if let Some(id) = id {
            a["id"] = id;
        }
        a
    }

    /// Lines from `from`, each answered on `to`, until `from` ends.
    pub fn serve_lines(self: &Arc<Self>, from: impl Read, mut to: impl Write) {
        let mut lines = BufReader::new(from);
        let mut line = String::new();
        loop {
            line.clear();
            match (&mut lines).take(REQUEST_MAX).read_line(&mut line) {
                Ok(0) | Err(_) => return,
                Ok(_) => {}
            }
            if line.trim().is_empty() {
                continue;
            }
            if writeln!(to, "{}", self.answer(&line)).and_then(|_| to.flush()).is_err() {
                return;
            }
        }
    }

    /// The game channel, served for good, from one open of the port: what
    /// the box sends while the guest has the port closed is dropped by the
    /// guest's driver, so it is never closed. A read of nothing means the
    /// box is not on the other end (it closed its line); it is read again a
    /// moment later.
    pub fn serve_channel(self: &Arc<Self>, port: PathBuf) {
        let mut said = false;
        let f = loop {
            match std::fs::OpenOptions::new().read(true).write(true).open(&port) {
                Ok(f) => break f,
                // said once: on Cloud Hypervisor there is no such port
                Err(e) if !said => {
                    eprintln!("{}: {e}", port.display());
                    said = true;
                }
                Err(_) => {}
            }
            std::thread::sleep(Duration::from_secs(1));
        };
        loop {
            self.serve_lines(&f, &f);
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Runner {
    /// The game channel on Cloud Hypervisor: vsock `port`, from the host
    /// alone (CID 2), one connection at a time, the same lines as the
    /// virtio-serial port's
    pub fn serve_vsock(self: &Arc<Self>, port: u32) {
        let listener = loop {
            match vsock::listen(port) {
                Ok(l) => break l,
                Err(e) => eprintln!("vsock port {port}: {e}"),
            }
            std::thread::sleep(Duration::from_secs(5));
        };
        loop {
            match vsock::accept(&listener) {
                Ok((conn, 2)) => {
                    let Ok(to) = conn.try_clone() else { continue };
                    self.serve_lines(&conn, to);
                }
                // anything but the host (another VM cannot reach it; a
                // process of this guest's over loopback must not)
                Ok(_) => {}
                Err(e) => {
                    eprintln!("vsock port {port}: {e}");
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        }
    }
}

mod vsock {
    use std::fs::File;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    #[repr(C)]
    struct SockaddrVm {
        family: libc::sa_family_t,
        reserved: u16,
        port: u32,
        cid: u32,
        flags: u8,
        zero: [u8; 3],
    }

    pub fn listen(port: u32) -> std::io::Result<OwnedFd> {
        // SAFETY: plain socket calls on a descriptor owned at once; the
        // address is a sockaddr_vm of the size given
        unsafe {
            let fd = libc::socket(libc::AF_VSOCK, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
            if fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let fd = OwnedFd::from_raw_fd(fd);
            let a = SockaddrVm { family: libc::AF_VSOCK as _, reserved: 0, port, cid: libc::VMADDR_CID_ANY, flags: 0, zero: [0; 3] };
            if libc::bind(fd.as_raw_fd(), &a as *const SockaddrVm as *const libc::sockaddr, std::mem::size_of::<SockaddrVm>() as u32) != 0
                || libc::listen(fd.as_raw_fd(), 4) != 0
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(fd)
        }
    }

    /// A connection and its peer's CID
    pub fn accept(l: &OwnedFd) -> std::io::Result<(File, u32)> {
        // SAFETY: accept into a sockaddr_vm of the size given; the new
        // descriptor is owned at once
        unsafe {
            let mut a: SockaddrVm = std::mem::zeroed();
            let mut len = std::mem::size_of::<SockaddrVm>() as libc::socklen_t;
            let fd = libc::accept4(l.as_raw_fd(), &mut a as *mut SockaddrVm as *mut libc::sockaddr, &mut len, libc::SOCK_CLOEXEC);
            if fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok((File::from(OwnedFd::from_raw_fd(fd)), a.cid))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_games_core::catalogue::bundled;

    fn spec() -> Spec {
        let mut game = bundled().game("minecraft").unwrap().clone();
        game.recipe.install = "mkdir -p world".into();
        game.recipe.startup = "echo Done; while read l; do [ \"$l\" = stop ] && exit 0; done".into();
        game.recipe.ready = Some("Done".into());
        game.recipe.files = json!({});
        game.rcon = None;
        // the game's own port stays (a spec's game is checked); the
        // environment's 0 keeps the stand-in from looking for it bound
        let env = [("SERVER_PORT".to_string(), "0".to_string())].into_iter().collect();
        Spec { game, env, update_on_start: false, memory_mib: 512, auto_stop: Default::default(), backup_every_secs: 900 }
    }

    fn layout(dir: &std::path::Path) -> Layout {
        Layout { state: dir.join("state"), server: dir.join("server"), wrap: vec![], xvfb: None }
    }

    #[test]
    fn nothing_before_the_spec_then_the_first_spec_only() {
        let tmp = tempfile::tempdir().unwrap();
        let r = Runner::new(layout(tmp.path()), Some(tmp.path().join("spec.json")));
        r.begin().unwrap();
        let a = r.answer(r#"{"do":"status","id":7}"#);
        assert_eq!(a["ok"]["spec"], false);
        assert_eq!(a["id"], 7, "the request's id comes back");
        assert!(r.answer(r#"{"do":"save"}"#)["error"].as_str().unwrap().contains("no spec"));
        assert!(!tmp.path().join("server").exists(), "nothing installed before a spec");
        let line = json!({"do": "spec", "spec": spec(), "id": 8}).to_string();
        assert_eq!(r.answer(&line)["ok"]["taken"], true);
        assert!(tmp.path().join("spec.json").exists(), "kept for a restart within the boot");
        let mut other = spec();
        other.memory_mib = 4096;
        assert_eq!(r.answer(&json!({"do": "spec", "spec": other}).to_string())["ok"]["held"], true);
        assert_eq!(r.control().unwrap().server.spec.memory_mib, 512);
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while r.answer(r#"{"do":"status"}"#)["ok"]["status"]["status"] != "running" {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(r.answer(r#"{"do":"status"}"#)["ok"]["spec"], true);
        r.answer(r#"{"do":"stop"}"#);
        // a runner started again in the same boot takes the kept spec
        let again = Runner::new(layout(tmp.path()), Some(tmp.path().join("spec.json")));
        again.begin().unwrap();
        assert_eq!(again.answer(r#"{"do":"status"}"#)["ok"]["spec"], true);
        again.answer(r#"{"do":"stop"}"#);
    }

    #[test]
    fn a_bad_spec_or_line_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let r = Runner::new(layout(tmp.path()), None);
        let mut bad = spec();
        bad.game.world = vec!["/etc".into()];
        assert!(r.answer(&json!({"do": "spec", "spec": bad}).to_string()).get("error").is_some());
        assert!(r.control().is_none());
        assert!(r.answer("not json").get("error").is_some());
        assert!(r.answer(r#"{"do":"no-such"}"#).get("error").is_some());
    }

    #[test]
    fn lines_through_a_stream() {
        let tmp = tempfile::tempdir().unwrap();
        let r = Runner::new(layout(tmp.path()), None);
        let mut out = Vec::new();
        r.serve_lines(&b"{\"do\":\"status\",\"id\":1}\n\n{\"do\":\"status\",\"id\":2}\n"[..], &mut out);
        let answers: Vec<Value> = String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(answers.len(), 2);
        assert_eq!(answers[1]["id"], 2);
    }
}
