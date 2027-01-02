// Mail that is new is shown before it is saved, and a search reads a message
// that left this device from what it kept of its text (arrived.rs, texts.rs)
use super::*;
use crate::lists::tests::take;
use crate::mail::message_file;
use commonty_mail::index::Entry;
use std::time::{Duration, Instant};

fn found(d: &Device, text: &str) -> Vec<String> {
    d.list_mail(&MailFilter { text: Some(text.into()), ..Default::default() }).unwrap().0.into_iter().map(|e| e.id).collect()
}

fn texts(d: &Device) -> std::path::PathBuf {
    d.dir.join(format!("mail-search-{}", hex::encode(d.account_key().unwrap()))).join("texts")
}

fn until(what: &str, is: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !is() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn new_mail_is_shown_and_opened_while_the_list_cannot_be_written() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, ann_box) = w.member("ann");
    pump(&w.svc, &w.mail, now());
    arrives(&w.mail, "a prize");
    ann.test_box_fetch(&ann_box);
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let (lent, is_lent) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|s| {
        // something else has the client: a long sync
        s.spawn(|| ann.with_client_lent(move |_| { lent.send(()).unwrap(); wait.recv().map_err(|e| e.to_string()) }).unwrap());
        is_lent.recv().unwrap();
        let taking = s.spawn(|| ann.mail(&Mail::TakeIn).unwrap());
        let list = || ann.list_mail(&MailFilter::default()).unwrap().0;
        let end = Instant::now() + Duration::from_secs(5);
        while list().is_empty() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        let (shown, busy) = (list(), !taking.is_finished());
        let opened = shown.first().map(|e| ann.mail(&Mail::Open { id: e.id.clone(), quietly: true }));
        // a mark given meanwhile is kept with it
        let marking = shown.first().map(|e| { let id = e.id.clone(); let ann = &ann; s.spawn(move || ann.mail(&Mail::Mark { id, read: Some(true), spam: None })) });
        std::thread::sleep(Duration::from_millis(50));
        go.send(()).unwrap();
        assert_eq!(shown.iter().map(|e| (e.subject.as_str(), e.start.as_str())).collect::<Vec<_>>(), [("a prize", "welcome ann, here is your casino prize")]);
        assert!(busy, "it was saved first");
        assert!(opened.unwrap().unwrap()["text"].as_str().unwrap().contains("casino"));
        marking.unwrap().join().unwrap().unwrap();
        taking.join().unwrap();
    });
    let (list, unread) = ann.list_mail(&MailFilter::default()).unwrap();
    assert_eq!((list.len(), list[0].read, unread), (1, true, 0));
    assert!(!crate::arrived::any(&ann));
    let kept = ann.with_client(|c| crate::lists::read_index(c).map(|l| l.0.entries.len())).unwrap();
    assert_eq!(kept, 1, "and it is in the list");
}

#[test]
fn a_search_asks_no_box_for_a_message_whose_text_was_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, ann_box) = w.member("ann");
    let all: Vec<Entry> = ann.with_client_mut(|c| Ok((1..=30).map(|n| take(c, n)).collect())).unwrap();
    // kept behind a look at the list
    ann.list_mail(&MailFilter::default()).unwrap();
    until("the texts were not kept", || crate::texts::unknown(&ann, all.iter().map(|e| e.id.as_str())).is_empty());
    ann.with_client_mut(|c| {
        c.sync().map_err(|e| e.to_string())?;
        for _ in 0..50 {
            c.reclaim_cache();
        }
        assert!(!c.is_here(&message_file(&all[6])), "it is here");
        Ok(())
    }).unwrap();
    // the box is away: only what is here can answer
    let away = ann_box.with_extension("away");
    std::fs::rename(&ann_box, &away).unwrap();
    assert_eq!(found(&ann, "\"BODY 7\""), [all[6].id.clone()]);
    assert_eq!(found(&ann, "nothing says this"), [""; 0]);
    std::fs::rename(&away, &ann_box).unwrap();
    // sealed: no word of a message is on the disk
    let on_disk = std::fs::read(texts(&ann)).unwrap();
    assert!(on_disk.len() > 100 && !on_disk.windows(4).any(|w| w == b"body"));
    // damaged, the messages themselves are read, and it is made again
    std::fs::write(texts(&ann), &on_disk[..on_disk.len() / 2]).unwrap();
    assert_eq!(found(&ann, "\"body 7\""), [all[6].id.clone()]);
}

#[test]
fn a_deleted_messages_text_goes_from_the_search() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = w.member("ann");
    let all: Vec<Entry> = ann.with_client_mut(|c| Ok((1..=30).map(|n| take(c, n)).collect())).unwrap();
    ann.list_mail(&MailFilter::default()).unwrap();
    let missing = || crate::texts::unknown(&ann, all.iter().map(|e| e.id.as_str())).len();
    until("the texts were not kept", || missing() == 0);
    ann.with_client_mut(|c| c.delete(&message_file(&all[6])).map(drop).map_err(|e| e.to_string())).unwrap();
    until("its text stayed", || {
        ann.list_mail(&MailFilter::default()).unwrap();
        missing() == 1
    });
    assert_eq!(found(&ann, "\"body 7\""), [""; 0]);
    assert_eq!(found(&ann, "\"body 8\""), [all[7].id.clone()]);
}

