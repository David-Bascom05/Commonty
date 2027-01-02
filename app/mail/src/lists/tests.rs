// The list and the filter across devices, over real storage clients: an older
// release writing beside, unreadable files, and the one-time repair.
use super::*;
use commonty_storage::boxes::MemStore;
use commonty_storage::keys::Keys;
use std::sync::Arc;
use tempfile::TempDir;

pub(crate) fn devices(n: usize) -> (TempDir, Vec<Client>) {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(MemStore::new(1 << 40));
    let (mut first, rk) = Client::init(&dir.path().join("0"), "d0").unwrap();
    first.clock = Some(1_000_000);
    first.attach(1, "r", "h", "b", store.clone());
    first.sync().unwrap();
    let keys = Keys::from_recovery(&rk).unwrap();
    let mut out = vec![first];
    for i in 1..n {
        let mut c = Client::create(&dir.path().join(i.to_string()), &format!("d{i}"), keys.clone()).unwrap();
        c.clock = Some(1_000_000);
        c.attach(1, "r", "h", "b", store.clone());
        c.sync().unwrap();
        out.push(c);
    }
    (dir, out)
}

pub(crate) fn sync(d: &mut [Client]) {
    for _ in 0..2 {
        for c in d.iter_mut() {
            c.sync().unwrap();
        }
    }
}

pub(crate) fn tick(c: &mut Client) {
    c.clock = c.clock.map(|t| t + 1);
}

pub(crate) fn raw(n: u32) -> Vec<u8> {
    format!("From: Shop <shop@example.net>\r\nTo: ann@commonty.org\r\nSubject: message {n}\r\n\r\nbody {n}\r\n").into_bytes()
}

// a message taken in: its file and its entry
pub(crate) fn take(c: &mut Client, n: u32) -> Entry {
    take_raw(c, n, raw(n))
}
pub(crate) fn take_raw(c: &mut Client, n: u32, body: Vec<u8>) -> Entry {
    let mut e = rebuilt(format!("{n:032x}"), blake3::hash(&body).to_hex().to_string(), u64::from(n), &body, "ann@commonty.org", &spam::Filter::default());
    (e.read, e.unverified) = (false, false);
    tick(c);
    c.put(&message_file(&e), &body).unwrap();
    let (mut index, from) = read_index(c).unwrap();
    index.add(e.clone());
    write_index(c, &from, &index).unwrap();
    e
}

fn rows(index: &Index) -> Vec<&Entry> {
    index.entries.iter().collect()
}

fn edit(c: &mut Client, id: &str, f: impl Fn(&mut Entry)) {
    let (mut index, from) = read_index(c).unwrap();
    f(index.get_mut(id).unwrap());
    tick(c);
    write_index(c, &from, &index).unwrap();
}

// as app-v0.12 and v0.46 write: the current version alone, an unreadable one as empty
pub(crate) fn old_release(c: &mut Client, f: impl Fn(&mut Index)) {
    let mut index = c.get(INDEX).ok().and_then(|b| Index::decode(&b)).unwrap_or_default();
    f(&mut index);
    c.clock = c.clock.map(|t| t + 100);
    c.put(INDEX, &index.encode()).unwrap();
}

fn entry(c: &Client, id: &str) -> Entry {
    index_at(c).unwrap().entries.into_iter().find(|e| e.id == id).expect("in the list")
}

