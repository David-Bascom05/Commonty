// Everything a person deleted is in Trash on every device, each version on its
// own, and comes back from there; and a file changed and then moved is still
// there while its new contents are on their way.
use commonty_storage::boxes::MemStore;
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use commonty_storage_core::index::VersionId;
use std::sync::Arc;
use tempfile::TempDir;

struct Devices {
    dir: TempDir,
    keys: Keys,
    boxes: Vec<Arc<MemStore>>,
    all: Vec<Client>,
    now: u64,
}

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
}

impl Devices {
    // `n` devices that all have "f" with "first" in it
    fn new(n: usize) -> Devices {
        let dir = TempDir::new().unwrap();
        let (mut a, recovery) = Client::init(&dir.path().join("0"), "d0").unwrap();
        let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
        attach(&mut a, &boxes);
        let mut d = Devices { dir, keys: Keys::from_recovery(&recovery).unwrap(), boxes, all: vec![a], now: 1_000_000 };
        d.at(0).put("f", b"first").unwrap();
        d.at(0).sync().unwrap();
        for i in 1..n {
            let c = d.joined(&i.to_string());
            d.all.push(c);
        }
        d.settle(&(0..n).collect::<Vec<_>>());
        d
    }

    fn joined(&self, name: &str) -> Client {
        let mut c = Client::create(&self.dir.path().join(name), &format!("d{name}"), Keys::from_master(*self.keys.master())).unwrap();
        c.clock = Some(self.now);
        attach(&mut c, &self.boxes);
        c.sync().unwrap();
        c
    }

    // the device, a second later than anything before
    fn at(&mut self, i: usize) -> &mut Client {
        self.now += 1;
        self.all[i].clock = Some(self.now);
        &mut self.all[i]
    }

    // every device has what every other did, told in this order
    fn settle(&mut self, order: &[usize]) {
        for _ in 0..2 {
            for i in order {
                self.at(*i).sync().unwrap();
            }
        }
    }

    // the list of what it has goes to the boxes, the contents do not
    fn tell_before_uploading(&mut self, i: usize) {
        let c = self.at(i);
        let n = c.writes().now().count;
        c.send_catalog(n).unwrap();
    }
}

fn text(c: &Client, v: VersionId) -> String {
    String::from_utf8(c.read_version(c.version(v).unwrap()).unwrap()).unwrap()
}

fn shows(c: &Client) -> Vec<String> {
    let mut all: Vec<String> = c.list().iter().map(|l| String::from_utf8(c.get(&l.name).unwrap()).unwrap()).collect();
    all.sort();
    all
}

fn named(c: &Client) -> Vec<String> {
    c.list().into_iter().map(|l| l.name).collect()
}

fn trash(c: &Client) -> Vec<String> {
    let mut all: Vec<String> = c.deleted().iter().map(|l| { assert_eq!(l.name, "f"); text(c, l.version) }).collect();
    all.sort();
    all
}

fn in_trash(c: &Client, what: &str) -> VersionId {
    c.deleted().iter().find(|l| text(c, l.version) == what).unwrap_or_else(|| panic!("{what:?} is not in Trash: {:?}", trash(c))).version
}

fn delete(c: &mut Client, what: &str) {
    let name = c.list().into_iter().find(|l| c.get(&l.name).unwrap() == what.as_bytes()).unwrap_or_else(|| panic!("no {what:?}")).name;
    c.delete(&name).unwrap();
}

fn back(c: &mut Client, v: VersionId) {
    c.restore_beside(&[], &[], &[v]).unwrap();
}

