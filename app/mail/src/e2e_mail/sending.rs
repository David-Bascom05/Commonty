//! A send cut off at each step: nothing is lost and nothing arrives twice
//! (docs/design/email.md, Sending). A proxy before the mail service loses the
//! request, or its answer, as the app stopping there would.
use super::*;
use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU8, Ordering};

const PASS: u8 = 0;
pub(super) const LOSE_REQUEST: u8 = 1;
pub(super) const LOSE_ANSWER: u8 = 2;

// added to one of these: the delivery after the next
pub(super) const AFTER_ONE: u8 = 4;

// one request a connection; `lose` is used up by the next delivery
pub(super) fn lossy(mail: String) -> (String, Arc<AtomicU8>) {
    let (url, lose, _) = heard(mail);
    (url, lose)
}

// and every delivery as it passed: whom it is for and its bytes
type Heard = Arc<std::sync::Mutex<Vec<(String, Vec<u8>)>>>;
pub(super) fn heard(mail: String) -> (String, Arc<AtomicU8>, Heard) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let lose = Arc::new(AtomicU8::new(PASS));
    let all = Heard::default();
    let hear = all.clone();
    let (to, told) = (mail.trim_start_matches("http://").to_string(), lose.clone());
    std::thread::spawn(move || {
        for from in listener.incoming().flatten() {
            let (to, lose, hear) = (to.clone(), told.clone(), hear.clone());
            std::thread::spawn(move || pass_on(from, &to, &lose, &hear));
        }
    });
    (url, lose, all)
}

fn pass_on(from: TcpStream, to: &str, lose: &AtomicU8, hear: &std::sync::Mutex<Vec<(String, Vec<u8>)>>) -> Option<()> {
    let mut reader = BufReader::new(from.try_clone().ok()?);
    let (mut head, mut length) = (String::new(), 0);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let lower = line.to_lowercase();
        if let Some(n) = lower.strip_prefix("content-length:") {
            length = n.trim().parse().ok()?;
        }
        if line == "\r\n" {
            break;
        }
        if !lower.starts_with("connection:") {
            head += &line;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let what = head.lines().next()?;
    let delivery = what.contains("/mail/deliver") || what.contains("/mail/outside-send");
    // (one that waits its turn is more than any here, and passes)
    let lost = if delivery { let l = lose.load(Ordering::SeqCst); lose.store(l.saturating_sub(AFTER_ONE), Ordering::SeqCst); l } else { PASS };
    if delivery {
        hear.lock().unwrap().push((head.clone(), body.clone()));
    }
    if lost == LOSE_REQUEST {
        return None;
    }
    let mut server = TcpStream::connect(to).ok()?;
    server.write_all(format!("{head}connection: close\r\n\r\n").as_bytes()).ok()?;
    server.write_all(&body).ok()?;
    let mut answer = Vec::new();
    server.read_to_end(&mut answer).ok()?;
    if lost != LOSE_ANSWER {
        let mut from = from;
        from.write_all(&answer).ok()?;
    }
    Some(())
}

struct Send {
    id: String,
    body: String,
    stamp: String,
}

// a draft as the window saves it before sending
fn draft(ann: &Device, id: char, body: &str, on: Option<&str>) -> Send {
    let id = id.to_string().repeat(32);
    let text = DraftText { to: "bob".into(), subject: body.into(), body: body.into(), files: vec![], ..DraftText::default() };
    let saved = ann.mail(&Mail::DraftSave { id: id.clone(), text, on: on.map(str::to_string), now: true }).unwrap();
    Send { id, body: body.into(), stamp: saved["stamp"].as_str().unwrap().into() }
}

fn send(ann: &Device, s: &Send) -> Result<Value, String> {
    let draft = DraftRef { id: s.id.clone(), stamp: s.stamp.clone() };
    ann.mail(&Mail::Send { to: "bob".into(), cc: String::new(), bcc: String::new(), subject: s.body.clone(), body: s.body.clone(), confirm: Default::default(), files: vec![], draft: Some(draft) })
}

// how many of this subject a list holds
pub(super) fn count(d: &Device, sent: bool, subject: &str) -> usize {
    let l = list(d, MailFilter { sent, ..MailFilter::default() });
    l["entries"].as_array().unwrap().iter().filter(|e| e["subject"] == subject).count()
}

#[test]
fn a_send_cut_off_anywhere_arrives_once_and_keeps_its_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let real = w.mail.clone();
    let (proxy, lose) = lossy(real.clone());
    w.mail = proxy;
    let (ann, _) = &w.member("ann");
    w.mail = real;
    let (bob, bob_box) = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    // what waits at the service reaches bob's box, and bob takes it in
    let receive = || {
        bob.test_box_fetch(bob_box);
        bob.mail(&Mail::TakeIn).unwrap();
    };
    let once = |subject: &str| {
        receive();
        assert_eq!(count(bob, false, subject), 1, "{subject}: received");
        assert_eq!(count(ann, true, subject), 1, "{subject}: in Sent");
        assert_eq!(ann.mail(&Mail::Drafts).unwrap(), json!([]), "{subject}: the draft is let go");
    };
    let cut = |s: &Send, how: u8| {
        lose.store(how, Ordering::SeqCst);
        assert_eq!(send(ann, s).unwrap(), json!({ "ok": true, "waits": true }));
        let kept = ann.mail(&Mail::Drafts).unwrap();
        assert_eq!((kept[0]["id"].as_str(), kept[0]["maybeSent"].as_bool()), (Some(s.id.as_str()), Some(true)), "kept, and said to be perhaps sent");
    };

    let waiting = || ann.mail(&Mail::SendWaiting { but: vec![] }).unwrap();
    let went = |sent: usize| json!({ "sent": sent, "waiting": 0, "problems": [] });

    // stopped before the service had it: it goes by itself
    let s = draft(ann, '1', "never reached the service", None);
    cut(&s, LOSE_REQUEST);
    assert_eq!(waiting(), went(1));
    once(&s.body);

    // the service has it, the answer is lost, and it is sent again
    let s = draft(ann, '2', "still at the service", None);
    cut(&s, LOSE_ANSWER);
    send(ann, &s).unwrap();
    once(&s.body);

    // the same when the recipient took it in meanwhile: the service let it
    // go and takes it again, and the recipient drops it
    let s = draft(ann, '3', "already received", None);
    cut(&s, LOSE_ANSWER);
    receive();
    assert_eq!(waiting(), went(1));
    once(&s.body);
    assert_eq!(waiting(), went(0));

    // stopped after the copy was kept, before the draft was let go: the same
    // send once more adds nothing
    let s = draft(ann, '4', "sent twice over", None);
    send(ann, &s).unwrap();
    receive();
    send(ann, &s).unwrap();
    once(&s.body);

    // stopped after the copy was kept, before it was listed: tried again at
    // once, and a second later, when the message has another date
    for (id, wait) in [('6', 0), ('7', 1100)] {
        let s = draft(ann, id, &format!("kept, not listed {id}"), None);
        send(ann, &s).unwrap();
        crate::lists::change(ann, |index| {
            index.entries.retain(|e| e.subject != s.body);
            Ok(())
        })
        .unwrap();
        assert_eq!(count(ann, true, &s.body), 0);
        let copies = || ann.with_client(|c| Ok(c.list())).unwrap().into_iter().map(|l| l.name).filter(|n| n.starts_with("mail/") && n.ends_with(".eml")).collect::<Vec<_>>();
        let before = copies();
        std::thread::sleep(std::time::Duration::from_millis(wait));
        assert_eq!(send(ann, &s).unwrap(), json!({ "ok": true }));
        once(&s.body);
        assert_eq!(copies(), before, "no second copy");
        let l = list(ann, MailFilter { sent: true, ..MailFilter::default() });
        let listed = l["entries"].as_array().unwrap().iter().find(|e| e["subject"] == s.body.as_str()).unwrap()["id"].as_str().unwrap().to_string();
        assert!(ann.mail(&Mail::Open { id: listed, quietly: false }).unwrap().to_string().contains(&s.body), "it opens");
    }

    // after an unheard answer its words stand: other ones are another mail
    let s = draft(ann, '5', "first words", None);
    cut(&s, LOSE_ANSWER);
    assert!(send(ann, &Send { body: "second words".into(), ..s }).unwrap_err().contains("other words"));
    send(ann, &draft(ann, 'a', "second words", None)).unwrap();
    receive();
    assert_eq!((count(bob, false, "first words"), count(bob, false, "second words")), (1, 1));
}