#[test]
fn every_pair_of_changes_on_two_devices_is_kept() {
    type Change = (&'static str, fn(&mut Entry), fn(&Entry) -> bool);
    let changes: [Change; 6] = [
        ("read", |e| e.read = true, |e| e.read),
        ("unread", |e| e.read = false, |e| !e.read),
        ("spam", |e| e.spam = Some(true), |e| e.spam == Some(true)),
        ("not spam", |e| e.spam = Some(false), |e| e.spam == Some(false)),
        ("label", |e| e.labels.push("new".into()), |e| e.labels.iter().any(|l| l == "new")),
        ("label off", |e| e.labels.retain(|l| l != "old"), |e| !e.labels.iter().any(|l| l == "old")),
    ];
    let (_dir, mut d) = devices(2);
    let mut n = 0;
    for (a_name, a, a_holds) in &changes {
        for (b_name, b, b_holds) in &changes {
            n += 1;
            let id = take(&mut d[0], n).id;
            // the state each change is made from, so each is a change
            edit(&mut d[0], &id, |e| {
                e.read = *a_name == "unread" || *b_name == "unread";
                e.spam = None;
                e.labels = vec!["old".into()];
            });
            sync(&mut d);
            edit(&mut d[0], &id, a);
            edit(&mut d[1], &id, b);
            sync(&mut d);
            settle(&mut d[(n % 2) as usize]).unwrap();
            sync(&mut d);
            let clash = [("read", "unread"), ("spam", "not spam")].iter().any(|(x, y)| (a_name, b_name) == (x, y) || (a_name, b_name) == (y, x));
            for c in &d {
                let e = entry(c, &id);
                if clash {
                    // not spam wins; read and unread cannot both be changes from one state
                    assert!(*a_name != "spam" && *a_name != "not spam" || e.spam == Some(false), "{a_name}/{b_name}");
                } else {
                    assert!(a_holds(&e) && b_holds(&e), "{a_name}/{b_name}: {e:?}");
                }
            }
        }
    }
}

#[test]
fn an_older_release_beside_a_new_one_loses_no_message_and_no_mark() {
    let (_dir, mut d) = devices(3);
    let first = take(&mut d[0], 1).id;
    sync(&mut d);
    // all three offline: the new ones take mail in, the old one marks
    let second = take(&mut d[0], 2).id;
    let third = take(&mut d[2], 3).id;
    old_release(&mut d[1], |i| i.get_mut(&first).unwrap().read = true);
    sync(&mut d);
    // the old release shows one side alone, the new ones all of it
    for c in &d {
        assert_eq!(index_at(c).unwrap().entries.len(), 3);
    }
    settle(&mut d[0]).unwrap();
    sync(&mut d);
    old_release(&mut d[1], |i| i.get_mut(&second).unwrap().spam = Some(true));
    sync(&mut d);
    for c in &d {
        assert!(entry(c, &first).read);
        assert_eq!(entry(c, &second).spam, Some(true));
        assert!(!entry(c, &third).read);
        assert_eq!(Index::decode(&c.get(INDEX).unwrap()).unwrap().entries.len(), 3, "the old release has them all");
    }
}

#[test]
fn a_list_that_cannot_be_read_is_an_error_and_is_kept() {
    let (_dir, mut d) = devices(1);
    d[0].put(INDEX, b"{\"entries\":[{").unwrap();
    assert!(index_at(&d[0]).is_err());
    assert!(read_index(&d[0]).is_err());
    assert!(settle(&mut d[0]).is_ok(), "one version: nothing to fold in");
    assert!(repair(&mut d[0], "ann@commonty.org").is_err());
    assert_eq!(d[0].get(INDEX).unwrap(), b"{\"entries\":[{");
    d[0].put(FILTER, b"junk").unwrap();
    assert!(filter_of(&d[0]).is_err());
}

#[test]
fn repair_puts_lost_entries_back_as_read_and_never_a_deleted_message() {
    let (_dir, mut d) = devices(3);
    let a = take(&mut d[0], 1);
    let b = take(&mut d[0], 2);
    let gone = take(&mut d[0], 3);
    edit(&mut d[0], &a.id, |e| e.labels.push("kept".into()));
    // a message no list ever held: its file alone
    let never = raw(4);
    let never_id = format!("{:032x}", 4);
    d[0].put(&format!("mail/{never_id}.{}.eml", blake3::hash(&never).to_hex()), &never).unwrap();
    tick(&mut d[0]);
    d[0].delete(&message_file(&gone)).unwrap();
    // an earlier release took the list as empty and wrote over it
    d[0].clock = d[0].clock.map(|t| t + 100);
    d[0].put(INDEX, &Index::default().encode()).unwrap();
    sync(&mut d);
    // two devices repair at once
    let one = repair(&mut d[0], "ann@commonty.org").unwrap();
    let two = repair(&mut d[1], "ann@commonty.org").unwrap();
    assert_eq!((one.restored, one.complete), (3, true));
    assert_eq!((two.restored, two.complete), (3, true));
    sync(&mut d);
    settle(&mut d[2]).unwrap();
    sync(&mut d);
    for c in &d {
        let index = index_at(c).unwrap();
        assert_eq!(index.entries.len(), 3);
        assert_eq!(index.unread(), 0, "old mail is not new");
        assert_eq!(entry(c, &a.id).labels, ["kept"]);
        assert_eq!(entry(c, &b.id).subject, "message 2");
        let r = entry(c, &never_id);
        assert!(r.unverified && !r.member && r.subject == "message 4");
        assert!(index.entries.iter().all(|e| e.id != gone.id));
    }
    let again = repair(&mut d[0], "ann@commonty.org").unwrap();
    assert_eq!((again.restored, again.complete), (0, true));
}

#[test]
fn a_deleted_message_does_not_come_back_by_a_merge() {
    let (_dir, mut d) = devices(2);
    let e = take(&mut d[0], 1);
    sync(&mut d);
    tick(&mut d[0]);
    d[0].delete(&message_file(&e)).unwrap();
    edit(&mut d[1], &e.id, |e| e.read = true);
    take(&mut d[0], 2);
    sync(&mut d);
    settle(&mut d[0]).unwrap();
    sync(&mut d);
    for c in &d {
        assert!(index_at(c).unwrap().entries.iter().all(|x| x.id != e.id));
    }
}

#[test]
fn the_filter_keeps_both_devices_marks() {
    let (_dir, mut d) = devices(2);
    let train = |c: &mut Client, text: &str, is: bool| {
        let from: Merged<Training> = merged::read(c, FILTER).unwrap();
        let mut f = from.value.clone().map(|f| f.0).unwrap_or_default();
        f.train(text, is);
        tick(c);
        merged::write(c, FILTER, &from, &Training(f.clone())).unwrap();
    };
    train(&mut d[0], "free prize", true);
    sync(&mut d);
    train(&mut d[0], "cheap pills", true);
    train(&mut d[1], "garden plans", false);
    sync(&mut d);
    settle(&mut d[1]).unwrap();
    sync(&mut d);
    for c in &d {
        let f = filter_of(c).unwrap();
        assert_eq!((f.spam, f.ham), (2, 1));
        assert!(f.words.contains_key("pills") && f.words.contains_key("garden"));
    }
}

#[test]
fn the_repair_runs_once_and_again_only_if_the_list_shrinks() {
    let (dir, mut d) = devices(1);
    let marker = dir.path().join("repaired");
    let held = |d: &[Client]| index_at(&d[0]).unwrap().entries.len();
    let run = |d: &mut [Client]| {
        let listed = read_index(&d[0]).unwrap().0.entries.len();
        repair_when_due(&mut d[0], &marker, "ann@commonty.org", listed)
    };
    take(&mut d[0], 1);
    old_release(&mut d[0], |i| i.entries.clear());
    assert!(run(&mut d));
    assert_eq!(held(&d), 1);
    // a file ahead of the list that names it is new mail, not lost mail
    let body = raw(2);
    d[0].put(&format!("mail/{:032x}.{}.eml", 2, blake3::hash(&body).to_hex()), &body).unwrap();
    assert!(!run(&mut d));
    assert_eq!(held(&d), 1);
    old_release(&mut d[0], |i| i.entries.clear());
    assert!(run(&mut d));
    assert_eq!(held(&d), 2);
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "2");
}

