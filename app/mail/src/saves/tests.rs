use super::*;
use commonty_storage::boxes::MemStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::finish_join;
use std::io::BufRead;
use std::sync::Arc;

fn rec(i: usize) -> BoxRec {
    BoxRec { place: i as u64 + 1, path: format!("mem:{}", i + 1), region: format!("r{i}"), home: format!("h{i}"), name: format!("b{i}") }
}

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        let r = rec(i);
        c.attach(r.place, &r.region, &r.home, &r.name, b.clone());
    }
}

// a device of the account: its storage client and its app folder
struct Dev {
    c: Client,
    app: PathBuf,
}

impl Dev {
    fn saves(&self) -> Saves {
        Saves::new(&self.app, "mail")
    }

    fn save(&self, text: &str, on: Option<&Stamp>) -> Stamp {
        self.saves().save_now(NAME, text.as_bytes(), on).unwrap()
    }

    fn read(&self) -> Option<Text> {
        self.saves().read(&self.c, NAME).unwrap()
    }

    fn texts(&self) -> Vec<String> {
        self.saves().peek(&self.c, NAME).unwrap().into_iter().map(|t| t.0).collect()
    }

    fn send(&mut self) {
        let s = self.saves();
        s.push(&mut self.c).unwrap();
        self.c.sync().unwrap();
    }

    fn take(&mut self) {
        self.c.sync().unwrap();
    }
}

const NAME: &str = "mail/drafts/0123456789abcdef0123456789abcdef";

// a laptop and a phone it approved, one account over shared boxes, each unlocked once
fn two(dir: &Path) -> (Dev, Dev) {
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    let (mut a, _) = Client::init(&dir.join("laptop"), "laptop").unwrap();
    a.clock = Some(1_000_000);
    attach(&mut a, &boxes);
    a.sync().unwrap();
    let phone = dir.join("phone");
    let code = commonty_storage::client::request_join(&phone, "phone", boxes[0].clone(), &rec(0)).unwrap();
    a.approve(&code.to_lowercase()).unwrap();
    let (mut b, _) = finish_join(&phone, boxes[0].clone()).unwrap();
    b.clock = Some(1_000_000);
    attach(&mut b, &boxes);
    b.sync().unwrap();
    a.sync().unwrap();
    let a = Dev { c: a, app: dir.join("laptop-app") };
    let b = Dev { c: b, app: dir.join("phone-app") };
    keep_keys(&a.app, &a.c);
    keep_keys(&b.app, &b.c);
    (a, b)
}

fn one(dir: &Path) -> Dev {
    two(dir).0
}

#[test]
fn a_save_needs_no_key_that_can_read_and_no_network() {
    let tmp = tempfile::TempDir::new().unwrap();
    let a = one(tmp.path());
    // as when locked: the save takes no client at all
    let first = Saves::new(&a.app, "mail").save_now(NAME, b"Dear Bob", None).unwrap();
    Saves::new(&a.app, "mail").save_now(NAME, b"Dear Bob, the", Some(&first)).unwrap();
    let read = a.read().unwrap();
    assert_eq!((read.text.as_str(), read.others.len()), ("Dear Bob, the", 0));
    // what this device keeps is sealed
    for f in std::fs::read_dir(a.app.join("saves/mail")).unwrap().flatten() {
        if f.path().extension().is_some_and(|e| e != "on") {
            let kept = std::fs::read(f.path()).unwrap();
            assert!(!kept.windows(8).any(|w| w == b"Dear Bob"), "{:?}", f.path());
        }
    }
}

#[test]
fn nothing_is_saved_before_the_first_unlock_outside_mail_or_past_a_megabyte() {
    let tmp = tempfile::TempDir::new().unwrap();
    let s = Saves::new(tmp.path(), "mail");
    assert_eq!(s.save_now(NAME, b"x", None), Err(NotSaved::NeverUnlocked));
    let a = one(tmp.path());
    let s = a.saves();
    for name in ["files/a", "mail/../a", "mail/", "mail//a", "mail"] {
        assert!(matches!(s.save_now(name, b"x", None), Err(NotSaved::Refused(_))), "{name}");
    }
    assert_eq!(s.save_now(NAME, &vec![b'a'; MOST + 1], None), Err(NotSaved::TooLarge));
    assert_eq!(a.read(), None);
}

// run by the test below in a process of its own, to be killed mid-save
#[test]
fn saves_until_killed() {
    let Ok(app) = std::env::var("COMMONTY_SAVES_UNTIL_KILLED") else { return };
    let s = Saves::new(Path::new(&app), "mail");
    let mut on: Option<Stamp> = None;
    for i in 0.. {
        let text = format!("{i} {}", "word ".repeat(20_000));
        on = Some(s.save_now(NAME, text.as_bytes(), on.as_ref()).unwrap());
        println!("saved {i}");
    }
}

