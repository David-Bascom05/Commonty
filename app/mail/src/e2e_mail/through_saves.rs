//! What Mail keeps goes through core's one way to save (saves.rs): with no box
//! in reach, a sync that never ends, and the app cut off right after, nothing
//! a person did is lost.
use super::away::{ann, REFUSES};
use super::several::{again, go, receive, second_of, text, ID};
use super::*;
use crate::later::LATER;
use crate::records;
use commonty_app_core::commands::MailSnooze;
use commonty_app_device::testing::hold_client;

// `f` done while a sync has the storage; then the app is cut off at once. Its
// folder as it was at that moment, started again
fn cut_after<T>(w: &World, d: Device, f: impl FnOnce(&Device) -> T) -> (T, Device) {
    let (home, copy) = (w.tmp.join("ann"), w.tmp.join("ann-cut"));
    let sync = hold_client(&d);
    let out = f(&d);
    let done = Command::new("cp").arg("-a").arg(&home).arg(&copy).status().unwrap();
    assert!(done.success());
    drop(sync);
    let boxes = d.test_boxes();
    drop(d);
    // (a thread of the app that is gone may hold its folder a moment longer)
    let folder = std::fs::File::open(home.join(commonty_app_device::device::STORAGE).join("lock")).unwrap();
    folder.lock().unwrap();
    std::fs::rename(&home, w.tmp.join("ann-gone")).unwrap();
    std::fs::rename(&copy, &home).unwrap();
    commonty_app_device::saves::folder(&home.join(commonty_app_device::device::STORAGE)).look_again();
    let d = w.device("ann", boxes);
    d.unlock(pin().as_deref().map(String::as_str)).unwrap();
    (out, d)
}

fn synced(w: &World, all: &[&Device]) {
    for _ in 0..3 {
        for d in all {
            d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
            w.sync(d);
            d.mail(&Mail::TakeIn).unwrap();
        }
    }
}

// what is in Sent, a conversation's own messages too: the list has one row of it
fn sent(d: &Device) -> Vec<Value> {
    let l = list(d, MailFilter { sent: true, ..MailFilter::default() });
    for e in l["entries"].as_array().unwrap() {
        assert!(e["conversation"].as_array().is_none_or(|c| c.len() < 2), "one mail, twice in Sent: {l}");
    }
    l["entries"].as_array().unwrap().iter().map(|e| d.mail(&Mail::Open { id: e["id"].as_str().unwrap().into(), quietly: true }).unwrap()).collect()
}

#[test]
fn a_draft_typed_with_the_box_away_is_there_after_a_cut_and_on_the_other_device() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (laptop, away) = ann(&mut w);
    let desk = second_of(&w, "ann", &laptop);
    away.go(REFUSES);
    let ((), laptop) = cut_after(&w, laptop, |d| {
        let mut on = None;
        for body in ["Dear", "Dear Bob"] {
            let saved = d.mail(&Mail::DraftSave { id: ID.into(), text: text("bob", "carol", "frank", body), on }).unwrap();
            on = saved["stamp"].as_str().map(String::from);
        }
    });
    let says = |d: &Device| {
        let v = d.mail(&Mail::DraftOpen { id: ID.into() }).unwrap();
        assert_eq!((&v["others"], d.mail(&Mail::Drafts).unwrap().as_array().unwrap().len()), (&json!([]), 1));
        ["to", "cc", "bcc", "body"].map(|k| v[k].as_str().unwrap().to_string())
    };
    assert_eq!(says(&laptop), ["bob", "carol", "frank", "Dear Bob"]);
    away.back();
    synced(&w, &[&laptop, &desk]);
    assert_eq!(says(&desk), says(&laptop));
}

