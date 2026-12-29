// Two made-up members, two boxes' code and the users Worker as Cloudflare runs it, in
// workerd, on one made-up clock (libfaketime): every day is lived through, none is
// written in. They need all three, so they run in a check of their own
// (tests/friends-whole), each with its own clock
use super::*;
use std::io::BufRead;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicU64;

const BY: &str = "654321";

struct Whole { w: World, child: Child, clock: std::path::PathBuf, gone: AtomicU64, seq: AtomicU64, outside: std::path::PathBuf }

impl Drop for Whole { fn drop(&mut self) { drop(self.child.stdin.take()); let _ = self.child.wait(); } }

impl Whole {
    fn new(names: &[&str]) -> (Whole, Vec<Device>) {
        let clock = std::path::PathBuf::from(std::env::var("FAKETIME_TIMESTAMP_FILE").expect("on a made-up clock"));
        let tmp = tempfile::tempdir().unwrap();
        let (admin_file, admin) = commonty_app_device::testing::ssh_key(tmp.path());
        let names_key = Speaker::public(&SigningKey::from_bytes(&[77; 32]));
        let outside = tmp.path().join("outside");
        let mut child = Command::new("node").arg(format!("{}/worker.mjs", std::env::var("WHOLE").expect("tests/friends-whole"))).env("ADMIN", &admin).env("OUTSIDE", &outside).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut url = String::new();
        std::io::BufReader::new(child.stdout.take().unwrap()).read_line(&mut url).unwrap();
        let url = url.trim().trim_end_matches('/').to_string();
        assert!(url.starts_with("http://127.0.0.1:"), "{url}");
        let users = Users::http(&url, OWNER, vec![admin.clone()]);
        let first = invite_key(&new_secret().unwrap());
        commonty_app_device::testing::first_invite(&users, &admin_file, Speaker::public(&first));
        users.hold(&first, "david").unwrap();
        let laptop = SigningKey::from_bytes(&[6; 32]);
        let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let mut w = World { tmp, url, admin, names_key, boxes: vec![], users, david, laptop, spent: Default::default(), down: Default::default(), keys: Default::default(), ahead: Default::default(), recovery: Default::default(), _rt: rt };
        let people: Vec<Device> = names.iter().map(|n| w.sign_up(n)).collect();
        let accounts: Vec<[u8; 32]> = people.iter().map(|d| d.with_client(|c| Ok(c.owner())).unwrap()).collect();
        w.boxes = [31, 32].iter().map(|n| a_box(&w._rt, w.tmp.path(), *n, &accounts, true)).collect();
        for d in &people { w.reach(d); }
        let gone = std::fs::read_to_string(&clock).unwrap().trim().trim_start_matches('+').parse().unwrap();
        let x = Whole { w, child, clock, gone: AtomicU64::new(gone), seq: AtomicU64::new(1), outside };
        x.boxes();
        (x, people)
    }
    // the clock of everything here moves on: devices, boxes, workerd
    fn later(&self, secs: u64) {
        let (before, to) = (now(), self.gone.fetch_add(secs, Ordering::SeqCst) + secs);
        let part = self.clock.with_extension("part");
        std::fs::write(&part, format!("+{to}\n")).unwrap();
        std::fs::rename(part, &self.clock).unwrap();
        assert!(now() >= before + secs, "the made-up clock moves");
    }
    // what a box's own rounds do: the month's key and the stamps, at the Worker
    fn boxes(&self) {
        for (i, b) in self.w.boxes.iter().enumerate() {
            let entry = || {
                let (name, key) = (format!("box{i}"), b.key.verifying_key().to_bytes());
                let sig = ed25519_dalek::Signer::sign(&SigningKey::from_bytes(&[9; 32]), al::box_message(&name, &key, 1).as_bytes()).to_bytes();
                Some(BoxEntry { name, key, at: 1, sig })
            };
            b.people.check_due(&self.w.url, &b.key, &entry).unwrap();
        }
    }
    // one round of the post, done when this returns: a clock that moves on by a day in the
    // middle of it locks the device, and on a slow machine nothing would ever be sent
    fn post(&self, d: &Device) {
        let Some(sitting) = d.this_sitting() else { return };
        crate::post::run(&sitting);
        let busy = || sitting.memory(|h: &mut crate::Held| h.post.busy) == Some(true);
        assert!((0..3000).any(|_| !busy() || { std::thread::sleep(Duration::from_millis(10)); false }), "the post ends");
    }
    fn round(&self, on: &[&Device]) {
        for _ in 0..2 {
            for d in on { self.post(d); }
            // what else runs behind has its time too
            std::thread::sleep(Duration::from_millis(130));
            self.boxes();
        }
        self.later(61);
        for d in on { self.on(d); }
    }
    fn until(&self, on: &[&Device], what: &str, done: impl Fn() -> bool) {
        for _ in 0..60 {
            if done() { return println!("ok: {what}"); }
            self.round(on);
        }
        panic!("never: {what}\n{}", on.iter().map(|d| short(d)).collect::<Vec<_>>().join("\n"));
    }
    // `days` go by with these on
    fn days(&self, days: u64, on: &[&Device]) {
        for _ in 0..days {
            self.later(commonty_people::DAY - 2 * 61);
            // a request under way as the day passed was stale to the box
            std::thread::sleep(Duration::from_millis(30));
            for d in on { self.on(d); d.net.reset(); }
            for _ in 0..2 { self.round(on); }
        }
    }
    // day after day until it is so: what a day's rounds do not get done, for a request
    // that was stale or a device that was slow, the next day's do
    fn until_days(&self, on: &[&Device], what: &str, most: u64, done: impl Fn() -> bool) {
        for day in 0..most {
            if done() { return println!("ok: {what}, {day} days on"); }
            self.days(1, on);
        }
        panic!("never in {most} days: {what}\n{}", on.iter().map(|d| waiting(d)).collect::<Vec<_>>().join("\n"));
    }
    // `who` learns that `of` is no friend any more from no box knowing the key: once
    // 30 days have gone by since the first that said so, and not before
    fn learns(&self, on: &[&Device], who: &Device, of: &Device) {
        let (to, over) = (of.account_key().unwrap(), || friends(who).is_empty());
        let since = || crate::kept::read(who).unwrap().mine.out.iter().filter(|o| o.send.item.to == to).find_map(|o| o.unknown_since);
        // a friend is told once a month that nothing is shown (people.md), the last time perhaps
        // a minute before the other was back; a lost one would be made up for after 34 days
        self.until_days(on, "no box knows the key", 31, || since().is_some() || over());
        let since = since().filter(|_| !over());
        self.until_days(on, "the end is learnt of", 40, over);
        assert!(since.is_none_or(|t| now() >= t + commonty_people::list::ASK_LIFE), "not before its time");
    }
    fn agree(&self, on: &[&Device; 2]) {
        let same = || friends(on[0]).len() == friends(on[1]).len();
        self.until_days(on, "both or neither are friends", 80, same);
        self.days(3, on);
        assert!(same(), "and so it stays");
    }
    fn on(&self, d: &Device) {
        if d.this_sitting().is_none() || d.people(&Ask::List).is_err() { d.unlock(Some(BY)).unwrap(); self.w.reach(d); }
        d.net.reset();
    }
    fn off(&self, d: &Device) { d.lock(commonty_app_core::lock::Why::Asked); }
    fn server(&self, d: &Device, ann: &[u8; 32]) {
        use commonty_network::{book, kept};
        let controller = SigningKey::from_bytes(&[88; 32]);
        let signers = kept::Signers { owner: OWNER, admins: vec![self.w.admin.clone()], names: self.w.names_key, controller: controller.verifying_key().to_bytes() };
        let keeper = d.privnet.keeper(&d.dir, Some(signers)).unwrap();
        let p = book::Placement { owner: hex::encode(ann), name: "midgard".into(), kind: "game-server".into(), carrier: hex::encode([31; 32]), thing: commonty_accounts_guests::game_thing(ann, "midgard"), until: now() + 3600, seq: self.seq.fetch_add(1, Ordering::SeqCst), gone: false };
        keeper.take(&[kept::Rec::Placement(book::sign(&controller, &p)).encode()], now());
    }
    fn end(self) { assert!(!self.outside.exists(), "the Worker asked outside: {:?}", std::fs::read_to_string(&self.outside)); }
}
fn short(d: &Device) -> String {
    let mut v = list(d);
    let cut = |f: &mut Value| if f["picture"].is_string() { f["picture"] = json!("(a picture)") };
    cut(&mut v["face"]);
    for f in v["friends"].as_array_mut().unwrap() { cut(&mut f["face"]); }
    v.as_object_mut().unwrap().remove("links");
    v.to_string()
}
fn friends(d: &Device) -> Vec<String> { names(d, "friends") }
fn dressed(ann: &Device) {
    ann.people(&Ask::SetName { name: "Ann Lee".into() }).unwrap();
    ann.people(&Ask::SetPicture { pictures: vec![PICTURE.into()] }).unwrap();
}
fn both(d: &Device, ann: &Device) -> bool { let f = face(d, ann); f["name"] == "Ann Lee" && f["picture"].is_string() }
fn made(x: &Whole, a: &Device, b: &Device) {
    a.people(&Ask::Ask { person: id(b) }).unwrap();
    x.until(&[a, b], "the ask comes", || names(b, "asks").len() == 1);
    b.people(&Ask::Accept { person: id(a) }).unwrap();
    x.until(&[a, b], "the yes comes", || friends(a).len() == 1);
}

