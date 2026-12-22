// One file every device writes (merged.rs): devices that change it before
// syncing each keep their change, in any order of syncing, again and again,
// offline for long, and across a crash in the middle of the merge.
use commonty_storage::boxes::{Faults, MemStore};
use commonty_storage::client::Client;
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
