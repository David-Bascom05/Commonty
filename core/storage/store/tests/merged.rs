// One file every device writes (merged.rs): devices that change it before
// syncing each keep their change, in any order of syncing, again and again,
// offline for long, and across a crash in the middle of the merge.
use commonty_storage::boxes::{Faults, MemStore};
use commonty_storage::client::{Client, Saved};
use commonty_storage::keys::Keys;
use commonty_storage::merged::{self, Mergeable, Merged};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tempfile::TempDir;

// marks: name -> on or off. A side that changed one from the base wins
#[derive(Clone, Debug, Default, PartialEq)]
struct Marks(BTreeMap<String, bool>);

impl Mergeable for Marks {
    fn decode(b: &[u8]) -> Option<Marks> {
        let text = std::str::from_utf8(b).ok()?.strip_prefix("marks\n")?;
        text.lines().map(|l| l.split_once('=').map(|(k, v)| (k.to_string(), v == "1"))).collect::<Option<_>>().map(Marks)
    }
    fn encode(&self) -> Vec<u8> {
        let mut s = String::from("marks\n");
        for (k, v) in &self.0 {
            s += &format!("{k}={}\n", u8::from(*v));
        }
        s.into_bytes()
    }
    fn merge(base: Option<&Marks>, a: &Marks, b: &Marks) -> Marks {
        let keys: BTreeSet<&String> = a.0.keys().chain(b.0.keys()).collect();
        Marks(keys
            .into_iter()
            .map(|k| {
                let (was, x, y) = (base.and_then(|m| m.0.get(k)), a.0.get(k), b.0.get(k));
                let v = match (x, y) {
                    (Some(x), Some(y)) if x == y => *x,
                    (Some(x), Some(y)) if was == Some(x) => *y,
                    (Some(x), Some(y)) if was == Some(y) => *x,
                    (Some(x), Some(y)) => *x || *y,
                    (x, y) => *x.or(y).unwrap(),
                };
                (k.clone(), v)
            })
            .collect())
    }
}

const PATH: &str = "mail/marks";

struct World {
    dir: TempDir,
    store: Arc<MemStore>,
    devices: Vec<Client>,
}

fn attach(c: &mut Client, s: &Arc<MemStore>) {
    c.attach(1, "r", "h", "b", s.clone());
}

fn world(n: usize) -> World {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(MemStore::new(1 << 40));
    let (mut first, rk) = Client::init(&dir.path().join("0"), "d0").unwrap();
    first.clock = Some(1_000_000);
    attach(&mut first, &store);
    first.sync().unwrap();
    let keys = Keys::from_recovery(&rk).unwrap();
    let mut devices = vec![first];
    for i in 1..n {
        let mut c = Client::create(&dir.path().join(i.to_string()), &format!("d{i}"), keys.clone()).unwrap();
        c.clock = Some(1_000_000);
        attach(&mut c, &store);
        c.sync().unwrap();
        devices.push(c);
    }
    World { dir, store, devices }
}

impl World {
    // every device sends and takes in, twice round
    fn sync(&mut self, order: &[usize]) {
        for _ in 0..2 {
            for &i in order {
                self.devices[i].sync().unwrap();
            }
        }
    }
    fn set(&mut self, d: usize, marks: &[(&str, bool)]) {
        let c = &mut self.devices[d];
        let r: Merged<Marks> = merged::read(c, PATH).unwrap();
        let mut m = r.value.clone().unwrap_or_default();
        for (k, v) in marks {
            m.0.insert(k.to_string(), *v);
        }
        c.clock = c.clock.map(|t| t + 1);
        merged::write(c, PATH, &r, &m).unwrap();
    }
    fn get(&self, d: usize) -> Vec<(String, bool)> {
        let r: Merged<Marks> = merged::read(&self.devices[d], PATH).unwrap();
        r.value.unwrap_or_default().0.into_iter().collect()
    }
}

fn marks(m: &[(&str, bool)]) -> Vec<(String, bool)> {
    m.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

const ORDERS: [[usize; 3]; 6] = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];

