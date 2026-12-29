//! Old mail out of an mbox file: message by message, never the whole file in
//! memory, and what the file says of each beside its bytes (docs/design/email.md,
//! Old mail). Google Takeout writes Gmail's labels into each message,
//! Thunderbird its marks; those lines are read and left out, so that the same
//! message out of another file has the same bytes.
use crate::message::decode_header;
use mail_parser::DateTime;
use std::io::{self, BufRead, Read};

/// A message larger than this is passed over
pub const LARGEST: usize = 100 << 20;

#[derive(Debug, PartialEq, Eq)]
pub struct Old {
    /// None: larger than `LARGEST`
    pub raw: Option<Vec<u8>>,
    /// when it came, in seconds, as the file says
    pub received: Option<u64>,
    pub marks: Marks,
}

/// What the file says of a message
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Marks {
    /// Gmail's labels, when the file has any
    pub labels: Option<Vec<String>>,
    pub unread: bool,
    /// deleted, and only still in the file
    pub deleted: bool,
}

/// The messages of an mbox file, in its order
pub struct Mbox<R> {
    from: R,
    // the line that begins the next message, once it was read
    next: Option<Vec<u8>>,
    begun: bool,
    read: u64,
    // the last line had no end
    cut: bool,
}

impl<R: BufRead> Mbox<R> {
    pub fn new(from: R) -> Self {
        Mbox { from, next: None, begun: false, read: 0, cut: false }
    }

    /// Where the next message begins, in bytes from where this did
    pub fn at(&self) -> u64 {
        self.read - self.next.as_ref().map_or(0, |l| l.len() as u64)
    }

    /// The file ended within a line
    pub fn cut(&self) -> bool {
        self.cut && self.next.is_none()
    }

    fn line(&mut self) -> io::Result<Option<Vec<u8>>> {
        let line = line(&mut self.from)?;
        if let Some(l) = &line {
            self.read += l.len() as u64;
            self.cut = !l.ends_with(b"\n");
        }
        Ok(line)
    }

    // the message up to the next one's first line
    fn body(&mut self) -> io::Result<Option<Vec<u8>>> {
        let (mut raw, mut size, mut blank) = (Vec::new(), 0usize, 0usize);
        let mut fresh = true;
        while let Some(line) = self.line()? {
            if (blank > 0 || size == 0) && fresh && begins(&line) {
                self.next = Some(line);
                break;
            }
            let at = if fresh { quoted(&line) } else { &line };
            size += at.len();
            blank = if fresh && (line == b"\n" || line == b"\r\n") { line.len() } else { 0 };
            fresh = line.ends_with(b"\n");
            if size <= LARGEST {
                raw.extend_from_slice(at);
            } else {
                raw = Vec::new();
            }
        }
        // the empty line before the next message is the file's, not its own
        raw.truncate(raw.len().saturating_sub(blank));
        Ok((size <= LARGEST).then_some(raw))
    }
}

/// Whether a file that starts like this is an mbox file
pub fn is_mbox(start: &[u8]) -> bool {
    begins(start.trim_ascii_start().split_inclusive(|b| *b == b'\n').next().unwrap_or_default())
}

// a line, or a piece of one without an end
fn line(from: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    from.take(1 << 20).read_until(b'\n', &mut line)?;
    Ok((!line.is_empty()).then_some(line))
}

// `From someone Mon Apr 30 16:24:43 2018`: a sentence that begins with "From"
// has no such date
fn begins(line: &[u8]) -> bool {
    line.starts_with(b"From ") && line.len() < 1000 && came(&String::from_utf8_lossy(line)).is_some()
}

