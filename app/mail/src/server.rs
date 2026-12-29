//! Old mail straight from another mailbox (docs/design/email.md, Old mail):
//! this device asks the person's old mail server itself, encrypted, and only
//! reads there. The password is held while it runs and kept nowhere.
use crate::old::{End, New};
use commonty_app_core::imap::{About, Failure, Folder, Imap};
use commonty_app_core::mbox::{self, Old, LARGEST};
use commonty_app_core::message;
use commonty_mail::index::Entry;
use rustls::pki_types::ServerName;
use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const PORT: u16 = 993;
/// an address that does not answer
const CONNECT: Duration = Duration::from_secs(10);
/// a server that says nothing more
const SILENT: Duration = Duration::from_secs(60);
/// how soon a Stop is heard
const LOOK: Duration = Duration::from_millis(300);
/// asked about in one go, and read in one go
const ABOUT: usize = 200;
const AT_ONCE: u64 = 4 << 20;
/// the connection went: again after so long
const AGAIN: [Duration; 4] = [Duration::from_secs(1), Duration::from_secs(5), Duration::from_secs(20), Duration::from_secs(60)];

pub(crate) trait Line: Read + Write {}
impl<T: Read + Write> Line for T {}
pub(crate) type Stopped = Arc<dyn Fn() -> bool + Send + Sync>;
/// to the server of this name; its encryption is the connection's own
pub(crate) type Connect = Box<dyn Fn(&str, Stopped) -> Result<Box<dyn Line>, String> + Send>;

pub(crate) struct Mailbox {
    pub server: String,
    pub address: String,
    pub password: Zeroizing<String>,
    pub connect: Connect,
}

/// The mailbox a person names, or what is wrong with it
pub(crate) fn mailbox(address: &str, password: &Zeroizing<String>, server: Option<&str>) -> Result<Mailbox, String> {
    let address = address.trim();
    let server = match server.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s.strip_suffix(":993").unwrap_or(s).to_lowercase(),
        None => commonty_app_core::imap::server_of(address).ok_or("That is not a whole email address")?,
    };
    if !server.contains('.') || !matches!(ServerName::try_from(server.as_str()), Ok(ServerName::DnsName(_))) {
        return Err(format!("{server} is not a server's name"));
    }
    if address.is_empty() || password.trim().is_empty() {
        return Err("The address and its password are needed".into());
    }
    // Google shows its passwords for apps in four groups
    let password = if server == "imap.gmail.com" { Zeroizing::new(password.split_whitespace().collect()) } else { password.clone() };
    Ok(Mailbox { server, address: address.into(), password, connect: Box::new(encrypted) })
}

// waits no longer than SILENT, and hears a Stop meanwhile
struct Heard {
    tcp: TcpStream,
    stopped: Stopped,
}

impl Read for Heard {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let since = Instant::now();
        loop {
            match self.tcp.read(to) {
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    if (self.stopped)() {
                        return Err(io::Error::other("stopped"));
                    }
                    if since.elapsed() >= SILENT {
                        return Err(io::Error::other("it does not answer"));
                    }
                }
                other => return other,
            }
        }
    }
}

impl Write for Heard {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.tcp.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.tcp.flush()
    }
}

fn reach(server: &str, port: u16) -> Result<TcpStream, String> {
    let all = (server, port).to_socket_addrs().map_err(|e| e.to_string())?;
    let mut why = "it has no address".to_string();
    for at in all {
        match TcpStream::connect_timeout(&at, CONNECT) {
            Ok(tcp) => return Ok(tcp),
            Err(e) => why = e.to_string(),
        }
    }
    Err(why)
}

fn encrypted(server: &str, stopped: Stopped) -> Result<Box<dyn Line>, String> {
    let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    over_tls(reach(server, PORT)?, server, roots, stopped)
}

