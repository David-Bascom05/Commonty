//! What two people with two devices see, each story named by it. The test does
//! only what a person does: sign up with an invite, unlock, lock, save, open,
//! quit and start again, and wait. It never syncs, never hands over a key and
//! never marks anything (src/bin/two-devices-device.rs).
//!
//! A story that fails on a known fault is marked with the pull request that
//! turns it green and what failing looks like; a marked story that passes
//! fails the test, so marks go away.
#![cfg(target_os = "linux")]

use commonty_two_devices::{until, Person, World, WorldSpec};
use serde_json::{json, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

/// "Within seconds", as a person waits for it
const SOON: Duration = Duration::from_secs(30);

/// The minute the relay counts a sender's requests over
const RELAY_MINUTE: Duration = Duration::from_secs(65);

/// Long enough for the loops' turns (15 s) to be over and nothing left to say
const QUIET: Duration = Duration::from_secs(30);

/// A world, its boxes not started yet
fn world(number: u8, name: &'static str) -> World {
    World::start(WorldSpec { number, name })
}

/// David's laptop, signed up with the first invite
fn david(world: &World) -> Person {
    let mut laptop = world.device("laptop");
    laptop.sign_up(&world.first_invite, "david");
    laptop
}

/// A second member, invited by David by email as an admin does, signing up
/// with the code from their mail
fn second_member(world: &World, david: &mut Person, name: &str) -> Person {
    let email = format!("{name}@example.net");
    david.does(json!({ "do": "invite", "email": email }));
    let code = world.invite_mailed_to(&email);
    let mut phone = world.device(name);
    phone.sign_up(&code, name);
    phone
}

/// The boxes started after these people signed up, and their apps used since:
/// what the stories that are not about a new account start from
fn settled(world: &mut World, people: &mut [&mut Person]) {
    for p in people.iter_mut() {
        p.quit();
    }
    world.start_boxes();
    // this first opening is when the storage service first hears of these
    // accounts (none ran at sign-up). It spends the relay's minute
    // (RELAY_FROM) before it has heard where the boxes answer
    for p in people.iter_mut() {
        p.start();
        p.does(json!({ "do": "unlock" }));
    }
    std::thread::sleep(RELAY_MINUTE);
    // opened again, as the next day: now it hears, and reaches them directly
    for p in people.iter_mut() {
        p.reopen();
    }
}

/// David with two devices, the second approved by the first
fn two_devices(world: &mut World) -> (Person, Person) {
    let mut laptop = david(world);
    settled(world, &mut [&mut laptop]);
    let mut desktop = world.device("desktop");
    desktop.join("david", &mut laptop);
    desktop.signed_in();
    // and the same for the new one: the boxes refuse it their addresses
    // until its account is on them, and it asks again only an hour later
    // (#496). Until then it has the relay alone, 20 requests a minute, and
    // what arrives within seconds depends on the moment
    std::thread::sleep(RELAY_MINUTE);
    desktop.reopen();
    // then quiet, as when a person saves something an hour later. Right after
    // an opening, the other device's signals can make this one sync by chance,
    // which publishes an upload that otherwise waits for the hourly sync
    std::thread::sleep(QUIET);
    (laptop, desktop)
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

/// A story that fails today, and how. `mark` names the pull request that
/// turns it green, or says that none has yet. Passing, or failing otherwise,
/// fails the test
fn known(mark: &str, symptom: &str, story: impl FnOnce()) {
    match catch_unwind(AssertUnwindSafe(story)) {
        Ok(()) => panic!("this story passes now: remove its mark ({mark})"),
        Err(e) => {
            let said = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            assert!(said.contains(symptom), "marked {mark}, which expects \"{symptom}\", but it failed otherwise: {said}");
            eprintln!("KNOWN FAILURE ({mark}): {said}");
        }
    }
}

#[test]
fn a_file_saved_on_one_device_is_readable_on_the_other_within_seconds() {
    known("#465", "files/note.txt opens on desktop", || {
        let mut w = world(1, "file");
        let (mut laptop, mut desktop) = two_devices(&mut w);
        let saved = laptop.does(json!({ "do": "save", "name": "files/note.txt", "text": "from the laptop" }));
        opens_on(&mut desktop, "files/note.txt", &saved, SOON);
    });
}

#[test]
fn a_photo_taken_on_one_device_shows_on_the_other_within_seconds() {
    known("#465", "the photo shows on the desktop", || {
        let mut w = world(2, "photo");
        let (mut laptop, mut desktop) = two_devices(&mut w);
        laptop.does(json!({ "do": "addPhoto", "shade": 60 }));
        until("the photo shows on the desktop", SOON, || (desktop.ask(json!({ "do": "photos" })).ok()? == 1).then_some(()));
    });
}

#[test]
fn a_big_file_is_never_listed_and_unreadable() {
    // either way it fails today: not listed in time, or listed and unreadable
    known("#465", "the big file", || {
        let mut w = world(3, "big-file");
        let (mut laptop, mut desktop) = two_devices(&mut w);
        let saved = laptop.does(json!({ "do": "save", "name": "files/big.bin", "size": 24 << 20 }));
        until("the big file opens on the desktop", Duration::from_secs(60), || {
            let size = listed(&mut desktop, "files/big.bin")?;
            // listed, so it must open, and whole
            let opened = desktop.ask(json!({ "do": "open", "name": "files/big.bin" })).unwrap_or_else(|e| panic!("the big file is listed and does not open: {e}"));
            assert_eq!((size, &opened["hash"]), (24 << 20, &saved["hash"]));
            Some(())
        });
    });
}

#[test]
fn a_sign_up_whose_first_request_is_refused_still_stores_the_account() {
    known("#465", "the storage service has the account", || {
        let mut w = world(4, "refused");
        w.start_boxes();
        w.storage_door.refuse_next("/storage/account", 1);
        let _laptop = david(&w);
        until("the storage service has the account", SOON, || w.storage_took_an_account().then_some(()));
        assert_eq!(w.storage_door.refused(), 1, "nothing was refused: the story did not happen");
    });
}

#[test]
fn mail_from_outside_reaches_a_new_member() {
    // #475 has the mail arrive, but a box looks for new members only every
    // 5 minutes, and no open pull request changes that
    known("#475, and still up to 5 minutes until a box looks for new members", "the mail is in ann's inbox", || {
        let mut w = world(5, "new-mail");
        let mut laptop = david(&w);
        let mut phone = second_member(&w, &mut laptop, "ann");
        settled(&mut w, &mut [&mut laptop, &mut phone]);
        w.mail_from_outside("ann@commonty.org", "Your order");
        until("the mail is in ann's inbox", SOON, || {
            let subjects = phone.ask(json!({ "do": "mail" })).ok()?;
            subjects.as_array()?.iter().any(|s| s == "Your order").then_some(())
        });
    });
}

#[test]
fn a_shared_file_reaches_a_second_account() {
    known("homes: #481 and #496 do not yet turn it green", "ann reads the shared file", || {
        let mut w = world(6, "shared");
        let mut david = david(&w);
        let mut ann = second_member(&w, &mut david, "ann");
        settled(&mut w, &mut [&mut david, &mut ann]);
        let org = david.does(json!({ "do": "org", "action": { "do": "found", "name": "bascoms", "kind": "family" } }));
        let id = org["id"].as_str().expect("the family's record").to_string();
        david.does(json!({ "do": "org", "action": { "do": "add", "id": id, "username": "ann", "role": "member", "pin": "654321" } }));
        until("ann sees the family", SOON, || {
            let list = ann.ask(json!({ "do": "org", "action": { "do": "list" } })).ok()?;
            (!list.as_array()?.is_empty()).then_some(())
        });
        david.does(json!({ "do": "sharedSave", "record": id, "name": "files/plan.txt", "text": "for the family" }));
        until("ann reads the shared file", SOON, || {
            let files = ann.ask(json!({ "do": "sharedFiles", "record": id })).ok()?;
            let file = files.as_array()?.iter().find(|f| f["name"] == "files/plan.txt")?;
            let text = ann.ask(json!({ "do": "sharedOpen", "record": id, "name": "files/plan.txt", "thing": file["thing"] })).ok()?;
            (text == "for the family").then_some(())
        });
    });
}

#[test]
fn a_save_survives_quitting_right_after_it() {
    known("#465", "files/quick.txt opens on desktop", || {
        let mut w = world(7, "quit");
        let (mut laptop, mut desktop) = two_devices(&mut w);
        let saved = laptop.does(json!({ "do": "save", "name": "files/quick.txt", "text": "saved, then quit" }));
        laptop.reopen();
        opens_on(&mut desktop, "files/quick.txt", &saved, SOON);
    });
}

#[test]
fn files_stay_readable_with_one_box_away() {
    known("homes: #481 and #496 do not yet turn it green", "files/away.txt opens on desktop", || {
        let mut w = world(8, "box-away");
        let (mut laptop, mut desktop) = two_devices(&mut w);
        w.unplug("a");
        let saved = laptop.does(json!({ "do": "save", "name": "files/away.txt", "text": "while a box is away" }));
        opens_on(&mut desktop, "files/away.txt", &saved, Duration::from_secs(60));
    });
}

#[test]
fn saved_files_are_safe_against_losing_a_home() {
    known("homes: #481 and #496 do not yet turn it green", "the app holds the files safe against losing a home", || {
        let mut w = world(9, "home-safe");
        let mut laptop = david(&w);
        settled(&mut w, &mut [&mut laptop]);
        laptop.does(json!({ "do": "save", "name": "files/keep.txt", "text": "keep" }));
        until("the app holds the files safe against losing a home", SOON, || {
            (laptop.ask(json!({ "do": "homeSafe" })).ok()? == true).then_some(())
        });
    });
}

#[test]
fn a_person_who_just_signed_up_adds_their_second_device() {
    known("no pull request yet", "the desktop signed in", || {
        let mut w = world(10, "just-signed-up");
        w.start_boxes();
        let mut laptop = david(&w);
        let mut desktop = w.device("desktop");
        desktop.join("david", &mut laptop);
        desktop.signed_in();
    });
}
