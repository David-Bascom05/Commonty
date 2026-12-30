// The first words in the list on a whole device (words.rs): filled in behind
// a look, from what is read anyway, and gone with their message
use super::*;
use crate::lists::tests::take;
use crate::mail::message_file;
use crate::words::{Words, WORDS};
use commonty_mail::index::Entry;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

fn known(d: &Device) -> BTreeMap<String, String> {
    crate::drafts::saves(d).record::<Words>(WORDS).unwrap().map(|w| w.words.clone()).unwrap_or_default()
}

fn until(d: &Device, is: impl Fn(&BTreeMap<String, String>) -> bool) -> BTreeMap<String, String> {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        d.list_mail(&MailFilter::default()).unwrap();
        let now = known(d);
        if is(&now) || Instant::now() > end {
            return now;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_look_at_the_list_fills_them_in_and_a_deleted_message_takes_its_own_along() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (d, _) = w.member("ann");
    let all: Vec<Entry> = d.with_client_mut(|c| {
        Ok((1..=250).map(|n| take(c, n)).collect())
    }).unwrap();
    let words = until(&d, |w| w.len() == 250);
    assert_eq!(words.len(), 250);
    assert_eq!(words[&all[6].id], "body 7");
    let start = |id: &str| d.list_mail(&MailFilter::default()).unwrap().0.into_iter().find(|e| e.id == id).map(|e| e.start);
    assert_eq!(start(&all[6].id).as_deref(), Some("body 7"));
    // one that came since is met by the next look
    let late = d.with_client_mut(|c| Ok(take(c, 300))).unwrap();
    assert_eq!(until(&d, |w| w.contains_key(&late.id)).get(&late.id).map(String::as_str), Some("body 300"));
    d.with_client_mut(|c| c.delete(&message_file(&all[6])).map(drop).map_err(|e| e.to_string())).unwrap();
    let left = until(&d, |w| !w.contains_key(&all[6].id));
    assert!(!left.contains_key(&all[6].id));
    assert_eq!(left.len(), 250);
}

#[test]
fn an_opened_message_has_its_words_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (d, _) = w.member("ann");
    let one = d.with_client_mut(|c| Ok(take(c, 1))).unwrap();
    d.mail(&Mail::Open { id: one.id.clone(), quietly: true }).unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    // no look at the list: from the message opened alone
    while known(&d).is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(known(&d).get(&one.id).map(String::as_str), Some("body 1"));
}

// The file's newest version on a box alone (another device wrote it, and it is
// too large to be kept): the list is drawn without it, which is read behind
#[test]
fn the_list_does_not_wait_for_words_that_are_not_here() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (d, _) = w.member("ann");
    let mut random = vec![0u8; 5 << 20];
    getrandom::getrandom(&mut random).unwrap();
    let one = d.with_client_mut(|c| {
        let one = take(c, 1);
        let mut all: BTreeMap<String, String> = random.chunks(50).enumerate().map(|(i, b)| (format!("{i:040}"), hex::encode(b))).collect();
        all.insert(one.id.clone(), "from the other device".into());
        crate::words::add(c, all);
        c.sync().map_err(|e| e.to_string())?;
        for _ in 0..50 {
            c.reclaim_cache();
        }
        assert!(!c.is_here(WORDS), "it is here");
        Ok(one)
    }).unwrap();
    let start = || d.list_mail(&MailFilter::default()).unwrap().0.into_iter().find(|e| e.id == one.id).unwrap().start;
    assert_eq!(start(), "", "it was waited for");
    let end = Instant::now() + Duration::from_secs(20);
    while start().is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(start(), "from the other device");
}

#[test]
fn mail_has_its_words_as_it_comes_in_and_as_it_is_sent() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let ((ann, ann_box), (bob, _)) = (w.member("ann"), w.member("bob"));
    pump(&w.svc, &w.mail, now());
    arrives(&w.mail, "a prize");
    ann.test_box_fetch(&ann_box);
    // (no look at the list, which would find them itself)
    ann.mail(&Mail::TakeIn).unwrap();
    assert_eq!(known(&ann).into_values().collect::<Vec<_>>(), ["welcome ann, here is your casino prize"]);
    bob.send_plain("ann", "hello", "Tuesday at nine then", None).unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while known(&bob).is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(known(&bob).into_values().collect::<Vec<_>>(), ["Tuesday at nine then"]);
}

// while a sync has the storage, what is learned of a message shows at once
#[test]
fn an_opened_message_shows_its_words_during_a_sync() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (d, _) = w.member("ann");
    let one = d.with_client_mut(|c| Ok(take(c, 1))).unwrap();
    crate::words::here(&d);
    let start = || d.list_mail(&MailFilter::default()).unwrap().0.into_iter().find(|e| e.id == one.id).unwrap().start;
    d.with_client_away(|_| {
        d.mail(&Mail::Open { id: one.id.clone(), quietly: true }).unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while start() != "body 1" {
            assert!(Instant::now() < end, "not shown while the sync goes on");
            std::thread::sleep(Duration::from_millis(20));
        }
    })
    .unwrap();
}