// 50,000 messages: reading the list and one mark stay within seconds
#[test]
fn fifty_thousand_messages_read_and_mark_quickly() {
    let (_dir, mut d) = devices(1);
    let mut index = Index::default();
    let template = take(&mut d[0], 1);
    index.entries = (0..50_000u32)
        .rev()
        .map(|n| Entry { id: format!("{n:032x}"), received: u64::from(n), ..template.clone() })
        .collect();
    let (_, from) = read_index(&d[0]).unwrap();
    write_index(&mut d[0], &from, &index).unwrap();
    let t = std::time::Instant::now();
    assert_eq!(index_at(&d[0]).unwrap().entries.len(), 50_000);
    edit(&mut d[0], &template.id, |e| e.read = true);
    // unoptimised test builds: a release build is several times faster
    assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
}

fn index_at(c: &Client) -> Result<Index, String> {
    let (index, _) = read_index(c)?;
    Ok(Index { entries: index.entries.into_iter().filter(|e| !gone(c, e)).collect() })
}

// the newest list not readable here (only on another device): this device's
// last copy is shown, searchable, and new mail goes in once it can
#[test]
fn an_unreadable_newest_list_shows_the_last_one_and_holds_new_mail() {
    let (dir, mut d) = devices(1);
    let file = dir.path().join("last.sealed");
    let first = take(&mut d[0], 1);
    assert_eq!(shown(&d[0], &file).0.entries.len(), 1);
    let good = d[0].get(INDEX).unwrap();
    tick(&mut d[0]);
    d[0].put(INDEX, b"not here yet").unwrap();
    let (index, behind) = shown(&d[0], &file);
    assert!(behind);
    assert_eq!(index.entries[0].subject, "message 1");
    let said = read_index(&d[0]).err().unwrap();
    assert!(!said.contains("mail/") && !said.contains(&first.hash), "{said}");
    let mut new = first.clone();
    (new.id, new.received) = ("new".into(), 9);
    assert!(hold(&d[0], &file, [new]));
    assert_eq!(shown(&d[0], &file).0.entries.len(), 2);
    assert!(caught_up(&mut d[0], &file).is_err());
    assert_eq!(d[0].get(INDEX).unwrap(), b"not here yet", "not written over");
    assert!(!std::fs::read(&file).unwrap().windows(9).any(|w| w == b"message 1"), "sealed");
    tick(&mut d[0]);
    d[0].put(INDEX, &good).unwrap();
    assert_eq!(caught_up(&mut d[0], &file).unwrap().0.entries.len(), 2);
    assert_eq!(index_at(&d[0]).unwrap().entries.len(), 2);
    assert!(load_last(&d[0], &file).pending.is_empty());
}