#[test]
fn a_mail_sent_and_the_app_cut_off_at_once_is_in_sent_once_on_both_devices() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (laptop, _) = w.member("ann");
    let others: Vec<_> = ["bob", "carol"].map(|n| w.member(n)).into();
    let desk = second_of(&w, "ann", &laptop);
    pump(&w.svc, &w.mail, now());
    let t = text("bob", "carol", "", "at ten");
    // a sync holds up neither the mail nor its copy
    let (told, laptop) = cut_after(&w, laptop, |d| go(d, &t, super::several::keep(d, &t)).unwrap());
    assert_eq!(told, json!({ "ok": true }));
    let whole = |d: &Device| {
        let all = sent(d);
        assert_eq!((all.len(), d.mail(&Mail::Drafts).unwrap()), (1, json!([])), "once, and no draft left of it");
        assert_eq!(all[0]["people"], json!({ "to": ["bob"], "cc": ["carol"], "bcc": [] }));
        assert!(all[0]["parts"].to_string().contains("at ten"));
    };
    whole(&laptop);
    synced(&w, &[&laptop, &desk]);
    whole(&laptop);
    whole(&desk);
    for o in &others {
        receive(o);
        assert_eq!(super::sending::count(&o.0, false, "Garden"), 1);
    }
}

// The copy that names one is replaced by the one that names both, though
// storage had not even the first yet: Sent never has an entry with no message
#[test]
fn the_copy_in_sent_that_names_more_takes_the_place_of_one_that_waited() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (laptop, _) = w.member("ann");
    let others: Vec<_> = ["bob", "carol"].map(|n| w.member(n)).into();
    pump(&w.svc, &w.mail, now());
    let t = text("bob, carol", "", "", "at ten");
    let sync = hold_client(&laptop);
    crate::send::stop::after(&laptop, 2);
    assert_eq!(go(&laptop, &t, super::several::keep(&laptop, &t)).unwrap_err(), "stopped");
    // cut off once bob's copy was kept: the next try keeps it, then the one of both
    let d = laptop.clone();
    let going = std::thread::spawn(move || again(&d).unwrap());
    std::thread::sleep(std::time::Duration::from_millis(500));
    drop(sync);
    assert_eq!(going.join().unwrap(), json!({ "ok": true }));
    let all = sent(&laptop);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0]["people"]["to"], json!(["bob", "carol"]));
    others.iter().for_each(receive);
    for (d, _) in &others {
        assert_eq!(super::sending::count(d, false, "Garden"), 1);
    }
}

#[test]
fn a_label_a_snooze_and_all_that_is_set_offline_is_there_after_a_cut_and_on_the_other_device() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (laptop, away) = ann(&mut w);
    let ids: Vec<String> = (1..=3).map(|n| laptop.with_client_mut(|c| Ok(crate::lists::tests::take(c, n).id)).unwrap()).collect();
    let desk = second_of(&w, "ann", &laptop);
    synced(&w, &[&laptop, &desk]);
    let until = records::now() + 9000;
    let snooze = Mail::Snooze { emails: vec![MailSnooze { ids: vec![ids[0].clone()], until: Some(until) }] };
    away.go(REFUSES);
    let (folder, laptop) = cut_after(&w, laptop, |d| {
        d.mail(&Mail::Label { ids: vec![ids[1].clone()], label: "Garden".into(), on: true }).unwrap();
        d.mail(&Mail::LabelColour { label: "Garden".into(), colour: Some("green".into()) }).unwrap();
        d.mail(&snooze).unwrap();
        d.mail(&Mail::SignatureSave { text: "Ann".into() }).unwrap();
        d.mail(&Mail::FolderMake { name: "House".into(), within: None }).unwrap()["folder"].clone()
    });
    assert!(folder.is_string() || folder.is_object(), "{folder}");
    let says = |d: &Device| {
        let l = list(d, MailFilter::default());
        let asleep = list(d, MailFilter { snoozed: true, ..MailFilter::default() });
        let of = |l: &Value| l["entries"].as_array().unwrap().iter().map(|e| (e["id"].clone(), e["labels"].clone())).collect::<Vec<_>>();
        (of(&l), of(&asleep), l["colours"].clone(), l["folders"].clone(), l["wakes"].clone(), d.mail(&Mail::Signature).unwrap()["text"].clone())
    };
    let here = says(&laptop);
    assert_eq!((here.0.len(), &here.1[0].0, &here.4, &here.5), (2, &json!(ids[0]), &json!(until), &json!("Ann")));
    assert!(here.0.contains(&(json!(ids[1]), json!(["Garden"]))) && here.2.to_string().contains("green") && here.3.to_string().contains("House"), "{here:?}");
    away.back();
    synced(&w, &[&laptop, &desk]);
    assert_eq!(says(&laptop), here);
    assert_eq!(says(&desk), here);
}