// (deprecated for having no post-quantum algorithms; the app has ring alone)
#[allow(deprecated)]
fn over_tls(tcp: TcpStream, server: &str, roots: rustls::RootCertStore, stopped: Stopped) -> Result<Box<dyn Line>, String> {
    let e = |e: &dyn std::fmt::Display| e.to_string();
    tcp.set_read_timeout(Some(LOOK)).map_err(|x| e(&x))?;
    tcp.set_write_timeout(Some(SILENT)).map_err(|x| e(&x))?;
    let mut tcp = Heard { tcp, stopped };
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|x| e(&x))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from(server.to_string()).map_err(|x| e(&x))?;
    let mut tls = rustls::ClientConnection::new(Arc::new(config), name).map_err(|x| e(&x))?;
    // now, so that a server that is not the one named is given nothing
    while tls.is_handshaking() {
        tls.complete_io(&mut tcp).map_err(|x| e(&x))?;
    }
    Ok(Box::new(rustls::StreamOwned::new(tls, tcp)))
}

// what tells one message from another before it is read
type Same = (u64, String, String, String);

fn same(e: &Entry) -> Same {
    (e.received, e.from_address.clone(), e.subject.clone(), e.date.clone())
}

fn same_of(a: &About) -> Option<Same> {
    let h = message::headers(&a.head);
    Some((a.received?, h.from_address, h.subject, h.date))
}

struct Work<'a, 'b> {
    new: &'a mut New<'b>,
    at: &'a Mailbox,
    // the messages here, by what they are: those are not read again
    here: HashMap<Same, usize>,
    // done with, by folder: a connection made again goes on after them
    done: HashMap<usize, HashSet<u32>>,
    all: usize,
}

pub(crate) fn bring(new: &mut New, at: &Mailbox) -> Result<(), End> {
    let mut here = HashMap::new();
    for e in new.there()? {
        *here.entry(same(&e)).or_default() += 1;
    }
    let mut work = Work { new, at, here, done: HashMap::new(), all: 0 };
    let (mut tries, mut entered) = (0, false);
    loop {
        let before = work.count();
        let why = match work.once(&mut entered) {
            Ok(()) => return Ok(()),
            Err(Broke::End(end)) => return Err(end),
            Err(Broke::Cut(why)) => why,
        };
        work.new.look(work.percent())?;
        if !entered {
            return Err(End::Failed(format!("{} could not be reached: {why}", at.server)));
        }
        if work.count() > before {
            tries = 0;
        }
        let Some(wait) = AGAIN.get(tries) else {
            return Err(End::Failed(format!("The connection to {} was lost: {why}. Begin again to bring in the rest", at.server)));
        };
        tries += 1;
        let until = Instant::now() + *wait;
        while Instant::now() < until {
            work.new.look(work.percent())?;
            std::thread::sleep(LOOK.min(*wait));
        }
    }
}

enum Broke {
    Cut(String),
    End(End),
}

impl From<End> for Broke {
    fn from(e: End) -> Broke {
        Broke::End(e)
    }
}

impl From<String> for Broke {
    fn from(e: String) -> Broke {
        Broke::End(e.into())
    }
}

impl Work<'_, '_> {
    fn count(&self) -> usize {
        self.done.values().map(HashSet::len).sum()
    }

    fn percent(&self) -> u64 {
        (self.count() * 100 / self.all.max(1)) as u64
    }

    fn broke(&self, f: Failure) -> Broke {
        match f {
            Failure::Cut(why) => Broke::Cut(why),
            Failure::Refused(why) => Broke::End(End::Failed(format!("{} answered: {why}", self.at.server))),
        }
    }

