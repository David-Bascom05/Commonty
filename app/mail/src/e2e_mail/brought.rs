// Old mail out of a file on a whole device (old.rs): each message once,
// where Gmail had it, and nobody's word that it is what it says.
use super::*;
use std::io::Write;

fn one(n: u32, labels: &str) -> String {
    format!("From {n}@xxx Mon Apr 30 16:24:{n:02} +0000 2018\r\nX-Gmail-Labels: {labels}\r\nFrom: Shop <news@shop.example>\r\nTo: me@old.example\r\nSubject: old {n}\r\nDate: Mon, 30 Apr 2018 16:24:{n:02} +0000\r\n\r\nthe rusty kettle {n}\r\n\r\n")
}

fn bring(d: &Device, files: &[&Path]) -> Value {
    d.bring_old(files.iter().map(|f| f.to_path_buf()).collect()).unwrap();
    for _ in 0..600 {
        let s = d.mail(&Mail::OldState).unwrap();
        if s["running"] == false {
            return s;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("not done after 30 seconds");
}

fn at(d: &Device, f: MailFilter) -> Vec<String> {
    let mut all: Vec<String> = d.mail(&Mail::List { filter: f }).unwrap()["entries"].as_array().unwrap().iter().map(|e| e["subject"].as_str().unwrap().into()).collect();
    all.sort();
    all
}

fn folder(d: &Device, name: &str) -> Vec<String> {
    at(d, MailFilter { folder: Some(name.into()), ..MailFilter::default() })
}

#[test]
fn old_mail_comes_once_and_its_labels_are_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (d, _) = &w.member("ann");
    d.mail(&Mail::FolderMake { name: "work".into(), within: None }).unwrap();
    d.with_client_mut(|c| Ok(crate::lists::tests::take(c, 1).id)).map(|id| d.mail(&Mail::Label { ids: vec![id], label: "Todo".into(), on: true })).unwrap().unwrap();
    let all = [
        one(1, "Inbox,Unread"), one(2, "Work/Acme,Opened"), one(3, "Inbox,Trips"), one(4, "Spam"), one(5, "Trash"),
        one(6, "a/b/c/d,Starred"), one(7, "todo"), one(8, "Archived"), one(9, "Sent"), one(10, "Inbox/sub"),
    ].concat();
    let mbox = tmp.path().join("All mail.mbox");
    std::fs::write(&mbox, &all).unwrap();
    let s = bring(d, &[&mbox]);
    assert_eq!((s["new"].as_u64(), s["leftOut"].as_u64(), s["had"].as_u64(), s["notRead"].as_u64(), s["percent"].as_u64()), (Some(8), Some(2), Some(0), Some(0), Some(100)), "{s}");
    let names: Vec<_> = d.mail(&Mail::List { filter: MailFilter::default() }).unwrap()["folders"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names, ["Inbox (old)", "Inbox (old)/sub", "Trips", "a", "a/b", "a/b/c - d", "work", "work/Acme"]);
    let inbox = at(d, MailFilter::default());
    assert!(inbox.contains(&"old 1".into()) && inbox.contains(&"old 3".into()) && inbox.len() == 3, "{inbox:?}");
    assert_eq!((folder(d, "work/Acme"), folder(d, "a/b/c - d"), folder(d, "Trips").len()), (vec!["old 2".to_string()], vec!["old 6".to_string()], 0));
    assert_eq!(at(d, MailFilter { archived: true, ..MailFilter::default() }), ["old 7", "old 8"]);
    assert_eq!(at(d, MailFilter { label: Some(" starred".into()), ..MailFilter::default() }), ["old 6"], "a star there is a star here");
    assert_eq!(at(d, MailFilter { label: Some("Todo".into()), ..MailFilter::default() }).len(), 2, "a label the person has stays one");
    assert_eq!(at(d, MailFilter { sent: true, ..MailFilter::default() }), ["old 9"]);
    // found by its words, opened, and vouched for by nobody
    let l = list(d, MailFilter { text: Some("\"rusty kettle 2\"".into()), ..MailFilter::default() });
    let e = &l["entries"][0];
    assert_eq!((e["subject"].as_str(), e["label"].as_str(), e["received"].as_u64(), e["read"].as_bool()), (Some("old 2"), Some("unverified"), Some(1_525_105_442), Some(true)));
    let m = d.mail(&Mail::Open { id: e["id"].as_str().unwrap().into(), quietly: true }).unwrap();
    assert!(m["text"].as_str().unwrap().contains("rusty kettle"));
    // again, out of Google's zip and with one more: only that one is new, and
    // what the person did with the others stands
    let id = e["id"].as_str().unwrap().to_string();
    d.mail(&Mail::Move { moves: vec![commonty_app_core::commands::MailMove { ids: vec![id], to: String::new() }] }).unwrap();
    let zip = tmp.path().join("takeout.zip");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
    z.start_file("Takeout/Mail/All mail.mbox", zip::write::SimpleFileOptions::default()).unwrap();
    z.write_all((all.clone() + &one(11, "Trips")).as_bytes()).unwrap();
    z.start_file("Takeout/archive_browser.html", zip::write::SimpleFileOptions::default()).unwrap();
    z.finish().unwrap();
    let s = bring(d, &[&zip]);
    assert_eq!((s["new"].as_u64(), s["had"].as_u64()), (Some(1), Some(8)), "{s}");
    assert_eq!((folder(d, "work/Acme").len(), folder(d, "Trips")), (0, vec!["old 11".to_string()]));
    // what is no mail is said to be none, by name
    std::fs::write(&mbox, "a letter\n").unwrap();
    assert!(bring(d, &[&mbox])["error"].as_str().unwrap().contains("All mail.mbox is not an mbox file"));
}

// stopped on the way: what was read is in the list, and the same file chosen
// again brings the rest
#[test]
fn stopped_and_chosen_again_all_of_it_is_there_once() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (d, _) = &w.member("ann");
    let mbox = tmp.path().join("Trips.mbox");
    let mail = |n: u32| format!("From - Mon Apr 30 16:24:43 2018\nMessage-ID: <{n}@x>\nFrom: a@x.example\nSubject: s {n}\n\nbody {n}\n\n");
    std::fs::write(&mbox, (0..3000).map(mail).collect::<String>()).unwrap();
    d.bring_old(vec![mbox.clone()]).unwrap();
    assert!(d.bring_old(vec![mbox.clone()]).unwrap_err().contains("already"));
    while d.mail(&Mail::OldState).unwrap()["new"] == 0 {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    d.mail(&Mail::StopOld).unwrap();
    while d.mail(&Mail::OldState).unwrap()["running"] == true {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let s = d.mail(&Mail::OldState).unwrap();
    let first = s["new"].as_u64().unwrap();
    assert_eq!((s["stopped"].as_bool(), folder(d, "Trips").len() as u64), (Some(true), first), "{s}");
    let s = bring(d, &[&mbox]);
    assert_eq!((s["had"].as_u64(), s["new"].as_u64()), (Some(first), Some(3000 - first)), "{s}");
    assert_eq!(folder(d, "Trips").len(), 3000);
}

// a bill is found by what its file is called, also behind a text longer than is
// kept; the first words in the list are the text's
#[test]
fn an_attachment_is_found_by_its_name() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (d, _) = &w.member("ann");
    let mbox = tmp.path().join("Bills.mbox");
    let mail = |n: u32, text: &str| format!("From - Mon Apr 30 16:24:43 2018\nMessage-ID: <{n}@x>\nFrom: a@x.example\nSubject: s {n}\nMIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=b\n\n--b\n\n{text}\n--b\nContent-Type: application/pdf; name=\"Stadtwerke-{n}.pdf\"\n\nx\n--b--\n\n");
    std::fs::write(&mbox, mail(1, "see the file") + &mail(2, &"many words ".repeat(9000))).unwrap();
    assert_eq!(bring(d, &[&mbox])["new"], 2);
    let found = |text: &str| at(d, MailFilter { text: Some(text.into()), ..MailFilter::default() });
    assert_eq!((found("stadtwerke pdf"), found("Stadtwerke-2 has:attachment")), (vec!["s 1".to_string(), "s 2".into()], vec!["s 2".to_string()]));
    let start = || list(d, MailFilter { folder: Some("Bills".into()), ..MailFilter::default() })["entries"].as_array().unwrap().iter().find(|e| e["subject"] == "s 1").unwrap()["start"].as_str().unwrap().to_string();
    for _ in 0..100 {
        if !start().is_empty() { break }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(start(), "see the file");
}

// how long a large one takes, and what else is asked meanwhile: by hand, with
// COMMONTY_MAIL_SCALE messages (20,000), each with an attachment of
// COMMONTY_MAIL_OLD_KB (none)
#[test]
#[ignore = "a measurement"]
fn twenty_thousand_old_messages() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (d, _) = &w.member("ann");
    let mbox = tmp.path().join("Inbox.mbox");
    let words = "the quick brown fox and a lazy dog went over the hill to see the sea ".repeat(60);
    let mut f = std::io::BufWriter::new(std::fs::File::create(&mbox).unwrap());
    let set = |name: &str, or: usize| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let (many, kb) = (set("COMMONTY_MAIL_SCALE", 20_000), set("COMMONTY_MAIL_OLD_KB", 0));
    let mut x = 0x9e37_79b9_7f4a_7c15_u64;
    let mut line = || -> String {
        (0..76).map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            char::from(b'a' + (x % 26) as u8)
        }).collect()
    };
    for n in 0..many {
        write!(f, "From - Mon Apr 30 16:24:43 2018\nMessage-ID: <{n}@x>\nFrom: a{}@x.example\nSubject: s {n}\n", n % 500).unwrap();
        if kb == 0 {
            write!(f, "\n{n} {words}\n\n").unwrap();
            continue;
        }
        write!(f, "MIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=b\n\n--b\n\n{n} {words}\n--b\nContent-Type: application/pdf; name=bill.pdf\nContent-Transfer-Encoding: base64\n\n").unwrap();
        for _ in 0..kb * 1024 / 77 {
            writeln!(f, "{}", line()).unwrap();
        }
        write!(f, "--b--\n\n").unwrap();
    }
    f.flush().unwrap();
    println!("{} MB in the file", std::fs::metadata(&mbox).unwrap().len() >> 20);
    let t = std::time::Instant::now();
    d.bring_old(vec![mbox]).unwrap();
    let (mut slowest, mut quarter) = (std::time::Duration::ZERO, 25);
    while d.mail(&Mail::OldState).unwrap()["running"] == true {
        let s = d.mail(&Mail::OldState).unwrap();
        if s["percent"].as_u64().unwrap() >= quarter {
            println!("{quarter}% after {:?}, {} in the list", t.elapsed(), s["new"]);
            quarter += 25;
        }
        let asked = std::time::Instant::now();
        d.mail(&Mail::List { filter: MailFilter { limit: Some(100), ..MailFilter::default() } }).unwrap();
        slowest = slowest.max(asked.elapsed());
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let memory = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    println!("{}", memory.lines().find(|l| l.starts_with("VmHWM")).unwrap_or_default());
    println!("{many} in {:?}; the list took at most {slowest:?}; {}", t.elapsed(), d.mail(&Mail::OldState).unwrap());
}