#[test]
fn three_devices_offline_keep_every_change_in_any_sync_order() {
    for order in ORDERS {
        for settler in 0..3 {
            let mut w = world(3);
            w.set(0, &[("a", true), ("b", true), ("c", false)]);
            w.sync(&[0, 1, 2]);
            w.set(0, &[("a", false)]); // taken off
            w.set(1, &[("c", true)]);
            for n in 0..5 {
                w.set(2, &[(&format!("new{n}"), true)]); // offline for long
            }
            w.sync(&order);
            let want = marks(&[("a", false), ("b", true), ("c", true), ("new0", true), ("new1", true), ("new2", true), ("new3", true), ("new4", true)]);
            assert_eq!(w.get(settler), want, "read, {order:?}");
            assert!(merged::settle::<Marks>(&mut w.devices[settler], PATH).unwrap());
            assert_eq!(w.devices[settler].heads_of(PATH).len(), 1);
            assert!(!merged::settle::<Marks>(&mut w.devices[settler], PATH).unwrap(), "again");
            w.sync(&order);
            for d in 0..3 {
                assert_eq!(w.get(d), want, "after, {order:?}");
                assert!(w.devices[d].list().iter().all(|f| !f.conflict), "{order:?}");
            }
        }
    }
}

// two devices merge the same two copies before either hears of the other's
// merge; a third, offline since before, takes a mark off
#[test]
fn merges_made_at_once_merge_and_a_mark_taken_off_stays_off() {
    for order in ORDERS {
        let mut w = world(3);
        w.set(0, &[("a", true), ("b", false)]);
        w.sync(&[0, 1, 2]);
        w.set(0, &[("x", true)]);
        w.set(1, &[("y", true)]);
        w.sync(&[0, 1]);
        // device 2 has seen one side only, and changes it later
        w.devices[2].sync().unwrap();
        merged::settle::<Marks>(&mut w.devices[0], PATH).unwrap();
        merged::settle::<Marks>(&mut w.devices[1], PATH).unwrap();
        w.set(2, &[("a", false), ("x", false), ("y", false)]);
        w.sync(&order);
        merged::settle::<Marks>(&mut w.devices[order[0]], PATH).unwrap();
        w.sync(&order);
        for d in 0..3 {
            assert_eq!(w.get(d), marks(&[("a", false), ("b", false), ("x", false), ("y", false)]), "{order:?} {d}");
        }
    }
}

// an older release reads the current version alone and writes over it
#[test]
fn an_older_release_writing_beside_loses_nothing() {
    let mut w = world(3);
    w.set(0, &[("a", true)]);
    w.sync(&[0, 1, 2]);
    w.set(0, &[("new", true)]);
    let old = |c: &mut Client, k: &str, v: bool| {
        let mut m = Marks::decode(&c.get(PATH).unwrap()).unwrap();
        m.0.insert(k.into(), v);
        c.clock = c.clock.map(|t| t + 10);
        c.put(PATH, &m.encode()).unwrap();
    };
    old(&mut w.devices[1], "a", false);
    old(&mut w.devices[1], "old", true);
    w.sync(&[0, 1, 2]);
    merged::settle::<Marks>(&mut w.devices[0], PATH).unwrap();
    w.sync(&[0, 1, 2]);
    let want = marks(&[("a", false), ("new", true), ("old", true)]);
    for d in 0..3 {
        assert_eq!(w.get(d), want);
        assert_eq!(Marks::decode(&w.devices[d].get(PATH).unwrap()).unwrap().0.into_iter().collect::<Vec<_>>(), want);
    }
}

#[test]
fn a_crash_at_any_step_of_the_merge_loses_nothing() {
    let mut crashes = 0;
    for steps in 0..16 {
        let mut w = world(2);
        w.set(0, &[("a", true)]);
        w.sync(&[0, 1]);
        w.set(0, &[("x", true)]);
        w.set(1, &[("a", false)]);
        w.sync(&[0, 1]);
        let faults = Arc::new(Faults::default());
        w.devices[0].faults = Some(faults.clone());
        faults.crash_after(steps);
        let done = merged::settle::<Marks>(&mut w.devices[0], PATH);
        crashes += u32::from(faults.crashed());
        drop(w.devices.remove(0));
        let mut again = Client::open(&w.dir.path().join("0")).unwrap();
        again.clock = Some(2_000_000);
        attach(&mut again, &w.store);
        w.devices.insert(0, again);
        // all of the merge or none of it
        let heads = w.devices[0].heads_of(PATH).len();
        assert!(heads == 1 || heads == 2, "{steps}: {heads}");
        merged::settle::<Marks>(&mut w.devices[0], PATH).unwrap();
        w.sync(&[0, 1]);
        for d in 0..2 {
            assert_eq!(w.get(d), marks(&[("a", false), ("x", true)]), "{steps} {done:?}");
        }
    }
    assert!(crashes >= 3, "the merge was crashed in: {crashes}");
}