// ">From " in a message was "From "
fn quoted(line: &[u8]) -> &[u8] {
    let marks = line.iter().take_while(|b| **b == b'>').count();
    if marks > 0 && line[marks..].starts_with(b"From ") { &line[1..] } else { line }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

// the date in a message's first line: `Apr 30 16:24:43 2018`, with the zone
// before or after the year or not at all (then UTC)
pub(crate) fn came(line: &str) -> Option<u64> {
    let words: Vec<&str> = line.split_ascii_whitespace().skip(1).collect();
    let at = (0..words.len()).rev().find(|i| MONTHS.contains(&words[*i]))?;
    let month = MONTHS.iter().position(|m| *m == words[at])? as u8 + 1;
    let day = words.get(at + 1)?.parse().ok().filter(|d| (1..=31).contains(d))?;
    let mut time = words.get(at + 2)?.split(':').map(|n| n.parse::<u8>().ok());
    let (hour, minute, second) = (time.next()??, time.next()??, time.next().unwrap_or(Some(0))?);
    let rest = words.get(at + 3..)?;
    let year = rest.iter().find(|w| w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()?;
    let zone = rest.iter().find(|w| w.len() == 5 && w.starts_with(['+', '-']) && w[1..].bytes().all(|b| b.is_ascii_digit()));
    let part = |r: std::ops::Range<usize>| zone.and_then(|z| z[r].parse().ok()).unwrap_or(0);
    let date = DateTime { year, month, day, hour, minute, second, tz_before_gmt: zone.is_some_and(|z| z.starts_with('-')), tz_hour: part(1..3), tz_minute: part(3..5) };
    (date.is_valid() && year >= 1970).then(|| date.to_timestamp().max(0) as u64)
}

impl<R: BufRead> Iterator for Mbox<R> {
    type Item = io::Result<Old>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut read = || -> io::Result<Option<Old>> {
            // empty lines before the first
            while !self.begun {
                match self.line()? {
                    Some(l) if l.trim_ascii().is_empty() => {}
                    Some(l) if begins(&l) => (self.next, self.begun) = (Some(l), true),
                    _ => return Ok(None),
                }
            }
            let Some(first) = self.next.take() else { return Ok(None) };
            let received = came(&String::from_utf8_lossy(&first));
            let mut raw = self.body()?;
            let marks = raw.as_mut().map(marks).unwrap_or_default();
            Ok(Some(Old { raw, received, marks }))
        };
        read().transpose()
    }
}

/// When a message says it was written, in seconds
pub fn written(raw: &[u8]) -> Option<u64> {
    let at = mail_parser::MessageParser::default().parse_headers(raw)?.date()?.to_timestamp();
    u64::try_from(at).ok()
}

/// A message out of another place than a file, without the lines a program
/// puts into it: the same bytes as out of a file
pub fn own_lines(raw: &mut Vec<u8>) {
    marks(raw);
}

// The lines the program that wrote the file put into the message, taken out
// of it and read
fn marks(raw: &mut Vec<u8>) -> Marks {
    let mut marks = Marks::default();
    let (mut kept, mut at, mut ours) = (Vec::new(), 0, None::<(String, String)>);
    let mut take = |ours: &mut Option<(String, String)>| {
        let Some((name, value)) = ours.take() else { return };
        match name.as_str() {
            "x-gmail-labels" => marks.labels = Some(split(&decode_header(value.trim()))),
            "x-mozilla-status" => {
                let bits = u32::from_str_radix(value.trim(), 16).unwrap_or(1);
                (marks.unread, marks.deleted) = (bits & 1 == 0, bits & 8 != 0);
            }
            _ => {}
        }
    };
    while at < raw.len() {
        let end = raw[at..].iter().position(|b| *b == b'\n').map_or(raw.len(), |n| at + n + 1);
        let line = &raw[at..end];
        if line.trim_ascii().is_empty() {
            break;
        }
        let more = line.starts_with(b" ") || line.starts_with(b"\t");
        if let (true, Some((_, value))) = (more, &mut ours) {
            // folded: the next line goes on where this one ended
            value.push_str(&format!(" {}", String::from_utf8_lossy(line).trim()));
        } else {
            take(&mut ours);
            let text = String::from_utf8_lossy(line);
            let head = if more { None } else { text.split_once(':') };
            match head.map(|(name, value)| (name.to_ascii_lowercase(), value)) {
                Some((name, value)) if PUT_IN.contains(&name.as_str()) => ours = Some((name, value.trim().into())),
                _ => kept.extend_from_slice(line),
            }
        }
        at = end;
    }
    take(&mut ours);
    if kept.len() < at {
        kept.extend_from_slice(&raw[at..]);
        *raw = kept;
    }
    marks
}
const PUT_IN: [&str; 7] = ["x-gmail-labels", "x-gm-thrid", "x-mozilla-status", "x-mozilla-status2", "x-mozilla-keys", "status", "x-status"];

// commas between, and quotes about a label that holds one
fn split(labels: &str) -> Vec<String> {
    let (mut all, mut now, mut quoted) = (Vec::new(), String::new(), false);
    for c in labels.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => all.push(std::mem::take(&mut now)),
            _ => now.push(c),
        }
    }
    all.push(now);
    all.into_iter().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

