//! The key to a computer (docs/design/compute.md, The key to a computer): in
//! the account's storage, so every device of the account opens it, and
//! changed on the computer once a device left the account.
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub const FOLDER: &str = ".commonty/computer-keys/";
/// offered at one login: a server hangs up after six that do not fit
pub const OFFERED: usize = 5;
#[cfg(any(target_os = "linux", target_os = "macos"))]
const WAIT: Duration = Duration::from_secs(30);

#[derive(Serialize, Deserialize)]
struct File {
    v: u32,
    seed: Zeroizing<String>,
    at: u64,
    gone: BTreeSet<u64>,
}

/// A stored key of the computer `of`
#[derive(Clone)]
pub struct Kept {
    pub of: String,
    pub key: SigningKey,
    pub at: u64,
    /// the devices that had left the account when it was made
    pub gone: BTreeSet<u64>,
}

/// Why a login did not work
#[derive(Clone, Debug, PartialEq)]
pub enum No {
    /// the computer answered, and the key is not one it lets in
    NotLetIn,
    Else(String),
}

/// What a look at one computer needs
pub trait Door {
    fn stored(&self) -> Result<Vec<Kept>, String>;
    /// one more, on this device from now on and on its way to the storage
    fn store(&self, key: &Kept) -> Result<(), String>;
    /// whether all this device stored is on the storage's boxes
    fn sent(&self) -> bool;
    /// every device that left the account
    fn gone(&self) -> Result<BTreeSet<u64>, String>;
    /// this device's own key, which computers from before let in
    fn own(&self) -> Result<SigningKey, String>;
    fn now(&self) -> u64;
    /// `script` run on the computer by its owner, let in by one of `keys`
    /// alone, at most `OFFERED`
    fn login(&self, id: &str, keys: &[SigningKey], script: &str) -> Result<(), No>;
}

/// What a look came to
#[derive(Debug, PartialEq)]
pub enum Look {
    /// nothing to do, or done
    Fine,
    /// no key this device has opens it
    Closed,
    /// goes on at the next look
    Later,
}

/// A key as `authorized_keys` has it
pub fn line(k: &SigningKey) -> String {
    crate::computers::openssh_public(&k.verifying_key().to_bytes())
}

// what a line of it holds, whatever its options and comment
fn blob(k: &SigningKey) -> String {
    line(k).split_once(' ').map(|(_, b)| b.to_string()).unwrap_or_default()
}

fn print(k: &SigningKey) -> String {
    hex::encode(&<sha2::Sha256 as sha2::Digest>::digest(k.verifying_key().to_bytes())[..16])
}

pub fn path(k: &Kept) -> String {
    format!("{FOLDER}{}/{}", k.of, print(&k.key))
}

pub fn written(k: &Kept) -> Zeroizing<Vec<u8>> {
    let f = File { v: 1, seed: Zeroizing::new(hex::encode(k.key.to_bytes())), at: k.at, gone: k.gone.clone() };
    Zeroizing::new(serde_json::to_vec(&f).unwrap_or_default())
}

/// The key stored at `path`, None for one this app does not know
pub fn read(path: &str, bytes: &[u8]) -> Option<Kept> {
    let (of, name) = path.strip_prefix(FOLDER)?.split_once('/')?;
    let f: File = serde_json::from_slice(bytes).ok()?;
    let mut seed = Zeroizing::new([0u8; 32]);
    hex::decode_to_slice(f.seed.as_bytes(), seed.as_mut()).ok()?;
    let key = SigningKey::from_bytes(&seed);
    (f.v == 1 && print(&key) == name).then(|| Kept { of: of.into(), key, at: f.at, gone: f.gone })
}

/// A new key of the computer `of`
pub fn made(of: &str, at: u64, gone: BTreeSet<u64>) -> Result<Kept, String> {
    let mut seed = Zeroizing::new([0u8; 32]);
    getrandom::getrandom(seed.as_mut()).map_err(|e| e.to_string())?;
    Ok(Kept { of: of.into(), key: SigningKey::from_bytes(&seed), at, gone })
}

/// The keys to try at the computer `id`: its newest, the first it had, which
/// a reset puts back, and this device's own
pub fn offered(all: &[Kept], id: &str, own: Option<&SigningKey>) -> Vec<SigningKey> {
    let mut its: Vec<&Kept> = all.iter().filter(|k| k.of == id).collect();
    its.sort_by_key(|k| (std::cmp::Reverse(k.at), print(&k.key)));
    let first = its.last().copied();
    let mut out: Vec<SigningKey> = vec![];
    let newest = its.into_iter().take(OFFERED - 2);
    for k in newest.chain(first).map(|k| &k.key).chain(own) {
        if !out.contains(k) {
            out.push(k.clone());
        }
    }
    out
}

