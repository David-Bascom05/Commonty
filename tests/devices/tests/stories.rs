//! What two people with two devices see, each story named by it. The test does
//! only what a person does: sign up with an invite, unlock, lock, save, open,
//! quit and start again, and wait. It never syncs, never hands over a key and
//! never marks anything (src/bin/two-devices-device.rs).
//!
//! All stories share one world, and each has members of its own. Most members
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
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// "Within seconds", as a person waits for it
const SOON: Duration = Duration::from_secs(30);

const ESTABLISHED: [&str; 8] = ["finn", "pia", "bo", "fay", "ben", "quin", "sol", "ava"];

struct Fleet {
    world: World,
    /// the fleet's owner, who invites everyone else
    david: Mutex<Person>,
    /// who signed up before the boxes started, each on a laptop now closed
    established: Mutex<HashMap<&'static str, Person>>,
    /// the two devices of the story that runs last, set up while the others run
    ready: Mutex<Option<(Person, Person)>>,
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
        laptop.reaches_boxes();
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
    let (mut laptop, mut desktop) = f.two_devices("finn");
    let saved = laptop.does(json!({ "do": "save", "name": "files/note.txt", "text": "from the laptop" }));
    opens_on(&mut desktop, "files/note.txt", &saved, SOON);
}

fn photo(f: &Fleet) {
    let (mut laptop, mut desktop) = f.two_devices("pia");
    laptop.does(json!({ "do": "addPhoto", "shade": 60 }));
    until("the photo shows on the desktop", SOON, || (desktop.ask(json!({ "do": "photos" })).ok()? == 1).then_some(()));
}

fn big_file(f: &Fleet) {
    let (mut laptop, mut desktop) = f.two_devices("bo");
    let saved = laptop.does(json!({ "do": "save", "name": "files/big.bin", "size": 24 << 20 }));
    until("the big file opens on the desktop", Duration::from_secs(60), || {
        let size = listed(&mut desktop, "files/big.bin")?;
        // listed, so it must open, and whole
        let opened = desktop.ask(json!({ "do": "open", "name": "files/big.bin" })).unwrap_or_else(|e| panic!("the big file is listed and does not open: {e}"));
        assert_eq!((size, &opened["hash"]), (24 << 20, &saved["hash"]));
        Some(())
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
    let (mut laptop, mut desktop) = f.two_devices("quin");
    let saved = laptop.does(json!({ "do": "save", "name": "files/quick.txt", "text": "saved, then quit" }));
    laptop.reopen();
    opens_on(&mut desktop, "files/quick.txt", &saved, SOON);
}

fn home_safe(f: &Fleet) {
    let mut sol = f.settled("sol");
    sol.does(json!({ "do": "save", "name": "files/keep.txt", "text": "keep" }));
    until("the app holds the files safe against losing a home", SOON, || (sol.ask(json!({ "do": "homeSafe" })).ok()? == true).then_some(()));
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
    let (mut laptop, mut desktop) = f.ready.lock().unwrap_or_else(PoisonError::into_inner).take().expect("ava's devices, set up with the rest");
    f.world.unplug("a");
    let saved = laptop.does(json!({ "do": "save", "name": "files/away.txt", "text": "while a box is away" }));
    opens_on(&mut desktop, "files/away.txt", &saved, SOON);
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
    Story { name: "mail from outside reaches a new member", red: Some("the mail is in mia's inbox"), run: mail },
    Story { name: "a shared file reaches a second account", red: Some("ben reads the shared file"), run: shared },
    Story { name: "a save survives quitting right after it", red: None, run: quit },
    Story { name: "saved files are safe against losing a home", red: Some("the app holds the files safe against losing a home"), run: home_safe },
    Story { name: "a second device added right after sign-up signs in", red: Some("the desktop signed in"), run: second_device_at_once },
];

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
    let mut world = World::start(WorldSpec { number: 1, name: "fleet" });
    let mut david = world.device("david", "laptop");
    david.sign_up(&world.first_invite, "david");
    let mut fleet = Fleet { world, david: Mutex::new(david), established: Default::default(), ready: Default::default() };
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
        // (a failure here is the last story's: it finds nothing ready)
        let ready = AFTER.iter().any(|t| t.name.contains(&only)).then(|| s.spawn(|| *fleet.ready.lock().unwrap_or_else(PoisonError::into_inner) = Some(fleet.two_devices("ava"))));
        let running: Vec<_> = AT_ONCE.iter().filter(|t| t.name.contains(&only)).map(|t| s.spawn(|| tell(t, &fleet))).collect();
        let table = running.into_iter().map(|r| r.join().expect("a story's thread")).collect();
        if let Some(ready) = ready {
            let _ = ready.join();
        }
        table
    });
    table.extend(AFTER.iter().filter(|t| t.name.contains(&only)).map(|t| tell(t, &fleet)));
    for (line, _) in &table {
        println!("{line}");
    }
    println!("the whole run: {} s", began.elapsed().as_secs());
    assert!(table.iter().all(|(_, expected)| *expected), "a story did not go as marked (the table above)");
}
