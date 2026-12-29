//! The records an app changes through its saves (`Saves::change`,
//! `update_here`, `put_stamped`), on two devices, with a sync holding the
//! storage, a box that does not answer and an app that ends.
use crate::saves::Saves;
use crate::testing::{again, alone, ended_at_every_step, hold_client, let_go, second, with_slow_box, PIN, PLACE};
use crate::device::Device;
use commonty_storage::boxes::DirStore;
use commonty_storage::client::{finish_join, request_join, Client};
use commonty_storage::{merged, VersionId};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

const N: &str = "mail/words";

fn words(b: &[u8]) -> BTreeSet<String> {
    std::str::from_utf8(b).unwrap().split_whitespace().map(String::from).collect()
}

fn text(w: &BTreeSet<String>) -> Vec<u8> {
    w.iter().cloned().collect::<Vec<_>>().join(" ").into_bytes()
}

// a set of words, joined by what each side added and took away
fn join(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let (base, a, b) = (words(base.unwrap_or_default()), words(a), words(b));
    Some(text(&a.union(&b).filter(|w| !base.contains(*w) || (a.contains(*w) && b.contains(*w))).cloned().collect()))
}

fn said(b: &[u8]) -> String {
    String::from_utf8(b.to_vec()).unwrap()
}

fn record(m: &Saves) -> Vec<u8> {
    m.update_joined(N, join, &mut |_| Ok(None)).unwrap().unwrap_or_default()
}

// what a page has of the record: its text, and the mark it was read with
type Page = (Vec<u8>, Option<String>);

fn read(d: &Device) -> Page {
    let m = d.saves("mail");
    let text = record(&m);
    let c = d.read_copy().unwrap();
    let mut list: Vec<_> = c.heads_of(N).first().map(|v| (N.to_string(), merged::stamp(v.id))).into_iter().collect();
    m.overlay(N, &mut list).unwrap();
    (text, list.into_iter().find(|l| l.0 == N).map(|l| l.1))
}

// a person's change on a page: a word more or a word less
fn change(m: &Saves, page: &Page, more: &str, less: &str) -> Page {
    let mut mine = words(&page.0);
    mine.remove(less);
    mine.extend(words(more.as_bytes()));
    let (mark, now) = m.change(N, join, page.1.as_deref(), &page.0, &text(&mine)).unwrap();
    (now, Some(mark))
}

fn note(m: &Saves, word: &str) -> Vec<u8> {
    let made = m.update_here(N, join, &mut |now| {
        let mut all = words(now.unwrap_or_default());
        all.insert(word.into());
        Ok(Some(text(&all)))
    });
    made.unwrap().unwrap()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().map(|e| e.unwrap()) {
        let to = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to);
        } else if !["lock", "lock.who"].iter().any(|l| e.file_name() == *l) {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
}

fn attach(c: &mut Client, dir: &Path) {
    c.attach(PLACE, "r", "h", "box", Arc::new(DirStore::open(&dir.join("box")).unwrap()));
}

fn laptop(dir: &Path) -> Device {
    let d = again(&dir.join("laptop"));
    d.unlock(Some(PIN)).unwrap();
    d.with_client_mut(|c| { attach(c, dir); Ok(()) }).unwrap();
    d
}

fn sync(d: &Device) {
    d.with_client_mut(|c| {
        let saves = crate::saves::folder(&d.storage_dir());
        saves.give(c, true);
        c.sync().map_err(|e| e.to_string())?;
        saves.give(c, true);
        Ok(())
    })
    .unwrap();
}

fn on_the_phone(c: &mut Client, more: &str, less: &str) {
    merged::update(c, N, join, &mut |now| {
        let mut all = words(now.unwrap_or_default());
        all.remove(less);
        all.extend(words(more.as_bytes()));
        Ok(Some(text(&all)))
    })
    .unwrap();
}

// every order of `n` things
fn orders(n: usize) -> Vec<Vec<usize>> {
    if n == 0 {
        return vec![vec![]];
    }
    orders(n - 1).into_iter().flat_map(|o| (0..n).map(move |at| { let mut o = o.clone(); o.insert(at, n - 1); o })).collect()
}