#[test]
#[ignore = "with the users Worker in workerd and a made-up clock: the check friends-whole"]
fn all_on() {
    let (x, p) = Whole::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    let all = [ann, ben];
    let key = ann.account_key().unwrap();
    assert_eq!(ann.people(&Ask::Find { name: "ben".into(), here: false }).unwrap()["id"], id(ben).as_str());
    made(&x, ann, ben);
    dressed(ann);
    x.until(&all, "name and picture", || both(ben, ann));
    x.server(ann, &key);
    show(ann, true);
    x.until(&all, "the server shows", || seen(ben) == ["ann midgard valheim false"]);
    join(ben);
    x.until(&all, "ben is let in", || { x.server(ann, &key); on_list(ann, ben) });
    ann.people(&Ask::Remove { person: id(ben) }).unwrap();
    assert!(!on_list(ann, ben));
    x.until(&all, "the end comes", || friends(ben).is_empty() && seen(ben).is_empty());
    assert!(friends(ann).is_empty());
    x.days(8, &all);
    assert!(friends(ben).is_empty() && friends(ann).is_empty());
    made(&x, ben, ann);
    x.until(&all, "friends again", || both(ben, ann));
    x.end();
}

#[test]
#[ignore = "with the users Worker in workerd and a made-up clock: the check friends-whole"]
fn asked_while_off() {
    let (x, p) = Whole::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    x.round(&[ann, ben]);
    x.off(ben);
    ann.people(&Ask::Ask { person: id(ben) }).unwrap();
    x.until(&[ann], "the ask is sent", || sent(ann));
    x.days(31, &[ann]);
    x.on(ben);
    for _ in 0..5 { x.round(&[ann, ben]); }
    println!("ann {}\nben {}", short(ann), short(ben));
    assert!(names(ann, "asked").is_empty(), "the ask is over for ann too");
    assert!(names(ben, "asks").is_empty());
    made(&x, ann, ben);
    x.end();
}