// the picture goes in the mail: the recipient has it without any emoji of
// their own, and so has the copy in Sent. The draft keeps the name only
#[test]
fn a_persons_own_emoji_is_seen_by_the_recipient() {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let (bob, bob_box) = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    let png = [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &128u32.to_be_bytes(), &128u32.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    ann.emoji(&json!({ "do": "add", "name": "cat", "base64": STANDARD.encode(&png) })).unwrap();
    let s = draft(ann, '8', "hello :cat: and :dog:", None);
    send(ann, &s).unwrap();
    bob.test_box_fetch(bob_box);
    bob.mail(&Mail::TakeIn).unwrap();
    for (d, sent) in [(bob, false), (ann, true)] {
        let l = list(d, MailFilter { sent, ..MailFilter::default() });
        let e = l["entries"].as_array().unwrap().iter().find(|e| e["subject"] == s.body.as_str()).unwrap();
        let m = d.mail(&Mail::Open { id: e["id"].as_str().unwrap().into(), quietly: true }).unwrap();
        assert_eq!(m["emoji"], json!([format!("data:image/png;base64,{}", STANDARD.encode(&png))]), "{m}");
        assert_eq!((m["html"].is_null(), m["text"].as_str().map(str::trim_end), &m["attachments"], &e["attachments"]), (true, Some(s.body.as_str()), &json!([]), &json!(0)));
    }
}

// what the screen asks before a mail waits for its Undo: a name that is no
// member's is said at once, and a good one sends nothing yet
#[test]
fn a_check_says_what_a_send_would_and_sends_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let (bob, bob_box) = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    let s = draft(ann, '9', "not yet", None);
    let check = |to: &str| ann.mail(&Mail::CheckSend { to: to.into(), cc: String::new(), bcc: String::new(), subject: s.body.clone(), body: s.body.clone(), confirm: Default::default(), files: vec![], draft: None });
    assert!(check("nobody").unwrap_err().contains("not a member"));
    assert_eq!(check("bob").unwrap(), json!({ "ok": true }));
    let kept = ann.mail(&Mail::Drafts).unwrap();
    assert_eq!((kept[0]["id"].as_str(), kept[0]["maybeSent"].as_bool(), count(ann, true, &s.body)), (Some(s.id.as_str()), Some(false), 0));
    bob.test_box_fetch(bob_box);
    bob.mail(&Mail::TakeIn).unwrap();
    assert_eq!(count(bob, false, &s.body), 0);
    send(ann, &s).unwrap();
    bob.test_box_fetch(bob_box);
    bob.mail(&Mail::TakeIn).unwrap();
    assert_eq!(count(bob, false, &s.body), 1);
    // To offers whom each has written with, and no member besides
    w.member("carol");
    let people = |d: &Device| d.mail(&Mail::People).unwrap();
    assert_eq!((people(ann), people(bob)), (json!(["bob"]), json!(["ann"])));
}