// what came in while the list could not be read shows at the next look, also
// after looks that found nothing waiting
#[cfg(unix)]
#[test]
fn what_is_held_shows_though_the_list_is_in_memory() {
    crate::register();
    let tmp = TempDir::new().unwrap();
    let d = commonty_app_device::testing::alone(tmp.path());
    d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
    let file = tmp.path().join("last");
    let entry = |n: u32| rebuilt(format!("{n:032x}"), format!("{n:064x}"), 5, &raw(n), "ann@commonty.org", &spam::Filter::default());
    let ids = || here_saved(&d, &file).unwrap().0.0.entries.iter().map(|e| e.id.clone()).collect::<Vec<_>>().len();
    change(&d, |i| { i.add(entry(1)); Ok(()) }).unwrap();
    assert_eq!((ids(), ids()), (1, 1));
    assert!(Arc::ptr_eq(&here_saved(&d, &file).unwrap().0, &here_saved(&d, &file).unwrap().0), "read again with nothing changed");
    d.with_client(|c| { assert!(hold_here(&d, c, &file, [entry(2)])); Ok(()) }).unwrap();
    assert_eq!((ids(), ids()), (2, 2));
    change(&d, |i| { i.get_mut(&format!("{:032x}", 1)).unwrap().read = true; Ok(()) }).unwrap();
    let list = here_saved(&d, &file).unwrap().0;
    assert_eq!((list.0.entries.len(), list.0.entries.iter().filter(|e| e.read).count()), (2, 2));
    d.lock(commonty_app_core::lock::Why::Asked);
    assert!(here_saved(&d, &file).is_err());
}

// a look says which versions the sealed copy holds, and nothing where the next
// look must open it again: it could not be written, something is held in it, or
// the list shown is the copy itself
#[test]
fn a_look_says_what_the_sealed_copy_holds() {
    let (dir, mut d) = devices(1);
    let entry = take(&mut d[0], 1);
    let c = &d[0];
    let file = dir.path().join("last");
    let look = |file: &Path| show(c, file, read_index(c).map(|r| Arc::new(List(r.0)))).2;
    assert_eq!(look(&dir.path().join("no folder/last")), None);
    for _ in 0..2 {
        assert_eq!(look(&file), Some(heads(c)));
        assert_eq!(load_last(c, &file).at, heads(c));
    }
    assert_eq!(show(c, &file, Err(BEHIND.into())).2, None);
    let mut last = load_last(c, &file);
    last.pending.push(entry);
    save_last(c, &file, &last);
    assert_eq!(look(&file), None);
}

// the sealed copy, shown while the list cannot be read, follows it behind the
// window, and what is held in it stays
#[cfg(unix)]
#[test]
fn the_sealed_copy_follows_the_list() {
    crate::register();
    let tmp = TempDir::new().unwrap();
    let d = commonty_app_device::testing::alone(tmp.path());
    d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
    let file = tmp.path().join("last");
    let entry = |n: u32| rebuilt(format!("{n:032x}"), format!("{n:064x}"), 5, &raw(n), "ann@commonty.org", &spam::Filter::default());
    let copy = || d.with_client(|c| Ok(load_last(c, &file))).unwrap();
    for n in 1..6 {
        change(&d, |i| { i.add(entry(n)); Ok(()) }).unwrap();
        here_saved(&d, &file).unwrap();
    }
    // into storage, as the app's uploader does: none runs here
    d.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while copy().index.entries.len() < 5 {
        assert!(std::time::Instant::now() < end, "{} of 5 in the copy", copy().index.entries.len());
        std::thread::sleep(std::time::Duration::from_millis(20));
        here_saved(&d, &file).unwrap();
    }
    // held while copies are written: never lost to one
    for n in 6..12 {
        change(&d, |i| { i.get_mut(&format!("{:032x}", 1)).unwrap().read = n % 2 == 0; Ok(()) }).unwrap();
        here_saved(&d, &file).unwrap();
        d.with_client(|c| { assert!(hold_here(&d, c, &file, [entry(n)])); Ok(()) }).unwrap();
        assert_eq!(here_saved(&d, &file).unwrap().0.0.entries.len(), n as usize);
    }
    assert_eq!(copy().pending.len(), 6);
}

