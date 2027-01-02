// What a locked phone put down, filed in by unlocked devices
// (docs/design/add-key.md, "Filing in"): found only with a grant of the
// account's own, read whole from boxes that each hold part of it, listed so
// that it never comes back, and let go only once the list is at the boxes.
use commonty_storage::adder::{drop_name, Grant, ADDERS};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::filing::{By, Done, Waiting, Whole};
use commonty_storage::client::Client;
use commonty_storage::dropped::{parts_of, seal_header, seal_part, About, Fixed, Item, PART};
use commonty_storage::keys::{DeviceKey, Key, KeySigner, Keys};
use commonty_storage::Error;
use ed25519_dalek::SigningKey;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tempfile::TempDir;

const ENDS: u64 = 3_000_000;

struct World { _dir: TempDir, boxes: Vec<Arc<MemStore>>, devices: Vec<Client> }

fn world() -> World {
    let dir = TempDir::new().unwrap();
    let boxes: Vec<Arc<MemStore>> = (0..4).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    let attach = |c: &mut Client| {
        c.clock = Some(1_000_000);
        for (i, b) in boxes.iter().enumerate() {
            c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
        }
    };
    let (mut first, words) = Client::init(&dir.path().join("0"), "d0").unwrap();
    attach(&mut first);
    first.sync().unwrap();
    let mut second = Client::create(&dir.path().join("1"), "d1", Keys::from_recovery(&words).unwrap()).unwrap();
    attach(&mut second);
    second.sync().unwrap();
    first.sync().unwrap();
    World { _dir: dir, boxes, devices: vec![first, second] }
}

fn phone(n: u8) -> SigningKey { SigningKey::from_bytes(&[n; 32]) }
fn bytes(n: usize) -> Vec<u8> { (0..n).map(|i| (i * 7 + i / 251) as u8).collect() }

impl World {
    fn grant(&self, adder: &SigningKey, owner: Key, device: &dyn KeySigner, on: &[usize]) {
        let g = Grant { owner, device: device.public(), adder: adder.public(), gen: 0, number: 1, ends: ENDS, bytes: 1 << 30, parts: 100, half: 1 << 30 };
        for b in on {
            self.boxes[*b].put(&format!("{ADDERS}/{}", hex(&adder.public())), &g.sign(device).unwrap()).unwrap();
        }
    }
    fn granted(&self, adder: &SigningKey) {
        let key: Arc<dyn DeviceKey> = self.devices[0].device_key();
        self.grant(adder, self.devices[0].owner(), &Signs(key), &[0, 1, 2, 3]);
    }
    // a file put down whole at some boxes
    fn send(&self, adder: &SigningKey, file: &[u8], on: &[usize]) -> Waiting {
        let (item, me, fixed) = (Item::new().unwrap(), adder.public(), Fixed::read(file).unwrap());
        let mut all = vec![];
        let mut hashes = vec![];
        for n in 0..parts_of(fixed.len) {
            let at = n as usize * PART;
            let part = seal_part(&item, &me, &fixed, n, &file[at..file.len().min(at + PART)]).unwrap().unwrap();
            hashes.push(*blake3::hash(&part).as_bytes());
            all.push((drop_name(&me, &item.id, Some(n)), part));
        }
        let (gen, inbox) = commonty_storage::inbox::locked_key(self.devices[0].dir()).unwrap();
        let about = About { name: "IMG_1.jpg".into(), kind: "image/jpeg".into(), folder: "Camera".into(), time: 1_700_000_000 };
        all.push((drop_name(&me, &item.id, None), seal_header(&item, adder, &about, &fixed, &hashes, (gen, &inbox)).unwrap()));
        for b in on {
            for (name, part) in &all { self.boxes[*b].put(name, part).unwrap(); }
        }
        Waiting { adder: me, item: item.id, from: By::Device(self.devices[0].device_key().public()), ends: ENDS }
    }
    fn read(&self, d: usize, w: &Waiting) -> Result<Vec<u8>, Error> {
        let drops = self.devices[d].drops();
        let h = self.devices[d].open_upload(w, &drops.headers(w))?;
        let mut out = vec![];
        drops.read(&h, &mut |b| { out.extend_from_slice(b); Ok(()) })?;
        Ok(out)
    }
    // the file saved and sent as the app sends: the files up, then the other
    // devices told
    fn saved(&mut self, d: usize) -> Whole {
        self.devices[d].put("photos/a", b"a photo").unwrap();
        self.up(d);
        self.devices[d].read_back(&["photos/a".into()]).unwrap().unwrap()
    }
    fn up(&mut self, d: usize) {
        let count = self.devices[d].writes().now().count;
        self.devices[d].sync().unwrap();
        assert!(self.devices[d].send_catalog(count).unwrap());
    }
    fn left(&self) -> usize { self.boxes.iter().map(|b| b.list("drops/").unwrap().len()).sum() }
}