// every key the computer `id` may let in, the newest first
fn every(all: &[Kept], id: &str, own: Option<&SigningKey>) -> Vec<SigningKey> {
    let mut its: Vec<&Kept> = all.iter().filter(|k| k.of == id).collect();
    its.sort_by_key(|k| (std::cmp::Reverse(k.at), print(&k.key)));
    let mut out: Vec<SigningKey> = vec![];
    for k in its.into_iter().map(|k| &k.key).chain(own) {
        if !out.contains(k) {
            out.push(k.clone());
        }
    }
    out
}

/// One look at the computer `id`, which runs: its key stored if this device's
/// opens it and none is, and changed if a device that could read it left the
/// account. Cut anywhere, a stored key still opens it
pub fn look(w: &dyn Door, id: &str) -> Result<Look, String> {
    let mut all = w.stored()?;
    let gone = w.gone()?;
    let own = w.own()?;
    if !all.iter().any(|k| k.of == id) {
        match w.login(id, std::slice::from_ref(&own), "true") {
            Ok(()) => {}
            Err(No::NotLetIn) => return Ok(Look::Closed),
            Err(No::Else(e)) => return Err(e),
        }
        let k = Kept { of: id.into(), key: own.clone(), at: w.now(), gone: gone.clone() };
        w.store(&k)?;
        all.push(k);
    }
    // whoever left could read it, from this computer's folder or another's
    let mut stale: Vec<SigningKey> = vec![];
    for k in all.iter().filter(|k| !gone.is_subset(&k.gone)) {
        if !stale.contains(&k.key) {
            stale.push(k.key.clone());
        }
    }
    if stale.is_empty() {
        return Ok(Look::Fine);
    }
    let new = match all.iter().filter(|k| k.of == id && !stale.contains(&k.key)).max_by_key(|k| (k.at, print(&k.key))) {
        Some(k) => k.key.clone(),
        None => {
            let k = made(id, w.now(), gone)?;
            w.store(&k)?;
            k.key
        }
    };
    let with_new = std::slice::from_ref(&new);
    match w.login(id, with_new, "true") {
        Ok(()) => {}
        Err(No::Else(e)) => return Err(e),
        Err(No::NotLetIn) => {
            let mut put = false;
            // each it ever had: an old backup may bring back any
            let had: Vec<SigningKey> = every(&all, id, Some(&own)).into_iter().filter(|k| *k != new).collect();
            for some in had.chunks(OFFERED) {
                match w.login(id, some, &adding(&new)) {
                    Ok(()) => {
                        put = true;
                        break;
                    }
                    Err(No::NotLetIn) => {}
                    Err(No::Else(e)) => return Err(e),
                }
            }
            if !put {
                return Ok(Look::Closed);
            }
            w.login(id, with_new, "true").map_err(|e| match e {
                No::NotLetIn => "it does not let in the new key it was given; the old one stays".to_string(),
                No::Else(e) => e,
            })?;
        }
    }
    // were it on this device alone, the others would lose their way in
    if !w.sent() {
        return Ok(Look::Later);
    }
    w.login(id, with_new, &taking_out(&new, &stale)).map_err(|e| match e {
        No::NotLetIn => "it no longer lets in the new key".to_string(),
        No::Else(e) => e,
    })?;
    Ok(Look::Fine)
}

// one at a time, on a copy that takes the file's place whole. One that is a
// link is another program's to write
const BEGIN: &str = r#"set -eu; umask 077; d="$HOME/.ssh"; f="$d/authorized_keys"; mkdir -p "$d"
if [ -L "$f" ]; then echo "~/.ssh/authorized_keys is a link: its keys are not changed" >&2; exit 1; fi
if command -v flock >/dev/null; then exec 9>"$d/.commonty-lock"; flock -w 10 9; fi
touch "$f"; t=$(mktemp "$d/.commonty-XXXXXX"); trap 'rm -f "$t"' EXIT
put() { sync "$t" 2>/dev/null || sync; mv -f "$t" "$f"; }
"#;