#[test]
fn what_cannot_be_read_is_an_error_and_is_left_as_it_is() {
    let mut w = world(2);
    let none: Merged<Marks> = merged::read(&w.devices[0], PATH).unwrap();
    assert!(none.value.is_none(), "never saved");
    w.devices[0].put(PATH, b"half a fi").unwrap();
    assert!(merged::read::<Marks>(&w.devices[0], PATH).is_err());
    assert!(!merged::settle::<Marks>(&mut w.devices[0], PATH).unwrap(), "nothing to fold in, nothing written");
    assert_eq!(w.devices[0].get(PATH).unwrap(), b"half a fi");

    // a conflict copy that does not read stays, the readable one is used
    let mut w = world(2);
    w.set(0, &[("a", true)]);
    w.sync(&[0, 1]);
    w.devices[0].clock = Some(1_000_100);
    w.devices[0].put(PATH, b"junk").unwrap();
    w.set(1, &[("b", true)]);
    w.devices[1].clock = Some(3_000_000);
    w.set(1, &[("c", true)]);
    w.sync(&[0, 1]);
    let r: Merged<Marks> = merged::read(&w.devices[0], PATH).unwrap();
    assert_eq!(r.unread, 1);
    merged::settle::<Marks>(&mut w.devices[0], PATH).unwrap();
    assert_eq!(w.devices[0].heads_of(PATH).len(), 2, "the unread copy is kept");
}

#[test]
fn a_file_deleted_by_hand_is_not_taken_as_empty() {
    let mut w = world(1);
    w.set(0, &[("a", true)]);
    w.devices[0].delete(PATH).unwrap();
    assert_eq!(w.get(0), marks(&[("a", true)]));
}

#[test]
fn a_purged_file_starts_again() {
    let mut w = world(1);
    w.set(0, &[("a", true)]);
    w.devices[0].purge(PATH, PATH).unwrap();
    w.set(0, &[("b", true)]);
    assert_eq!(w.get(0), marks(&[("b", true)]));
}

// all marks of either, for records changed with no box asked
fn join(base: Option<&[u8]>, a: &[u8], b: &[u8]) -> Option<Vec<u8>> {
    let base = base.and_then(Marks::decode);
    Some(Marks::merge(base.as_ref(), &Marks::decode(a)?, &Marks::decode(b)?).encode())
}

fn on(names: &[&str]) -> Vec<u8> {
    Marks(names.iter().map(|n| (n.to_string(), true)).collect()).encode()
}

// Made on what is there, joined with what is there and on this device, or
// saved beside what only the box has and joined by the next update: no box is
// asked for any of it, and every device ends with both changes
#[test]
fn a_change_asks_no_box_and_ends_joined() {
    use std::sync::atomic::Ordering::SeqCst;
    for (theirs, here) in [(false, true), (true, true), (true, false)] {
        let mut w = world(2);
        w.devices[1].keep_prefixes = vec!["mail/".into()];
        let first = w.devices[0].put(PATH, &on(&["was"])).unwrap();
        w.sync(&[0, 1]);
        assert_eq!(w.devices[1].get(PATH).unwrap(), on(&["was"]));
        if theirs {
            w.devices[0].put(PATH, &on(&["was", "theirs"])).unwrap();
            w.devices[0].sync().unwrap();
            w.devices[1].sync().unwrap();
            if here { w.devices[1].get(PATH).unwrap(); }
        }
        let reads = w.store.reads.load(SeqCst);
        let (id, now) = merged::change_on(&mut w.devices[1], PATH, join, Some(first), &on(&["was"]), &on(&["mine", "was"])).unwrap();
        assert_eq!(w.store.reads.load(SeqCst), reads, "the box was asked: {theirs} {here}");
        assert_eq!(merged::of_stamp(&merged::stamp(id)), Some(id));
        let shown: &[&str] = if theirs && here { &["mine", "theirs", "was"] } else { &["mine", "was"] };
        assert_eq!(now, on(shown), "{theirs} {here}");
        w.sync(&[1, 0]);
        let want = if theirs { on(&["mine", "theirs", "was"]) } else { on(&["mine", "was"]) };
        for d in [1, 0] {
            assert_eq!(merged::update(&mut w.devices[d], PATH, join, &mut |_| Ok(None)).unwrap(), Some(want.clone()), "device {d}: {theirs} {here}");
            w.sync(&[1, 0]);
        }
        assert_eq!(w.devices[0].list().iter().filter(|l| l.name.starts_with("mail/")).count(), 1, "one record is left");
    }
}