// A laptop whose storage a sync holds for two of its three changes, that is
// killed once and syncs once, and a phone that is offline until it saves its
// own: in every order. Nobody's change is lost or undone, what the laptop
// showed as done stays, and in the end there is one record, in the bytes any
// version reads
#[test]
fn no_change_of_two_devices_is_lost_in_any_order() {
    crate::example_app::register_mail();
    let start = crate::testing::in_memory();
    let dir = start.path();
    let store = Arc::new(DirStore::create(&dir.join("box")).unwrap());
    drop(alone(&dir.join("laptop")));
    let d = laptop(dir);
    let place = commonty_storage::catalog::BoxRec { place: PLACE, path: "mem:9".into(), region: "r".into(), home: "h".into(), name: "box".into() };
    sync(&d);
    let code = request_join(&dir.join("phone"), "phone", store.clone(), &place).unwrap();
    d.with_client_mut(|c| c.approve(&code).map(drop).map_err(|e| e.to_string())).unwrap();
    let (mut phone, _) = finish_join(&dir.join("phone"), store).unwrap();
    attach(&mut phone, dir);
    d.saves("mail").put_stamped(N, b"x y z").unwrap();
    sync(&d);
    phone.sync().unwrap();
    assert_eq!(phone.get(N).unwrap(), b"x y z");
    sync(&d);
    drop(phone);
    drop(d);

    let one = |order: &[usize], stale: bool| {
        let tmp = crate::testing::in_memory();
        let dir = tmp.path();
        copy_dir(start.path(), dir);
        let mut running = Some(laptop(dir));
        let mut phone = Client::open(&dir.join("phone")).unwrap();
        attach(&mut phone, dir);
        let mut page = read(running.as_ref().unwrap());
        let (mut mine, mut gone) = (BTreeSet::new(), BTreeSet::new());
        for step in order {
            if *step == 5 {
                // killed: a new start finds the disk as it is
                drop(running.take());
                running = Some(laptop(dir));
            }
            let d = running.as_ref().unwrap();
            let m = d.saves("mail");
            let now = match step {
                0 => {
                    let _sync = hold_client(d);
                    mine.insert("typed".to_string());
                    Some(change(&m, &page, "typed", ""))
                }
                1 => {
                    gone.insert("x".to_string());
                    Some(change(&m, &page, "", "x"))
                }
                2 => {
                    let _sync = hold_client(d);
                    mine.insert("noted".into());
                    let now = note(&m, "noted");
                    Some((now, None))
                }
                3 => {
                    on_the_phone(&mut phone, "phone", "y");
                    phone.sync().unwrap();
                    None
                }
                4 => {
                    sync(d);
                    None
                }
                _ => None,
            };
            let shown = now.as_ref().map_or_else(|| read(d), Clone::clone);
            let has = words(&shown.0);
            assert!(mine.is_subset(&has) && gone.is_disjoint(&has), "{order:?}, stale {stale}, after {step}: {}", said(&shown.0));
            // a page left open keeps what it read first
            if !stale {
                page = read(d);
                let seen = m.read_marked(N, join).unwrap().unwrap();
                assert_eq!((&seen.0, seen.1.is_some()), (&page.0, true), "{order:?}, after {step}");
                // the one way to read a record and the other are the same
                if order[0].is_multiple_of(2) {
                    page = seen;
                }
            }
        }
        let d = running.unwrap();
        sync(&d);
        phone.sync().unwrap();
        sync(&d);
        assert_eq!(said(&read(&d).0), "noted phone typed z", "{order:?}, stale {stale}");
        sync(&d);
        phone.sync().unwrap();
        assert_eq!(said(&phone.get(N).unwrap()), "noted phone typed z", "{order:?}, stale {stale}: on the phone");
        assert_eq!(phone.heads_of(N).len(), 1, "{order:?}, stale {stale}");
        assert_eq!(d.saves_waiting(), [], "{order:?}, stale {stale}");
    };
    let all: Vec<_> = orders(6).into_iter().flat_map(|o| [(o.clone(), false), (o, true)]).collect();
    assert_eq!(all.len(), 1440);
    std::thread::scope(|s| {
        for part in all.chunks(all.len().div_ceil(4)) {
            s.spawn(|| part.iter().for_each(|(o, stale)| one(o, *stale)));
        }
    });
}

