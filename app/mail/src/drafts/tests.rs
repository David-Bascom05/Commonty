//! What Mail's drafts rely on from core's saves, with Mail's names and text
use super::*;
use commonty_app_core::commands::Had;
use commonty_app_device::saves::{folder, Folder, MOST_BYTES};
use commonty_storage::boxes::MemStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use std::io::BufRead;
use std::sync::Arc;

const NAME: &str = "mail/drafts/0123456789abcdef0123456789abcdef";

fn rec(i: usize) -> BoxRec {
    BoxRec { place: i as u64 + 1, path: format!("mem:{}", i + 1), region: format!("r{i}"), home: format!("h{i}"), name: format!("b{i}") }
}

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        let r = rec(i);
        c.attach(r.place, &r.region, &r.home, &r.name, b.clone());
    }
}

// a laptop and a phone it approved, one account over shared boxes
fn two(dir: &Path) -> (Client, Client) {
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    let (mut a, _) = Client::init(&dir.join("laptop"), "laptop").unwrap();
    attach(&mut a, &boxes);
    a.sync().unwrap();
    let phone = dir.join("phone");
    let code = request_join(&phone, "phone", boxes[0].clone(), &rec(0)).unwrap();
    a.approve(&code.to_lowercase()).unwrap();
    let (mut b, _) = finish_join(&phone, boxes[0].clone()).unwrap();
    attach(&mut b, &boxes);
    b.sync().unwrap();
    a.sync().unwrap();
    (a, b)
}

fn saved(at: &Arc<Folder>, body: &str, on: Option<Stamp>) -> Result<Stamp, NotSaved> {
    let text = DraftText { body: body.into(), ..DraftText::default() };
    at.save("mail", NAME, &encode(&text).unwrap(), on)
}

fn save(c: &Client, body: &str, on: Option<Stamp>) -> Stamp {
    saved(&folder(c.dir()), body, on).unwrap()
}

// the texts of the draft, the draft's own first
fn texts(c: &Client) -> Vec<String> {
    let at = folder(c.dir());
    let Some(read) = at.read(c, "mail", NAME).unwrap() else { return vec![] };
    let others = read.others.iter().map(|o| at.bytes(c, "mail", NAME, o.stamp).unwrap());
    std::iter::once(read.bytes.clone()).chain(others).map(|b| decode(&b).unwrap().text.body).collect()
}

fn stamp(c: &Client) -> Stamp {
    folder(c.dir()).read(c, "mail", NAME).unwrap().unwrap().stamp
}

fn send(c: &mut Client) {
    let at = folder(c.dir());
    at.give(c, true);
    c.sync().unwrap();
    at.give(c, true);
}

#[test]
fn a_draft_saved_with_no_network_is_here_sealed_and_reaches_the_other_device() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (mut a, mut b) = two(tmp.path());
    // as when locked: the save takes no client at all
    let first = save(&a, "Dear Bob", None);
    save(&a, "Dear Bob, the", Some(first));
    assert_eq!(texts(&a), ["Dear Bob, the"]);
    // what this device keeps of it is sealed
    for f in std::fs::read_dir(a.dir().join("saves")).unwrap().flatten() {
        let kept = std::fs::read(f.path()).unwrap();
        assert!(!kept.windows(8).any(|w| w == b"Dear Bob"), "{:?}", f.path());
    }
    let waiting = folder(a.dir()).waiting(Some(a.ring()));
    assert_eq!(waiting.iter().map(|w| w.name.as_deref()).collect::<Vec<_>>(), [Some(NAME)]);
    send(&mut a);
    assert_eq!(folder(a.dir()).waiting(None), []);
    assert_eq!(a.list().into_iter().filter(|l| l.path == NAME).count(), 1, "what the Drafts list reads");
    b.sync().unwrap();
    assert_eq!(texts(&b), ["Dear Bob, the"]);
    save(&b, "Dear Bob, the phone", Some(stamp(&b)));
    send(&mut b);
    a.sync().unwrap();
    assert_eq!(texts(&a), ["Dear Bob, the phone"], "typed on it: it takes its place");
}