struct Signs(Arc<dyn DeviceKey>);
impl KeySigner for Signs {
    fn public(&self) -> Key { self.0.public() }
    fn sign(&self, m: &[u8]) -> [u8; 64] { self.0.sign(m) }
}
fn hex(k: &[u8]) -> String { k.iter().map(|b| format!("{b:02x}")).collect() }

#[test]
fn an_upload_is_read_whole_from_boxes_that_each_hold_only_some_of_it() {
    let w = world();
    w.granted(&phone(1));
    let file = bytes(2 * PART + 77);
    let up = w.send(&phone(1), &file, &[0, 1, 2]);
    assert_eq!(w.devices[1].drops().waiting(), vec![up.clone()], "found once, by a device that is not the phone");
    // each box spoils another part of it, and one its header
    let name = |p| drop_name(&up.adder, &up.item, p);
    w.boxes[0].tamper(&name(Some(0)), 30);
    w.boxes[1].delete(&name(Some(1))).unwrap();
    w.boxes[2].tamper(&name(Some(2)), 30);
    w.boxes[0].tamper(&name(None), 40);
    assert!(w.read(1, &up).unwrap() == file);
    w.boxes[1].delete(&name(Some(0))).unwrap();
    w.boxes[2].delete(&name(Some(0))).unwrap();
    assert!(w.read(1, &up).is_err(), "a part that no box has whole");
}

#[test]
fn only_an_add_key_that_a_device_of_the_account_granted_counts() {
    let w = world();
    let owner = w.devices[0].owner();
    w.send(&phone(1), b"no grant", &[0, 1, 2]);
    // granted by a key that never was a device, and for another account
    w.grant(&phone(2), owner, &phone(9), &[0]);
    w.send(&phone(2), b"a stranger's", &[0, 1, 2]);
    w.grant(&phone(3), [7; 32], &Signs(w.devices[0].device_key()), &[0]);
    w.send(&phone(3), b"another account's", &[0, 1, 2]);
    let before = w.left();
    assert_eq!(w.devices[1].drops().waiting(), vec![]);
    assert_eq!(w.left(), before, "left where it is");
}

#[test]
fn the_parts_of_an_unfinished_upload_go_only_once_no_box_takes_more_of_it() {
    let w = world();
    w.granted(&phone(1));
    let (half, whole) = (w.send(&phone(1), b"half sent", &[0, 1]), w.send(&phone(1), b"a photo", &[0, 1]));
    for b in [0, 1] { w.boxes[b].delete(&drop_name(&half.adder, &half.item, None)).unwrap(); }
    // one box has lost the photo's header, and the other has it
    w.boxes[0].delete(&drop_name(&whole.adder, &whole.item, None)).unwrap();
    // granted by nobody of this account: left where it is
    w.grant(&phone(2), w.devices[0].owner(), &phone(9), &[0]);
    let odd = w.send(&phone(2), b"a stranger's", &[0]);
    w.boxes[0].delete(&drop_name(&odd.adder, &odd.item, None)).unwrap();
    let drops = w.devices[1].drops();
    let all = drops.unfinished().unwrap();
    assert_eq!(all.iter().map(|u| u.item).collect::<Vec<_>>(), [half.item]);
    let before = w.left();
    for now in [0, ENDS, ENDS + 86_400] { assert!(!drops.clear_over(&all[0], now)); }
    assert_eq!(w.left(), before);
    // a box that is away may have the header
    w.boxes[2].offline.store(true, Ordering::SeqCst);
    assert!(drops.unfinished().is_none());
    w.boxes[2].offline.store(false, Ordering::SeqCst);
    assert!(drops.clear_over(&all[0], ENDS + 3 * 86_400));
    assert_eq!(w.left(), before - 2);
    assert_eq!(w.read(1, &whole).unwrap(), b"a photo");
}