/// The label of a message with a star, Mail's own (commonty-mail's index.rs,
/// STARRED): no folder
pub const STAR: &str = " starred";

/// Where an old message goes in Mail
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// spam, thrown away or never finished: not brought along
    pub left_out: bool,
    pub inbox: bool,
    pub sent: bool,
    pub unread: bool,
    pub labels: Vec<String>,
}

// Google's own labels, which it writes in the account's language, and the
// folders of mail programs. One in a language that is not here comes along as
// a label: nothing is left out by a guess
const INBOX: &[&str] = &["inbox", "posteingang", "boîte de réception", "recibidos"];
const SENT: &[&str] = &["sent", "sent mail", "sent items", "sent messages", "gesendet", "gesendete elemente", "gesendete objekte", "messages envoyés", "enviados"];
const UNREAD: &[&str] = &["unread", "ungelesen", "non lus", "no leídos"];
const STARRED: &[&str] = &["starred", "markiert", "suivis", "destacados"];
const LEFT_OUT: &[&str] = &["spam", "junk", "junk email", "junk e-mail", "bulk mail", "trash", "deleted items", "deleted messages", "drafts", "papierkorb", "gelöschte elemente", "gelöschte objekte", "spamverdacht", "entwürfe", "corbeille", "brouillons", "papelera", "borradores"];
const SAY_NOTHING: &[&str] = &[
    "opened", "archived", "important", "muted", "snoozed", "archive", "archives", "all mail", "geöffnet", "archiviert", "wichtig", "ouvert", "messages archivés", "importants", "abierto",
    "archivados", "importantes",
];
const KINDS: &[&str] = &["category ", "kategorie: ", "kategorie ", "catégorie ", "categoría "];

/// By what the file says of it, else by the name of the `file` it was in,
/// when the file says nothing of any
pub fn place(marks: &Marks, file: Option<&str>) -> Place {
    let mut place = Place { left_out: marks.deleted, unread: marks.unread, ..Place::default() };
    let folder: Vec<String>;
    let labels = match (&marks.labels, file) {
        (Some(labels), _) => labels.as_slice(),
        (None, file) => {
            folder = file.map(|f| f.trim().to_string()).into_iter().collect();
            &folder
        }
    };
    for label in labels {
        let l = label.to_lowercase();
        let is = |all: &[&str]| all.contains(&l.as_str());
        if is(LEFT_OUT) {
            place.left_out = true;
        } else if is(INBOX) {
            place.inbox = true;
        } else if is(SENT) {
            place.sent = true;
        } else if is(UNREAD) {
            place.unread = true;
        } else if is(STARRED) {
            place.labels.push(STAR.into());
        } else if !is(SAY_NOTHING) && !KINDS.iter().any(|k| l.starts_with(k)) {
            place.labels.extend(named(label));
        }
    }
    place.labels.sort();
    place.labels.dedup();
    place
}