#[test]
fn nothing_is_saved_before_the_first_unlock_outside_mail_or_past_a_megabyte() {
    let tmp = tempfile::TempDir::new().unwrap();
    assert_eq!(saved(&folder(tmp.path()), "x", None), Err(NotSaved::NeverUnlocked));
    let (a, _b) = two(tmp.path());
    let at = folder(a.dir());
    for name in ["files/a", "mail/../a", "mail/", "mail//a", "mail"] {
        assert!(matches!(at.save("mail", name, b"x", None), Err(NotSaved::Refused(_))), "{name}");
    }
    assert_eq!(at.save("mail", NAME, &vec![b'a'; MOST_BYTES + 1], None), Err(NotSaved::TooLarge));
    assert_eq!(texts(&a), Vec::<String>::new());
}

// run by the test below in a process of its own, to be killed mid-save
#[test]
fn saves_until_killed() {
    let Ok(dir) = std::env::var("COMMONTY_SAVES_UNTIL_KILLED") else { return };
    let at = folder(Path::new(&dir));
    let mut on: Option<Stamp> = None;
    for i in 0..u64::MAX {
        on = Some(saved(&at, &format!("{i} {}", "word ".repeat(20_000)), on).unwrap());
        println!("saved {i}");
    }
}

#[test]
fn killed_at_any_moment_the_last_save_that_returned_is_there_whole() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (a, _b) = two(tmp.path());
    for round in 0..8 {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["drafts::tests::saves_until_killed", "--exact", "--nocapture"])
            .env("COMMONTY_SAVES_UNTIL_KILLED", a.dir())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let kept = said
            .by_ref()
            .map(|l| l.unwrap())
            .filter_map(|l| l.rsplit_once("saved ").and_then(|(_, n)| n.parse::<usize>().ok()))
            .nth(round)
            .expect("the child saves");
        child.kill().unwrap();
        child.wait().unwrap();
        let body = texts(&a).remove(0);
        let (i, words) = body.split_once(' ').unwrap();
        assert!(i.parse::<usize>().unwrap() >= kept, "{i} after {kept} returned");
        assert_eq!(words, "word ".repeat(20_000), "whole");
        folder(a.dir()).remove("mail", NAME, stamp(&a)).unwrap();
    }
}

#[test]
fn two_devices_typing_on_one_draft_lose_neither_text() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (mut a, mut b) = two(tmp.path());
    save(&a, "start", None);
    send(&mut a);
    b.sync().unwrap();
    let (on_a, on_b) = (stamp(&a), stamp(&b));
    save(&a, "start, laptop", Some(on_a));
    save(&b, "start, phone", Some(on_b));
    send(&mut a);
    // it hears of the laptop's text while its own still waits
    b.sync().unwrap();
    send(&mut b);
    a.sync().unwrap();
    b.sync().unwrap();
    let both = |c: &Client| {
        let mut t = texts(c);
        t.sort();
        t
    };
    assert_eq!(both(&a), ["start, laptop", "start, phone"]);
    assert_eq!(both(&b), both(&a));
    // typed on the draft's own text: the other is still there
    let typed = format!("{}, again", texts(&a)[0]);
    let other = texts(&a)[1].clone();
    save(&a, &typed, Some(stamp(&a)));
    assert_eq!(texts(&a), [typed.clone(), other]);
    // the person removes the other one: gone on both
    let at = folder(a.dir());
    let read = at.read(&a, "mail", NAME).unwrap().unwrap();
    at.remove("mail", NAME, read.others[0].stamp).unwrap();
    send(&mut a);
    b.sync().unwrap();
    assert_eq!(texts(&b), std::slice::from_ref(&typed));
    assert_eq!(texts(&a), [typed]);
}

#[test]
fn sent_or_discarded_goes_everywhere_but_what_was_typed_elsewhere_since_stays() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (mut a, mut b) = two(tmp.path());
    save(&a, "to send", None);
    send(&mut a);
    b.sync().unwrap();
    let held = stamp(&b);
    // sent from the laptop: gone on the phone, which only had it open
    folder(a.dir()).remove("mail", NAME, stamp(&a)).unwrap();
    send(&mut a);
    b.sync().unwrap();
    assert_eq!((texts(&a), texts(&b)), (vec![], vec![]));
    // and a stale device does not bring it back
    send(&mut b);
    a.sync().unwrap();
    assert_eq!(texts(&a), Vec::<String>::new());
    // but what the phone types on it afterwards is new text, and stays
    save(&b, "to send, and more", Some(held));
    send(&mut b);
    a.sync().unwrap();
    assert_eq!(texts(&a), ["to send, and more"]);
}

