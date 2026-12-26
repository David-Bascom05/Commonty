//! Going back to the version before, with saves still waiting: that version
//! opens the folder, takes in what a person typed and leaves alone the saves
//! it cannot read; the next start of this one has all of it.
//!
//! `tests/data/back` is a folder `fill` made, which the version before then
//! opened, worked in and locked: `write.md` there says how
use crate::device::Device;
use crate::example_app::register_mail;
use crate::saves::{folder, FOLDER};
use crate::testing::{again, alone, hold_client, PIN};
use commonty_app_core::lock::Why;
use std::collections::BTreeSet;
use std::path::Path;

const TYPED: &str = "mail/drafts/typed";
const NEW: &str = "mail/drafts/new";
const GONE: &str = "mail/drafts/gone";
const WORDS: &str = "mail/words";
const FILE: &str = "mail/written";
const HIDDEN: &str = ".commonty/mail/written";
const ONCE: &str = "mail/once";

fn give(d: &Device) {
    d.with_client_mut(|c| Ok(folder(&d.storage_dir()).give(c, true))).unwrap();
}

// words, each side's kept, and those one side took off gone
fn join(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let words = |b: &[u8]| -> Option<BTreeSet<String>> { Some(std::str::from_utf8(b).ok()?.split_whitespace().map(String::from).collect()) };
    let (base, a, b) = (words(base.unwrap_or_default())?, words(a)?, words(b)?);
    let kept = a.union(&b).filter(|w| !base.contains(*w) || (a.contains(*w) && b.contains(*w)));
    Some(kept.cloned().collect::<Vec<_>>().join(" ").into_bytes())
}

fn add(d: &Device, word: &str) {
    d.saves("mail").update_joined(WORDS, join, &mut |now| Ok(join(None, now.unwrap_or_default(), word.as_bytes()))).unwrap();
}

fn text(d: &Device, name: &str) -> Option<String> {
    let t = d.saves("mail").read(name).unwrap()?;
    assert_eq!(t.others, [], "{name}");
    Some(String::from_utf8(t.bytes).unwrap())
}

// a record, as every change to it finds it: joined
fn words(d: &Device) -> Option<String> {
    d.saves("mail").update_joined(WORDS, join, &mut |_| Ok(None)).unwrap().map(|b| String::from_utf8(b).unwrap())
}

// Every kind of save there is, waiting: a sync has the client, then the lock
fn fill(dir: &Path) {
    register_mail();
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    let s = d.saves("mail");
    let typed = s.save(TYPED, b"Dear", None).unwrap();
    s.save(GONE, b"never mind", None).unwrap();
    add(&d, "stored");
    give(&d);
    let sync = hold_client(&d);
    let typed = s.save(TYPED, b"Dear Bob", Some(typed)).unwrap();
    s.remove(GONE, s.stamp(GONE).unwrap().unwrap()).unwrap();
    add(&d, "waiting");
    s.write(FILE, b"written too").unwrap();
    s.write(HIDDEN, b"written").unwrap();
    s.grow(ONCE, b"once".to_vec(), None).unwrap().1.recv().unwrap().unwrap();
    // the client is not given back before the lock: nothing goes on its way
    let f = folder(&d.storage_dir());
    let locks = { let d = d.clone(); std::thread::spawn(move || d.lock(Why::Asked)) };
    while d.sitting().is_some() {
        std::thread::yield_now();
    }
    drop(sync);
    locks.join().unwrap();
    f.save("mail", TYPED, b"Dear Bob, thursday", Some(typed)).unwrap();
    f.save("mail", NEW, b"typed last", None).unwrap();
}

// what each save's file says it is, where the version before reads it
fn kinds(dir: &Path) -> Vec<u8> {
    let mut all: Vec<u8> = std::fs::read_dir(dir.join(crate::device::STORAGE).join(FOLDER)).unwrap().map(|e| std::fs::read(e.unwrap().path()).unwrap()[8]).collect();
    all.sort();
    all
}

// All of it is there, and once
fn whole(d: &Device, record: &str) {
    let all = || {
        assert_eq!(text(d, TYPED).as_deref(), Some("Dear Bob, thursday"));
        assert_eq!(text(d, NEW).as_deref(), Some("typed last"));
        assert_eq!(text(d, GONE), None);
        assert_eq!(words(d).as_deref(), Some(record));
        assert_eq!(text(d, FILE).as_deref(), Some("written too"));
        assert_eq!(text(d, HIDDEN).as_deref(), Some("written"));
        assert_eq!(text(d, ONCE).as_deref(), Some("once"));
    };
    all();
    give(d);
    all();
    assert!(d.saves_waiting().iter().all(|w| w.name.is_some()));
}

#[test]
fn what_waits_is_all_there_at_the_next_start() {
    // made for the version before to open (tests/data/back/write.md)
    if let Ok(out) = std::env::var("DATA_OUT") {
        fill(Path::new(&out));
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    fill(tmp.path());
    // texts, files written whole among them, and removals it takes in (0 and
    // 1), but for one in an app's hidden folder; the others it refuses. What
    // it does not take it leaves
    assert_eq!(kinds(tmp.path()), [0, 0, 0, 0, 1, 0x10, 0x20]);
    let d = again(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    whole(&d, "stored waiting");
}

#[test]
fn going_back_to_the_version_before_with_saves_waiting_loses_nothing() {
    register_mail();
    let tmp = tempfile::tempdir().unwrap();
    crate::e2e_upgrade::copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/back/data"), tmp.path());
    let d = again(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    // with what was changed there meanwhile
    whole(&d, "before stored waiting");
}

// A text, a removal, a record and a file, each by an app that ends at every step
#[test]
fn a_save_is_there_whichever_step_the_app_ends_at() {
    register_mail();
    let before = |d: &Device| {
        let s = d.saves("mail");
        s.save(TYPED, b"Dear", None).unwrap();
        s.write(HIDDEN, b"one").unwrap();
        add(d, "stored");
    };
    let shows = |d: &Device| format!("{:?} {:?} {:?}", text(d, TYPED), text(d, HIDDEN), words(d));
    let changes: [crate::testing::Change; 5] = [
        &|d| { let s = d.saves("mail"); s.save(TYPED, b"Dear Bob", s.stamp(TYPED)?).map(drop).map_err(|e| e.to_string()) },
        &|d| { let s = d.saves("mail"); s.remove(TYPED, s.stamp(TYPED)?.unwrap()).map_err(|e| e.to_string()) },
        &|d| d.saves("mail").update_joined(WORDS, join, &mut |now| Ok(join(None, now.unwrap_or_default(), b"new"))).map(drop),
        &|d| d.saves("mail").write(HIDDEN, b"two"),
        &|d| d.saves("mail").delete(HIDDEN),
    ];
    for change in changes {
        crate::testing::ended_at_every_step(&before, change, &shows);
    }
}

// What the release and this version wrote in one folder is there, no file twice
#[test]
fn a_folder_two_versions_worked_in_has_every_file_once() {
    crate::testing::between(|d| {
        let all = d.with_client(|c| Ok(c.list())).unwrap();
        for app in [".commonty/passwords/", "photos/", "movies/x/", ".commonty/games/", ".commonty/pages/"] {
            assert!(all.iter().any(|l| l.path.starts_with(app)), "{app}: {:?}", all.iter().map(|l| &l.path).collect::<Vec<_>>());
        }
        assert!(all.iter().all(|l| !l.conflict));
        assert_eq!(d.saves_waiting(), []);
    });
}
