// Old mail straight from another mailbox, on a whole device (server.rs): a
// server of the test's own, spoken to without encryption, that only answers
// what reads.
use super::*;
use crate::server::Mailbox;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct There {
    folder: &'static str,
    flags: &'static str,
    raw: String,
}

#[derive(Default)]
struct Box_ {
    // name and what the server says it is
    folders: Vec<(&'static str, &'static str)>,
    mail: Mutex<Vec<There>>,
    asked: Mutex<Vec<String>>,
    // messages read whole
    read: AtomicUsize,
    // hangs up after so many of them, once
    cut: AtomicUsize,
    slow: AtomicBool,
}

fn letter(n: u32) -> String {
    format!("From: Shop <news@shop.example>\r\nTo: ann@old.example\r\nSubject: old {n}\r\nDate: Mon, 30 Apr 2018 16:{:02}:{:02} +0000\r\n\r\nthe rusty kettle {n}\r\n", n / 60, n % 60)
}

fn serve(b: &Box_, tcp: TcpStream) -> Option<()> {
    let mut out = tcp.try_clone().ok()?;
    write!(out, "* OK hello\r\n").ok()?;
    let mut now = "";
    for line in BufReader::new(tcp).lines() {
        let line = line.ok()?;
        b.asked.lock().unwrap().push(line.clone());
        let (tag, ask) = line.split_once(' ')?;
        let mail = b.mail.lock().unwrap();
        let here = |now: &str| mail.iter().enumerate().filter(|(_, m)| m.folder == now).map(|(i, m)| (i + 1, m)).collect::<Vec<_>>();
        match ask {
            "LOGIN \"ann@old.example\" \"seven rusty-kettles\"" => {}
            _ if ask.starts_with("LOGIN") => {
                write!(out, "{tag} NO [AUTHENTICATIONFAILED] Wrong password\r\n").ok()?;
                continue;
            }
            "CAPABILITY" => write!(out, "* CAPABILITY IMAP4rev1\r\n").ok()?,
            _ if ask.starts_with("LIST") => b.folders.iter().try_for_each(|(name, is)| write!(out, "* LIST ({is}) \"/\" \"{name}\"\r\n")).ok()?,
            _ if ask.starts_with("EXAMINE") => now = b.folders.iter().find(|(n, _)| ask == format!("EXAMINE \"{n}\""))?.0,
            "UID SEARCH ALL" => write!(out, "* SEARCH{}\r\n", here(now).iter().map(|(i, _)| format!(" {i}")).collect::<String>()).ok()?,
            _ if ask.starts_with("UID FETCH") => {
                let whole = ask.ends_with("(UID BODY.PEEK[])");
                let wants = |i: usize| ask.split(' ').nth(2).unwrap().split(',').any(|r| {
                    let (a, z) = r.split_once(':').unwrap_or((r, r));
                    (a.parse().unwrap()..=z.parse().unwrap()).contains(&i)
                });
                for (i, m) in here(now).into_iter().filter(|(i, _)| wants(*i)) {
                    if !whole {
                        let head = format!("{}\r\n", m.raw.lines().take_while(|l| !l.is_empty()).filter(|l| !l.starts_with("To")).map(|l| format!("{l}\r\n")).collect::<String>());
                        write!(out, "* {i} FETCH (UID {i} FLAGS ({}) INTERNALDATE \"30-Apr-2018 16:00:{:02} +0000\" RFC822.SIZE {} BODY[HEADER.FIELDS (FROM SUBJECT DATE)] {{{}}}\r\n{head})\r\n", m.flags, i % 60, m.raw.len(), head.len()).ok()?;
                        continue;
                    }
                    if b.cut.load(Ordering::SeqCst) == b.read.load(Ordering::SeqCst) + 1 {
                        b.cut.store(0, Ordering::SeqCst);
                        write!(out, "* {i} FETCH (UID {i} BODY[] {{{}}}\r\nFrom", m.raw.len()).ok()?;
                        return None;
                    }
                    b.read.fetch_add(1, Ordering::SeqCst);
                    if b.slow.load(Ordering::SeqCst) {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    write!(out, "* {i} FETCH (UID {i} BODY[] {{{}}}\r\n{})\r\n", m.raw.len(), m.raw).ok()?;
                }
            }
            "LOGOUT" => write!(out, "* BYE\r\n").ok()?,
            _ => {
                write!(out, "{tag} BAD no such thing\r\n").ok()?;
                continue;
            }
        }
        write!(out, "{tag} OK done\r\n").ok()?;
    }
    Some(())
}

fn open(b: Arc<Box_>) -> u16 {
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = door.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for tcp in door.incoming() {
            let (b, tcp) = (b.clone(), tcp.unwrap());
            std::thread::spawn(move || serve(&b, tcp));
        }
    });
    port
}

fn begin(d: &Device, port: u16, password: &str) {
    let at = Mailbox {
        server: "imap.old.example".into(), address: "ann@old.example".into(), password: password.to_string().into(),
        connect: Box::new(move |_, _| TcpStream::connect(("127.0.0.1", port)).map(|t| Box::new(t) as Box<dyn crate::server::Line>).map_err(|e| e.to_string())),
    };
    crate::old::start_from(d, at).unwrap();
}