#[test]
fn killed_at_any_moment_the_last_save_that_returned_is_there_whole() {
    let tmp = tempfile::TempDir::new().unwrap();
    let a = one(tmp.path());
    for round in 0..8 {
        let app = a.app.join(format!("killed-{round}"));
        keep_keys(&app, &a.c);
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["saves::tests::saves_until_killed", "--exact", "--nocapture"])
            .env("COMMONTY_SAVES_UNTIL_KILLED", &app)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let saved = said
            .by_ref()
            .map(|l| l.unwrap())
            .filter_map(|l| l.rsplit_once("saved ").and_then(|(_, n)| n.parse::<usize>().ok()))
            .nth(round)
            .expect("the child saves");
        child.kill().unwrap();
        child.wait().unwrap();
        let text = Saves::new(&app, "mail").read(&a.c, NAME).unwrap().expect("a save is there").text;
        let (i, words) = text.split_once(' ').unwrap();
        assert!(i.parse::<usize>().unwrap() >= saved, "{i} after {saved} returned");
        assert_eq!(words, "word ".repeat(20_000), "whole");
    }
}

#[test]
fn a_draft_saved_offline_reaches_the_other_device_later_and_goes_back_and_forth() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (mut a, mut b) = two(tmp.path());
    a.save("from the laptop", None);
    // no sync: still here, and waiting
    assert_eq!(a.saves().waiting(&a.c).unwrap(), [NAME]);
    assert_eq!(a.read().unwrap().text, "from the laptop");
    a.send();
    assert_eq!(a.saves().waiting(&a.c).unwrap(), Vec::<String>::new());
    b.take();
    let on_phone = b.read().unwrap();
    assert_eq!(on_phone.text, "from the laptop");
    assert_eq!(b.saves().names(&b.c, "mail/drafts/").unwrap(), [NAME]);
    b.save("from the laptop, and the phone", Some(&on_phone.stamp));
    b.send();
    a.take();
    let back = a.read().unwrap();
    assert_eq!((back.text.as_str(), back.others.len()), ("from the laptop, and the phone", 0), "typed on it: it takes its place");
}

#[test]
fn two_devices_typing_on_one_draft_lose_neither_text() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (mut a, mut b) = two(tmp.path());
    a.save("start", None);
    a.send();
    b.take();
    let (on_a, on_b) = (a.read().unwrap().stamp, b.read().unwrap().stamp);
    a.save("start, laptop", Some(&on_a));
    std::thread::sleep(std::time::Duration::from_millis(5));
    b.save("start, phone", Some(&on_b));
    a.send();
    b.send();
    a.take();
    b.send();
    a.take();
    for d in [&a, &b] {
        assert_eq!(d.texts(), ["start, phone", "start, laptop"], "newest first, the older kept");
    }
    // the laptop, its own text now beside the newer one, types on the newer: still both
    let read = a.read().unwrap();
    a.save("start, phone, laptop again", Some(&read.stamp));
    assert_eq!(a.texts(), ["start, phone, laptop again", "start, laptop"]);
    // the person removes the other one: gone on both
    let read = a.read().unwrap();
    a.saves().remove(&a.c, NAME, &read.others[0].stamp).unwrap();
    a.send();
    b.take();
    assert_eq!(b.texts(), ["start, phone, laptop again"]);
    assert_eq!(a.texts(), b.texts());
}

#[test]
fn sent_or_discarded_goes_everywhere_but_what_was_typed_elsewhere_since_stays() {
    let tmp = tempfile::TempDir::new().unwrap();
    let (mut a, mut b) = two(tmp.path());
    a.save("to send", None);
    a.send();
    b.take();
    let held = b.read().unwrap();
    // sent from the laptop: gone on the phone, which only had it open
    let read = a.read().unwrap();
    a.saves().remove(&a.c, NAME, &read.stamp).unwrap();
    a.send();
    b.take();
    assert_eq!((a.read(), b.read()), (None, None));
    // and a stale device's copy does not bring it back
    b.send();
    a.take();
    assert_eq!(a.read(), None);
    // but what the phone types on it afterwards is new text, and stays
    b.save("to send, and more", Some(&held.stamp));
    b.send();
    a.take();
    assert_eq!(a.texts(), ["to send, and more"]);
}

#[test]
fn a_second_window_is_told_the_text_changed() {
    let tmp = tempfile::TempDir::new().unwrap();
    let a = one(tmp.path());
    let first = a.save("one", None);
    a.save("one two", Some(&first));
    assert_eq!(a.saves().save_now(NAME, b"one three", Some(&first)), Err(NotSaved::Changed));
    assert_eq!(a.saves().save_now(NAME, b"other", None), Err(NotSaved::Changed));
    // it reads, and keeps both: typed on nothing of what is there
    a.save("one three", Some(&Stamp::new()));
    assert_eq!(a.texts(), ["one three", "one two"]);
}
