//! What Mail's drafts rely on from core's saves, with Mail's names and text
use super::*;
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

// A draft typed on, and one discarded, by an app that ends at every step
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