#[test]
fn an_upload_without_its_header_is_not_finished() {
    let w = world();
    w.granted(&phone(1));
    let up = w.send(&phone(1), b"half sent", &[0]);
    w.boxes[0].delete(&drop_name(&up.adder, &up.item, None)).unwrap();
    assert_eq!(w.devices[1].drops().waiting(), vec![]);
}

#[test]
fn what_a_removed_device_sent_is_told_apart() {
    let mut w = world();
    let key = w.devices[1].device_key();
    w.grant(&phone(1), w.devices[0].owner(), &Signs(key.clone()), &[0]);
    w.send(&phone(1), b"from the removed one", &[0]);
    let from = |w: &World| w.devices[0].drops().waiting().iter().map(|u| u.from).collect::<Vec<_>>();
    assert_eq!(from(&w), vec![By::Device(key.public())]);
    w.devices[0].sync().unwrap();
    w.devices[0].revoke("d1").unwrap();
    assert_eq!(from(&w), vec![By::Removed(key.public())]);
}

#[test]
fn an_upload_goes_only_once_the_list_is_at_the_boxes() {
    let mut w = world();
    w.granted(&phone(1));
    let up = w.send(&phone(1), b"a photo", &[0, 1, 2]);
    let other = w.send(&phone(1), b"another photo", &[0, 1, 2]);
    let all = w.left();
    assert!(w.devices[0].may_clear(&up.adder, &up.item).unwrap().is_none(), "not on the list");
    let file = w.saved(0);
    w.devices[0].note_in(&up.adder, ENDS, up.item, &file).unwrap();
    assert!(w.devices[0].may_clear(&up.adder, &up.item).unwrap().is_none(), "the list is on this device alone");
    let count = w.devices[0].writes().now().count;
    w.devices[0].sync().unwrap();
    assert!(w.devices[0].may_clear(&up.adder, &up.item).unwrap().is_none(), "no other device was told yet");
    assert!(w.devices[0].send_catalog(count).unwrap());
    let leave = w.devices[0].may_clear(&up.adder, &up.item).unwrap().expect("the list is up");
    // the boxes lost the list's pieces since: nothing goes
    let gone: Vec<_> = w.boxes.iter().map(|b| b.list("pieces/").unwrap().into_iter().map(|n| (n.clone(), b.get(&n).unwrap())).collect::<Vec<_>>()).collect();
    for (b, names) in w.boxes.iter().zip(&gone) { for (n, _) in names { b.delete(n).unwrap(); } }
    assert!(!w.devices[0].drops().clear(&leave));
    assert_eq!(w.left(), all);
    for (b, names) in w.boxes.iter().zip(&gone) { for (n, v) in names { b.put(n, v).unwrap(); } }
    // a box away keeps its copy, and it goes when the box is back
    w.boxes[2].offline.store(true, Ordering::SeqCst);
    w.devices[0].drops().clear(&leave);
    w.boxes[2].offline.store(false, Ordering::SeqCst);
    assert!(w.devices[0].drops().waiting().contains(&up), "still at the box that was away");
    assert!(w.devices[0].drops().clear(&leave));
    assert_eq!(w.devices[0].drops().waiting(), vec![other], "the other one is untouched");
}