#[test]
fn a_change_of_a_record_removed_meanwhile_is_refused() {
    let mut w = world(1);
    let c = &mut w.devices[0];
    let first = c.put(PATH, &on(&["was"])).unwrap();
    c.delete(PATH).unwrap();
    assert!(merged::change_on(c, PATH, join, Some(first), &on(&["was"]), &on(&["mine", "was"])).is_err());
    assert!(c.get(PATH).is_err());
}

// A joined record waited, and storage takes it in later: what it let go of
// stays gone also where another device went on from the copy it was joined with
#[test]
fn a_joined_record_that_waited_still_knows_what_it_replaced() {
    for cut in [false, true] {
        let mut w = world(2);
        w.set(0, &[("was", true)]);
        w.sync(&[0, 1]);
        w.set(0, &[("one", true)]);
        w.set(1, &[("two", true)]);
        w.sync(&[0, 1]);
        let two = w.devices[1].put("mail/other", b"x").unwrap().device;
        let heads: Vec<_> = w.devices[0].heads_of(PATH).iter().map(|v| v.id).collect();
        let (theirs, own): (Vec<_>, Vec<_>) = heads.iter().partition(|v| v.device == two);
        let mine = Marks([("one", true), ("two", false), ("was", true)].map(|(k, v)| (k.to_string(), v)).into()).encode();
        let c = &mut w.devices[0];
        let at = c.clock.unwrap() + 1;
        let saved = Saved { at, after: None };
        c.clock = Some(at + 500);
        let id = match cut {
            false => c.put_saved_for(PATH, &mine, Some(own[0]), saved, &theirs).unwrap(),
            // an earlier version was cut off between the two
            true => {
                let id = c.put_saved(PATH, &mine, Some(own[0]), saved).unwrap();
                assert_eq!(c.put_saved_for(PATH, &mine, Some(own[0]), saved, &theirs).unwrap(), id);
                id
            }
        };
        assert_eq!(c.heads_of(PATH).iter().map(|v| (v.id, v.time)).collect::<Vec<_>>(), [(id, at)]);
        assert_eq!(c.put_saved_for(PATH, &mine, Some(own[0]), saved, &theirs).unwrap(), id, "given twice");
        if cut {
            continue;
        }
        // offline, on the copy it had
        let late = Marks([("two", true), ("was", true), ("late", true)].map(|(k, v)| (k.to_string(), v)).into()).encode();
        w.devices[1].put_on(PATH, &late, Some(theirs[0])).unwrap();
        w.sync(&[1, 0]);
        for d in 0..2 {
            assert_eq!(w.get(d), marks(&[("late", true), ("one", true), ("two", false), ("was", true)]));
        }
    }
}