#[test]
fn a_removed_device_keeps_no_texts_and_another_key_begins_anew() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = w.member("ann");
    let all: Vec<Entry> = ann.with_client_mut(|c| Ok((1..=30).map(|n| take(c, n)).collect())).unwrap();
    let kept = || {
        ann.list_mail(&MailFilter::default()).unwrap();
        crate::texts::unknown(&ann, all.iter().map(|e| e.id.as_str())).is_empty() && std::fs::metadata(texts(&ann)).is_ok_and(|m| m.len() > 0)
    };
    until("the texts were not kept", kept);
    // signed in again: what is there is under a key this device has no more
    let folder = texts(&ann).parent().unwrap().to_path_buf();
    ann.lock(Why::Asked);
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::create_dir(&folder).unwrap();
    commonty_storage::keys::key_in(&folder, &commonty_storage::keys::FileDeviceKey::from_secret([8; 32])).unwrap();
    ann.unlock(Some("654321")).unwrap();
    // (read by the search itself, or behind the look)
    assert_eq!(found(&ann, "\"body 7\""), [all[6].id.clone()]);
    until("the texts were not kept again", kept);
    // the account is removed: its device hears so when it asks
    let key = ann.with_client(|c| Ok(c.device_key())).unwrap();
    w.u.remove_member(&w.david, &w.laptop, &ann.account_key().unwrap()).unwrap();
    assert!(ann.check_standing(key.as_ref()).unwrap_err().contains("removed"));
    assert!(!folder.exists(), "its texts are still there");
    // and nothing brings them back
    crate::texts::add(&ann, &[("new".to_string(), "text".to_string())].into());
    assert!(!folder.exists());
}

// The app ends, or locks, after a new mail was shown and before it was saved:
// it is not lost, and there once
#[test]
fn a_mail_shown_and_not_saved_is_taken_in_again() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, ann_box) = w.member("ann");
    pump(&w.svc, &w.mail, now());
    arrives(&w.mail, "a prize");
    ann.test_box_fetch(&ann_box);
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let (lent, is_lent) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|s| {
        s.spawn(|| ann.with_client_lent(move |_| { lent.send(()).unwrap(); let _ = wait.recv(); Ok(()) }));
        is_lent.recv().unwrap();
        let taking = s.spawn(|| ann.mail(&Mail::TakeIn));
        let end = Instant::now() + Duration::from_secs(5);
        while !crate::arrived::any(&ann) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        let shown = crate::arrived::any(&ann);
        ann.lock(Why::Asked);
        go.send(()).unwrap();
        assert!(shown, "it was not shown");
        // (saved or not is seen below, from what the next sitting finds)
        let _ = taking.join().unwrap();
    });
    ann.unlock(Some("654321")).unwrap();
    assert!(!crate::arrived::any(&ann));
    let subjects = || ann.list_mail(&MailFilter::default()).unwrap().0.into_iter().map(|e| e.subject).collect::<Vec<_>>();
    assert_eq!(subjects(), [""; 0], "it was saved");
    ann.mail(&Mail::TakeIn).unwrap();
    assert_eq!(subjects(), ["a prize"]);
    ann.mail(&Mail::TakeIn).unwrap();
    assert_eq!(subjects(), ["a prize"]);
}

#[test]
fn the_one_search_finds_mail_here_and_asks_no_box() {
    use commonty_app_device::find::{find, held_to, Asked, Chip};
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, ann_box) = w.member("ann");
    let all: Vec<Entry> = ann.with_client_mut(|c| Ok((1..=30).map(|n| take(c, n)).collect())).unwrap();
    ann.list_mail(&MailFilter::default()).unwrap();
    until("the texts were not kept", || crate::texts::unknown(&ann, all.iter().map(|e| e.id.as_str())).is_empty());
    ann.mail(&Mail::MarkAll { ids: vec![all[3].id.clone()], read: None, spam: None, archived: None, trashed: Some(true) }).unwrap();
    held_to(&ann, "mail", "body", &[&all[3].id]);
    let ask = |words: &str, chips: Vec<Chip>| find(&ann, Asked { app: "mail".into(), words: words.into(), chips, by: "t".into(), turn: 1, ..Asked::default() }).unwrap();
    let ids = |words: &str| ask(words, vec![]).hits.into_iter().map(|h| h.id).collect::<Vec<_>>();
    assert_eq!(ids("\"body 7\""), [all[6].id.clone()]);
    assert_eq!(ask("body", vec![Chip { kind: "place".into(), value: "Rome".into(), n: None }]).hits.len(), 0, "another app's chip");
    // every message away, and its text lost: none is fetched as one types
    ann.with_client_mut(|c| {
        c.sync().map_err(|e| e.to_string())?;
        for _ in 0..50 {
            c.reclaim_cache();
        }
        assert!(!c.is_here(&message_file(&all[6])), "it is here");
        Ok(())
    }).unwrap();
    std::fs::write(texts(&ann), b"damaged").unwrap();
    ann.lock(Why::Asked);
    ann.unlock(Some("654321")).unwrap();
    assert_eq!(ids("\"body 7\""), [""; 0]);
    assert!(!ann.with_client(|c| Ok(c.is_here(&message_file(&all[6])))).unwrap(), "a box was asked for it");
    assert!(ann_box.exists());
}