#[test]
fn a_second_window_is_told_and_overwrites_nothing() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (a, _b) = two(tmp.path());
    let at = folder(a.dir());
    let first = save(&a, "one", None);
    save(&a, "one two", Some(first));
    assert_eq!(saved(&at, "one three", Some(first)), Err(NotSaved::Changed));
    assert_eq!(saved(&at, "other", None), Err(NotSaved::Changed));
    assert_eq!(texts(&a), ["one two"]);
}

#[cfg(unix)]
mod files {
    use super::super::{attached, keep_file, name_of, open, remove, save, saves, stored};
    use commonty_app_core::commands::{DraftFile, DraftText};
    use commonty_app_device::device::Device;
    use commonty_app_device::testing::{alone, PIN};
    use std::path::Path;

    fn unlocked(dir: &Path) -> Device {
        crate::register();
        let d = alone(dir);
        d.unlock(Some(PIN)).unwrap();
        d
    }

    fn with_file(d: &Device, id: &str, file: &DraftFile) -> String {
        let text = DraftText { body: "see the file".into(), files: vec![file.clone()], ..DraftText::default() };
        save(d, id, &text, None).unwrap()["stamp"].as_str().unwrap().into()
    }

    // A draft that cannot be read now (its text on a box, or written by a newer
    // version) may name the file that goes with another draft: it stays
    #[test]
    fn a_file_stays_while_a_draft_that_may_name_it_cannot_be_read() {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked(tmp.path());
        let file = keep_file(&d, "a.txt", b"a note").unwrap();
        let (one, two) = ("1".repeat(32), "2".repeat(32));
        let (first, second) = (with_file(&d, &one, &file), with_file(&d, &two, &file));
        let s = saves(&d);
        let name = name_of(&two).unwrap();
        let newer = s.save(&name, b"\x02 as a newer version writes it", Some(second.parse().unwrap())).unwrap();
        remove(&d, &one, &first).unwrap();
        // readable again
        let bytes = super::encode(&DraftText { files: vec![file.clone()], ..DraftText::default() }).unwrap();
        s.save(&name, &bytes, Some(newer)).unwrap();
        assert!(s.stamp(&stored(&file).unwrap()).unwrap().is_some(), "the file went");
        assert_eq!(attached(&d, std::slice::from_ref(&file)).unwrap()[0].bytes, b"a note");
        // the last draft that names it takes it along
        let last = open(&d, &two).unwrap()["stamp"].as_str().unwrap().to_string();
        remove(&d, &two, &last).unwrap();
        assert!(s.stamp(&stored(&file).unwrap()).unwrap().is_none(), "nothing names it now");
    }