// Deleted on one device and changed on another, neither knowing: every device
// names it, until one says that it stays. A copy that was joined, or a deletion
// that was known of, is none
#[test]
fn a_record_that_outlived_a_deletion_is_named_until_it_is_said_to_stay() {
    let named = |w: &World| w.devices.iter().map(|c| merged::outlived(c, "mail/").into_iter().map(|o| o.name).collect::<Vec<_>>()).collect::<Vec<_>>();
    for (first, twice) in [([0, 1], false), ([1, 0], false), ([0, 1], true)] {
        let mut w = world(2);
        let was = w.devices[0].put(PATH, &on(&["was"])).unwrap();
        w.sync(&[0, 1]);
        for d in &w.devices[..2] { d.get(PATH).unwrap(); }
        assert_eq!(named(&w), [[""; 0]; 2]);
        if twice { w.devices[0].put(PATH, &on(&["last", "was"])).unwrap(); }
        w.devices[0].delete(PATH).unwrap();
        merged::change_on(&mut w.devices[1], PATH, join, Some(was), &on(&["was"]), &on(&["mine", "was"])).unwrap();
        w.sync(&first);
        for d in &w.devices[..2] { d.get(PATH).unwrap(); }
        assert_eq!(named(&w), [[PATH]; 2], "{first:?}");
        for (d, own) in [(0, false), (1, true)] {
            let o = merged::outlived(&w.devices[d], "mail/").remove(0);
            assert_eq!((o.own, o.now, o.before), (own, on(&["mine", "was"]), Some(on(&["was"]))));
            assert_eq!(o.was, Some(if twice { on(&["last", "was"]) } else { on(&["was"]) }));
        }
        merged::stands(&mut w.devices[1], PATH).unwrap();
        w.sync(&first);
        assert_eq!(named(&w), [[""; 0]; 2], "it stays");
        for c in &w.devices {
            assert_eq!(c.get(PATH).unwrap(), on(&["mine", "was"]));
            assert_eq!(c.heads_of(PATH).len(), 1);
        }
        // deleted by one who knows it, it is gone
        w.devices[0].delete(PATH).unwrap();
        w.sync(&first);
        assert!(w.devices.iter().all(|c| c.get(PATH).is_err()));
        assert_eq!(named(&w), [[""; 0]; 2]);
    }
    // both changed it, and one joined the two
    let mut w = world(2);
    w.set(0, &[("was", true)]);
    w.sync(&[0, 1]);
    for d in 0..2 { w.set(d, &[(["one", "two"][d], true)]); }
    w.sync(&[0, 1]);
    assert!(merged::settle::<Marks>(&mut w.devices[0], PATH).unwrap());
    w.set(0, &[("three", true)]);
    w.sync(&[0, 1]);
    assert_eq!(named(&w), [[""; 0]; 2], "a copy joined is no deletion");
}

// Prepared beside the client, written only on what it was made from
#[test]
fn what_was_prepared_is_not_written_over_a_later_version() {
    let mut w = world(1);
    let c = &mut w.devices[0];
    c.put(PATH, &on(&["was"])).unwrap();
    let mut add = |now: Option<&[u8]>| Ok(join(None, now.unwrap(), &on(&["mine"])));
    let made = merged::prepare(c, PATH, join, &mut add).unwrap();
    c.put(PATH, &on(&["later", "was"])).unwrap();
    assert_eq!(made.write(c, PATH).unwrap(), None);
    assert_eq!(c.get(PATH).unwrap(), on(&["later", "was"]));
    let made = merged::prepare(c, PATH, join, &mut add).unwrap();
    assert!(made.write(c, PATH).unwrap().is_some());
    assert_eq!(c.get(PATH).unwrap(), on(&["later", "mine", "was"]));
}

// Two copies on this device with what they were made from are joined at once,
// whatever older versions only the box has; without that nothing is asked for
// and the change waits beside them
#[test]
fn two_copies_are_here_with_what_they_were_made_from() {
    use std::sync::atomic::Ordering::SeqCst;
    for base_here in [true, false] {
        let mut w = world(3);
        w.devices[2].keep_prefixes = vec!["mail/".into()];
        for marks in [&["oldest"][..], &["older", "oldest"], &["older", "oldest", "was"]] { w.devices[0].put(PATH, &on(marks)).unwrap(); }
        w.sync(&[0, 1, 2]);
        if base_here { w.devices[2].get(PATH).unwrap(); }
        for (d, own) in [(0, "one"), (1, "two")] { w.devices[d].put(PATH, &on(&["older", "oldest", own, "was"])).unwrap(); }
        w.sync(&[0, 1, 2]);
        let c = &mut w.devices[2];
        assert!(!merged::here(c, PATH), "not read yet");
        for name in c.kept_missing() { c.get(&name).unwrap(); }
        assert_eq!(merged::here(c, PATH), base_here);
        let reads = w.store.reads.load(SeqCst);
        let add = |now: Option<&[u8]>| Ok(Some(now.map_or(on(&["three"]), |now| join(None, now, &on(&["three"])).unwrap())));
        let made = merged::update_here(c, PATH, join, &mut { add }).unwrap().unwrap();
        assert_eq!(w.store.reads.load(SeqCst), reads, "the box was asked, base here {base_here}");
        let all = on(&["older", "oldest", "one", "three", "two", "was"]);
        assert_eq!(made, if base_here { all.clone() } else { on(&["three"]) });
        assert_eq!(merged::update(c, PATH, join, &mut |_| Ok(None)).unwrap(), Some(all), "base here {base_here}");
    }
}