    fn once(&mut self, entered: &mut bool) -> Result<(), Broke> {
        let line = (self.at.connect)(&self.at.server, self.new.stopped()).map_err(Broke::Cut)?;
        let mut s = Imap::enter(line, &self.at.address, &self.at.password).map_err(|f| match f {
            Failure::Refused(why) => Broke::End(End::Failed(refused(&self.at.server, &why))),
            cut => self.broke(cut),
        })?;
        *entered = true;
        self.new.entered()?;
        let folders = s.folders().map_err(|f| self.broke(f))?;
        let mut all = Vec::new();
        for f in &folders {
            match s.open(f) {
                Ok(uids) => all.push(uids),
                // (one that is not to be opened is no reason to leave the rest)
                Err(Failure::Refused(why)) => {
                    eprintln!("mail: a folder of the old mailbox does not open: {why}");
                    all.push(vec![]);
                }
                Err(cut) => return Err(self.broke(cut)),
            }
            self.new.look(self.percent())?;
        }
        self.all = all.iter().map(Vec::len).sum::<usize>().max(self.count());
        for (n, (f, uids)) in folders.iter().zip(&all).enumerate() {
            self.folder(&mut s, n, f, uids)?;
        }
        s.leave();
        Ok(())
    }

    // the newest first: what a person looks for soonest
    fn folder<S: Read + Write>(&mut self, s: &mut Imap<S>, n: usize, f: &Folder, uids: &[u32]) -> Result<(), Broke> {
        let left: Vec<u32> = uids.iter().rev().filter(|u| !self.done.get(&n).is_some_and(|d| d.contains(u))).copied().collect();
        if left.is_empty() {
            return Ok(());
        }
        s.open(f).map_err(|e| self.broke(e))?;
        // of those here, how many were met in this folder: two alike are two
        let mut met: HashMap<Same, usize> = HashMap::new();
        for some in left.chunks(ABOUT) {
            let mut about = s.about(f, some).map_err(|e| self.broke(e))?;
            about.sort_unstable_by_key(|a| std::cmp::Reverse(a.uid));
            let known: HashSet<u32> = about.iter().map(|a| a.uid).collect();
            let mut alike: HashMap<Same, usize> = HashMap::new();
            let kinds: Vec<Option<Same>> = about.iter().map(same_of).collect();
            for k in kinds.iter().flatten() {
                *alike.entry(k.clone()).or_default() += 1;
            }
            let mut want: Vec<(About, Option<Same>)> = vec![];
            for (a, kind) in about.into_iter().zip(kinds) {
                let here = kind.as_ref().is_some_and(|k| {
                    let has = self.here.get(k).copied().unwrap_or(0);
                    has >= met.get(k).copied().unwrap_or(0) + alike[k]
                });
                if mbox::place(&a.marks, None).left_out {
                    self.new.count.left_out += 1;
                } else if here {
                    self.new.count.had += 1;
                } else if a.size > LARGEST as u64 {
                    self.new.count.not_read += 1;
                } else {
                    want.push((a, kind));
                    continue;
                }
                self.done.entry(n).or_default().insert(a.uid);
            }
            for (k, many) in alike {
                *met.entry(k).or_default() += many;
            }
            // (gone from the server since it was counted)
            self.done.entry(n).or_default().extend(some.iter().filter(|u| !known.contains(u)));
            self.new.look(self.percent())?;
            let mut want = want.into_iter().peekable();
            while want.peek().is_some() {
                let (mut part, mut size) = (HashMap::new(), 0);
                while let Some((a, kind)) = want.next_if(|(a, _)| part.is_empty() || size + a.size <= AT_ONCE) {
                    size += a.size;
                    part.insert(a.uid, (a, kind));
                }
                self.part(s, n, part)?;
            }
        }
        Ok(())
    }

    fn part<S: Read + Write>(&mut self, s: &mut Imap<S>, n: usize, mut part: HashMap<u32, (About, Option<Same>)>) -> Result<(), Broke> {
        let mut uids: Vec<u32> = part.keys().copied().collect();
        uids.sort_unstable();
        let mut end = Ok(());
        let read = s.read(&uids, |uid, raw| {
            let Some((a, kind)) = part.remove(&uid).filter(|_| end.is_ok()) else { return };
            self.done.entry(n).or_default().insert(uid);
            let percent = self.percent();
            let before = self.new.taken();
            end = self.new.take(Old { raw, received: a.received, marks: a.marks }, None, &|| percent);
            if let (true, Some(k)) = (self.new.taken() > before, kind) {
                *self.here.entry(k).or_default() += 1;
            }
        });
        end?;
        read.map_err(|e| self.broke(e))?;
        // asked for and not given
        for uid in part.into_keys() {
            self.new.count.not_read += 1;
            self.done.entry(n).or_default().insert(uid);
        }
        Ok(())
    }
}