// The phone's newer record is known here and not on this device, and the box
// says nothing: neither with the storage free nor held by a sync is it asked,
// each change is kept at once, and joined when the record is read
#[test]
fn a_record_that_is_elsewhere_is_changed_with_no_box_asked() {
    crate::example_app::register_mail();
    for held in [false, true] {
        for first in [false, true] {
            let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let (d, slow) = with_slow_box(one.path());
            let m = d.saves("mail");
            m.put_stamped(N, b"x y z").unwrap();
            crate::testing::until_whole(&d);
            let mut phone = second(&d, &two.path().join("phone"), &slow);
            let mut page = read(&d);
            if first {
                let _sync = hold_client(&d);
                page = change(&m, &page, "before", "");
            }
            on_the_phone(&mut phone, "phone", "y");
            phone.sync().unwrap();
            d.with_client_mut(|c| c.sync().map(drop).map_err(|e| e.to_string())).unwrap();
            let_go(&d.storage_dir());
            assert!(!d.with_client(|c| Ok(merged::here(c, N))).unwrap(), "it is all here");
            slow.hold();
            let began = std::time::Instant::now();
            let sync = held.then(|| hold_client(&d));
            let typed = change(&m, &page, "typed", "x");
            let noted = words(&note(&m, "noted"));
            let took = began.elapsed();
            drop(sync);
            slow.release();
            let has = words(&typed.0);
            assert!(has.contains("typed") && !has.contains("x"), "held {held}: {}", said(&typed.0));
            assert!(noted.contains("noted"), "held {held}");
            assert!(took.as_secs() < 5, "held {held}: it waited {took:?}");
            d.with_client_mut(|c| Ok(crate::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
            let want = if first { "before noted phone typed z" } else { "noted phone typed z" };
            assert_eq!(said(&record(&m)), want, "held {held}, first {first}");
        }
    }
}

// Every file of `at` that `of` does without, deleted
fn let_go_but(d: &Device, at: &Path, of: &[VersionId]) {
    for path in std::fs::read_dir(at).unwrap().map(|e| e.unwrap().path()) {
        if path.is_dir() {
            let_go_but(d, &path, of);
        } else if path.file_name().is_some_and(|n| n.len() == 64) && ["cache", "keep"].iter().any(|f| at.ends_with(f)) {
            let was = std::fs::read(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
            let there = d.with_client(|c| Ok(c.versions_of(N).iter().filter(|v| of.contains(&v.id)).all(|v| c.version_here(v)))).unwrap();
            if !there {
                std::fs::write(&path, was).unwrap();
            }
        }
    }
}

// The versions `of` are the only ones on the laptop, and the box is silent
fn only_here(d: &Device, slow: &crate::testing::Slow, of: &[VersionId]) {
    let here = |v: &commonty_storage::Version| d.with_client(|c| Ok(c.version_here(v))).unwrap();
    let all = d.with_client(|c| Ok(c.versions_of(N))).unwrap();
    d.with_client(|c| {
        for l in c.list().iter().filter(|l| l.path == N && of.contains(&l.version)) {
            c.not_here(&l.name).unwrap().iter().for_each(|r| c.bring_here(r).unwrap());
        }
        Ok(())
    })
    .unwrap();
    let_go_but(d, &d.storage_dir(), of);
    for v in &all {
        assert_eq!(here(v), of.contains(&v.id), "{:?} of {of:?}", v.id);
    }
    slow.hold();
}

fn page_of(d: &Device, v: VersionId) -> Page {
    let text = d.with_client(|c| Ok(c.versions_of(N).into_iter().find(|o| o.id == v).map(|v| c.read_version(&v).unwrap()))).unwrap().unwrap();
    (text, Some(merged::stamp(v)))
}

// a laptop with `text` on the box, and a phone that has it too
fn laptop_and_phone(dir: &Path, text: &[u8]) -> (Device, Arc<crate::testing::Slow>, Client, VersionId) {
    crate::example_app::register_mail();
    let (d, slow) = with_slow_box(&dir.join("laptop"));
    d.saves("mail").put_stamped(N, text).unwrap();
    crate::testing::until_whole(&d);
    let phone = second(&d, &dir.join("phone"), &slow);
    let first = d.with_client(|c| Ok(c.heads_of(N)[0].id)).unwrap();
    (d, slow, phone, first)
}

fn get(d: &Device) {
    d.with_client_mut(|c| c.sync().map(drop).map_err(|e| e.to_string())).unwrap();
}

// storage has all of it, the box answers, and the record is read
fn at_the_end(d: &Device, slow: &crate::testing::Slow) -> String {
    slow.release();
    d.with_client_mut(|c| Ok(crate::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
    said(&record(&d.saves("mail")))
}

// The page has this device's version, another's stands beside it, and what
// both were made from is not here: what the person takes away stays away
#[test]
fn what_is_taken_away_beside_anothers_version_stays_away() {
    for held in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow, mut phone, _) = laptop_and_phone(tmp.path(), b"x");
        on_the_phone(&mut phone, "p", "");
        let mine = d.with_client_mut(|c| c.put(N, b"x y").map_err(|e| e.to_string())).unwrap();
        phone.sync().unwrap();
        get(&d);
        let page = page_of(&d, mine);
        let heads: Vec<_> = d.with_client(|c| Ok(c.heads_of(N).iter().map(|v| v.id).collect())).unwrap();
        assert_eq!(heads.len(), 2);
        only_here(&d, &slow, &heads);
        let sync = held.then(|| hold_client(&d));
        let now = change(&d.saves("mail"), &page, "", "y");
        assert!(!words(&now.0).contains("y"), "held {held}");
        // the page as it was once, and once more
        let now = change(&d.saves("mail"), &page, "typed", "y");
        assert!(!words(&now.0).contains("y"), "held {held}");
        drop(sync);
        assert_eq!(at_the_end(&d, &slow), "p typed x", "held {held}");
    }
}

// The page's version is no longer one of those there are: one device went on
// from it, and that is not here; another never had it, and that is
#[test]
fn what_is_taken_away_of_a_version_that_was_replaced_stays_away() {
    for held in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow, mut phone, _) = laptop_and_phone(tmp.path(), b"x");
        on_the_phone(&mut phone, "p", "");
        let page = d.with_client_mut(|c| c.put(N, b"x y").map_err(|e| e.to_string())).unwrap();
        let page = page_of(&d, page);
        let later = d.with_client_mut(|c| c.put(N, b"c x y").map_err(|e| e.to_string())).unwrap();
        phone.sync().unwrap();
        get(&d);
        let theirs: Vec<_> = d.with_client(|c| Ok(c.heads_of(N).iter().map(|v| v.id).filter(|v| *v != later).collect())).unwrap();
        assert_eq!(theirs.len(), 1);
        only_here(&d, &slow, &theirs);
        let sync = held.then(|| hold_client(&d));
        let now = change(&d.saves("mail"), &page, "", "y");
        assert!(!words(&now.0).contains("y"), "held {held}");
        drop(sync);
        assert_eq!(at_the_end(&d, &slow), "c p x", "held {held}");
    }
}

// The page has a text saved here before the last one, of which only the last is
// known by its mark: it goes on that, not on another's later version
#[test]
fn what_is_taken_away_of_a_text_saved_here_before_the_last_stays_away() {
    for held in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow, mut phone, first) = laptop_and_phone(tmp.path(), b"x");
        on_the_phone(&mut phone, "p", "");
        let give = || d.with_client_mut(|c| Ok(crate::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
        let m = d.saves("mail");
        let saved = |page: &Page, more: &str| {
            let sync = hold_client(&d);
            let now = change(&m, page, more, "");
            drop(sync);
            give();
            now
        };
        let page = saved(&page_of(&d, first), "y");
        assert!(page.1.as_ref().unwrap().starts_with("saved here"));
        saved(&page, "later");
        std::thread::sleep(std::time::Duration::from_millis(1100));
        phone.sync().unwrap();
        on_the_phone(&mut phone, "q", "");
        phone.sync().unwrap();
        get(&d);
        let heads: Vec<_> = d.with_client(|c| Ok(c.heads_of(N).iter().map(|v| v.id).collect())).unwrap();
        assert_eq!(heads.len(), 2);
        only_here(&d, &slow, &heads);
        let sync = held.then(|| hold_client(&d));
        let now = change(&m, &page, "", "y");
        assert_eq!(said(&now.0), "later x", "held {held}");
        drop(sync);
        assert_eq!(at_the_end(&d, &slow), "later p q x", "held {held}");
    }
}

// A note of the app's own waits, made on an older version than the page has,
// which may have gone from the device since. Neither what the person takes
// away nor what the phone did comes back, and the note stays
#[test]
fn what_is_taken_away_over_a_note_on_an_older_version_stays_away() {
    for (held, old_here) in [(false, true), (false, false), (true, true), (true, false)] {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow, mut phone, old) = laptop_and_phone(tmp.path(), b"x z");
        on_the_phone(&mut phone, "y", "z");
        phone.sync().unwrap();
        get(&d);
        let page = d.with_client(|c| Ok(c.heads_of(N)[0].id)).unwrap();
        let page = page_of(&d, page);
        assert_eq!(page.0, b"x y");
        only_here(&d, &slow, &[old]);
        let sync = held.then(|| hold_client(&d));
        note(&d.saves("mail"), "n");
        if !old_here {
            let_go(&d.storage_dir());
        }
        let now = change(&d.saves("mail"), &page, "", "y");
        // (a note that storage has already shows again once they are joined)
        let shown = |n: &Page, want: &str| assert!(said(&n.0) == want || (!held && format!("n {}", said(&n.0)) == want), "{}, held {held}, old here {old_here}", said(&n.0));
        shown(&now, "n x");
        let now = change(&d.saves("mail"), &now, "typed", "x");
        shown(&now, "n typed");
        drop(sync);
        assert_eq!(at_the_end(&d, &slow), "n typed", "held {held}, old here {old_here}");
        assert_eq!(d.with_client(|c| Ok(c.heads_of(N).len())).unwrap(), 1, "held {held}, old here {old_here}");
        // nothing of it is left beside the storage
        let left = std::fs::read_dir(d.storage_dir().join("here")).map_or(0, |all| all.filter(|e| e.as_ref().unwrap().file_name().len() == 32).count());
        assert_eq!(left, 0, "held {held}, old here {old_here}");
    }
}

