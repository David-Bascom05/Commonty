//! What runs on a computer, opened from here (docs/design/compute.md, Opening
//! what runs on a computer): one `commonty computer ssh <name>` for each
//! computer, kept as ssh's shared connection. So the way there, what it asks
//! in the window and its key are Open terminal's, and the box sees nothing
//! new. What listens there is read over it, and a port is put on this
//! device's own address (127.0.0.1) when the person opens it.
//!
//! Nobody waits for ssh to end here: `look` says how far it is. The ways are
//! the device's memory of the sitting: a lock drops them, which ends every
//! ssh and closes what it had opened.
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener};
use std::os::fd::OwnedFd;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// ports shown of one computer, and opened, at most
pub const MOST_PORTS: usize = 64;
// what a computer may say, and how long it may take over it
const MOST_SAID: usize = 64 * 1024;
const WAIT: Duration = Duration::from_secs(10);
// the system's own: SSH, DNS and its kin
const NOT_SHOWN: [u16; 3] = [22, 53, 5355];

/// Something that listens on a computer
#[derive(Clone, Debug, PartialEq)]
pub struct Port {
    pub port: u16,
    /// the program, where its owner may know it
    pub name: Option<String>,
    // where to meet it, as the computer itself does
    host: String,
}

/// `ss -Hltnp`, read as from a stranger: only addresses, ports and plain
/// names come out of it
pub fn listening(said: &str) -> Vec<Port> {
    let mut all: BTreeMap<u16, Port> = BTreeMap::new();
    for line in said.lines() {
        // its own address is the first with a port; the other end's is `*`
        let Some((host, port)) = line.split_whitespace().find_map(|w| {
            let (at, port) = w.rsplit_once(':')?;
            Some((met_at(at)?, port.parse::<u16>().ok().filter(|p| *p > 0)?))
        }) else { continue };
        if NOT_SHOWN.contains(&port) {
            continue;
        }
        let name = line.split_once("users:((\"").and_then(|(_, n)| n.split_once('"')).map(|(n, _)| n)
            .filter(|n| !n.is_empty() && n.len() <= 40 && n.bytes().all(|b| b.is_ascii_graphic() || b == b' ')).map(String::from);
        match all.get_mut(&port) {
            Some(had) => {
                had.name = had.name.take().or(name);
                if host == "localhost" {
                    had.host = host;
                }
            }
            None => drop(all.insert(port, Port { port, name, host })),
        }
    }
    all.into_values().take(MOST_PORTS).collect()
}