// a mailbox of `n` messages, the newest first; the message `deep` alone says
// "needle", and only in its text
fn mailbox(c: &mut Client, n: u32, deep: u32) -> Index {
    let entries = (0..n)
        .rev()
        .map(|i| {
            let body = if i == deep { b"Subject: x\r\n\r\nneedle\r\n".to_vec() } else { raw(i) };
            let mut e = rebuilt(format!("{i:032x}"), blake3::hash(&body).to_hex().to_string(), u64::from(i), &body, "ann@commonty.org", &spam::Filter::default());
            (e.read, e.unverified) = (false, false);
            if n < 1000 {
                c.put(&message_file(&e), &body).unwrap();
            }
            e
        })
        .collect();
    let index = Index { entries };
    let (_, from) = read_index(c).unwrap();
    write_index(c, &from, &index).unwrap();
    index
}

#[test]
fn a_page_of_a_large_mailbox_is_a_page() {
    let (_dir, mut d) = devices(1);
    let index = mailbox(&mut d[0], 50_000, 0);
    let all = Filter::default();
    let (mut after, mut seen, mut pages) = (None, BTreeSet::new(), 0);
    loop {
        let page = page(&d[0], &rows(&index), &|e| e.received, None, &all, None, &mut Search::default(), after.as_deref(), Some(10_000));
        assert_eq!(page.bodies, 0, "a list reads no message");
        assert!(page.entries.len() <= 10_000);
        seen.extend(page.entries.iter().map(|e| e.id.clone()));
        pages += 1;
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!((seen.len(), pages), (50_000, 5));
    // a search gives up after its share of texts, however many there are
    let found = page(&d[0], &rows(&index), &|e| e.received, None, &all, Some(&Asked::of("needle")), &mut Search::default(), None, Some(100));
    assert_eq!((found.bodies, found.entries.len()), (BODIES, 0));
    assert!(found.next.is_some());
}

#[test]
fn a_search_goes_on_page_by_page_to_the_oldest_message() {
    let (_dir, mut d) = devices(1);
    let index = mailbox(&mut d[0], 700, 3);
    let all = Filter::default();
    let (mut after, mut found, mut bodies) = (None, Vec::new(), Vec::new());
    loop {
        let page = page(&d[0], &rows(&index), &|e| e.received, None, &all, Some(&Asked::of("Needle")), &mut Search::default(), after.as_deref(), Some(100));
        found.extend(page.entries.iter().map(|e| e.id.clone()));
        bodies.push(page.bodies);
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(found, [format!("{:032x}", 3)]);
    assert_eq!(bodies, [BODIES, BODIES, 100], "each text once");
    // asked for all at once (no screen), all are read
    assert_eq!(page(&d[0], &rows(&index), &|e| e.received, None, &all, Some(&Asked::of("needle")), &mut Search::default(), None, None).bodies, 700);
}

#[test]
fn a_deleted_message_is_not_shown_or_counted() {
    let (_dir, mut d) = devices(1);
    let (kept, deleted) = (take(&mut d[0], 1), take(&mut d[0], 2));
    edit(&mut d[0], &kept.id, |e| e.labels.push("both".into()));
    edit(&mut d[0], &deleted.id, |e| e.labels.extend(["both".into(), "only".into()]));
    tick(&mut d[0]);
    d[0].delete(&message_file(&deleted)).unwrap();
    let (index, _) = read_index(&d[0]).unwrap();
    assert_eq!(index.entries.len(), 2, "the list still names it");
    let ids = |f: &Filter| page(&d[0], &rows(&index), &|e| e.received, None, f, None, &mut Search::default(), None, Some(10)).entries.iter().map(|e| e.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&Filter::default()), std::slice::from_ref(&kept.id));
    assert_eq!(unread(&d[0], &rows(&index)), 1);
    assert_eq!(labels(&d[0], &rows(&index)), ["both"]);
}

// one member, one subject: one conversation, both ways. A subject without its
// "Re:" begins another; other people's and spam stay out
#[test]
fn a_conversation_is_one_row_with_all_its_messages() {
    let (_dir, d) = devices(1);
    let entry = |n: u32, sent: bool, who: &str, subject: &str| {
        let mut e = rebuilt(format!("{n:032x}"), format!("{n:064x}"), 5, &raw(n), "ann@commonty.org", &spam::Filter::default());
        (e.received, e.member, e.sent, e.read, e.subject, e.spam) = (n as u64, true, sent, true, subject.into(), None);
        (e.from, e.to) = if sent { ("ann".into(), who.into()) } else { (who.into(), "ann".into()) };
        e
    };
    let mut index = Index::default();
    let mut outside = entry(8, false, "bob", "Re: lunch");
    outside.member = false;
    let mut spam = entry(9, false, "bob", "Re: lunch");
    spam.spam = Some(true);
    for e in [
        entry(1, true, "bob", "lunch"), entry(2, false, "bob", "Re: lunch"), entry(3, false, "cy", "Re: lunch"), entry(4, true, "bob", "RE: Re:  Lunch"),
        entry(5, false, "bob", "re: lunch"), entry(6, false, "bob", "lunch"), entry(7, true, "bob", "Re: lunch"), outside, spam, entry(10, false, "bob", ""), entry(11, false, "bob", "Re: "),
    ] {
        index.add(e);
    }
    let threads = Threads::new(&rows(&index), false);
    let short = |e: &&Entry| u64::from_str_radix(&e.id, 16).unwrap();
    let with = |n: usize| threads.with(index.entries.iter().find(|e| short(e) == n as u64).unwrap()).iter().map(short).collect::<Vec<_>>();
    assert_eq!((with(1), with(5)), (vec![1, 2, 4, 5], vec![1, 2, 4, 5]));
    assert_eq!(with(7), [6, 7]);
    for alone in [3, 8, 9, 10, 11] {
        assert!(with(alone).is_empty(), "{alone}");
    }
    let shown = |f: &Filter, limit: usize| {
        let (mut all, mut after) = (vec![], None::<String>);
        loop {
            let p = page(&d[0], &rows(&index), &|e| e.received, Some(&threads), f, None, &mut Search::default(), after.as_deref(), Some(limit));
            all.extend(p.entries.iter().map(short));
            after = p.next;
            if after.is_none() {
                return all;
            }
        }
    };
    // the other side's clock is behind: its answer seems the older one
    let mut skewed = Index::default();
    skewed.add(entry(700, true, "bob", "tea"));
    skewed.add(entry(650, false, "bob", "Re: tea"));
    assert_eq!(Threads::new(&rows(&skewed), false).with(&skewed.entries[0]).len(), 2);
    // someone outside: only with what was sent there, and an answer that is proved to be theirs
    let shop = |n: u32, subject: &str, proved: bool| {
        let mut e = entry(n, false, "Dan", subject);
        (e.member, e.from_address, e.unverified) = (false, "dan@example.net".into(), !proved);
        e.checks.dmarc = if proved { "pass" } else { "" }.into();
        e
    };
    let mut out = Index::default();
    for e in [shop(1, "News", true), shop(2, "News", true), shop(3, "Trip", false), entry(4, true, "dan@example.net", "Re: Trip"), shop(5, "Re: Trip", true), shop(6, "Re: Trip", false), entry(7, true, "dan@example.net", "News")] {
        out.add(e);
    }
    let all = rows(&out);
    let threads_out = Threads::new(&all, false);
    let one = |n: usize| threads_out.with(out.entries.iter().find(|e| short(e) == n as u64).unwrap()).iter().map(short).collect::<Vec<_>>();
    assert_eq!((one(3), one(5)), (vec![3, 4, 5], vec![3, 4, 5]));
    assert!([1, 2, 6, 7].iter().all(|n| one(*n).is_empty()));
    // a page of any size: a conversation is not shown again further down
    for limit in [1, 2, 3, 100] {
        assert_eq!(shown(&Filter::default(), limit), [11, 10, 8, 6, 5, 3], "{limit} a page");
        assert_eq!(shown(&Filter { sent: true, ..Filter::default() }, limit), [7, 4]);
    }
}
