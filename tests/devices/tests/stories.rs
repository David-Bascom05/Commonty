//! What two people with two devices see, each story named by it. The test does
//! only what a person does: sign up with an invite, unlock, lock, save, open,
//! quit and start again, and wait. It never syncs, never hands over a key and
//! never marks anything (src/bin/two-devices-device.rs).
//!
//! All stories share one world. The stories of one person and their two devices
//! are one household's and take turns (`at_home`): every member making first
//! contact with the boxes spends the relay's 30 requests a minute a box, and
//! many at once crowd each other out by chance. Most members
//! signed up before the boxes were started (`ESTABLISHED`): what a new member
//! cannot do in their first minutes, with boxes already running, is in the
//! stories that sign up after. The stories run at once; the one that takes a
//! box away runs last.
//!
//! A story that fails on a known fault is marked with what failing looks like;
//! a marked story that passes fails the test, so marks go away. The table at
//! the end is what a person can and cannot do.
#![cfg(target_os = "linux")]

use commonty_two_devices::{until, Person, World, WorldSpec};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// "Within seconds", as a person waits for it
const SOON: Duration = Duration::from_secs(30);

const ESTABLISHED: [&str; 4] = ["finn", "fay", "ben", "rex"];

struct Fleet {
    world: World,
    /// the fleet's owner, who invites everyone else
    david: Mutex<Person>,
    /// who signed up before the boxes started, each on a laptop now closed
    established: Mutex<HashMap<&'static str, Person>>,
    /// finn's laptop and desktop, set up by whichever story comes first
    home: Mutex<Option<(Person, Person)>>,
}

impl Fleet {
    /// A new member: invited by David by email as an admin does, signing up on
    /// their laptop with the code from their mail
    fn member(&self, user: &str) -> Person {
        let laptop = self.world.device(user, "laptop");
        self.sign_up(laptop, user)
    }

    fn sign_up(&self, mut laptop: Person, user: &str) -> Person {
        let email = format!("{user}@example.net");
        self.david.lock().unwrap_or_else(PoisonError::into_inner).does(json!({ "do": "invite", "email": email }));
        laptop.sign_up(&self.world.invite_mailed_to(&email), user);
        laptop
    }

    /// An established member opening their laptop, and going on opening it
    /// until it has heard where the boxes answer
    fn settled(&self, user: &str) -> Person {
        let mut laptop = self.established.lock().unwrap_or_else(PoisonError::into_inner).remove(user).unwrap_or_else(|| panic!("{user} is not in ESTABLISHED"));
        if let Err(failed) = catch_unwind(AssertUnwindSafe(|| laptop.reaches_boxes())) {
            // for the next story that asks, to try and to say why it cannot
            self.established.lock().unwrap_or_else(PoisonError::into_inner).insert(ESTABLISHED.iter().find(|u| **u == user).expect("listed"), laptop);
            resume_unwind(failed);
        }
        laptop
    }

    /// Such a member with two devices, the second approved by the first
    fn two_devices(&self, user: &str) -> (Person, Person) {
        let mut laptop = self.settled(user);
        let mut desktop = self.world.device(user, "desktop");
        let code = desktop.join(user);
        laptop.approve(&code).unwrap_or_else(|e| panic!("{user}'s second device is not approved: {e}"));
        desktop.signed_in();
        (laptop, desktop)
    }

    /// A story on finn's two devices, both open, one story at a time
    fn at_home(&self, story: impl FnOnce(&mut Person, &mut Person)) {
        let mut home = self.home.lock().unwrap_or_else(PoisonError::into_inner);
        let (laptop, desktop) = home.get_or_insert_with(|| self.two_devices("finn"));
        // a story that failed may have left one shut
        laptop.open();
        desktop.open();
        story(laptop, desktop);
    }
}

fn listed(p: &mut Person, name: &str) -> Option<u64> {
    let files = p.ask(json!({ "do": "files" })).ok()?;
    files.as_array()?.iter().find(|f| f["name"] == name)?["size"].as_u64()
}