// A name and marks, joined as Movies joins a title: a field both changed is
// the greater
fn title(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let of = |x: &[u8]| std::str::from_utf8(x).unwrap().split_once('|').map(|(n, m)| (n.to_string(), m.as_bytes().to_vec())).unwrap();
    let (base, a, b) = (base.map(of), of(a), of(b));
    let was = base.as_ref().map(|x| &x.0);
    let name = if a.0 == b.0 || was == Some(&b.0) { &a.0 } else if was == Some(&a.0) { &b.0 } else { (&a.0).max(&b.0) };
    Some(format!("{name}|{}", said(&join(base.as_ref().map(|x| &x.1[..]), &a.1, &b.1)?)).into_bytes())
}

// "Alien" was "Zulu" on the phone, and is renamed "Brazil" here over a note
// made on "Zulu", or beside the phone's: no older name wins for being greater
#[test]
fn an_older_name_does_not_win_over_the_one_just_typed() {
    for (noted, old_here) in [(true, true), (true, false), (false, false)] {
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow, mut phone, old) = laptop_and_phone(tmp.path(), b"Zulu|");
        phone.put(N, b"Alien|").unwrap();
        phone.sync().unwrap();
        get(&d);
        let page = d.with_client(|c| Ok(c.heads_of(N)[0].id)).unwrap();
        only_here(&d, &slow, &[old]);
        let _sync = hold_client(&d);
        let m = d.saves("mail");
        if noted {
            m.update_here(N, title, &mut |now| Ok(Some(title(now, now.unwrap_or(b"|"), format!("{}seen", said(now.unwrap_or(b"|"))).as_bytes()).unwrap()))).unwrap();
        }
        if !old_here {
            let_go(&d.storage_dir());
        }
        let (_, now) = m.change(N, title, Some(&merged::stamp(page)), b"Alien|", b"Brazil|").unwrap();
        let want = if noted { "Brazil|seen" } else { "Brazil|" };
        assert_eq!(said(&now), want, "noted {noted}, old here {old_here}");
        drop(_sync);
        slow.release();
        d.with_client_mut(|c| Ok(crate::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
        assert_eq!(said(&m.update_joined(N, title, &mut |_| Ok(None)).unwrap().unwrap()), want, "noted {noted}, old here {old_here}");
    }
}

// While the phone's newer record is only on a silent box, many changes, each in
// storage before the next, are one copy beside it and not many, and all of them
// are there once joined
#[test]
fn many_changes_beside_a_silent_box_are_one_copy() {
    crate::example_app::register_mail();
    for held in [false, true] {
        let (tmp, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (d, slow) = with_slow_box(tmp.path());
        d.saves("mail").put_stamped(N, b"x").unwrap();
        crate::testing::until_whole(&d);
        let mut phone = second(&d, &other.path().join("phone"), &slow);
        phone.put(N, b"theirs x").unwrap();
        phone.sync().unwrap();
        d.with_client_mut(|c| c.sync().map(drop).map_err(|e| e.to_string())).unwrap();
        let_go(&d.dir);
        slow.hold();
        for word in ["a", "b", "b", "c"] {
            let sync = held.then(|| hold_client(&d));
            note(&d.saves("mail"), word);
            drop(sync);
            d.with_client_mut(|c| Ok(crate::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
            assert_eq!(d.with_client(|c| Ok(c.heads_of(N).len())).unwrap(), 2, "held {held}, after {word}");
        }
        slow.release();
        assert_eq!(said(&record(&d.saves("mail"))), "a b c theirs x", "held {held}");
    }
}

// Storage free, and refusing every write: a change is kept here all the same,
// and there is one record with all of it once storage writes again
#[test]
fn what_storage_refuses_is_kept_here() {
    crate::example_app::register_mail();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let m = d.saves("mail");
    m.put_stamped(N, b"x y").unwrap();
    let page = read(&d);
    let full = Arc::new(commonty_storage::boxes::Faults::default());
    let refuses = |on: bool| d.with_client_mut(|c| { c.faults = on.then(|| full.clone()); Ok(()) }).unwrap();
    let new = "mail/new";
    refuses(true);
    full.crash_after(0);
    change(&m, &page, "typed", "x");
    note(&m, "noted");
    m.put_stamped(new, b"n").unwrap();
    assert!(d.saves("mail").waits(), "storage took it");
    full.disarm();
    refuses(false);
    d.with_client_mut(|c| Ok(crate::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
    assert_eq!(said(&record(&m)), "noted typed y");
    for name in [N, new] {
        assert_eq!(d.with_client(|c| Ok(c.heads_of(name).len())).unwrap(), 1, "{name}");
    }
    assert_eq!(d.with_client(|c| c.get(new).map_err(|e| e.to_string())).unwrap(), b"n");
}

// One removed on the phone, or here with storage not told yet, is no longer
// changed, and does not come back
#[test]
fn a_record_that_was_removed_does_not_come_back() {
    crate::example_app::register_mail();
    for held in [false, true] {
        for here in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let d = alone(tmp.path());
            d.unlock(Some(PIN)).unwrap();
            let m = d.saves("mail");
            m.put_stamped(N, b"x y").unwrap();
            let page = read(&d);
            if !here {
                d.with_client_mut(|c| c.delete(N).map(drop).map_err(|e| e.to_string())).unwrap();
            }
            let sync = held.then(|| hold_client(&d));
            if here {
                m.delete(N).unwrap();
            }
            let answer = m.change(N, join, page.1.as_deref(), &page.0, b"x y z").unwrap_err();
            assert!(answer.contains("removed it") || answer.contains("was removed"), "{answer}");
            drop(sync);
            d.with_client_mut(|c| Ok(crate::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
            assert!(d.with_client(|c| Ok(c.heads_of(N).is_empty())).unwrap(), "held {held}, here {here}");
        }
    }
}

// made and changed again before storage has any of it, over a lock; a mark
// given while it waited is still good once storage has it
#[test]
fn a_new_record_is_changed_while_it_waits_and_after() {
    crate::example_app::register_mail();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let m = d.saves("mail");
    let sync = hold_client(&d);
    let mark = m.put_stamped(N, b"x").unwrap();
    let page = change(&m, &(b"x".to_vec(), Some(mark)), "y", "");
    assert_eq!(said(&page.0), "x y");
    drop(sync);
    d.lock(commonty_app_core::lock::Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(said(&record(&m)), "x y");
    d.with_client_mut(|c| Ok(crate::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
    let page = change(&m, &page, "z", "x");
    assert_eq!(said(&page.0), "y z");
    assert_eq!(d.with_client(|c| Ok(c.heads_of(N).len())).unwrap(), 1);
    // not a name of the app's: with the storage free and not
    for held in [false, true] {
        let _sync = held.then(|| hold_client(&d));
        assert!(m.put_stamped("photos/state", b"x").is_err());
        assert!(m.update_here("photos/state", join, &mut |_| Ok(Some(b"x".to_vec()))).is_err());
        assert!(m.change("photos/state", join, None, b"", b"x").is_err());
    }
}

#[test]
fn an_app_that_ends_keeps_the_record_it_was_told_of() {
    crate::example_app::register_mail();
    let before = |d: &Device| drop(d.saves("mail").put_stamped(N, b"x y").unwrap());
    let shows = |d: &Device| said(&record(&d.saves("mail")));
    let typed = |d: &Device| d.saves("mail").change(N, join, read(d).1.as_deref(), b"x y", b"y z").map(drop);
    ended_at_every_step(&before, &typed, &shows);
    ended_at_every_step(&before, &|d| { let _sync = hold_client(d); typed(d) }, &shows);
    ended_at_every_step(&|_| {}, &|d| { let _sync = hold_client(d); d.saves("mail").put_stamped(N, b"new").map(drop) }, &shows);
}

// The page shows the laptop's version, the phone's came beside it, and
// what both were made from is not on this device
#[test]
fn a_word_taken_away_stays_away() {
    crate::example_app::register_mail();
    let mut bad = vec![];
    for (held, only_theirs) in [(false, false), (true, false), (false, true), (true, true)] {
        let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (d, slow) = with_slow_box(one.path());
        let m = d.saves("mail");
        m.put_stamped(N, b"x").unwrap();
        crate::testing::until_whole(&d);
        let mut phone = second(&d, &two.path().join("phone"), &slow);
        let page = change(&m, &read(&d), "y", "");
        crate::testing::until_whole(&d);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        // offline until now
        phone.put_on(N, b"x p", phone.heads_of(N).first().map(|v| v.id)).unwrap();
        phone.sync().unwrap();
        d.with_client_mut(|c| c.sync().map(drop).map_err(|e| e.to_string())).unwrap();
        let_go(&d.storage_dir());
        d.with_client(|c| {
            let heads = c.heads_of(N);
            assert_eq!(heads.len(), 2);
            for l in c.list_under(N).iter().filter(|l| !only_theirs || Some(merged::stamp(l.version)) != page.1) { for r in c.not_here(&l.name).unwrap() { c.bring_here(&r).unwrap(); } }
            assert!(!merged::here(c, N), "what both were made from is here");
            Ok(())
        }).unwrap();
        slow.hold();
        let sync = held.then(|| hold_client(&d));
        assert!(!words(&change(&m, &page, "", "y").0).contains("y"));
        drop(sync);
        slow.release();
        d.with_client_mut(|c| Ok(crate::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
        let end = said(&record(&m));
        if end != "p x" { bad.push((held, only_theirs, end)); }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

// The app noted something on an older version, which waits, and the
// person then takes away a word of the newer one their page shows
#[test]
fn a_note_waits_and_a_word_is_taken_away() {
    crate::example_app::register_mail();
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (d, slow) = with_slow_box(one.path());
    let m = d.saves("mail");
    m.put_stamped(N, b"x").unwrap();
    crate::testing::until_whole(&d);
    let first = d.with_client(|c| Ok(c.heads_of(N)[0].clone())).unwrap();
    let mut phone = second(&d, &two.path().join("phone"), &slow);
    phone.put(N, b"x y").unwrap();
    phone.sync().unwrap();
    let_go(&d.storage_dir());
    d.with_client(|c| { for r in c.not_here(N).unwrap() { c.bring_here(&r).unwrap(); } Ok(()) }).unwrap();
    d.with_client_mut(|c| c.sync().map(drop).map_err(|e| e.to_string())).unwrap();
    let page = read(&d);
    assert_eq!(said(&page.0), "x y");
    assert!(!d.with_client(|c| Ok(merged::here(c, N))).unwrap(), "it is all here");
    assert!(d.with_client(|c| Ok(c.version_here(&first))).unwrap());
    slow.hold();
    let sync = hold_client(&d);
    note(&m, "n");
    assert!(!words(&change(&m, &page, "", "y").0).contains("y"));
    drop(sync);
    slow.release();
    d.with_client_mut(|c| Ok(crate::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
    let end = said(&record(&m));
    assert_eq!(end, "n x");
}