// without what Mail's own words begin with
fn named(label: &str) -> Option<String> {
    let clean: String = label.chars().filter(|c| !c.is_control()).collect();
    Some(clean.trim().to_string()).filter(|n| !n.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(file: &str) -> Vec<Old> {
        Mbox::new(file.as_bytes()).map(Result::unwrap).collect()
    }
    fn text(o: &Old) -> &str {
        std::str::from_utf8(o.raw.as_ref().unwrap()).unwrap()
    }

    #[test]
    fn messages_are_cut_where_they_begin_and_only_there() {
        let file = "From 1523378214325523912@xxx Mon Apr 30 16:24:43 +0000 2018\r\nSubject: One\r\n\r\nFrom here on\r\n\r\nFrom Monday at 10:30 we meet\r\n>From the top\r\n>>From two\r\n> From a quote\r\n\r\n\
                    From bob@example.org Sat Jan  3 01:02:03 2015\nSubject: Two\n\nlast\n";
        let m = all(file);
        assert_eq!(m.len(), 2);
        assert_eq!(text(&m[0]), "Subject: One\r\n\r\nFrom here on\r\n\r\nFrom Monday at 10:30 we meet\r\nFrom the top\r\n>From two\r\n> From a quote\r\n");
        assert_eq!(text(&m[1]), "Subject: Two\n\nlast\n");
        assert_eq!((m[0].received, m[1].received), (Some(1_525_105_483), Some(1_420_246_923)));
        // the zone counts, after the year too
        assert_eq!(came("From x Mon Apr 30 18:24:43 2018 +0200"), Some(1_525_105_483));
        assert!(is_mbox(file.as_bytes()) && is_mbox(b"\n\nFrom - Mon Apr 30 16:24:43 2018\n"));
        assert!(!is_mbox(b"From my point of view\n") && !is_mbox(b"PK\x03\x04") && !is_mbox(b"") && !is_mbox(b"Subject: a\n"));
        assert!(all("").is_empty() && all("no mail\nat all\n").is_empty());
    }

    #[test]
    fn what_the_program_wrote_into_a_message_is_read_and_not_kept() {
        let one = |heads: &str| all(&format!("From - Mon Apr 30 16:24:43 2018\n{heads}Subject: A\n folded\n\nX-Gmail-Labels: in the text\n")).remove(0);
        let plain = one("");
        assert_eq!(plain.marks, Marks::default());
        let gmail = one("X-GM-THRID: 12\nX-Gmail-Labels: =?UTF-8?Q?Bo=C3=AEte_de_r=C3=A9ception,\n =?UTF-8?Q?_Caf=C3=A9?=,\"a, b\",Clients/Acme\n");
        assert_eq!(gmail.raw, plain.raw, "the same message, whichever file it comes from");
        let simple = one("X-Gmail-Labels: =?UTF-8?Q?Posteingang,Caf=C3=A9?=,\n Ungelesen,\"a, b\"\n");
        assert_eq!(simple.marks.labels.as_deref().unwrap(), ["Posteingang", "Café", "Ungelesen", "a, b"]);
        let bird = one("X-Mozilla-Status: 0000\nX-Mozilla-Keys: \n");
        assert_eq!((bird.raw, bird.marks.unread, bird.marks.deleted), (plain.raw, true, false));
        assert!(one("X-Mozilla-Status: 0009\n").marks.deleted);
    }

    #[test]
    fn labels_say_where_a_message_goes() {
        let at = |labels: &[&str]| place(&Marks { labels: Some(labels.iter().map(|l| l.to_string()).collect()), ..Marks::default() }, Some("All mail"));
        assert_eq!(at(&["Inbox", "Unread", "Important", "Category Updates", "Clients/Acme"]), Place { inbox: true, unread: true, labels: vec!["Clients/Acme".into()], ..Place::default() });
        assert_eq!(at(&["Gesendet", "Geöffnet", "Markiert"]), Place { sent: true, labels: vec![STAR.into()], ..Place::default() });
        assert_eq!(at(&["Archived", "Opened"]), Place::default());
        for out in ["Spam", "Trash", "Entwürfe", "Corbeille"] {
            assert!(at(&[out, "Inbox"]).left_out, "{out}");
        }
        // a language that is not known is not guessed at
        assert_eq!(at(&["Postvak IN"]), Place { labels: vec!["Postvak IN".into()], ..Place::default() });
        // Mail's own words stay its own
        assert_eq!(at(&[" archived\n"]).labels, ["archived"]);
        // a file that says nothing of its messages is a folder
        let folder = |f| place(&Marks::default(), Some(f));
        assert!(folder("Inbox").inbox && folder("Sent").sent && folder("Trash").left_out);
        assert_eq!(folder("Taxes").labels, ["Taxes"]);
        assert_eq!(place(&Marks::default(), None), Place::default());
        assert!(place(&Marks { deleted: true, ..Marks::default() }, Some("Inbox")).left_out);
    }

    #[test]
    fn a_message_too_large_is_passed_over_and_the_next_one_read() {
        struct Long(u64);
        impl Read for Long {
            fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
                let n = (to.len() as u64).min(self.0) as usize;
                to[..n].fill(b'x');
                self.0 -= n as u64;
                Ok(n)
            }
        }
        let file = b"From - Mon Apr 30 16:24:43 2018\nSubject: A\n\n".chain(Long(LARGEST as u64)).chain(&b"\n\nFrom - Mon Apr 30 16:24:43 2018\nSubject: B\n"[..]);
        let m: Vec<Old> = Mbox::new(io::BufReader::new(file)).map(Result::unwrap).collect();
        assert_eq!((m.len(), &m[0].raw, text(&m[1])), (2, &None, "Subject: B\n"));
    }
}