/// The file is listed on `on` and opens to what was saved
fn opens_on(on: &mut Person, name: &str, saved: &Value, most: Duration) {
    let end = Instant::now() + most;
    loop {
        // what the person sees last, for the failure to say
        let seen = match listed(on, name) {
            None => "it is not listed".to_string(),
            Some(_) => match on.ask(json!({ "do": "open", "name": name })) {
                Ok(got) if got["hash"] == saved["hash"] => return,
                Ok(_) => "other bytes open".to_string(),
                Err(e) => format!("it does not open: {e}"),
            },
        };
        assert!(Instant::now() < end, "not within {} s: {name} opens on {} ({seen})", most.as_secs(), on.name);
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn file(f: &Fleet) {
    f.at_home(|laptop, desktop| {
        let saved = laptop.does(json!({ "do": "save", "name": "files/note.txt", "text": "from the laptop" }));
        opens_on(desktop, "files/note.txt", &saved, SOON);
    });
}

fn photo_count(on: &mut Person) -> u64 {
    on.does(json!({ "do": "photos" })).as_u64().expect("a count")
}

fn photo(f: &Fleet) {
    f.at_home(|laptop, desktop| {
        let before = photo_count(desktop);
        laptop.does(json!({ "do": "addPhoto", "shade": 60 }));
        until("the photo shows on the desktop", SOON, || (desktop.ask(json!({ "do": "photos" })).ok()? == before + 1).then_some(()));
    });
}

fn big_file(f: &Fleet) {
    f.at_home(|laptop, desktop| {
        let saved = laptop.does(json!({ "do": "save", "name": "files/big.bin", "size": 24 << 20 }));
        until("the big file opens on the desktop", Duration::from_secs(60), || {
            let size = listed(desktop, "files/big.bin")?;
            // listed, so it must open, and whole
            let opened = desktop.ask(json!({ "do": "open", "name": "files/big.bin" })).unwrap_or_else(|e| panic!("the big file is listed and does not open: {e}"));
            assert_eq!((size, &opened["hash"]), (24 << 20, &saved["hash"]));
            Some(())
        });
    });
}

fn refused_sign_up(f: &Fleet) {
    let door = f.world.another_storage_door();
    door.refuse_next("/storage/account", 1);
    let _laptop = f.sign_up(f.world.device_through("rae", "laptop", &door), "rae");
    until("the storage service has the account", SOON, || (door.taken() > 0).then_some(()));
    assert_eq!(door.refused(), 1, "nothing was refused: the story did not happen");
}

fn mail(f: &Fleet) {
    let mut mia = f.member("mia");
    // a sender tries again while the address is new to the mail service
    until("mia's address takes mail", SOON, || f.world.mail_from_outside("mia@commonty.org", "Your order").then_some(()));
    until("the mail is in mia's inbox", SOON, || {
        let subjects = mia.ask(json!({ "do": "mail" })).ok()?;
        subjects.as_array()?.iter().any(|s| s == "Your order").then_some(())
    });
}

fn shared(f: &Fleet) {
    let mut fay = f.settled("fay");
    let mut ben = f.settled("ben");
    let org = fay.does(json!({ "do": "org", "action": { "do": "found", "name": "fays", "kind": "family" } }));
    let id = org["id"].as_str().expect("the family's record").to_string();
    fay.does(json!({ "do": "org", "action": { "do": "add", "id": id, "username": "ben", "role": "member", "pin": "654321" } }));
    until("ben sees the family", SOON, || {
        let list = ben.ask(json!({ "do": "org", "action": { "do": "list" } })).ok()?;
        (!list.as_array()?.is_empty()).then_some(())
    });
    fay.does(json!({ "do": "sharedSave", "record": id, "name": "files/plan.txt", "text": "for the family" }));
    until("ben reads the shared file", SOON, || {
        let files = ben.ask(json!({ "do": "sharedFiles", "record": id })).ok()?;
        let file = files.as_array()?.iter().find(|f| f["name"] == "files/plan.txt")?;
        let text = ben.ask(json!({ "do": "sharedOpen", "record": id, "name": "files/plan.txt", "thing": file["thing"] })).ok()?;
        (text == "for the family").then_some(())
    });
}

fn quit(f: &Fleet) {
    f.at_home(|laptop, desktop| {
        let saved = laptop.does(json!({ "do": "save", "name": "files/quick.txt", "text": "saved, then quit" }));
        laptop.reopen();
        opens_on(desktop, "files/quick.txt", &saved, SOON);
    });
}

fn home_safe(f: &Fleet) {
    f.at_home(|laptop, _| {
        laptop.does(json!({ "do": "save", "name": "files/keep.txt", "text": "keep" }));
        until("the app holds the files safe against losing a home", SOON, || (laptop.ask(json!({ "do": "homeSafe" })).ok()? == true).then_some(()));
    });
}

fn second_device_at_once(f: &Fleet) {
    let mut laptop = f.member("jo");
    let mut desktop = f.world.device("jo", "desktop");
    let code = desktop.join("jo");
    // a refused approval leaves the desktop unsigned: one symptom either way
    if let Err(e) = laptop.approve(&code) {
        eprintln!("jo's approval: {e}");
    }
    desktop.signed_in();
}

fn box_away(f: &Fleet) {
    f.at_home(|laptop, desktop| {
        // the second device has had the boxes' addresses a while: without
        // them it hears of nothing until its ten-minute sync
        desktop.reaches_boxes();
        f.world.unplug("a");
        let saved = laptop.does(json!({ "do": "save", "name": "files/away.txt", "text": "while a box is away" }));
        opens_on(desktop, "files/away.txt", &saved, SOON);
    });
}

fn ten_devices(f: &Fleet) {
    f.at_home(|first, second| ten(f, first, second));
}

fn ten(f: &Fleet, first: &mut Person, second: &mut Person) {
    let mut others = Vec::new();
    for n in 3..=10 {
        let mut next = f.world.device("finn", &format!("device{n}"));
        let code = next.join("finn");
        first.approve(&code).unwrap_or_else(|e| panic!("device {n} of ten is not approved: {e}"));
        next.signed_in();
        others.push(next);
    }
    let saved = first.does(json!({ "do": "save", "name": "files/all.txt", "text": "for every device" }));
    for (i, device) in std::iter::once(second).chain(others.iter_mut()).enumerate() {
        let n = i + 2;
        until(&format!("files/all.txt opens on device {n} of ten"), SOON, || {
            (device.ask(json!({ "do": "open", "name": "files/all.txt" })).ok()?["hash"] == saved["hash"]).then_some(())
        });
    }
    let last = others.last_mut().expect("eight more");
    let back = last.does(json!({ "do": "save", "name": "files/tenth.txt", "text": "from the tenth" }));
    until("what the tenth device saved opens on the first", SOON, || {
        (first.ask(json!({ "do": "open", "name": "files/tenth.txt" })).ok()?["hash"] == back["hash"]).then_some(())
    });
}

/// The second device shut while the first goes on. The clock does not move:
/// what only a week's passing would do (something expiring) is not tried
fn a_week_away(f: &Fleet) {
    f.at_home(a_week);
}

fn a_week(laptop: &mut Person, desktop: &mut Person) {
    let old = laptop.does(json!({ "do": "save", "name": "files/week.txt", "text": "before the week" }));
    opens_on(desktop, "files/week.txt", &old, SOON);
    let photos = photo_count(desktop);
    desktop.quit();
    let new = laptop.does(json!({ "do": "save", "name": "files/week.txt", "text": "after the week" }));
    let more: Vec<_> = (1..=20).map(|i| (format!("files/day-{i}.txt"), laptop.does(json!({ "do": "save", "name": format!("files/day-{i}.txt"), "text": format!("day {i}") })))).collect();
    let big = laptop.does(json!({ "do": "save", "name": "files/film.bin", "size": 20_000_000, "seed": 7 }));
    laptop.does(json!({ "do": "addPhoto", "shade": 200 }));
    // the laptop is shut too before the desktop is opened again: what it
    // missed it gets from the boxes alone
    laptop.quit();
    desktop.reopen();
    opens_on(desktop, "files/week.txt", &new, SOON);
    for (name, saved) in &more {
        opens_on(desktop, name, saved, SOON);
    }
    opens_on(desktop, "files/film.bin", &big, SOON);
    until("the photo taken meanwhile shows", SOON, || (desktop.ask(json!({ "do": "photos" })).ok()? == photos + 1).then_some(()));
    laptop.open();
}

fn removed_member(f: &Fleet) {
    let mut rex = f.settled("rex");
    let saved = rex.does(json!({ "do": "save", "name": "files/mine.txt", "text": "rex's own" }));
    let entry = |david: &mut Person| {
        let members = david.does(json!({ "do": "admin", "action": { "do": "members" } }));
        members["members"].as_array().or(members.as_array()).unwrap_or_else(|| panic!("no members listed: {members}")).iter().find(|m| m["name"] == "rex").cloned()
    };
    {
        let mut david = f.david.lock().unwrap_or_else(PoisonError::into_inner);
        let key = entry(&mut david).expect("rex is listed")["key"].as_str().expect("a key").to_string();
        david.does(json!({ "do": "admin", "action": { "do": "remove", "key": key } }));
        until("the owner sees rex removed", SOON, || {
            entry(&mut david).is_none_or(|m| !m["exportDeadline"].is_null()).then_some(())
        });
    }
    // thirty days to take their own out: it still opens, after closing the app
    rex.reopen();
    until("the removed member still opens what they saved", SOON, || {
        (rex.ask(json!({ "do": "open", "name": "files/mine.txt" })).ok()?["hash"] == saved["hash"]).then_some(())
    });
}

/// A story, and if it fails today, what failing looks like
struct Story {
    name: &'static str,
    red: Option<&'static str>,
    run: fn(&Fleet),
}

const AT_ONCE: &[Story] = &[
    Story { name: "a file saved on one device opens on the other within seconds", red: None, run: file },
    Story { name: "a photo shows on the other device", red: None, run: photo },
    Story { name: "a big file is never listed and unreadable", red: None, run: big_file },
    Story { name: "a sign-up with its first request refused still stores the account", red: None, run: refused_sign_up },
    // a box's mail program looks for new members every 5 minutes (LOG_EVERY)
    Story { name: "mail from outside reaches a new member", red: Some("the mail is in mia's inbox"), run: mail },
    // no box accepts the shared manifest; why is not known
    Story { name: "a shared file reaches a second account", red: Some("ben reads the shared file"), run: shared },
    Story { name: "a save survives quitting right after it", red: None, run: quit },
    // this build leaves home-loss protection out (storage's protection.rs)
    Story { name: "saved files are safe against losing a home", red: Some("the app holds the files safe against losing a home"), run: home_safe },
    Story { name: "one person's ten devices all show a save, and the tenth's reaches the first", red: None, run: ten_devices },
    Story { name: "a device shut while the other went on catches up", red: None, run: a_week_away },
    Story { name: "a removed member still opens their own files", red: None, run: removed_member },
    // a new member's devices are refused by the Worker and boxes at first
    Story { name: "a second device added right after sign-up signs in", red: Some("the desktop signed in"), run: second_device_at_once },
];

// a box that answers nothing holds up the send, then the read, for more
// than a minute each: 174 s until the file opens, 44 s with the box's
// service stopped instead
const AFTER: &[Story] = &[Story { name: "files open with one box away", red: Some("files/away.txt opens on desktop"), run: box_away }];

/// The story's line of the table, and whether it went as marked
fn tell(story: &Story, fleet: &Fleet) -> (String, bool) {
    let began = Instant::now();
    let said = catch_unwind(AssertUnwindSafe(|| (story.run)(fleet))).err().map(|e| {
        e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default()
    });
    let (line, expected) = match (story.red, said) {
        (None, None) => ("green".to_string(), true),
        (Some(symptom), Some(said)) if said.contains(symptom) => (format!("RED    {said}"), true),
        (Some(_), None) => ("PASSES NOW: remove its mark".to_string(), false),
        (_, Some(said)) => (format!("FAILED {said}"), false),
    };
    (format!("{:>3} s  {:<66} {line}", began.elapsed().as_secs(), story.name), expected)
}

#[test]
fn stories() {
    let began = Instant::now();
    let world = World::start(WorldSpec { number: 1, name: "fleet" });
    let mut david = world.device("david", "laptop");
    david.sign_up(&world.first_invite, "david");
    let mut fleet = Fleet { world, david: Mutex::new(david), established: Default::default(), home: Default::default() };
    std::thread::scope(|s| {
        let joining: Vec<_> = ESTABLISHED.iter().map(|&user| (user, s.spawn(|| fleet.member(user)))).collect();
        for (user, person) in joining {
            let mut person = person.join().expect("a member signs up");
            person.quit();
            fleet.established.lock().unwrap().insert(user, person);
        }
    });
    fleet.world.start_boxes();
    println!("the fleet is up: {} s", began.elapsed().as_secs());
    // one story alone, by a part of its name: for looking into it
    let only = std::env::var("TWO_DEVICES_ONLY").unwrap_or_default();
    let mut table: Vec<(String, bool)> = std::thread::scope(|s| {
        let running: Vec<_> = AT_ONCE.iter().filter(|t| t.name.contains(&only)).map(|t| s.spawn(|| tell(t, &fleet))).collect();
        running.into_iter().map(|r| r.join().expect("a story's thread")).collect()
    });
    table.extend(AFTER.iter().filter(|t| t.name.contains(&only)).map(|t| tell(t, &fleet)));
    for (line, _) in &table {
        println!("{line}");
    }
    println!("the whole run: {} s", began.elapsed().as_secs());
    assert!(table.iter().all(|(_, expected)| *expected), "a story did not go as marked (the table above)");
}