// The record is on a box alone, and no box answers: what is put off here is
// kept beside it, and both count once it is read
#[test]
fn a_snooze_is_kept_though_the_ones_before_it_are_on_a_box_out_of_reach() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (laptop, away) = ann(&mut w);
    let ids: Vec<String> = (1..=2).map(|n| laptop.with_client_mut(|c| Ok(crate::lists::tests::take(c, n).id)).unwrap()).collect();
    let desk = second_of(&w, "ann", &laptop);
    synced(&w, &[&laptop, &desk]);
    let until = records::now() + 9000;
    let snooze = |d: &Device, id: &str| d.mail(&Mail::Snooze { emails: vec![MailSnooze { ids: vec![id.into()], until: Some(until) }] }).unwrap();
    snooze(&laptop, &ids[0]);
    laptop.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&laptop.storage_dir()).give(c, true))).unwrap();
    w.sync(&laptop);
    // the desk hears of it, and what it read is let go again
    w.sync(&desk);
    std::fs::remove_dir_all(desk.storage_dir().join("keep")).unwrap();
    assert!(desk.with_client(|c| Ok(!c.heads_of(LATER).is_empty() && !commonty_storage::merged::here(c, LATER))).unwrap(), "on the box alone");
    away.go(REFUSES);
    snooze(&desk, &ids[1]);
    away.back();
    synced(&w, &[&desk, &laptop]);
    for d in [&desk, &laptop] {
        let asleep = list(d, MailFilter { snoozed: true, ..MailFilter::default() });
        assert_eq!(asleep["entries"].as_array().unwrap().len(), 2, "{asleep}");
    }
}

// `desk` hears that `name` changed, and what it says is on the box alone,
// which does not answer
fn unread(w: &World, laptop: &Device, desk: &Device, name: &str) {
    laptop.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&laptop.storage_dir()).give(c, true))).unwrap();
    w.sync(laptop);
    w.sync(desk);
    std::fs::remove_dir_all(desk.storage_dir().join("keep")).unwrap();
    assert!(desk.with_client(|c| Ok(!c.heads_of(name).is_empty() && !commonty_storage::merged::here(c, name))).unwrap(), "on the box alone");
}

// Taken back on a device that cannot read the time: it does not go all the same
#[test]
fn a_mail_that_was_to_go_later_and_is_stopped_out_of_reach_does_not_go() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (laptop, away) = ann(&mut w);
    let desk = second_of(&w, "ann", &laptop);
    let when = records::now() + 9000;
    crate::later::send_at(&laptop, ID, "what it says", Some(when), &Default::default()).unwrap();
    unread(&w, &laptop, &desk, LATER);
    away.go(REFUSES);
    // (a second later: the later of two is what counts)
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let stopped = crate::later::send_at(&desk, ID, "what it says", None, &Default::default());
    away.back();
    synced(&w, &[&desk, &laptop]);
    for d in [&desk, &laptop] {
        assert!(stopped.is_ok() && crate::later::sends(d).is_empty(), "{stopped:?}: {:?}", crate::later::sends(d));
    }
}

