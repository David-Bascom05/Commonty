//! Old mail out of another mailbox, by IMAP (RFC 3501): what is asked to bring
//! it along and no more (docs/design/email.md, Old mail). Everything is only
//! read: a folder is opened with EXAMINE and a message read with BODY.PEEK, so
//! nothing changes there, not even what is unread. The connection is given,
//! encrypted already; what the server says is held to sizes, for it may be any.
use crate::mbox::{self, Marks, LARGEST};
use base64::engine::general_purpose::STANDARD_NO_PAD;
use base64::Engine;
use std::io::{BufRead, BufReader, Read, Write};
use zeroize::Zeroizing;

/// a line, the numbers of every message in a folder among them
const LINE: u64 = 32 << 20;

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    /// the connection went
    Cut(String),
    /// the server's own words
    Refused(String),
}

impl From<std::io::Error> for Failure {
    fn from(e: std::io::Error) -> Failure {
        Failure::Cut(e.to_string())
    }
}

fn odd() -> Failure {
    Failure::Refused("an answer that is not IMAP's".into())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    // as the server writes it
    wire: Vec<u8>,
    /// the labels its mail has by lying in it, as `mbox::place` knows them;
    /// None: each message says its own (Gmail)
    pub labels: Option<Vec<String>>,
}

/// What a message is, before it is read
#[derive(Debug, PartialEq, Eq)]
pub struct About {
    pub uid: u32,
    pub size: u64,
    pub received: Option<u64>,
    pub marks: Marks,
    /// its From, Subject and Date lines
    pub head: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
enum Tok {
    Open,
    Close,
    Word(Vec<u8>),
}

enum Arg<'a> {
    Plain(&'a str),
    // quoted, or as a literal when it cannot be
    Text(&'a [u8]),
}

pub struct Imap<S> {
    line: BufReader<S>,
    asked: u32,
    can: Vec<String>,
}

impl<S: Read + Write> Imap<S> {
    /// The server's greeting taken, the person's name and password given
    pub fn enter(stream: S, user: &str, password: &str) -> Result<Self, Failure> {
        let mut s = Imap { line: BufReader::with_capacity(1 << 16, stream), asked: 0, can: vec![] };
        let hello = s.answer()?;
        match word(&hello, 1).as_str() {
            "OK" => {}
            _ => return Err(Failure::Refused(said(&hello, 2))),
        }
        s.ask(&[Arg::Plain("LOGIN"), Arg::Text(user.as_bytes()), Arg::Text(password.as_bytes())], |_| Ok(()))?;
        let mut can = vec![];
        s.ask(&[Arg::Plain("CAPABILITY")], |a| {
            if word(&a, 1) == "CAPABILITY" {
                can = (2..a.len()).map(|i| word(&a, i)).collect();
            }
            Ok(())
        })?;
        s.can = can;
        Ok(s)
    }

    fn can(&self, what: &str) -> bool {
        self.can.iter().any(|c| c == what)
    }

    /// The folders whose mail is brought. Gmail has every message once in one
    /// of them, with its labels
    pub fn folders(&mut self) -> Result<Vec<Folder>, Failure> {
        let kinds = self.can("LIST-EXTENDED") && self.can("SPECIAL-USE");
        let mut all: Vec<(Vec<String>, Vec<u8>, String)> = vec![];
        let mut ask = vec![Arg::Plain("LIST"), Arg::Text(b""), Arg::Plain("*")];
        ask.extend(kinds.then_some(Arg::Plain("RETURN (SPECIAL-USE)")));
        self.ask(&ask, |a| {
            if word(&a, 1) != "LIST" {
                return Ok(());
            }
            let end = a.iter().position(|t| *t == Tok::Close).ok_or_else(odd)?;
            let is: Vec<String> = (3..end).map(|i| word(&a, i).to_lowercase()).collect();
            let (Some(Tok::Word(between)), Some(Tok::Word(wire))) = (a.get(end + 1), a.get(end + 2)) else { return Err(odd()) };
            let named = named(wire, between);
            all.push((is, wire.clone(), named));
            Ok(())
        })?;
        let is = |f: &(Vec<String>, Vec<u8>, String), what: &str| f.0.iter().any(|k| k == what);
        if self.can("X-GM-EXT-1") {
            if let Some(f) = all.iter().find(|f| is(f, "\\all")) {
                return Ok(vec![Folder { wire: f.1.clone(), labels: None }]);
            }
        }
        // (one that shows what lies in others would bring it twice)
        Ok(all.iter().filter(|f| !["\\noselect", "\\nonexistent", "\\all", "\\flagged"].iter().any(|k| is(f, k))).map(|f| {
            let label = if is(f, "\\sent") {
                Some("Sent".to_string())
            } else if ["\\trash", "\\junk", "\\drafts"].iter().any(|k| is(f, k)) {
                Some("Trash".into())
            } else if is(f, "\\archive") {
                None
            } else {
                Some(f.2.clone())
            };
            Folder { wire: f.1.clone(), labels: Some(label.into_iter().collect()) }
        }).collect())
    }

    /// Opened to be read only: its messages, the newest last
    pub fn open(&mut self, f: &Folder) -> Result<Vec<u32>, Failure> {
        self.ask(&[Arg::Plain("EXAMINE"), Arg::Text(&f.wire)], |_| Ok(()))?;
        let mut all = vec![];
        self.ask(&[Arg::Plain("UID SEARCH ALL")], |a| {
            if word(&a, 1) == "SEARCH" {
                all.extend((2..a.len()).filter_map(|i| word(&a, i).parse::<u32>().ok()));
            }
            Ok(())
        })?;
        all.sort_unstable();
        all.dedup();
        Ok(all)
    }

    /// What these of the open folder are
    pub fn about(&mut self, f: &Folder, uids: &[u32]) -> Result<Vec<About>, Failure> {
        let labels = if f.labels.is_none() { "X-GM-LABELS " } else { "" };
        let ask = format!("UID FETCH {} (UID FLAGS INTERNALDATE RFC822.SIZE {labels}BODY.PEEK[HEADER.FIELDS (FROM SUBJECT DATE)])", set(uids));
        let mut out = vec![];
        self.ask(&[Arg::Plain(&ask)], |a| {
            let Some(has) = fetched(&a) else { return Ok(()) };
            let one = |name: &str| has.iter().find(|(n, _)| n.starts_with(name)).map(|(_, v)| v.as_slice()).unwrap_or_default();
            let first = |name: &str| one(name).first().map(|v| String::from_utf8_lossy(v).into_owned()).unwrap_or_default();
            let Ok(uid) = first("UID").parse::<u32>() else { return Ok(()) };
            // (told of a change to a message: no answer to this)
            if !uids.contains(&uid) || !has.iter().any(|(n, _)| n == "RFC822.SIZE") {
                return Ok(());
            }
            let flags: Vec<String> = one("FLAGS").iter().map(|v| String::from_utf8_lossy(v).to_lowercase()).collect();
            let flag = |f: &str| flags.iter().any(|x| x == f);
            let mut labels = f.labels.clone().unwrap_or_else(|| one("X-GM-LABELS").iter().map(|v| gmails(v)).collect());
            labels.extend(flag("\\flagged").then(|| mbox::STAR.to_string()));
            labels.extend(flag("\\draft").then(|| "Drafts".to_string()));
            out.push(About {
                uid,
                size: first("RFC822.SIZE").parse().unwrap_or(0),
                received: came(&first("INTERNALDATE")),
                marks: Marks { labels: Some(labels), unread: !flag("\\seen"), deleted: flag("\\deleted") },
                head: one("BODY[").first().cloned().unwrap_or_default(),
            });
            Ok(())
        })?;
        Ok(out)
    }

    /// Their bytes, one by one; none for one that is larger than it said
    pub fn read(&mut self, uids: &[u32], mut each: impl FnMut(u32, Option<Vec<u8>>)) -> Result<(), Failure> {
        self.ask(&[Arg::Plain(&format!("UID FETCH {} (UID BODY.PEEK[])", set(uids)))], |a| {
            let Some(mut has) = fetched(&a) else { return Ok(()) };
            let uid = has.iter().find(|(n, _)| n == "UID").and_then(|(_, v)| std::str::from_utf8(v.first()?).ok()?.parse().ok());
            let body = has.iter_mut().find(|(n, _)| n == "BODY[]").and_then(|(_, v)| v.first_mut());
            if let (Some(uid), Some(body)) = (uid, body) {
                let mut raw = std::mem::take(body);
                mbox::own_lines(&mut raw);
                each(uid, (!raw.is_empty()).then_some(raw));
            }
            Ok(())
        })
    }

    pub fn leave(mut self) {
        let _ = self.ask(&[Arg::Plain("LOGOUT")], |_| Ok(()));
    }

    // one command, and every answer to it
    fn ask(&mut self, args: &[Arg], mut each: impl FnMut(Vec<Tok>) -> Result<(), Failure>) -> Result<(), Failure> {
        self.asked += 1;
        let tag = format!("C{}", self.asked);
        let mut out = Zeroizing::new(Vec::with_capacity(4096));
        out.extend_from_slice(tag.as_bytes());
        for a in args {
            out.push(b' ');
            match a {
                Arg::Plain(p) => out.extend_from_slice(p.as_bytes()),
                Arg::Text(t) if t.len() < 1000 && t.iter().all(|b| (b' '..=b'~').contains(b)) => {
                    out.push(b'"');
                    for b in *t {
                        out.extend((matches!(b, b'"' | b'\\')).then_some(b'\\'));
                        out.push(*b);
                    }
                    out.push(b'"');
                }
                Arg::Text(t) => {
                    out.extend_from_slice(format!("{{{}}}\r\n", t.len()).as_bytes());
                    self.say(&out)?;
                    out.clear();
                    loop {
                        let a = self.answer()?;
                        match word(&a, 0).as_str() {
                            "+" => break,
                            "*" => each(a)?,
                            _ => return Err(Failure::Refused(said(&a, 2))),
                        }
                    }
                    out.extend_from_slice(t);
                }
            }
        }
        out.extend_from_slice(b"\r\n");
        self.say(&out)?;
        let mut bye = None;
        loop {
            let a = match self.answer() {
                // it said why before it hung up
                Err(Failure::Cut(why)) => return Err(Failure::Cut(bye.unwrap_or(why))),
                other => other?,
            };
            if word(&a, 0) == tag {
                return match word(&a, 1).as_str() {
                    "OK" => Ok(()),
                    "NO" | "BAD" => Err(Failure::Refused(said(&a, 2))),
                    _ => Err(odd()),
                };
            }
            if word(&a, 0) != "*" {
                return Err(odd());
            }
            if word(&a, 1) == "BYE" {
                bye = Some(said(&a, 2));
            }
            each(a)?;
        }
    }

    fn say(&mut self, bytes: &[u8]) -> Result<(), Failure> {
        let s = self.line.get_mut();
        s.write_all(bytes)?;
        Ok(s.flush()?)
    }

    // a line, without its end
    fn line(&mut self) -> Result<Vec<u8>, Failure> {
        let mut l = Vec::new();
        (&mut self.line).take(LINE).read_until(b'\n', &mut l)?;
        if l.pop() != Some(b'\n') {
            return Err(if l.len() as u64 + 1 >= LINE { odd() } else { Failure::Cut("the connection was closed".into()) });
        }
        if l.last() == Some(&b'\r') {
            l.pop();
        }
        Ok(l)
    }

    // an answer whole, what stands in it at its length included
    fn answer(&mut self) -> Result<Vec<Tok>, Failure> {
        let l = self.line()?;
        // words for a person: the rest is no more than that
        let mut words = l.splitn(3, |b| *b == b' ');
        let (first, second) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
        if first == b"+" || [&b"OK"[..], b"NO", b"BAD", b"BYE", b"PREAUTH"].iter().any(|w| second.eq_ignore_ascii_case(w)) {
            return Ok(vec![Tok::Word(first.into()), Tok::Word(second.into()), Tok::Word(words.next().unwrap_or_default().into())]);
        }
        let mut all = vec![];
        let mut l = l;
        while let Some((until, long)) = literal(&l) {
            toks(&l[..until], &mut all)?;
            let mut bytes = Vec::new();
            if long <= LARGEST as u64 {
                (&mut self.line).take(long).read_to_end(&mut bytes)?;
                if (bytes.len() as u64) < long {
                    return Err(Failure::Cut("the connection was closed".into()));
                }
            } else if std::io::copy(&mut (&mut self.line).take(long), &mut std::io::sink())? < long {
                return Err(Failure::Cut("the connection was closed".into()));
            }
            all.push(Tok::Word(bytes));
            l = self.line()?;
        }
        toks(&l, &mut all)?;
        Ok(all)
    }
}

// a line that ends with `{12}`: where that begins, and the 12
fn literal(l: &[u8]) -> Option<(usize, u64)> {
    let at = l.strip_suffix(b"}")?.iter().rposition(|b| *b == b'{')?;
    let n = std::str::from_utf8(&l[at + 1..l.len() - 1]).ok()?;
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then(|| n.parse().ok()).flatten().map(|n| (at, n))
}

fn toks(l: &[u8], all: &mut Vec<Tok>) -> Result<(), Failure> {
    let mut at = 0;
    while let Some(b) = l.get(at) {
        at += 1;
        match b {
            b' ' => {}
            b'(' => all.push(Tok::Open),
            b')' => all.push(Tok::Close),
            b'"' => {
                let mut text = vec![];
                loop {
                    match l.get(at) {
                        Some(b'"') => break,
                        Some(b'\\') => {
                            text.push(*l.get(at + 1).ok_or_else(odd)?);
                            at += 1;
                        }
                        Some(b) => text.push(*b),
                        None => return Err(odd()),
                    }
                    at += 1;
                }
                at += 1;
                all.push(Tok::Word(text));
            }
            _ => {
                // (`BODY[HEADER.FIELDS (FROM)]` is one)
                let (from, mut within) = (at - 1, *b == b'[');
                while let Some(b) = l.get(at) {
                    match b {
                        b'[' => within = true,
                        b']' => within = false,
                        b' ' | b'(' | b')' if !within => break,
                        _ => {}
                    }
                    at += 1;
                }
                all.push(Tok::Word(l[from..at].into()));
            }
        }
    }
    Ok(())
}

fn word(a: &[Tok], at: usize) -> String {
    match a.get(at) {
        Some(Tok::Word(w)) => String::from_utf8_lossy(w).to_ascii_uppercase(),
        _ => String::new(),
    }
}

// what the server says to people, on one line and not for long
fn said(a: &[Tok], at: usize) -> String {
    let Some(Tok::Word(w)) = a.get(at) else { return String::new() };
    let text = String::from_utf8_lossy(w);
    // (`[ALERT] ` is for programs)
    let text = text.strip_prefix('[').and_then(|t| t.split_once(']')).map_or(&*text, |(_, t)| t);
    text.chars().filter(|c| !c.is_control()).take(200).collect::<String>().trim().to_string()
}

// `* 12 FETCH (NAME value NAME (several))`
fn fetched(a: &[Tok]) -> Option<Vec<(String, Vec<Vec<u8>>)>> {
    if word(a, 2) != "FETCH" || a.get(3) != Some(&Tok::Open) {
        return None;
    }
    let (mut out, mut at) = (vec![], 4);
    while let Some(Tok::Word(name)) = a.get(at) {
        let name = String::from_utf8_lossy(name).to_ascii_uppercase();
        let (mut values, mut deep) = (vec![], 0u32);
        at += 1;
        loop {
            match a.get(at)? {
                Tok::Open => deep += 1,
                Tok::Close => deep = deep.checked_sub(1)?,
                Tok::Word(w) => values.push(w.clone()),
            }
            at += 1;
            if deep == 0 {
                break;
            }
        }
        out.push((name, values));
    }
    Some(out)
}

// `1:4,7`
fn set(uids: &[u32]) -> String {
    let mut sorted = uids.to_vec();
    sorted.sort_unstable();
    let mut runs: Vec<(u32, u32)> = vec![];
    for u in sorted {
        match runs.last_mut() {
            Some(r) if u - r.1 <= 1 => r.1 = u,
            _ => runs.push((u, u)),
        }
    }
    runs.iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{a}:{b}") }).collect::<Vec<_>>().join(",")
}

// `17-Jul-1996 02:44:25 -0700`
fn came(at: &str) -> Option<u64> {
    let (day, rest) = at.trim().split_once(' ')?;
    let (time, zone) = rest.split_once(' ')?;
    let mut day = day.split('-');
    let (d, m, y) = (day.next()?, day.next()?, day.next()?);
    mbox::came(&format!("From {m} {d} {time} {y} {zone}"))
}

// a folder by its names from the top, `/` between
fn named(wire: &[u8], between: &[u8]) -> String {
    let name = letters(wire);
    let between = match between {
        // (NIL: folders have none in them)
        [b] if b.is_ascii() => Some(char::from(*b)),
        _ => None,
    };
    let mut parts: Vec<String> = match between {
        Some(b) => name.split(b).map(|p| p.replace('/', "-")).collect(),
        None => vec![name.replace('/', "-")],
    };
    // some servers have every folder in the inbox
    if parts.len() > 1 && parts[0].eq_ignore_ascii_case("inbox") {
        parts.remove(0);
    }
    parts.join("/")
}

// names are written in seven bits: `Entw&APw-rfe`
fn letters(wire: &[u8]) -> String {
    let text = String::from_utf8_lossy(wire).into_owned();
    let (mut out, mut rest) = (String::new(), text.as_str());
    while let Some((before, after)) = rest.split_once('&') {
        out.push_str(before);
        let Some((code, then)) = after.split_once('-') else { return text };
        if code.is_empty() {
            out.push('&');
        } else {
            let Ok(bytes) = STANDARD_NO_PAD.decode(code.replace(',', "/")) else { return text };
            let units: Vec<u16> = bytes.as_chunks().0.iter().map(|b| u16::from_be_bytes(*b)).collect();
            out.push_str(&String::from_utf16_lossy(&units));
        }
        rest = then;
    }
    out + rest
}

// Gmail's own begin with a `\`
fn gmails(label: &[u8]) -> String {
    let l = letters(label);
    match l.strip_prefix('\\') {
        Some("Draft") => "Drafts".into(),
        Some(own) => own.into(),
        None => l,
    }
}

/// The server a person's mail is at, where the address says it; else the name
/// most give it
pub fn server_of(address: &str) -> Option<String> {
    let domain = address.trim().rsplit_once('@')?.1.to_lowercase();
    if domain.is_empty() {
        return None;
    }
    Some(match domain.as_str() {
        "gmail.com" | "googlemail.com" => "imap.gmail.com".into(),
        "icloud.com" | "me.com" | "mac.com" => "imap.mail.me.com".into(),
        "outlook.com" | "hotmail.com" | "live.com" | "msn.com" => "outlook.office365.com".into(),
        "aol.com" => "imap.aol.com".into(),
        "fastmail.fm" => "imap.fastmail.com".into(),
        d if d.starts_with("yahoo.") || d == "ymail.com" => "imap.mail.yahoo.com".into(),
        d => format!("imap.{d}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Cursor};

    // what it answers is written beforehand; what it was asked is kept
    struct Told(Cursor<Vec<u8>>, Vec<u8>);
    impl Read for Told {
        fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
            self.0.read(to)
        }
    }
    impl Write for Told {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.1.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn told(more: &str) -> Imap<Told> {
        Imap { line: BufReader::new(Told(Cursor::new(more.as_bytes().to_vec()), vec![])), asked: 0, can: vec![] }
    }
    fn asked(s: &Imap<Told>) -> String {
        String::from_utf8(s.line.get_ref().1.clone()).unwrap()
    }

    #[test]
    fn a_name_and_password_of_any_letters_are_given_and_a_refusal_said() {
        let enter = |answers: &str, user: &str, password: &str| Imap::enter(Told(Cursor::new(answers.as_bytes().to_vec()), vec![]), user, password);
        let s = enter("* OK hi\r\nC1 OK in\r\n* CAPABILITY IMAP4rev1 X-GM-EXT-1\r\nC2 OK\r\n", "ann@old.example", "a \"b\\").ok().unwrap();
        assert!(asked(&s).starts_with("C1 LOGIN \"ann@old.example\" \"a \\\"b\\\\\"\r\nC2 CAPABILITY\r\n") && s.can("X-GM-EXT-1"));
        let s = enter("* OK hi\r\n+ go on\r\nC1 OK in\r\nC2 OK\r\n", "ann", "grün\r\nC9 X").ok().unwrap();
        assert!(asked(&s).starts_with("C1 LOGIN \"ann\" {11}\r\ngrün\r\nC9 X\r\n"), "{}", asked(&s));
        let no = |answers: &str| enter(answers, "a", "b").err().unwrap();
        assert_eq!(no("* OK hi\r\nC1 NO [AUTHENTICATIONFAILED] Invalid credentials\r\n"), Failure::Refused("Invalid credentials".into()));
        assert_eq!(no("* BYE too busy\r\n"), Failure::Refused("too busy".into()));
        assert_eq!(no("* OK hi\r\n* BYE for today\r\n"), Failure::Cut("for today".into()));
        assert!(matches!(no(""), Failure::Cut(_)) && matches!(no("HTTP/1.1 400 Bad Request\r\n"), Failure::Refused(_)));
    }

    #[test]
    fn folders_are_known_by_what_the_server_says_they_are_else_by_name() {
        let list = "* LIST (\\HasNoChildren) \".\" INBOX\r\n* LIST (\\Sent) \".\" \"INBOX.Versendet\"\r\n* LIST (\\Junk) \".\" INBOX.Bad\r\n* LIST (\\Noselect) \".\" INBOX.x\r\n\
            * LIST () \".\" \"INBOX.Work.A/B\"\r\n* LIST () \".\" {16}\r\nINBOX.K&APw-che\"\r\n* LIST (\\All) \".\" All\r\n* LIST (\\Archive) \".\" Old\r\nC1 OK\r\n";
        let f = told(list).folders().unwrap();
        let labels: Vec<_> = f.iter().map(|f| f.labels.clone().unwrap()).collect();
        assert_eq!(labels, [vec!["INBOX"], vec!["Sent"], vec!["Trash"], vec!["Work/A-B"], vec!["Küche\""], vec![]]);
        let mut gmail = told("* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n* LIST (\\All \\HasNoChildren) \"/\" \"[Gmail]/Alle Nachrichten\"\r\nC1 OK\r\n* 3 EXISTS\r\nC2 OK\r\n* SEARCH 9 4 5\r\nC3 OK\r\n");
        gmail.can = vec!["X-GM-EXT-1".into()];
        let f = gmail.folders().unwrap();
        assert_eq!((f.len(), &f[0].labels), (1, &None));
        assert_eq!(gmail.open(&f[0]).unwrap(), [4, 5, 9]);
        assert!(asked(&gmail).ends_with("C2 EXAMINE \"[Gmail]/Alle Nachrichten\"\r\nC3 UID SEARCH ALL\r\n"));
        assert_eq!((letters(b"a &- b"), letters(b"&bad"), letters(b"&2D3eAA-")), ("a & b".into(), "&bad".into(), "😀".into()));
    }

    #[test]
    fn a_message_is_known_before_it_is_read_and_read_as_it_is() {
        let mut s = told("* 1 FETCH (X-GM-LABELS (\"\\\\Inbox\" \\Sent \"K&APw-che\" Work/A) UID 7 RFC822.SIZE 40 INTERNALDATE \"17-Jul-1996 02:44:25 -0700\" FLAGS (\\Flagged) BODY[HEADER.FIELDS (FROM SUBJECT DATE)] {16}\r\nSubject: (a)\r\n\r\n)\r\n\
            * 5 FETCH (FLAGS (\\Seen))\r\n* 2 FETCH (UID 8 RFC822.SIZE 1 FLAGS (\\Seen \\Draft) INTERNALDATE \" 1-Jan-2020 00:00:00 +0000\" BODY[HEADER.FIELDS (FROM SUBJECT DATE)] \"\")\r\nC1 OK\r\n\
            * 1 FETCH (UID 7 BODY[] {33}\r\nStatus: O\r\nSubject: (a)\r\n\r\n)\r\nC\r\n)\r\n* 2 FETCH (UID 8 BODY[] NIL)\r\nC2 OK\r\n");
        let f = Folder { wire: b"x".to_vec(), labels: None };
        let a = s.about(&f, &[7, 8]).unwrap();
        assert_eq!((a.len(), a[0].uid, a[0].size, a[0].received, a[0].marks.unread, a[0].head.as_slice()), (2, 7, 40, Some(837_596_665), true, &b"Subject: (a)\r\n\r\n"[..]));
        assert_eq!(a[0].marks.labels.as_ref().unwrap(), &["Inbox", "Sent", "Küche", "Work/A", mbox::STAR]);
        assert_eq!((a[1].marks.unread, a[1].received, a[1].marks.labels.as_ref().unwrap()), (false, Some(1_577_836_800), &vec!["Drafts".to_string()]));
        let mut got = vec![];
        s.read(&[8, 7], |uid, raw| got.push((uid, raw))).unwrap();
        assert_eq!(got[0], (7, Some(b"Subject: (a)\r\n\r\n)\r\nC\r\n"[..].to_vec())));
        assert!(asked(&s).contains("C2 UID FETCH 7:8 (UID BODY.PEEK[])\r\n") && !asked(&s).contains("BODY["));
        assert_eq!(set(&[9, 1, 2, 3, 7]), "1:3,7,9");
    }

    // any server at all: it ends, and nothing breaks
    #[test]
    fn whatever_a_server_says_is_read_or_refused() {
        for bad in ["* LIST", "* LIST (", "* LIST (\\x) \"", "* LIST () \"/\" \"a\\", "* 1 FETCH (UID", "* 1 FETCH (UID 1 BODY[] {5}\r\nab", "* 1 FETCH (((((((", "* 1 FETCH (UID 1 FLAGS ))))", "* LIST () \"/\" {99999999999999999999}", "* LIST () \"/\" {99999999999}\r\nab", "X OK", "+ x", ""] {
            for ask in [|s: &mut Imap<Told>| s.folders().map(|_| ()), |s: &mut Imap<Told>| s.read(&[1], |_, _| ()), |s: &mut Imap<Told>| s.about(&Folder { wire: vec![], labels: None }, &[1]).map(|_| ())] {
                assert!(ask(&mut told(&format!("{bad}\r\n"))).is_err(), "{bad}");
            }
        }
        // deep, and long
        assert!(told(&format!("* 1 FETCH (UID {}\r\nC1 OK\r\n", "(".repeat(1 << 20))).read(&[1], |_, _| ()).is_ok());
    }

    #[test]
    fn the_server_is_found_from_the_address() {
        let of = |a: &str| server_of(a).unwrap_or_default();
        assert_eq!((of("ann@GoogleMail.com"), of("a@yahoo.de"), of("a@b.example"), of("ann")), ("imap.gmail.com".into(), "imap.mail.yahoo.com".into(), "imap.b.example".into(), String::new()));
    }
}