// ben says yes, and ann's only device is off until after the box let the yes go
#[test]
#[ignore = "with the users Worker in workerd and a made-up clock: the check friends-whole"]
fn answered_while_off() {
    let (x, p) = Whole::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    let all = [ann, ben];
    ann.people(&Ask::Ask { person: id(ben) }).unwrap();
    x.until(&all, "the ask comes", || names(ben, "asks").len() == 1);
    x.off(ann);
    ben.people(&Ask::Accept { person: id(ann) }).unwrap();
    x.until(&[ben], "the yes is sent", || sent(ben));
    x.days(31, &[ben]);
    x.on(ann);
    for _ in 0..5 { x.round(&all); }
    println!("back: ann {}\nben {}", short(ann), short(ben));
    x.agree(&all);
    if friends(ann).is_empty() { made(&x, ann, ben); }
    x.end();
}

#[test]
#[ignore = "with the users Worker in workerd and a made-up clock: the check friends-whole"]
fn shown_and_joined_while_off() {
    let (x, p) = Whole::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    let all = [ann, ben];
    let key = ann.account_key().unwrap();
    made(&x, ann, ben);
    x.off(ben);
    dressed(ann);
    x.server(ann, &key);
    show(ann, true);
    x.until(&[ann], "it is sent", || sent(ann));
    x.days(31, &[ann]);
    x.on(ben);
    x.until(&all, "ben is back and sees name, picture and server", || both(ben, ann) && seen(ben).len() == 1);
    // the friend who was off longest is told of nothing wrong
    assert_eq!((friends(ann).len(), friends(ben).len()), (1, 1));
    x.off(ann);
    join(ben);
    x.until(&[ben], "the join is sent", || sent(ben));
    x.days(31, &[ben]);
    println!("ann away 31 days: ben {} {:?}", short(ben), seen(ben));
    assert!(!both(ben, ann) && friends(ben).len() == 1);
    x.on(ann);
    x.server(ann, &key);
    x.until(&all, "all shows again", || both(ben, ann) && seen(ben).len() == 1);
    if !on_list(ann, ben) {
        println!("the join was too old: pressed again, {:?}", seen(ben));
        assert_eq!(seen(ben), ["ann midgard valheim false"], "it can be pressed again");
        join(ben);
    }
    x.until(&all, "ben is let in", || { x.server(ann, &key); on_list(ann, ben) });
    x.days(40, &all);
    assert_eq!((friends(ann).len(), friends(ben).len()), (1, 1), "and they stay friends");
    x.end();
}