    // Too large for a save, while a sync has the storage and does not give way:
    // attached at once, there for the draft, and goes with it; one that stays
    // is in storage after
    #[test]
    fn a_large_file_is_attached_while_a_sync_holds_the_storage() {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked(tmp.path());
        let bytes: Vec<u8> = (0..commonty_app_device::saves::MOST_BYTES + 5).map(|i| (i / 997) as u8).collect();
        let mut sync = Some(commonty_app_device::testing::hold_client(&d));
        let (told, done) = std::sync::mpsc::channel();
        let files = std::thread::scope(|t| {
            t.spawn(|| told.send(["a.txt", "b.txt"].map(|n| keep_file(&d, n, &bytes).unwrap())).unwrap());
            done.recv_timeout(std::time::Duration::from_secs(15)).unwrap_or_else(|_| {
                sync = None;
                panic!("it waited for the sync")
            })
        });
        let (one, two) = ("1".repeat(32), "2".repeat(32));
        let first = with_file(&d, &one, &files[0]);
        with_file(&d, &two, &files[1]);
        let here = |f: &DraftFile| attached(&d, std::slice::from_ref(f)).is_ok_and(|a| a[0].bytes == bytes);
        assert!(here(&files[0]) && here(&files[1]));
        assert!(open(&d, &two).unwrap().get("problem").is_none());
        remove(&d, &one, &first).unwrap();
        assert!(!here(&files[0]) && here(&files[1]), "gone with its draft alone");
        drop(sync);
        let at = files.each_ref().map(|f| stored(f).unwrap());
        let there = || d.with_client(|c| Ok(at.each_ref().map(|n| c.resolve(n).is_ok()))).unwrap();
        for _ in 0..200 {
            if there()[1] && !saves(&d).held(&at[1]) { break; }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(there(), [false, true]);
        assert!(here(&files[1]));
    }

    // The version before kept an attached file by the hash of its bytes, and
    // its drafts name it by nothing else
    #[test]
    fn a_draft_of_the_version_before_keeps_its_text_and_its_file() {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked(tmp.path());
        let (id, hash) = ("3".repeat(32), blake3::hash(b"a note").to_hex().to_string());
        d.with_client_mut(|c| c.put(&format!("mail/drafts-files/{hash}"), b"a note").map(drop).map_err(|e| e.to_string())).unwrap();
        let old = format!(r#"{{"to":"bob","subject":"","body":"half written","files":[{{"name":"a.txt","mime":"text/plain","size":6,"hash":"{hash}"}}],"at":1}}"#);
        saves(&d).save(&name_of(&id).unwrap(), old.as_bytes(), None).unwrap();
        let shown = open(&d, &id).unwrap();
        assert_eq!(shown["body"], "half written");
        let files: Vec<DraftFile> = serde_json::from_value(shown["files"].clone()).unwrap();
        assert_eq!(attached(&d, &files).unwrap()[0].bytes, b"a note");
        // typed on here, then let go: the file goes with it
        let on = shown["stamp"].as_str().unwrap();
        let now = save(&d, &id, &DraftText { body: "written".into(), files: files.clone(), ..DraftText::default() }, Some(on)).unwrap();
        assert_eq!(attached(&d, &files).unwrap()[0].bytes, b"a note");
        remove(&d, &id, now["stamp"].as_str().unwrap()).unwrap();
        assert!(saves(&d).stamp(&stored(&files[0]).unwrap()).unwrap().is_none(), "nothing names it now");
    }

    // Whoever has the disk and a copy of a file cannot tell that it was
    // attached: neither its hash nor a name made from it is anywhere
    #[test]
    fn nothing_on_the_disk_is_named_after_an_attached_files_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked(tmp.path());
        let bytes = b"a file others have too";
        let file = keep_file(&d, "a.txt", bytes).unwrap();
        with_file(&d, &"1".repeat(32), &file);
        let hash = blake3::hash(bytes).to_hex().to_string();
        let made = [hash.clone(), blake3::hash(format!("mail/drafts-files/{hash}").as_bytes()).to_hex()[..32].to_string()];
        let mut left = vec![tmp.path().to_path_buf()];
        let mut seen = 0;
        while let Some(p) = left.pop() {
            if p.is_dir() {
                left.extend(std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
                continue;
            }
            seen += 1;
            let kept = std::fs::read(&p).unwrap();
            for m in &made {
                assert!(!p.to_string_lossy().contains(m.as_str()), "{} is named after it", p.display());
                assert!(!kept.windows(m.len()).any(|w| w == m.as_bytes()), "{} says it", p.display());
            }
        }
        assert!(seen > 3);
        assert_ne!(stored(&keep_file(&d, "a.txt", bytes).unwrap()), stored(&file), "the same file twice has two names");
    }
}

// A draft typed on, and one discarded, by an app that ends at every step
#[cfg(unix)]
#[test]
fn a_draft_is_there_whichever_step_the_app_ends_at() {
    use commonty_app_core::commands::DraftText;
    use commonty_app_device::testing::ended_at_every_step;
    use commonty_app_device::device::Device;
    crate::register();
    const ID: &str = "00112233445566778899aabbccddeeff";
    let open = |d: &Device| crate::drafts::open(d, ID);
    let typed = |d: &Device, body: &str| -> Result<(), String> {
        let on = open(d)?["stamp"].as_str().map(String::from);
        let r = crate::drafts::save(d, ID, &DraftText { to: "bob".into(), body: body.into(), ..DraftText::default() }, on.as_deref())?;
        r["stamp"].as_str().map(drop).ok_or(r.to_string())
    };
    let shows = |d: &Device| {
        let v = open(d).unwrap();
        format!("{} {} {}", v["body"], v["others"].as_array().map_or(0, Vec::len), crate::drafts::list(d).unwrap().len())
    };
    let before = |d: &Device| typed(d, "Dear").unwrap();
    ended_at_every_step(&before, &|d| typed(d, "Dear Bob"), &shows);
    ended_at_every_step(
        &before,
        &|d| {
            let on = open(d)?["stamp"].as_str().map(String::from).ok_or("no draft")?;
            crate::drafts::remove(d, ID, &on)
        },
        &shows,
    );
}

// a forward locked before its files were in: the draft names the message they
// are of, until it is saved with them; one of an older version names none
#[test]
fn a_draft_whose_files_are_missing_says_so_until_they_are_in() {
    let whole = |files_of: Option<&str>| serde_json::to_value(DraftText { subject: "Fwd: x".into(), files_of: files_of.map(Into::into), ..Default::default() }).unwrap();
    assert_eq!(whole(Some("2"))["filesOf"], "2");
    assert!(whole(None).get("filesOf").is_none(), "saved as before");
    let old: DraftText = serde_json::from_str(r#"{"to":"bob","subject":"s","body":"b","files":[]}"#).unwrap();
    assert_eq!(old.files_of, None);
}

// an older version opens a draft whole or not at all
#[test]
fn a_draft_with_more_than_a_to_is_not_for_older_versions_and_a_plain_one_is_as_before() {
    let plain = DraftText { to: "bob".into(), subject: "Garden".into(), body: "at ten".into(), files: vec![DraftFile { id: String::new(), name: "a.txt".into(), mime: "text/plain".into(), size: 1, hash: "ab".repeat(32) }], ..DraftText::default() };
    let had = Had { name: "bob".into(), account: "cd".into(), ..Had::default() };
    let more = [
        DraftText { cc: "carol".into(), ..plain.clone() },
        DraftText { bcc: "frank".into(), ..plain.clone() },
        DraftText { answers: Some("ef".repeat(16)), ..plain.clone() },
        DraftText { files_of: Some("ef".repeat(16)), ..plain.clone() },
        DraftText { begun: Some(Begun { words: "w".into(), had: vec![had] }), ..plain.clone() },
        DraftText { goes: true, ..plain.clone() },
        // its file is under a name of its own, which they would drop
        DraftText { files: vec![DraftFile { id: "12".repeat(16), ..plain.files[0].clone() }], ..plain.clone() },
    ];
    for t in &more {
        let bytes = encode(t).unwrap();
        assert!(older::decode(&bytes).is_none(), "an older version opens it, and saves it without the rest: {t:?}");
        assert_eq!(decode(&bytes).unwrap().text, *t);
        // saved as any other, before this form: read as it is
        let flat = serde_json::to_vec(&Draft { text: t.clone(), at: 7 }).unwrap();
        assert_eq!(decode(&flat).unwrap().text, *t);
    }
    // a form of a later version is refused here the same way
    let mut next: serde_json::Value = serde_json::from_slice(&encode(&more[0]).unwrap()).unwrap();
    next["form"] = 2.into();
    assert!(decode(&serde_json::to_vec(&next).unwrap()).is_none());
    // one of theirs, byte for byte what is saved here
    let theirs = older::encode(&older::Draft { text: older::DraftText { to: plain.to.clone(), subject: plain.subject.clone(), body: plain.body.clone(), files: plain.files.iter().map(|f| older::DraftFile { name: f.name.clone(), mime: f.mime.clone(), size: f.size, hash: f.hash.clone() }).collect() }, at: 7 });
    let read = decode(&theirs).unwrap();
    assert_eq!((&read.text, read.at), (&plain, 7));
    assert_eq!(bytes_as_saved(read).unwrap(), theirs);
}

// a phone on an older version had the draft open before Cc came to it
#[test]
fn an_older_version_that_types_on_it_takes_nothing_away() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (mut a, mut b) = two(tmp.path());
    let first = save(&a, "one", None);
    send(&mut a);
    send(&mut b);
    let open_there = stamp(&b);
    let whole = DraftText { cc: "carol".into(), body: "two".into(), ..DraftText::default() };
    folder(a.dir()).save("mail", NAME, &encode(&whole).unwrap(), Some(first)).unwrap();
    let typed = older::encode(&older::Draft { text: older::DraftText { body: "three".into(), ..Default::default() }, at: 9 });
    folder(b.dir()).save("mail", NAME, &typed, Some(open_there)).unwrap();
    for _ in 0..2 {
        send(&mut a);
        send(&mut b);
    }
    for c in [&a, &b] {
        let at = folder(c.dir());
        let read = at.read(c, "mail", NAME).unwrap().unwrap();
        let all: Vec<_> = std::iter::once(read.bytes.clone()).chain(read.others.iter().map(|o| at.bytes(c, "mail", NAME, o.stamp).unwrap())).map(|b| decode(&b).unwrap().text).collect();
        assert!(all.len() == 2 && all.contains(&whole) && all.iter().any(|t| t.body == "three"), "{all:?}");
    }
}