#[test]
fn an_upload_brought_back_after_it_was_filed_in_is_known_on_every_device() {
    let mut w = world();
    w.granted(&phone(1));
    let up = w.send(&phone(1), b"a photo", &[0]);
    // both devices file an item in before either hears of the other
    let mine = [3; 16];
    let (a, b) = (w.saved(0), w.saved(1));
    w.devices[0].note_in(&up.adder, ENDS, up.item, &a).unwrap();
    w.devices[1].note_in(&up.adder, ENDS + 5, mine, &b).unwrap();
    w.devices[1].note_given_up(&up.adder, ENDS + 5, up.item).unwrap();
    for _ in 0..2 { for d in &mut w.devices { d.sync().unwrap(); } }
    for d in &w.devices {
        let list = d.filed(&up.adder).unwrap();
        assert_eq!(list.ends, ENDS + 5);
        assert_eq!(list.items.into_iter().collect::<Vec<_>>(), {
            let mut want = vec![(mine, Done::In), (up.item, Done::In)];
            want.sort();
            want
        }, "filed in is stronger than given up, and nothing is lost");
    }
    // and nothing takes an item off again
    let list = w.devices[0].note_given_up(&up.adder, 1, up.item).unwrap();
    assert_eq!((list.items[&up.item], list.ends), (Done::In, ENDS + 5));
}

#[test]
fn a_list_that_is_not_one_is_never_taken_as_empty() {
    let mut w = world();
    let adder = phone(1).public();
    w.devices[0].put(&format!(".commonty/phone-uploads/{}", hex(&adder)), b"something else").unwrap();
    assert!(w.devices[0].filed(&adder).is_err());
    assert!(w.devices[0].note_given_up(&adder, ENDS, [1; 16]).is_err());
    assert!(w.devices[0].may_clear(&adder, &[1; 16]).is_err());
}

#[test]
fn a_file_counts_as_stored_only_once_it_is_whole_at_the_boxes() {
    let mut w = world();
    w.devices[0].put("photos/a", b"a photo").unwrap();
    assert!(w.devices[0].stored("photos/a").unwrap().is_none(), "on this device alone");
    w.up(0);
    let stored = w.devices[0].stored("photos/a").unwrap().unwrap();
    assert!(stored.whole() && w.devices[0].read_back(&["photos/a".into()]).unwrap().is_some());
    for b in &w.boxes { for n in b.list("pieces/").unwrap() { b.delete(&n).unwrap(); } }
    assert!(!stored.whole(), "a box's word from before does not count");
    assert!(w.devices[0].read_back(&["photos/a".into()]).unwrap().is_none());
}

#[test]
fn an_upload_brought_here_is_sealed_on_the_disk_and_read_from_any_place() {
    use std::io::{Read, Seek, SeekFrom};
    let w = world();
    w.granted(&phone(1));
    let file = bytes(PART + 1000);
    let up = w.send(&phone(1), &file, &[0, 1]);
    let (drops, dir) = (w.devices[1].drops(), TempDir::new().unwrap());
    let h = w.devices[1].open_upload(&up, &drops.headers(&up)).unwrap();
    // stopped after its first part: the rest is asked for alone
    drops.fetch(&h, dir.path()).unwrap();
    std::fs::remove_file(dir.path().join("1")).unwrap();
    for b in &w.boxes[..2] { b.delete(&drop_name(&up.adder, &up.item, Some(0))).unwrap(); }
    let here = drops.fetch(&h, dir.path()).unwrap();
    for f in std::fs::read_dir(dir.path()).unwrap() {
        let f = f.unwrap().path();
        if f.is_dir() { continue; }
        let b = std::fs::read(f).unwrap();
        assert!(!b.windows(64).any(|x| x == &file[..64] || x == &file[PART..PART + 64]), "the file's own bytes on the disk");
    }
    let mut all = vec![];
    here.open().read_to_end(&mut all).unwrap();
    assert!(all == file);
    let mut r = here.open();
    let mut some = [0; 40];
    r.seek(SeekFrom::Start(PART as u64 - 20)).unwrap();
    r.read_exact(&mut some).unwrap();
    assert_eq!(some, file[PART - 20..PART + 20]);
    r.seek(SeekFrom::End(-5)).unwrap();
    assert_eq!(r.read(&mut some).unwrap(), 5);
    // a part here that is not what the phone sent is asked for again
    std::fs::write(dir.path().join("0"), b"other").unwrap();
    assert!(drops.fetch(&h, dir.path()).is_err(), "no box has it any more");
}