// ben is off when ann ends it
#[test]
#[ignore = "with the users Worker in workerd and a made-up clock: the check friends-whole"]
fn ended_while_off() {
    let (x, p) = Whole::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    let all = [ann, ben];
    made(&x, ann, ben);
    dressed(ann);
    x.until(&all, "name and picture", || both(ben, ann));
    x.off(ben);
    ann.people(&Ask::Remove { person: id(ben) }).unwrap();
    x.until(&[ann], "the end is sent", || sent(ann));
    x.days(31, &[ann]);
    x.on(ben);
    assert_eq!(face(ben, ann), json!({}), "no old name or picture");
    x.learns(&all, ben, ann);
    x.end();
}

// ann ends it with no network, and her device is off after that
#[test]
#[ignore = "with the users Worker in workerd and a made-up clock: the check friends-whole"]
fn ended_by_one_who_is_then_off() {
    let (x, p) = Whole::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    let all = [ann, ben];
    made(&x, ann, ben);
    dressed(ann);
    x.until(&all, "name and picture", || both(ben, ann));
    ann.people(&Ask::Remove { person: id(ben) }).unwrap();
    x.off(ann);
    x.days(31, &[ben]);
    assert_eq!(face(ben, ann), json!({}));
    x.on(ann);
    x.learns(&all, ben, ann);
    x.end();
}

// ann's link is opened while her only device is off for longer than a box waits
#[test]
#[ignore = "with the users Worker in workerd and a made-up clock: the check friends-whole"]
fn link_opened_while_off() {
    let (x, p) = Whole::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    let all = [ann, ben];
    let link = ann.people(&Ask::Link).unwrap()["made"]["address"].as_str().unwrap().to_string();
    x.round(&all);
    x.off(ann);
    ben.people(&Ask::Open { link }).unwrap();
    x.until(&[ben], "the opening is sent", || sent(ben));
    x.days(31, &[ben]);
    x.on(ann);
    x.agree(&all);
    if friends(ann).is_empty() { made(&x, ann, ben); }
    x.end();
}

// a friend who is off for long is one still, with nothing set and then with a name
#[test]
#[ignore = "with the users Worker in workerd and a made-up clock: the check friends-whole"]
fn a_friend_off_for_long_stays_one() {
    let (x, p) = Whole::new(&["ann", "ben"]);
    let (ann, ben) = (&p[0], &p[1]);
    let all = [ann, ben];
    made(&x, ann, ben);
    x.off(ben);
    x.days(70, &[ann]);
    dressed(ann);
    x.days(30, &[ann]);
    x.on(ben);
    x.until(&all, "ben sees ann's name", || both(ben, ann));
    x.days(33, &all);
    assert_eq!((friends(ann).len(), friends(ben).len()), (1, 1));
    x.end();
}