fn adding(new: &SigningKey) -> String {
    format!(r#"{BEGIN}if ! grep -qF "{}" "$f"; then
cat "$f" >"$t"; if [ -n "$(tail -c1 "$t")" ]; then echo >>"$t"; fi
echo "{}" >>"$t"; put; fi"#, blob(new), line(new))
}

fn taking_out(new: &SigningKey, old: &[SigningKey]) -> String {
    let old: String = old.iter().map(|k| format!(" -e \"{}\"", blob(k))).collect();
    format!(r#"{BEGIN}grep -vF{old} "$f" >"$t" || [ $? -eq 1 ]
if ! grep -qF "{}" "$t"; then echo "the new key is not there: the old one stays" >&2; exit 1; fi
if ! cmp -s "$t" "$f"; then put; fi"#, blob(new))
}

/// A login over the system's ssh, let in by `keys` alone. The one connection
/// it makes is given to `carry`, which returns at once. The computer's own
/// host key is not looked at: the private network says which computer it is,
/// and a reset gives it another
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub struct Login<'a> {
    pub ssh: std::process::Command,
    pub user: &'a str,
    pub keys: &'a [SigningKey],
    pub carry: &'a dyn Fn(std::net::TcpStream),
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn failed(e: std::io::Error) -> No {
    No::Else(e.to_string())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Login<'_> {
    /// `script` run there, to its end
    pub fn run(self, script: &str) -> Result<(), No> {
        let mut child = self.start(&[], Some(script), std::process::Stdio::null(), &mut || false)?;
        match child.wait() {
            Ok(s) if s.success() => Ok(()),
            _ => Err(why(&mut child)),
        }
    }

    /// What `script` run there says, its first 4 KB
    pub fn said(self, script: &str) -> Result<String, No> {
        self.said_up_to(4096, script)
    }

    /// The same, its first `most` bytes
    pub fn said_up_to(self, most: u64, script: &str) -> Result<String, No> {
        use std::io::Read;
        let (from, into) = std::os::unix::net::UnixStream::pair().map_err(failed)?;
        let mut child = self.start(&[], Some(script), std::process::Stdio::from(std::os::fd::OwnedFd::from(into)), &mut || false)?;
        let mut said = Vec::new();
        from.take(most).read_to_end(&mut said).map_err(failed)?;
        match child.wait() {
            Ok(s) if s.success() => Ok(String::from_utf8_lossy(&said).into_owned()),
            _ => Err(why(&mut child)),
        }
    }

    /// ssh with `more` of its own options, running `script` there or nothing:
    /// back once it ended or `there` says it is let in. No other program can
    /// use it: it shares its connection with none, and the keys sign for the
    /// very process started here
    pub fn start(self, more: &[String], script: Option<&str>, out: std::process::Stdio, there: &mut dyn FnMut() -> bool) -> Result<std::process::Child, No> {
        self.fed(more, script, None, out, there)
    }

    /// The same, `script` reading `into`
    pub fn fed(mut self, more: &[String], script: Option<&str>, into: Option<std::process::Stdio>, out: std::process::Stdio, there: &mut dyn FnMut() -> bool) -> Result<std::process::Child, No> {
        use std::os::unix::fs::DirBuilderExt;
        let mut n = [0u8; 4];
        getrandom::getrandom(&mut n).map_err(|e| No::Else(e.to_string()))?;
        // only this user reaches it. Short: a socket's whole path is at most
        // 103 bytes on a Mac
        let base = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, std::path::PathBuf::from);
        let dir = base.join(format!("commonty-k{}", hex::encode(n)));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).map_err(failed)?;
        let r = self.served(&dir.join("a"), more, script, into, out, there);
        let _ = std::fs::remove_dir_all(&dir);
        r
    }

    fn served(&mut self, socket: &std::path::Path, more: &[String], script: Option<&str>, into: Option<std::process::Stdio>, out: std::process::Stdio, there: &mut dyn FnMut() -> bool) -> Result<std::process::Child, No> {
        use ed25519_dalek::Signer;
        use std::process::Stdio;
        // the keys go to ssh as signatures, never as files
        let agent = std::os::unix::net::UnixListener::bind(socket).map_err(failed)?;
        let door = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).map_err(failed)?;
        agent.set_nonblocking(true).map_err(failed)?;
        door.set_nonblocking(true).map_err(failed)?;
        let ssh = &mut self.ssh;
        // none of the person's own settings for ssh: they may name a shared
        // connection, or a program to run
        ssh.args(["-F", "/dev/null", "-T"]);
        if into.is_none() {
            ssh.arg("-n");
        }
        for o in ["BatchMode=yes", "IdentityFile=none", "PreferredAuthentications=publickey", "StrictHostKeyChecking=no", "UserKnownHostsFile=/dev/null", "LogLevel=ERROR",
            "ControlMaster=no", "ControlPath=none", "ServerAliveInterval=5", "ServerAliveCountMax=3", "ExitOnForwardFailure=yes"] {
            ssh.arg("-o").arg(o);
        }
        ssh.arg("-o").arg(format!("IdentityAgent={}", socket.display())).args(more);
        ssh.arg("-p").arg(door.local_addr().map_err(failed)?.port().to_string()).arg("-l").arg(self.user).arg("127.0.0.1");
        if let Some(script) = script {
            ssh.arg(format!("exec sh -c '{}'", script.replace('\'', r"'\''")));
        }
        let mut child = ssh.stdin(into.unwrap_or_else(Stdio::null)).stdout(out).stderr(Stdio::piped()).spawn().map_err(|e| No::Else(format!("ssh: {e}")))?;
        let (pid, keys) = (child.id(), self.keys);
        let public: Vec<[u8; 32]> = keys.iter().map(|k| k.verifying_key().to_bytes()).collect();
        let public = &public;
        let until = Instant::now() + WAIT;
        let mut met = false;
        let still = std::thread::scope(|t| loop {
            if let Ok((mut c, _)) = agent.accept() {
                if of_process(&c) == Some(pid) {
                    t.spawn(move || {
                        // a login later than WAIT is not signed; ssh's end ends it sooner
                        let _ = c.set_nonblocking(false);
                        let _ = c.set_read_timeout(Some(WAIT));
                        commonty_agent::sshagent::serve(&mut c, public, &mut |data| {
                            let key = keys.iter().zip(public).find(|(_, p)| crate::computers::login_ok(data, p).is_ok()).ok_or("not a login by one of its keys")?.0;
                            Ok(key.sign(data).to_bytes())
                        });
                    });
                }
            }
            if !met {
                if let Ok((c, _)) = door.accept() {
                    met = true;
                    let _ = c.set_nonblocking(false);
                    (self.carry)(c);
                }
            }
            match child.try_wait() {
                Ok(Some(_)) => break true,
                Ok(None) if there() => break true,
                Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(10)),
                _ => {
                    end(&mut child);
                    break false;
                }
            }
        });
        if still { Ok(child) } else { Err(No::Else("the computer does not answer".into())) }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn end(child: &mut std::process::Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// What a page says of a login that did not work
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn words(no: No) -> String {
    match no {
        No::NotLetIn => "it lets in none of your account's keys".into(),
        No::Else(e) => e,
    }
}

/// Why an ssh that ended did, from its last words
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn why(child: &mut std::process::Child) -> No {
    use std::io::Read;
    let mut said = Vec::new();
    if let Some(e) = child.stderr.take() {
        let _ = e.take(16 * 1024).read_to_end(&mut said);
    }
    let said = String::from_utf8_lossy(&said);
    if child.wait().is_ok_and(|s| s.code() == Some(255)) && said.contains("Permission denied") {
        return No::NotLetIn;
    }
    No::Else(said.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("the connection ended").chars().filter(|c| !c.is_control()).take(200).collect())
}

/// A connection's writing half that closes all of it at its end: the other
/// half's read ends with it
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub struct Whole(pub std::net::TcpStream);
#[cfg(any(target_os = "linux", target_os = "macos"))]
impl std::io::Write for Whole {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Drop for Whole {
    fn drop(&mut self) {
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
}

/// `s` carried to the SSH port of `address`, a name the system knows, until
/// either side closes
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub fn between(s: std::net::TcpStream, address: &str) {
    between_port(s, address, 22);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn between_port(s: std::net::TcpStream, address: &str, port: u16) {
    let to = std::net::ToSocketAddrs::to_socket_addrs(&(address, port)).ok().and_then(|mut a| a.find_map(|a| std::net::TcpStream::connect_timeout(&a, WAIT).ok()));
    let (Some(to), Ok(s2)) = (to, s.try_clone()) else { return };
    let Ok(to2) = to.try_clone() else { return };
    std::thread::scope(|t| {
        t.spawn(move || { let (mut a, mut b) = (s2, Whole(to2)); let _ = std::io::copy(&mut a, &mut b); });
        let (mut a, mut b) = (to, Whole(s));
        let _ = std::io::copy(&mut a, &mut b);
    });
}

// the process at the other end of a socket of this machine
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn of_process(c: &std::os::unix::net::UnixStream) -> Option<u32> {
    use std::os::fd::AsRawFd;
    #[cfg(target_os = "linux")]
    let (level, name, mut v) = (libc::SOL_SOCKET, libc::SO_PEERCRED, libc::ucred { pid: 0, uid: 0, gid: 0 });
    #[cfg(target_os = "macos")]
    let (level, name, mut v) = (libc::SOL_LOCAL, libc::LOCAL_PEERPID, 0 as libc::pid_t);
    let mut n = std::mem::size_of_val(&v) as libc::socklen_t;
    // SAFETY: `v` is what this option writes, `n` its size, both live here
    let r = unsafe { libc::getsockopt(c.as_raw_fd(), level, name, std::ptr::from_mut(&mut v).cast(), &mut n) };
    #[cfg(target_os = "linux")]
    let v = v.pid;
    (r == 0).then(|| u32::try_from(v).ok()).flatten().filter(|p| *p > 0)
}

// run by a real shell
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::path::Path;
    use std::process::{Command, Stdio};

    fn key(n: u8) -> SigningKey {
        SigningKey::from_bytes(&[n; 32])
    }

    // the storage of the account, and a computer whose `~` is a folder here:
    // the scripts are run as there, by a real shell
    struct World {
        home: tempfile::TempDir,
        stored: RefCell<Vec<Kept>>,
        gone: RefCell<BTreeSet<u64>>,
        own: SigningKey,
        on: Cell<bool>,
        sent: Cell<bool>,
        /// the calls let through before everything stops: a lock, a crash
        cut: Cell<Option<usize>>,
        /// what works from the outside, after every call
        asked: RefCell<Vec<String>>,
    }

    impl World {
        fn new(lets_in: &[&SigningKey]) -> World {
            let w = World { home: tempfile::tempdir().unwrap(), stored: RefCell::default(), gone: RefCell::default(), own: key(1), on: Cell::new(true), sent: Cell::new(true),
                cut: Cell::new(None), asked: RefCell::default() };
            w.put(lets_in);
            w
        }
        fn file(&self) -> std::path::PathBuf {
            self.home.path().join(".ssh/authorized_keys")
        }
        fn put(&self, keys: &[&SigningKey]) {
            std::fs::create_dir_all(self.home.path().join(".ssh")).unwrap();
            // no newline at its end, as a person's editor may leave it
            std::fs::write(self.file(), keys.iter().map(|k| line(k)).chain([OWNERS.to_string()]).collect::<Vec<_>>().join("\n")).unwrap();
        }
        fn has(&self, k: &SigningKey) -> bool {
            std::fs::read_to_string(self.file()).unwrap().lines().any(|l| l.starts_with(&line(k)))
        }
        /// another device of the account can open it with what is stored
        fn opens(&self) -> bool {
            offered(&self.stored.borrow(), "a", None).iter().any(|k| self.has(k))
        }
        fn step(&self) -> Result<(), String> {
            match self.cut.get() {
                Some(0) => Err("cut".into()),
                n => {
                    self.cut.set(n.map(|n| n - 1));
                    Ok(())
                }
            }
        }
    }

    // a key the owner put there, with a word on it
    const OWNERS: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIownersown me@desk";

    fn sh(home: &Path, script: &str) -> Result<(), No> {
        let o = Command::new("sh").arg("-c").arg(script).env("HOME", home).stdin(Stdio::null()).output().unwrap();
        o.status.success().then_some(()).ok_or_else(|| No::Else(String::from_utf8_lossy(&o.stderr).into_owned()))
    }

    impl Door for World {
        fn stored(&self) -> Result<Vec<Kept>, String> {
            Ok(self.stored.borrow().clone())
        }
        fn store(&self, k: &Kept) -> Result<(), String> {
            self.step()?;
            assert!(!self.stored.borrow().iter().any(|s| path(s) == path(k)), "written once");
            self.stored.borrow_mut().push(k.clone());
            Ok(())
        }
        fn sent(&self) -> bool {
            self.sent.get()
        }
        fn gone(&self) -> Result<BTreeSet<u64>, String> {
            Ok(self.gone.borrow().clone())
        }
        fn own(&self) -> Result<SigningKey, String> {
            Ok(self.own.clone())
        }
        fn now(&self) -> u64 {
            100 + self.stored.borrow().len() as u64
        }
        fn login(&self, id: &str, keys: &[SigningKey], script: &str) -> Result<(), No> {
            assert!(!keys.is_empty() && keys.len() <= OFFERED, "a server hangs up after six");
            assert_eq!(id, "a");
            self.step().map_err(No::Else)?;
            if !self.on.get() {
                return Err(No::Else("no answer".into()));
            }
            let Some(k) = keys.iter().find(|k| self.has(k)) else { return Err(No::NotLetIn) };
            self.asked.borrow_mut().push(hex::encode(k.verifying_key().to_bytes()));
            sh(self.home.path(), script)
        }
    }

    fn kept(n: u8, at: u64, gone: &[u64]) -> Kept {
        Kept { of: "a".into(), key: key(n), at, gone: gone.iter().copied().collect() }
    }

    #[test]
    fn a_computer_from_before_opens_for_every_device_once_its_first_was_on() {
        let w = World::new(&[&key(1)]);
        *w.gone.borrow_mut() = [7].into();
        assert!(!w.opens());
        assert_eq!(look(&w, "a"), Ok(Look::Fine));
        assert!(w.opens());
        // a device gone before it was shared never read it
        assert_eq!(w.stored.borrow()[0].gone, [7].into());
        assert_eq!(look(&w, "a"), Ok(Look::Fine));
        assert_eq!(w.stored.borrow().len(), 1, "stored once");
        // another device's: nothing is stored, and it is said
        let w = World::new(&[&key(2)]);
        assert_eq!(look(&w, "a"), Ok(Look::Closed));
        assert!(w.stored.borrow().is_empty());
        // off now: nothing is known
        let w = World::new(&[&key(1)]);
        w.on.set(false);
        assert!(look(&w, "a").is_err() && w.stored.borrow().is_empty());
    }

    #[test]
    fn a_removed_device_loses_its_way_in_and_the_others_keep_theirs() {
        let w = World::new(&[&key(1)]);
        w.stored.borrow_mut().push(kept(1, 1, &[]));
        assert_eq!(look(&w, "a"), Ok(Look::Fine));
        assert!(w.has(&key(1)) && w.asked.borrow().is_empty(), "nobody left: the computer is left alone");
        w.gone.borrow_mut().insert(7);
        assert_eq!(look(&w, "a"), Ok(Look::Fine));
        assert!(!w.has(&key(1)) && w.opens());
        let new = w.stored.borrow()[1].clone();
        assert!(new.gone.contains(&7) && w.has(&new.key));
        let text = std::fs::read_to_string(w.file()).unwrap();
        assert!(text.lines().any(|l| l == OWNERS), "{text}");
        assert_eq!(text.lines().count(), 2, "{text}");
        // again: nothing more is made
        assert_eq!(look(&w, "a"), Ok(Look::Fine));
        assert_eq!(std::fs::read_to_string(w.file()).unwrap(), text);
        assert_eq!(w.stored.borrow().len(), 2);
        // the next that leaves
        w.gone.borrow_mut().insert(8);
        assert_eq!(look(&w, "a"), Ok(Look::Fine));
        assert!(!w.has(&new.key) && w.opens() && w.stored.borrow().len() == 3);
    }

    #[test]
    fn cut_anywhere_a_stored_key_opens_it_and_the_next_look_ends_it() {
        for cut in 0.. {
            let w = World::new(&[&key(1)]);
            w.stored.borrow_mut().push(kept(1, 1, &[]));
            w.gone.borrow_mut().insert(7);
            w.cut.set(Some(cut));
            let r = look(&w, "a");
            assert!(w.opens(), "cut after {cut}");
            let whole = w.cut.get() != Some(0) || r.is_ok();
            w.cut.set(None);
            assert_eq!(look(&w, "a"), Ok(Look::Fine));
            assert!(w.opens() && !w.has(&key(1)), "cut after {cut}");
            assert_eq!(w.stored.borrow().len(), 2, "cut after {cut}: the key made before the cut is used");
            if whole {
                assert!(cut >= 4, "{cut}");
                return;
            }
        }
    }

    #[test]
    fn the_old_key_goes_only_once_the_new_one_let_somebody_in_and_is_in_the_storage() {
        let w = World::new(&[&key(1)]);
        w.stored.borrow_mut().push(kept(1, 1, &[]));
        w.gone.borrow_mut().insert(7);
        w.sent.set(false);
        assert_eq!(look(&w, "a"), Ok(Look::Later));
        let new = w.stored.borrow()[1].key.clone();
        assert!(w.has(&key(1)) && w.has(&new), "this device alone has the new one: the old stays");
        w.sent.set(true);
        assert_eq!(look(&w, "a"), Ok(Look::Fine));
        assert!(!w.has(&key(1)) && w.has(&new));
        // a computer that takes the new key and lets nobody in with it: its
        // sshd reads another file
        struct Deaf(World);
        impl Door for Deaf {
            fn stored(&self) -> Result<Vec<Kept>, String> { self.0.stored() }
            fn store(&self, k: &Kept) -> Result<(), String> { self.0.store(k) }
            fn sent(&self) -> bool { true }
            fn gone(&self) -> Result<BTreeSet<u64>, String> { self.0.gone() }
            fn own(&self) -> Result<SigningKey, String> { self.0.own() }
            fn now(&self) -> u64 { self.0.now() }
            fn login(&self, id: &str, k: &[SigningKey], s: &str) -> Result<(), No> {
                if k[0] == key(1) { self.0.login(id, k, s) } else { Err(No::NotLetIn) }
            }
        }
        let w = Deaf(World::new(&[&key(1)]));
        w.0.stored.borrow_mut().push(kept(1, 1, &[]));
        w.0.gone.borrow_mut().insert(7);
        assert!(look(&w, "a").is_err());
        assert!(w.0.has(&key(1)));
    }

    #[test]
    fn a_reset_and_an_old_backup_put_the_old_key_back_and_the_next_look_takes_it_out() {
        let w = World::new(&[&key(1)]);
        w.stored.borrow_mut().push(kept(1, 1, &[]));
        w.gone.borrow_mut().insert(7);
        look(&w, "a").unwrap();
        let new = w.stored.borrow()[1].key.clone();
        // Reset: beside what /home has
        w.put(&[&new, &key(1)]);
        assert_eq!(look(&w, "a"), Ok(Look::Fine));
        assert!(!w.has(&key(1)) && w.has(&new));
        // an old backup: the old one alone
        w.put(&[&key(1)]);
        assert!(w.opens());
        assert_eq!(look(&w, "a"), Ok(Look::Fine));
        assert!(!w.has(&key(1)) && w.has(&new));
        assert_eq!(w.stored.borrow().len(), 2, "no new key for it");
        // a new computer from another's backup: that one's stale key goes too
        w.stored.borrow_mut().push(Kept { of: "b".into(), ..kept(9, 1, &[]) });
        w.put(&[&new, &key(9)]);
        assert_eq!(look(&w, "a"), Ok(Look::Fine));
        assert!(!w.has(&key(9)) && w.has(&new));
    }

    // one device's key is that of every computer it made before: read from one
    // computer's file by who left, it is stale at the other too
    #[test]
    fn a_key_two_computers_share_is_stale_at_both() {
        let w = World::new(&[&key(1)]);
        w.stored.borrow_mut().push(Kept { of: "b".into(), ..kept(1, 1, &[]) });
        w.gone.borrow_mut().insert(7);
        // stored for this one only now, after 7 left
        assert_eq!(look(&w, "a"), Ok(Look::Fine));
        assert!(!w.has(&key(1)) && w.opens());
    }

    // after many removals an old backup may hold any of the keys there were
    #[test]
    fn whichever_stored_key_an_old_backup_has_opens_it() {
        for had in 1..=12 {
            let w = World::new(&[&key(had)]);
            *w.stored.borrow_mut() = (1..=12).map(|n| kept(n, n.into(), &(0..u64::from(n)).collect::<Vec<_>>())).collect();
            *w.gone.borrow_mut() = (0..12).collect();
            assert_eq!(look(&w, "a"), Ok(Look::Fine), "{had}");
            assert!(w.has(&key(12)) && (had == 12 || !w.has(&key(had))), "{had}");
        }
    }

    // a file grep cannot read is not one without the old key
    #[test]
    fn what_cannot_be_read_is_left_as_it_is() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(".ssh")).unwrap();
        std::fs::create_dir(d.path().join("bin")).unwrap();
        let f = d.path().join(".ssh/authorized_keys");
        let text = format!("{}\n{}\n{OWNERS}\n", line(&key(1)), line(&key(2)));
        std::fs::write(&f, &text).unwrap();
        // says part of it, the new key too, then fails
        let real = program("grep").unwrap();
        let fake = d.path().join("bin/grep");
        std::fs::write(&fake, format!("#!/bin/sh\ncase \"$1\" in -vF) echo '{}'; exit 2;; esac\nexec '{}' \"$@\"\n", line(&key(2)), real.display())).unwrap();
        std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        let script = format!("PATH='{}':$PATH; {}", d.path().join("bin").display(), taking_out(&key(2), &[key(1)]));
        assert!(sh(d.path(), &script).is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), text, "the owner's own line is still there");
    }

    #[test]
    fn two_devices_at_it_leave_a_key_of_each() {
        let w = World::new(&[&key(1)]);
        w.stored.borrow_mut().push(kept(1, 1, &[]));
        w.gone.borrow_mut().insert(7);
        w.sent.set(false);
        look(&w, "a").unwrap();
        // the other device's, made before it heard of this one's
        let theirs = kept(5, 200, &[7]);
        w.put(&[&key(1), &w.stored.borrow()[1].key, &theirs.key]);
        w.stored.borrow_mut().push(theirs.clone());
        w.sent.set(true);
        assert_eq!(look(&w, "a"), Ok(Look::Fine));
        assert!(w.has(&theirs.key) && w.has(&w.stored.borrow()[1].key) && !w.has(&key(1)));
    }

    #[test]
    fn what_a_login_offers() {
        let all: Vec<Kept> = (1..=9).map(|n| kept(n, n.into(), &[])).chain([Kept { of: "b".into(), ..kept(20, 99, &[]) }]).collect();
        let is = |l: Vec<SigningKey>| l.iter().map(|k| k.to_bytes()[0]).collect::<Vec<_>>();
        // the newest, and the first, which a reset puts back
        assert_eq!(is(offered(&all, "a", Some(&key(30)))), [9, 8, 7, 1, 30]);
        assert_eq!(is(offered(&all, "b", Some(&key(20)))), [20]);
        assert_eq!(is(offered(&all, "c", Some(&key(30)))), [30]);
    }

    #[test]
    fn a_stored_key_reads_back_and_another_does_not() {
        let k = kept(3, 5, &[u64::MAX, 7]);
        let p = path(&k);
        assert!(p.starts_with(&format!("{FOLDER}a/")) && p.len() == FOLDER.len() + 2 + 32);
        let b = written(&k);
        let r = read(&p, &b).unwrap();
        assert!(r.of == "a" && r.key == k.key && r.at == 5 && r.gone == k.gone);
        for (p, b) in [(format!("{FOLDER}a/{}", "0".repeat(32)), b.to_vec()), (p.clone(), b"{".to_vec()), (p.clone(), String::from_utf8(b.to_vec()).unwrap().replace("\"v\":1", "\"v\":2").into_bytes())] {
            assert!(read(&p, &b).is_none());
        }
    }

    fn program(name: &str) -> Option<std::path::PathBuf> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path).chain(["/usr/sbin".into()]).map(|d| d.join(name)).find(|p| p.is_file())
    }

    // a real ssh and a real ssh server: let in by the key alone, refused as
    // such, the script's own failure told apart
    #[test]
    fn a_login_over_ssh() {
        let (Some(sshd), Some(keygen), Some(_)) = (program("sshd"), program("ssh-keygen"), program("ssh")) else {
            eprintln!("skipped: no ssh or sshd here");
            return;
        };
        let d = tempfile::tempdir().unwrap();
        let at = |f: &str| d.path().join(f).display().to_string();
        assert!(Command::new(&keygen).args(["-q", "-t", "ed25519", "-N", "", "-f", &at("host")]).status().unwrap().success());
        std::fs::write(at("keys"), line(&key(1)) + "\n").unwrap();
        std::fs::write(at("sshd"), format!("HostKey {}\nAuthorizedKeysFile {}\nStrictModes no\nUsePAM no\nPidFile none\n", at("host"), at("keys"))).unwrap();
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let to = l.local_addr().unwrap();
        let config = at("sshd");
        std::thread::spawn(move || {
            for s in l.incoming() {
                let s = std::os::fd::OwnedFd::from(s.unwrap());
                let out = s.try_clone().unwrap();
                Command::new(&sshd).args(["-i", "-f", &config]).stdin(s).stdout(out).stderr(Stdio::null()).status().unwrap();
            }
        });
        let user = String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout).unwrap();
        let carry = |s: std::net::TcpStream| {
            let to = std::net::TcpStream::connect(to).unwrap();
            std::thread::spawn(move || std::thread::scope(|t| {
                let (mut a, mut b) = (s.try_clone().unwrap(), to.try_clone().unwrap());
                t.spawn(move || { let _ = std::io::copy(&mut a, &mut b); let _ = b.shutdown(std::net::Shutdown::Write); });
                let (mut a, mut b) = (to, s);
                let _ = std::io::copy(&mut a, &mut b);
                let _ = b.shutdown(std::net::Shutdown::Both);
            }));
        };
        let by = |keys: &[SigningKey], script: &str| Login { ssh: Command::new("ssh"), user: user.trim(), keys, carry: &carry }.run(script);
        let made = at("made");
        assert_eq!(by(&[key(2), key(1)], &format!("echo 'it is' > {made}")), Ok(()));
        assert_eq!(std::fs::read_to_string(&made).unwrap(), "it is\n");
        assert_eq!(by(&[key(2)], "true"), Err(No::NotLetIn));
        // what changes the keys, as it goes over ssh
        let home = format!("export HOME={}\n", d.path().display());
        std::fs::create_dir(d.path().join(".ssh")).unwrap();
        std::fs::write(at(".ssh/authorized_keys"), line(&key(1))).unwrap();
        let now = || std::fs::read_to_string(at(".ssh/authorized_keys")).unwrap();
        assert_eq!(by(&[key(1)], &(home.clone() + &adding(&key(2)))), Ok(()));
        assert_eq!(now(), format!("{}\n{}\n", line(&key(1)), line(&key(2))));
        assert_eq!(by(&[key(1)], &(home.clone() + &taking_out(&key(3), &[key(1)]))), Err(No::Else("the new key is not there: the old one stays".into())));
        assert_eq!(by(&[key(1)], &(home + &taking_out(&key(2), &[key(1)]))), Ok(()));
        assert_eq!(now(), line(&key(2)) + "\n");
        // another program of this user that finds the socket gets no signature
        let l = std::os::unix::net::UnixListener::bind(at("a")).unwrap();
        let _c = std::os::unix::net::UnixStream::connect(at("a")).unwrap();
        assert_eq!(of_process(&l.accept().unwrap().0), Some(std::process::id()));
        assert_eq!(by(&[key(1)], "echo why >&2; exit 3"), Err(No::Else("why".into())));
    }
}
