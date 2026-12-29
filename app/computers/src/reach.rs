//! What runs on a computer, opened from here (docs/design/compute.md, Opening
//! what runs on a computer). One login says every few seconds what listens
//! there; each port the person opens has a login of its own that carries that
//! port and nothing else, to this device's own address (127.0.0.1). None is
//! shared, so no other program can run anything on the computer through them.
//!
//! The ways are the device's memory of the sitting: a lock drops them, which
//! ends every ssh and closes what it had opened.
use crate::keys::{end, why, Login, No};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpListener};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};

/// ports shown of one computer, and opened, at most
pub const MOST_PORTS: usize = 64;
// what a computer may say at once
const MOST_SAID: usize = 64 * 1024;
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

// what listens, said again and again, each list ended by a dot
const LISTS: &str = "ss -Hltnp >/dev/null && while ss -Hltnp; do echo .; sleep 3; done";

/// What an ssh says, read without waiting
struct Said {
    from: UnixStream,
    all: Vec<u8>,
}

impl Said {
    fn new() -> Result<(Said, Stdio), String> {
        let (from, into) = UnixStream::pair().map_err(|e| e.to_string())?;
        from.set_nonblocking(true).map_err(|e| e.to_string())?;
        Ok((Said { from, all: vec![] }, Stdio::from(OwnedFd::from(into))))
    }

    /// The newest list said to its end since the last look
    fn whole(&mut self) -> Option<String> {
        let mut b = [0u8; 4096];
        let mut last = None;
        while let Ok(n @ 1..) = self.from.read(&mut b) {
            self.all.extend_from_slice(&b[..n]);
            while let Some(e) = ended(&self.all) {
                last = Some(String::from_utf8_lossy(&self.all[..e]).into_owned());
                self.all.drain(..e + 2);
            }
            // more than any list: the rest of it is not kept
            if self.all.len() > MOST_SAID {
                self.all.clear();
            }
        }
        last
    }
}

// where the line that is a dot alone begins
fn ended(b: &[u8]) -> Option<usize> {
    if b.starts_with(b".\n") { Some(0) } else { b.windows(3).position(|w| w == b"\n.\n").map(|i| i + 1) }
}

#[derive(Default)]
struct Seen {
    ports: Vec<Port>,
    // there -> here, and the ssh that holds it
    open: BTreeMap<u16, (u16, Child)>,
    over: bool,
}

/// The way to one computer
pub struct Way {
    // says what listens
    child: Mutex<Child>,
    said: Mutex<Said>,
    seen: Mutex<Seen>,
    // one port opened at a time: two presses open it once
    opening: Mutex<()>,
}

fn words(no: No) -> String {
    match no {
        No::NotLetIn => "it lets in none of your account's keys".into(),
        No::Else(e) => e,
    }
}

impl Way {
    /// Back once the computer said what listens
    pub fn start(login: Login) -> Result<Way, String> {
        let (mut said, out) = Said::new()?;
        let mut first = None;
        let mut child = login.start(&[], Some(LISTS), out, &mut || {
            first = said.whole();
            first.is_some()
        }).map_err(words)?;
        let Some(first) = first else {
            return Err(words(why(&mut child)));
        };
        let seen = Seen { ports: listening(&first), ..Seen::default() };
        Ok(Way { child: Mutex::new(child), said: Mutex::new(said), seen: Mutex::new(seen), opening: Mutex::default() })
    }

    /// What listens there now, as the page shows it; an error once it is over
    pub fn look(&self) -> Result<Value, String> {
        {
            let mut child = held(&self.child);
            if !matches!(child.try_wait(), Ok(None)) {
                return Err(words(why(&mut child)));
            }
        }
        let new = held(&self.said).whole();
        let mut seen = held(&self.seen);
        if let Some(said) = new {
            seen.ports = listening(&said);
        }
        // one whose ssh ended is no longer open
        seen.open.retain(|_, (_, c)| matches!(c.try_wait(), Ok(None)));
        let mut all: Vec<Value> = seen.ports.iter().map(|p| json!({ "port": p.port, "name": p.name, "here": seen.open.get(&p.port).map(|o| o.0) })).collect();
        // opened by its number, and not listening now
        all.extend(seen.open.iter().filter(|(p, _)| !seen.ports.iter().any(|s| s.port == **p)).map(|(p, o)| json!({ "port": p, "name": null, "here": o.0 })));
        Ok(json!({ "ports": all }))
    }

    /// `port` there, on 127.0.0.1 here from now on: at the same number where
    /// it is free, as what runs there may name it in its own pages
    pub fn open<'a>(&self, login: &dyn Fn() -> Login<'a>, port: u16) -> Result<u16, String> {
        let _one = held(&self.opening);
        let host = {
            let mut seen = held(&self.seen);
            seen.open.retain(|_, (_, c)| matches!(c.try_wait(), Ok(None)));
            if let Some((here, _)) = seen.open.get(&port) {
                return Ok(*here);
            }
            if seen.open.len() >= MOST_PORTS {
                return Err(format!("{MOST_PORTS} are open; disconnect first"));
            }
            seen.ports.iter().find(|p| p.port == port).map_or("localhost", |p| &p.host).to_string()
        };
        let mut wrong = String::new();
        for want in [port, 0] {
            let Some(here) = free(want) else { continue };
            let (mut said, out) = Said::new()?;
            let mut holds = false;
            // no session there at all; ssh runs the local command once it holds
            // the port here, and ends if it cannot
            let carried = ["-N", "-o", "PermitLocalCommand=yes", "-o", "LocalCommand=echo .", "-L", &format!("127.0.0.1:{here}:{host}:{port}")].map(String::from);
            let mut child = login().start(&carried, None, out, &mut || {
                holds = said.whole().is_some();
                holds
            }).map_err(words)?;
            if !holds {
                wrong = words(why(&mut child));
                continue;
            }
            let mut seen = held(&self.seen);
            if seen.over {
                end(&mut child);
                return Err("disconnected".into());
            }
            seen.open.insert(port, (here, child));
            return Ok(here);
        }
        Err(wrong)
    }

    /// Ends every ssh, and with it every port it had here
    pub fn end(&self) {
        let mut seen = held(&self.seen);
        seen.over = true;
        for (_, (_, mut c)) in std::mem::take(&mut seen.open) {
            end(&mut c);
        }
        end(&mut held(&self.child));
    }
}