fn done(d: &Device) -> Value {
    for _ in 0..1200 {
        let s = d.mail(&Mail::OldState).unwrap();
        if s["running"] == false {
            return s;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    panic!("not done after 30 seconds");
}

fn at(d: &Device, f: MailFilter) -> Vec<String> {
    let mut all: Vec<String> = d.mail(&Mail::List { filter: f }).unwrap()["entries"].as_array().unwrap().iter().map(|e| e["subject"].as_str().unwrap().into()).collect();
    all.sort();
    all
}

#[test]
fn a_mailbox_elsewhere_comes_along_once_and_nothing_changes_there() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (d, _) = &w.member("ann");
    let one = |folder, flags, n| There { folder, flags, raw: letter(n) };
    let b = Arc::new(Box_ {
        folders: vec![("INBOX", ""), ("Verschickt", "\\Sent"), ("Muell", "\\Trash"), ("Trips/2018", ""), ("All", "\\All"), ("x", "\\Noselect")],
        mail: Mutex::new(vec![one("INBOX", "", 1), one("INBOX", "\\Seen \\Flagged", 2), one("Verschickt", "\\Seen", 3), one("Muell", "\\Seen", 4), one("Trips/2018", "\\Seen", 5), one("INBOX", "\\Seen \\Deleted", 6), one("All", "", 7)]),
        ..Box_::default()
    });
    let port = open(b.clone());
    begin(d, port, "wrong");
    let s = done(d);
    let e = s["error"].as_str().unwrap();
    assert!(e.contains("imap.old.example did not take this address and password (Wrong password)") && s["connecting"] == false, "{s}");
    begin(d, port, "seven rusty-kettles");
    let s = done(d);
    assert_eq!((s["error"].as_str(), s["new"].as_u64(), s["leftOut"].as_u64(), s["had"].as_u64(), s["notRead"].as_u64(), s["percent"].as_u64()), (None, Some(4), Some(2), Some(0), Some(0), Some(100)), "{s}");
    assert_eq!((at(d, MailFilter::default()), at(d, MailFilter { sent: true, ..MailFilter::default() })), (vec!["old 1".into(), "old 2".into()], vec!["old 3".to_string()]));
    assert_eq!(at(d, MailFilter { folder: Some("Trips/2018".into()), ..MailFilter::default() }), ["old 5"]);
    let l = list(d, MailFilter { text: Some("\"rusty kettle 1\"".into()), ..MailFilter::default() });
    assert_eq!((l["entries"][0]["read"].as_bool(), l["entries"][0]["label"].as_str(), l["entries"][0]["received"].as_u64()), (Some(false), Some("unverified"), Some(1_525_104_001)));
    // the Trash was not even read, and nothing was asked that changes a thing
    assert_eq!(b.read.load(Ordering::SeqCst), 4);
    let asked = b.asked.lock().unwrap().join("\n");
    assert!(!["SELECT", "STORE", "EXPUNGE", "COPY", "MOVE", "BODY["].iter().any(|bad| asked.contains(bad)), "{asked}");
    // again, with two alike in one second of which one was here, and one more
    b.mail.lock().unwrap().push(one("INBOX", "", 8));
    b.mail.lock().unwrap().push(There { folder: "INBOX", flags: "", raw: letter(8).replace("kettle", "teapot") });
    begin(d, port, "seven rusty-kettles");
    let s = done(d);
    assert_eq!((s["new"].as_u64(), s["had"].as_u64(), b.read.load(Ordering::SeqCst)), (Some(2), Some(4), 6), "{s}");
    // the password is nowhere on the device
    let mut dirs = vec![tmp.path().to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for f in std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()) {
            if f.is_dir() {
                dirs.push(f);
            } else if f.is_file() {
                // (one the app has just put another in the place of is gone)
                let bytes = commonty_storage::kept::read(&f).unwrap().unwrap_or_default();
                assert!(!bytes.windows(19).any(|w| w == b"seven rusty-kettles"), "{}", f.display());
            }
        }
    }
}

// the connection goes half way, and the person stops half way: what came is
// kept, and nothing is read or listed twice
#[test]
fn a_lost_connection_goes_on_and_a_stopped_one_goes_on_when_begun_again() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (d, _) = &w.member("ann");
    let b = Arc::new(Box_ { folders: vec![("INBOX", "")], mail: Mutex::new((0..900).map(|n| There { folder: "INBOX", flags: "\\Seen", raw: letter(n) }).collect()), ..Box_::default() });
    b.cut.store(300, Ordering::SeqCst);
    let port = open(b.clone());
    begin(d, port, "seven rusty-kettles");
    let s = done(d);
    assert_eq!((s["error"].as_str(), s["new"].as_u64(), s["had"].as_u64(), b.read.load(Ordering::SeqCst)), (None, Some(900), Some(0), 900), "{s}");
    let (d, _) = &w.member("bob");
    b.slow.store(true, Ordering::SeqCst);
    begin(d, port, "seven rusty-kettles");
    while d.mail(&Mail::OldState).unwrap()["percent"].as_u64() < Some(30) {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    d.mail(&Mail::StopOld).unwrap();
    let s = done(d);
    let first = s["new"].as_u64().unwrap();
    assert!(s["stopped"] == true && (200..900).contains(&first), "{s}");
    b.slow.store(false, Ordering::SeqCst);
    begin(d, port, "seven rusty-kettles");
    let s = done(d);
    assert_eq!((s["new"].as_u64(), s["had"].as_u64()), (Some(900 - first), Some(first)), "{s}");
    assert_eq!(at(d, MailFilter { limit: Some(1000), ..MailFilter::default() }).len(), 900);
}