fn refused(server: &str, why: &str) -> String {
    let how = match server {
        "imap.gmail.com" => "Gmail takes an app password, made in your Google account under Security, and only with 2-Step Verification on",
        "outlook.office365.com" => "Outlook.com may let no app in by password any more",
        _ => "Many providers want an app password, made in your account there, and IMAP switched on",
    };
    format!("{server} did not take this address and password{}. {how}", if why.is_empty() { String::new() } else { format!(" ({why})") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mailbox_is_named_by_its_address_or_its_server() {
        let p = Zeroizing::new("abcd efgh ijkl mnop".to_string());
        let of = |a: &str, s: Option<&str>| mailbox(a, &p, s).map(|m| (m.server, m.address, m.password.to_string()));
        assert_eq!(of(" ann@gmail.com ", None).unwrap(), ("imap.gmail.com".into(), "ann@gmail.com".into(), "abcdefghijklmnop".into()));
        assert_eq!(of("ann", Some("Mail.Old.example:993")).unwrap(), ("mail.old.example".into(), "ann".into(), "abcd efgh ijkl mnop".into()));
        for bad in ["127.0.0.1", "localhost", "a b.c", "x.example:143", "https://x.example"] {
            assert!(of("ann@x.example", Some(bad)).is_err(), "{bad}");
        }
        assert!(of("ann", None).is_err() && mailbox("ann@x.example", &Zeroizing::new(" ".into()), None).is_err());
    }

    // the password goes to nobody but the server named
    #[test]
    #[allow(deprecated)]
    fn only_the_server_named_is_spoken_to() {
        let made = rcgen::generate_simple_self_signed(vec!["mail.old.example".to_string()]).unwrap();
        let (cert, key) = (made.cert.der().clone(), rustls::pki_types::PrivateKeyDer::try_from(made.signing_key.serialize_der()).unwrap());
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![cert.clone()], key).unwrap();
        let config = Arc::new(config);
        let mut trusts = rustls::RootCertStore::empty();
        trusts.add(cert).unwrap();
        let ask = |name: &str, roots: rustls::RootCertStore| {
            let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = door.local_addr().unwrap().port();
            let config = config.clone();
            let server = std::thread::spawn(move || {
                let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(config).unwrap(), door.accept().unwrap().0);
                let _ = tls.write_all(b"* OK hi\r\n");
                let mut got = [0; 8];
                tls.read(&mut got).unwrap_or(0)
            });
            let line = over_tls(reach("127.0.0.1", port).unwrap(), name, roots, Arc::new(|| false));
            let said = line.map(|mut l| {
                let mut hello = [0; 9];
                l.read_exact(&mut hello).unwrap();
                l.write_all(b"C1").unwrap();
                l.flush().unwrap();
                hello.to_vec()
            });
            (said, server.join().unwrap())
        };
        assert_eq!(ask("mail.old.example", trusts.clone()), (Ok(b"* OK hi\r\n".to_vec()), 2));
        let (other, got) = ask("mail.other.example", trusts);
        assert!(other.unwrap_err().contains("certificate") && got == 0);
        let (nobody, got) = ask("mail.old.example", rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() });
        assert!(nobody.is_err() && got == 0);
    }

    #[test]
    fn a_silent_server_is_left_when_the_person_stops() {
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let tcp = reach("127.0.0.1", door.local_addr().unwrap().port()).unwrap();
        let t = Instant::now();
        assert!(over_tls(tcp, "mail.old.example", rustls::RootCertStore::empty(), Arc::new(|| true)).is_err());
        assert!(t.elapsed() < Duration::from_secs(10));
    }
}