// every order of 0..n
fn orders(n: usize) -> Vec<Vec<usize>> {
    if n == 0 {
        return vec![vec![]];
    }
    orders(n - 1).into_iter().flat_map(|o| (0..n).map(move |at| { let mut o = o.clone(); o.insert(at, n - 1); o })).collect()
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

// Each device changed the file, so there are as many versions of it; any of
// them deleted, by any device: exactly those are in Trash, on every device,
// and each comes back by itself, whatever comes first
#[test]
fn a_deleted_conflict_copy_is_in_trash_and_comes_back() {
    for n in [2, 3] {
        for order in orders(n) {
            for gone in 1..1usize << n {
                let mut d = Devices::new(n);
                let what: Vec<String> = (0..n).map(|i| format!("by {i}")).collect();
                for i in &order {
                    d.at(*i).put("f", what[*i].as_bytes()).unwrap();
                }
                d.settle(&order);
                for c in &d.all {
                    assert_eq!(shows(c), what);
                }
                // by the device next to the one that made it
                for i in order.iter().filter(|i| gone >> **i & 1 == 1) {
                    delete(d.at((i + 1) % n), &what[*i]);
                }
                d.settle(&order);
                let (went, stayed): (Vec<_>, Vec<_>) = (0..n).partition(|i| gone >> i & 1 == 1);
                let say = |l: &[usize]| l.iter().map(|i| what[*i].clone()).collect::<Vec<_>>();
                for c in &d.all {
                    assert_eq!((shows(c), trash(c)), (say(&stayed), say(&went)), "{order:?}, {went:?} deleted");
                }
                let (mut left, mut there) = (went.clone(), stayed.clone());
                for i in order.iter().filter(|i| went.contains(i)) {
                    let c = d.at(*i);
                    let v = in_trash(c, &what[*i]);
                    back(c, v);
                    d.settle(&order);
                    left.retain(|l| l != i);
                    there.push(*i);
                    for c in &d.all {
                        assert_eq!((shows(c), trash(c)), (sorted(say(&there)), say(&left)), "{order:?}, {went:?} deleted, {i} put back");
                    }
                }
                d.settle(&order);
                for c in &d.all {
                    assert_eq!((shows(c), trash(c), named(c).len()), (what.clone(), vec![], n), "{order:?}, all put back");
                }
            }
        }
    }
}

// Deleted on several devices at once, some of which had changed it before:
// what the changes made is in Trash, or the file itself when none changed it;
// put back by one, it is back for all, and once only
#[test]
fn a_file_deleted_on_several_devices_is_in_trash() {
    for n in [2, 3] {
        for order in orders(n) {
            for changed in 0..1usize << n {
                let mut d = Devices::new(n);
                for i in &order {
                    if changed >> i & 1 == 1 {
                        d.at(*i).put("f", format!("by {i}").as_bytes()).unwrap();
                    }
                    d.at(*i).delete("f").unwrap();
                }
                d.settle(&order);
                let mut want: Vec<String> = (0..n).filter(|i| changed >> i & 1 == 1).map(|i| format!("by {i}")).collect();
                if want.is_empty() {
                    want.push("first".into());
                }
                for c in d.all.iter().chain([&d.joined("new")]) {
                    assert_eq!((shows(c), trash(c)), (vec![], want.clone()), "{order:?}, changed {changed:b}");
                }
                for w in &want {
                    let c = d.at(order[0]);
                    let v = in_trash(c, w);
                    back(c, v);
                    d.settle(&order);
                }
                for c in &d.all {
                    assert_eq!((shows(c), trash(c)), (want.clone(), vec![]), "{order:?}, changed {changed:b}, put back");
                }
                // and deleted again it is there again
                delete(d.at(order[0]), &want[0]);
                d.settle(&order);
                for c in &d.all {
                    assert_eq!(trash(c), want[..1], "{order:?}, changed {changed:b}, deleted again");
                }
            }
        }
    }
}

// Two devices put one file back at once, or one deletes it as the other does:
// it is there, with its bytes
#[test]
fn put_back_and_deleted_again_at_once_loses_nothing() {
    for n in [2, 3] {
        for order in orders(n) {
            for backs in 1..1usize << n {
                let mut d = Devices::new(n);
                d.at(0).delete("f").unwrap();
                d.settle(&order);
                for i in &order {
                    let c = d.at(*i);
                    if backs >> i & 1 == 1 {
                        let v = in_trash(c, "first");
                        back(c, v);
                    }
                }
                d.settle(&order);
                for c in &d.all {
                    assert!(shows(c).iter().all(|t| t == "first") && !shows(c).is_empty() && trash(c).is_empty(), "{order:?} {backs:b}: {:?} {:?}", shows(c), trash(c));
                }
            }
        }
    }
}

// Two copies, any of them put back, or both at once, also when both were saved
// in one second: each has the name it had, on every device
#[test]
fn a_copy_put_back_leaves_the_name_where_it_is() {
    for one_second in [false, true] {
        for by in [0, 1] {
            let mut d = Devices::new(2);
            d.at(0).put("f", b"by 0").unwrap();
            if one_second { d.now -= 1; }
            d.at(1).put("f", b"by 1").unwrap();
            d.settle(&[0, 1]);
            let who = |c: &Client| c.list().into_iter().map(|l| (l.name == "f", c.get(&l.name).unwrap())).collect::<std::collections::BTreeSet<_>>();
            let before = who(&d.all[0]);
            assert_eq!(before.len(), 2);
            for gone in [vec!["by 0"], vec!["by 1"], vec!["by 0", "by 1"], vec!["by 1", "by 0"]] {
                let c = d.at(by);
                for g in &gone { delete(c, g); }
                let v: Vec<_> = gone.iter().map(|g| in_trash(c, g)).collect();
                c.restore_beside(&[], &[], &v).unwrap();
                d.settle(&[0, 1]);
                for c in &d.all {
                    assert_eq!(who(c), before, "{gone:?} by {by}, one second {one_second}");
                }
            }
        }
    }
}

// Changed, then renamed, on a device whose list goes out before the contents,
// and which may be lost then: the others show the file as it was, under its
// old name, until the new contents are there, and nothing is in Trash
#[test]
fn a_file_changed_and_renamed_stays_until_its_contents_are_there() {
    for n in [2, 3] {
        for order in orders(n) {
            // renamed once or twice, alone, in a folder, or over another file
            for how in ["f to g", "f to g to h", "folder", "onto another"] {
                for lost in [true, false] {
                    let mut d = Devices::new(n);
                    if how == "folder" { d.at(0).rename("f", "in/f").unwrap(); }
                    if how == "onto another" { d.at(0).put("g", b"other").unwrap(); }
                    d.settle(&order);
                    let before = (named(&d.all[1]), shows(&d.all[1]));
                    let old = if how == "folder" { "in/f" } else { "f" };
                    d.at(0).put(old, b"changed").unwrap();
                    let new = match how {
                        "folder" => { d.at(0).rename_folder("in", "out").unwrap(); "out/f" }
                        "f to g to h" => { d.at(0).rename("f", "g").unwrap(); d.at(0).rename("g", "h").unwrap(); "h" }
                        _ => { d.at(0).rename("f", "g").unwrap(); "g" }
                    };
                    d.tell_before_uploading(0);
                    for i in order.iter().filter(|i| **i != 0) { d.at(*i).sync().unwrap(); }
                    for c in d.all[1..].iter().chain([&d.joined("new")]) {
                        assert_eq!((named(c), shows(c)), before, "{how}, {order:?}");
                        assert!(c.deleted().is_empty() && c.on_its_way(old), "{how}, {order:?}");
                    }
                    if lost { continue; }
                    d.settle(&order);
                    for c in &d.all {
                        assert_eq!((named(c), shows(c)), (vec![new.to_string()], vec!["changed".to_string()]), "{how}, {order:?}, arrived");
                    }
                }
            }
        }
    }
}

// The same, and changed under its old name elsewhere meanwhile: both are there
#[test]
fn a_change_under_the_old_name_stands_beside_the_renamed_file() {
    for n in [2, 3] {
        for order in orders(n) {
            let mut d = Devices::new(n);
            d.at(0).put("f", b"changed").unwrap();
            d.at(0).rename("f", "g").unwrap();
            d.tell_before_uploading(0);
            d.at(1).sync().unwrap();
            d.at(1).put("f", b"mine").unwrap();
            assert_eq!(shows(&d.all[1]), ["mine"]);
            d.settle(&order);
            for c in &d.all {
                assert_eq!((named(c), shows(c)), (vec!["f".to_string(), "g".to_string()], vec!["changed".to_string(), "mine".to_string()]), "{order:?}");
                assert!(c.deleted().is_empty());
            }
        }
    }
}

// Changed, then deleted, and the contents never came: Trash has the last
// version there is, and the newest once it is there
#[test]
fn a_file_changed_and_deleted_before_it_came_is_in_trash_as_it_was() {
    for renamed in [false, true] {
        let mut d = Devices::new(2);
        d.at(0).put("f", b"changed").unwrap();
        let name = if renamed { d.at(0).rename("f", "g").unwrap(); "g" } else { "f" };
        d.at(0).delete(name).unwrap();
        d.tell_before_uploading(0);
        d.at(1).sync().unwrap();
        let c = d.at(1);
        assert_eq!((shows(c), trash(c)), (vec![], vec!["first".to_string()]));
        let v = in_trash(c, "first");
        back(c, v);
        assert_eq!((shows(c), trash(c)), (vec!["first".to_string()], vec![]));
        d.settle(&[0, 1]);
        for c in &d.all {
            assert_eq!(shows(c), ["first"]);
            let t: Vec<_> = c.deleted().iter().map(|l| (l.name.clone(), text(c, l.version))).collect();
            assert_eq!(t, [(name.to_string(), "changed".to_string())]);
        }
    }
}