// where the computer itself meets what listens at `at`
fn met_at(at: &str) -> Option<String> {
    let at = at.split('%').next()?.trim_matches(['[', ']']);
    if at == "*" {
        return Some("localhost".into());
    }
    let ip: IpAddr = at.parse().ok()?;
    let own = ip.is_unspecified() || ip == Ipv4Addr::LOCALHOST || ip == Ipv6Addr::LOCALHOST;
    Some(match ip {
        _ if own => "localhost".into(),
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("[{ip}]"),
    })
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct Seen {
    ports: Vec<Port>,
    // there -> here
    open: BTreeMap<u16, u16>,
}

/// The way to one computer
pub struct Way {
    child: Mutex<Child>,
    // only this user reaches it: the shared connection, and what ssh says
    dir: PathBuf,
    seen: Mutex<Seen>,
}

/// How far a way is
#[derive(Debug, PartialEq)]
pub enum Is {
    Connecting,
    There,
    /// over, with what ssh said last
    Over(String),
}

impl Way {
    /// `ssh` is `commonty computer ssh <name>`: its own options follow
    pub fn start(mut ssh: Command) -> Result<Way, String> {
        let mut n = [0u8; 4];
        getrandom::getrandom(&mut n).map_err(|e| e.to_string())?;
        // short: a socket's whole path is at most 103 bytes on a Mac, ssh's
        // own ending of 17 with it
        let base = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
        let dir = base.join(format!("commonty-w{}", hex::encode(n)));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let child = std::fs::File::create(dir.join("said")).and_then(|said| {
            ssh.args(["-N", "-T", "-M", "-S"]).arg(dir.join("c"));
            // whatever the person's own settings for ssh say: it ends with
            // the app, asks nothing where nobody sees it, opens nothing by
            // itself, and knows soon when the computer is gone
            for o in ["ControlPersist=no", "BatchMode=yes", "ClearAllForwardings=yes", "ServerAliveInterval=5", "ServerAliveCountMax=3"] {
                ssh.arg("-o").arg(o);
            }
            ssh.stdin(Stdio::null()).stdout(Stdio::null()).stderr(said).process_group(0).spawn()
        });
        match child {
            Ok(child) => Ok(Way { child: Mutex::new(child), dir, seen: Mutex::default() }),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&dir);
                Err(format!("ssh: {e}"))
            }
        }
    }

    pub fn is(&self) -> Is {
        match held(&self.child).try_wait() {
            // ssh puts it there once it is let in
            Ok(None) if self.dir.join("c").exists() => Is::There,
            Ok(None) => Is::Connecting,
            _ => Is::Over(self.said()),
        }
    }

    // ssh's last words, or the command's
    fn said(&self) -> String {
        let mut b = Vec::new();
        if let Ok(f) = std::fs::File::open(self.dir.join("said")) {
            let _ = f.take(MOST_SAID as u64).read_to_end(&mut b);
        }
        last_words(&b).unwrap_or_else(|| "the connection ended".into())
    }

    /// One thing done over the shared connection, and what was said. `ssh`
    /// is the system's; it never makes a connection of its own
    fn over(&self, mut ssh: Command, what: &[&str]) -> Result<Vec<u8>, String> {
        let (mut from, into) = UnixStream::pair().map_err(|e| e.to_string())?;
        let err = into.try_clone().map_err(|e| e.to_string())?;
        ssh.args(["-F", "/dev/null", "-o", "BatchMode=yes", "-o", "ProxyCommand=false", "-S"]).arg(self.dir.join("c")).args(what);
        ssh.stdin(Stdio::null()).stdout(OwnedFd::from(into)).stderr(OwnedFd::from(err));
        let mut child = ssh.spawn().map_err(|e| format!("ssh: {e}"))?;
        // its copy of the other end goes, or the end is never read
        drop(ssh);
        let until = Instant::now() + WAIT;
        let (mut all, mut b) = (Vec::new(), [0u8; 4096]);
        let whole = loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || all.len() >= MOST_SAID || from.set_read_timeout(Some(left)).is_err() {
                break false;
            }
            match from.read(&mut b) {
                Ok(0) => break true,
                Ok(n) => all.extend_from_slice(&b[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break false,
            }
        };
        if !whole {
            let _ = child.kill();
        }
        let ended = child.wait().map_err(|e| e.to_string())?;
        match whole && ended.success() {
            true => Ok(all),
            false if !whole => Err("the computer does not answer".into()),
            false => Err(last_words(&all).unwrap_or_else(|| "it did not work".into())),
        }
    }

    /// What listens there now
    pub fn look(&self, ssh: Command) -> Result<Vec<Port>, String> {
        let said = self.over(ssh, &["computer", "ss -Hltnp"])?;
        let ports = listening(&String::from_utf8_lossy(&said));
        held(&self.seen).ports = ports.clone();
        Ok(ports)
    }

    /// `port` there, on 127.0.0.1 here from now on: at the same number where
    /// it is free, as what runs there may name it in its own pages
    pub fn open(&self, ssh: impl Fn() -> Command, port: u16) -> Result<u16, String> {
        // one at a time: two presses open it once
        let mut seen = held(&self.seen);
        if let Some(here) = seen.open.get(&port) {
            return Ok(*here);
        }
        if seen.open.len() >= MOST_PORTS {
            return Err(format!("{MOST_PORTS} are open; disconnect first"));
        }
        let host = seen.ports.iter().find(|p| p.port == port).map_or("localhost", |p| &p.host).to_string();
        let mut why = String::new();
        for want in [port, 0] {
            let Some(here) = free(want) else { continue };
            match self.over(ssh(), &["-O", "forward", "-L", &format!("127.0.0.1:{here}:{host}:{port}"), "computer"]) {
                Ok(_) => {
                    seen.open.insert(port, here);
                    return Ok(here);
                }
                Err(e) => why = e,
            }
        }
        Err(why)
    }

    /// As the page shows it
    pub fn shown(&self) -> Value {
        let seen = held(&self.seen);
        let mut all: Vec<Value> = seen.ports.iter().map(|p| json!({ "port": p.port, "name": p.name, "here": seen.open.get(&p.port) })).collect();
        // opened by its number, and not listening now
        all.extend(seen.open.iter().filter(|(p, _)| !seen.ports.iter().any(|s| s.port == **p)).map(|(p, here)| json!({ "port": p, "name": null, "here": here })));
        json!({ "ports": all })
    }

    /// Ends ssh and all it started, which are one group, and with it every
    /// port it had here. The child is asked first, held: its number is no
    /// other program's until then
    pub fn end(&self) {
        let mut child = held(&self.child);
        if matches!(child.try_wait(), Ok(None)) {
            // SAFETY: a signal to the group the child leads
            unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Drop for Way {
    fn drop(&mut self) {
        self.end();
    }
}

// the last line said, without what the command says while it waits
fn last_words(said: &[u8]) -> Option<String> {
    let said = String::from_utf8_lossy(said);
    let line = said.lines().map(str::trim).rfind(|l| !l.is_empty() && !l.contains("Waiting for you"))?;
    Some(line.trim_start_matches("commonty: ").chars().filter(|c| !c.is_control()).take(200).collect())
}

// a port nothing here listens at, on either of localhost's addresses: a
// browser tries both. The system's own are not asked for
fn free(want: u16) -> Option<u16> {
    if want > 0 && want < 1024 {
        return None;
    }
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, want)).ok()?;
    let port = l.local_addr().ok()?.port();
    match TcpListener::bind((Ipv6Addr::LOCALHOST, port)) {
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => None,
        _ => Some(port),
    }
}

/// The open ways, by the computers' ids; dropped, all end
#[derive(Default)]
pub struct Ways(BTreeMap<String, Arc<Way>>);

impl commonty_app_device::sitting::OfSitting for Ways {
    const APP: &'static str = "computers";
}

impl Drop for Ways {
    fn drop(&mut self) {
        // one may be in use just now: ended all the same
        self.0.values().for_each(|w| w.end());
    }
}

impl Ways {
    pub fn of(&self, id: &str) -> Option<Arc<Way>> {
        self.0.get(id).cloned()
    }

    /// The way to `id`, started when there is none
    pub fn to(&mut self, id: &str, start: impl FnOnce() -> Result<Way, String>) -> Result<Arc<Way>, String> {
        if let Some(w) = self.0.get(id) {
            return Ok(w.clone());
        }
        let w = Arc::new(start()?);
        self.0.insert(id.into(), w.clone());
        Ok(w)
    }

    pub fn end(&mut self, id: &str) {
        if let Some(w) = self.0.remove(id) {
            w.end();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn what_listens_is_read_from_ss() {
        let said = "LISTEN 0 511  127.0.0.1:3000 0.0.0.0:* users:((\"node\",pid=10,fd=18))\n\
            LISTEN 0 128 0.0.0.0:22 0.0.0.0:*\n\
            LISTEN 0 4096 127.0.0.53%lo:53 0.0.0.0:*\n\
            LISTEN 0 4096 *:8080 *:* users:((\"my server\",pid=11,fd=3),(\"other\",pid=12,fd=3))\n\
            LISTEN 0 5 [::1]:5432 [::]:*\n\
            LISTEN 0 5 10.0.0.7:9000 0.0.0.0:*\n\
            LISTEN 0 5 [fd7a::1]:9001 [::]:*\n\
            LISTEN 0 5 10.0.0.7:3000 0.0.0.0:*\n";
        let all: Vec<(u16, Option<String>, String)> = listening(said).into_iter().map(|p| (p.port, p.name, p.host)).collect();
        let is = |port, name: Option<&str>, host: &str| (port, name.map(String::from), host.to_string());
        assert_eq!(all, [is(3000, Some("node"), "localhost"), is(5432, None, "localhost"), is(8080, Some("my server"), "localhost"),
            is(9000, None, "10.0.0.7"), is(9001, None, "[fd7a::1]")]);
    }

    #[test]
    fn a_computer_broken_into_puts_nothing_else_in_the_list() {
        for said in ["bash: ss: command not found", "LISTEN 0 1 -oProxyCommand=x:80 *:*", "LISTEN 0 1 a.example:80 *:*", "LISTEN 0 1 1.2.3.4:0 *:*", "LISTEN 0 1 1.2.3.4:99999 *:*", "\u{1b}]0;x\u{7}"] {
            assert_eq!(listening(said), [], "{said}");
        }
        assert_eq!(listening("LISTEN 0 1 *:80 *:* users:((\"\u{202e}evil\",pid=1,fd=1))")[0].name, None);
        let many: String = (1000..3000).map(|p| format!("LISTEN 0 1 *:{p} *:*\n")).collect();
        assert_eq!(listening(&many).len(), MOST_PORTS);
    }

    #[test]
    fn a_port_taken_here_on_either_address_is_not_free() {
        let four = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        assert_eq!(free(four.local_addr().unwrap().port()), None);
        if let Ok(six) = TcpListener::bind(("::1", 0)) {
            assert_eq!(free(six.local_addr().unwrap().port()), None);
        }
        assert_eq!(free(80), None);
        assert!(free(0).is_some());
    }

    #[test]
    fn why_it_ended_is_its_last_words() {
        assert_eq!(last_words(b"commonty: Waiting for you in the Commonty app\n").as_deref(), None);
        assert_eq!(last_words(b"a\ncommonty: dev is not on a network\n\n").as_deref(), Some("dev is not on a network"));
    }

    fn program(name: &str) -> Option<PathBuf> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path).chain(["/usr/sbin".into()]).map(|d| d.join(name)).find(|p| p.is_file())
    }

    // a real ssh and a real ssh server in the computer's place, met by
    // ProxyCommand as a computer is: what listens is found, opened at its own
    // number's neighbour (this is one machine), read and written, and a lock
    // ends all of it
    #[test]
    fn a_website_there_is_opened_here_until_the_lock() {
        let (Some(sshd), Some(keygen), Some(_), Some(ss)) = (program("sshd"), program("ssh-keygen"), program("ssh"), program("ss")) else {
            eprintln!("skipped: no ssh, sshd or ss here; the window walk does this too");
            return;
        };
        let d = tempfile::tempdir().unwrap();
        let at = |f: &str| d.path().join(f).display().to_string();
        for k in ["host", "me"] {
            assert!(Command::new(&keygen).args(["-q", "-t", "ed25519", "-N", "", "-f", &at(k)]).status().unwrap().success());
        }
        std::fs::copy(at("me.pub"), at("keys")).unwrap();
        std::fs::write(at("sshd"), format!("HostKey {}\nAuthorizedKeysFile {}\nStrictModes no\nUsePAM no\nPidFile none\nSetEnv PATH={}:/usr/bin:/bin\n",
            at("host"), at("keys"), ss.parent().unwrap().display())).unwrap();
        // the website: says back what it was asked
        let site = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = site.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for c in site.incoming() {
                let mut c = c.unwrap();
                let mut b = [0u8; 5];
                if c.read_exact(&mut b).is_ok() {
                    c.write_all(&b).unwrap();
                }
            }
        });
        let user = String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout).unwrap();
        let mut ssh = Command::new("ssh");
        ssh.args(["-F", "/dev/null", "-i", &at("me"), "-o", "IdentitiesOnly=yes", "-o", "StrictHostKeyChecking=no", "-o", &format!("UserKnownHostsFile={}", at("known")),
            "-o", &format!("ProxyCommand={} -i -f {}", sshd.display(), at("sshd")), &format!("{}@dev", user.trim())]);
        let mut ways = Ways::default();
        let way = ways.to("a", || Way::start(ssh)).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        while way.is() == Is::Connecting && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(way.is(), Is::There);
        assert!(way.look(Command::new("ssh")).unwrap().iter().any(|p| p.port == port), "{port} is found");
        let here = way.open(|| Command::new("ssh"), port).unwrap();
        assert_ne!(here, port, "taken on this machine");
        assert_eq!(way.open(|| Command::new("ssh"), port).unwrap(), here, "once");
        assert!(way.shown()["ports"].as_array().unwrap().iter().any(|p| p["port"] == port && p["here"] == here));
        let mut c = std::net::TcpStream::connect(("127.0.0.1", here)).unwrap();
        c.write_all(b"hello").unwrap();
        let mut b = [0u8; 5];
        c.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"hello");
        let dir = way.dir.clone();
        // what the device does with its memory at a lock, one still in use
        drop(ways);
        assert!(matches!(way.is(), Is::Over(_)) && !dir.exists());
        assert!(std::net::TcpStream::connect(("127.0.0.1", here)).is_err());
        // and nothing is reached past it: ssh makes no connection of its own
        assert!(way.look(Command::new("ssh")).is_err());
    }
}