// The same for a signature taken away; and the screen shows at once what was
// done to a record not read
#[test]
fn what_is_set_out_of_reach_shows_at_once_and_an_emptied_signature_stays_empty() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = world(tmp.path());
    let (laptop, away) = ann(&mut w);
    let desk = second_of(&w, "ann", &laptop);
    crate::signature::save(&laptop, "Ann, by the sea").unwrap();
    crate::later::send_at(&laptop, &"cd".repeat(16), "the first", Some(records::now() + 9000), &Default::default()).unwrap();
    unread(&w, &laptop, &desk, crate::signature::SIGNATURE);
    away.go(REFUSES);
    // (a second later: the later of two is what counts)
    std::thread::sleep(std::time::Duration::from_millis(1100));
    crate::signature::save(&desk, "").unwrap();
    crate::later::send_at(&desk, ID, "what it says", Some(records::now() + 9000), &Default::default()).unwrap();
    assert!(crate::later::sends(&desk).iter().any(|s| s.0 == ID), "not on the screen: {:?}", crate::later::sends(&desk));
    away.back();
    synced(&w, &[&desk, &laptop]);
    for d in [&desk, &laptop] {
        assert_eq!((crate::signature::shown(d).text.as_str(), crate::later::sends(d).len()), ("", 2));
    }
}

// A filter has no time to say which is newer: changed or deleted unread, the
// person is told, and what is said to be done is
#[test]
fn a_filter_changed_or_deleted_out_of_reach_is_so_or_the_person_is_told() {
    use commonty_app_core::commands::MailRule;
    for change in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let mut w = world(tmp.path());
        let (laptop, away) = ann(&mut w);
        let desk = second_of(&w, "ann", &laptop);
        let rule = |label: &str| MailRule { from: Some("shop".into()), label: Some(label.into()), ..MailRule::default() };
        let id = crate::rules::save(&laptop, None, rule("zebra")).unwrap();
        unread(&w, &laptop, &desk, crate::rules::RULES);
        away.go(REFUSES);
        let done = if change { crate::rules::save(&desk, Some(&id), rule("apple")).map(drop) } else { crate::rules::remove(&desk, &id) };
        // one that is new is kept beside those not read
        let new = crate::rules::save(&desk, None, rule("new")).unwrap();
        away.back();
        synced(&w, &[&desk, &laptop]);
        for d in [&desk, &laptop] {
            let all: std::collections::BTreeMap<_, _> = crate::rules::all(d).unwrap().into_iter().map(|r| (r.id, r.rule.label.unwrap())).collect();
            assert!(all.contains_key(&new), "{all:?}");
            let now = all.get(&id).map(String::as_str);
            assert!(if done.is_err() { now == Some("zebra") } else { now == change.then_some("apple") }, "said {done:?}, and it is {now:?}");
        }
    }
}

// With as much waiting for the boxes as core lets an app have, a mail that
// goes is in Sent all the same
#[test]
fn a_mail_sent_with_much_waiting_for_the_boxes_is_in_sent() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (laptop, _) = w.member("ann");
    let bob = w.member("bob");
    pump(&w.svc, &w.mail, now());
    let t = DraftText { body: "long ".repeat(400_000), ..text("bob", "", "", "") };
    let kept = super::several::keep(&laptop, &t);
    let saves = laptop.saves("mail");
    // room for the draft once more, and not for its copy beside it
    let (most, piece) = (commonty_app_device::saves::MOST_WAITING_BYTES, 24 << 20);
    let mut left = most - 3_000_000;
    for n in 0.. {
        let some = left.min(piece);
        if some == 0 {
            break;
        }
        saves.save(&format!("mail/fill/{n}"), &vec![7; some as usize], None).unwrap();
        left -= some;
    }
    assert_eq!(go(&laptop, &t, kept).unwrap(), json!({ "ok": true }));
    assert_eq!(sent(&laptop).len(), 1);
    let file = crate::drafts::keep_file(&laptop, "a.bin", &vec![1; 5_000_000]).unwrap();
    assert_eq!(file.size, 5_000_000);
    receive(&bob);
    assert_eq!(super::sending::count(&bob.0, false, "Garden"), 1);
}