impl Drop for Way {
    fn drop(&mut self) {
        self.end();
    }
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

    /// The way to `id`: one made meanwhile stays, and this one ends
    pub fn add(&mut self, id: &str, way: Way) -> Arc<Way> {
        self.0.entry(id.into()).or_insert_with(|| Arc::new(way)).clone()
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
    use ed25519_dalek::SigningKey;
    use std::io::Write;
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::{Duration, Instant};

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
    fn a_list_counts_once_it_was_said_whole() {
        use std::io::Write;
        let (from, mut to) = UnixStream::pair().unwrap();
        from.set_nonblocking(true).unwrap();
        let mut said = Said { from, all: vec![] };
        let mut say = |b: &[u8]| to.write_all(b).unwrap();
        assert_eq!(said.whole(), None);
        say(b"one\ntwo");
        assert_eq!(said.whole(), None);
        say(b"\n.\nthree\n.\nfo");
        assert_eq!(said.whole().as_deref(), Some("three\n"));
        say(b"ur\n.");
        assert_eq!(said.whole(), None);
        say(b"\n.\n");
        assert_eq!(said.whole().as_deref(), Some(""), "nothing listens now");
        // a computer that never ends one fills nothing here
        for _ in 0..40 {
            say(&[b'x'; 4096]);
            assert_eq!(said.whole(), None);
        }
        assert!(said.all.len() <= MOST_SAID);
        say(b"\n.\nfive\n.\n");
        assert_eq!(said.whole().as_deref(), Some("five\n"));
    }

    fn program(name: &str) -> Option<PathBuf> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path).chain(["/usr/sbin".into()]).map(|d| d.join(name)).find(|p| p.is_file())
    }

    // a real ssh and a real ssh server in the computer's place: what listens is found, opened at its own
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
        assert!(Command::new(&keygen).args(["-q", "-t", "ed25519", "-N", "", "-f", &at("host")]).status().unwrap().success());
        let keys = [SigningKey::from_bytes(&[1; 32])];
        std::fs::write(at("keys"), crate::keys::line(&keys[0]) + "\n").unwrap();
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
        let config = at("sshd");
        let carry = |s: std::net::TcpStream| {
            let s = OwnedFd::from(s);
            let out = s.try_clone().unwrap();
            let mut c = Command::new(&sshd).args(["-i", "-f", &config]).stdin(s).stdout(out).stderr(Stdio::null()).spawn().unwrap();
            std::thread::spawn(move || c.wait());
        };
        let login = || Login { ssh: Command::new("ssh"), user: user.trim(), keys: &keys, carry: &carry };
        // a key it does not let in
        let other = [SigningKey::from_bytes(&[2; 32])];
        assert!(Way::start(Login { keys: &other, ..login() }).err().unwrap().contains("none of your account's keys"));
        let mut ways = Ways::default();
        let way = ways.add("a", Way::start(login()).unwrap());
        let ports = |w: &Way| w.look().unwrap()["ports"].as_array().unwrap().clone();
        assert!(ports(&way).iter().any(|p| p["port"] == port && p["here"].is_null()), "{port} is found");
        let here = way.open(&login, port).unwrap();
        assert_ne!(here, port, "taken on this machine");
        assert_eq!(way.open(&login, port).unwrap(), here, "once");
        assert!(ports(&way).iter().any(|p| p["port"] == port && p["here"] == here));
        // what starts to listen later is found too
        let later = TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        let _later = TcpListener::bind(("127.0.0.1", later)).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        while !ports(&way).iter().any(|p| p["port"] == later) {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(100));
        }
        let mut c = std::net::TcpStream::connect(("127.0.0.1", here)).unwrap();
        c.write_all(b"hello").unwrap();
        let mut b = [0u8; 5];
        c.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"hello");
        // no ssh of these shares its connection, and no key lies in a file
        for c in [held(&way.child).id(), held(&way.seen).open[&port].1.id()] {
            #[cfg(target_os = "linux")]
            {
                let line = String::from_utf8(std::fs::read(format!("/proc/{c}/cmdline")).unwrap()).unwrap();
                assert!(line.contains("ControlMaster=no\0") && line.contains("ControlPath=none\0") && line.contains("IdentityFile=none\0"), "{line}");
                let agent = line.split('\0').find_map(|a| a.strip_prefix("IdentityAgent=")).unwrap();
                assert!(!PathBuf::from(agent).exists(), "the way to a signature is gone once it is let in");
            }
            assert!(c > 0);
        }
        // what the device does with its memory at a lock, one still in use
        drop(ways);
        assert!(way.look().is_err());
        assert!(std::net::TcpStream::connect(("127.0.0.1", here)).is_err());
        assert!(way.open(&login, port).is_err(), "one asked for before the lock is not opened after it");
        assert!(std::net::TcpStream::connect(("127.0.0.1", here)).is_err());
    }
}