// Another device made the very same change and took it off again, and only the
// box has what it left: the change made here is a new one, not that old one
#[test]
fn a_change_made_and_taken_off_elsewhere_is_made_again_here() {
    // on the version it was made from, and with nothing known of the record
    for known in [true, false] {
        let mut w = world(2);
        w.devices[1].keep_prefixes = vec!["mail/".into()];
        let was: &[&str] = if known { &["was"] } else { &[] };
        let first = known.then(|| w.devices[0].put(PATH, &on(was)).unwrap());
        w.sync(&[0, 1]);
        if known { w.devices[1].get(PATH).unwrap(); }
        let mine = on(&[&["mine"], was].concat());
        w.devices[0].put(PATH, &mine).unwrap();
        w.devices[0].put(PATH, &on(&[&["other"], was].concat())).unwrap();
        w.sync(&[0, 1]);
        let c = &mut w.devices[1];
        assert!(!merged::here(c, PATH));
        if known {
            merged::change_on(c, PATH, join, first, &on(was), &mine).unwrap();
        } else {
            merged::update_here(c, PATH, join, &mut |now| { assert!(now.is_none()); Ok(Some(mine.clone())) }).unwrap();
        }
        // given again, it is that one still
        let copies = c.heads_of(PATH).len();
        assert_eq!(copies, 2, "{known}");
        if known { merged::change_on(c, PATH, join, first, &on(was), &mine).unwrap(); }
        assert_eq!(c.heads_of(PATH).len(), copies);
        let all = on(&[&["mine", "other"], was].concat());
        assert_eq!(merged::update(c, PATH, join, &mut |_| Ok(None)).unwrap(), Some(all), "{known}");
    }
}

// The last version of a removed record is read by a join too
#[test]
fn a_removed_record_only_the_box_has_is_not_asked_for() {
    use std::sync::atomic::Ordering::SeqCst;
    let mut w = world(2);
    w.devices[0].put(PATH, &on(&["was"])).unwrap();
    w.devices[0].delete(PATH).unwrap();
    w.sync(&[0, 1]);
    let reads = w.store.reads.load(SeqCst);
    let c = &mut w.devices[1];
    assert!(!merged::here(c, PATH));
    let made = merged::update_here(c, PATH, join, &mut |now| { assert!(now.is_none()); Ok(Some(on(&["mine"]))) }).unwrap();
    assert_eq!(made, Some(on(&["mine"])));
    assert_eq!(w.store.reads.load(SeqCst), reads, "the box was asked");
    assert!(merged::here(&w.devices[0], PATH), "it wrote it");
}

// While what another device left is only on the box, a record changed again and
// again is one copy beside it, and all of it is there once joined
#[test]
fn many_changes_beside_a_box_are_one_copy() {
    let mut w = world(2);
    w.devices[1].keep_prefixes = vec!["mail/".into()];
    w.devices[0].put(PATH, &on(&["theirs"])).unwrap();
    w.sync(&[0, 1]);
    let c = &mut w.devices[1];
    let names = ["a", "b", "b", "c"];
    for (n, name) in names.iter().enumerate() {
        assert!(!merged::here(c, PATH));
        merged::update_here(c, PATH, join, &mut |now| join(None, now.unwrap_or(&on(&[])), &on(&[name])).map(Some).ok_or("unread".into())).unwrap();
        assert_eq!(c.heads_of(PATH).len(), 2, "after change {n}");
    }
    assert_eq!(c.versions_of(PATH).len(), 4, "the same again is no new version");
    w.sync(&[1, 0]);
    for c in &mut w.devices {
        assert_eq!(merged::update(c, PATH, join, &mut |_| Ok(None)).unwrap(), Some(on(&["a", "b", "c", "theirs"])));
    }
}
