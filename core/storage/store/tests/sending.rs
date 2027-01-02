// A locked phone's file on its way to the boxes (docs/design/add-key.md):
// stopped after any step it goes on, it is whole at each box before it counts,
// and once it is sent the phone can't open it any more.
use commonty_storage::adder::{drop_name, Grant, ADDERS, GOOD_FOR};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::dropped::{About, PART};
use commonty_storage::keys::{Key, KeySigner};
use commonty_storage::sending::{DropBox, Sent, Upload};
use ed25519_dalek::SigningKey;
use std::cell::{Cell, RefCell};
use std::io::Cursor;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tempfile::TempDir;

const NOW: u64 = 1_800_000_000;

struct World { _dir: TempDir, boxes: Vec<Arc<MemStore>>, client: Client }

fn world(free: &[u64]) -> World {
    let dir = TempDir::new().unwrap();
    let boxes: Vec<Arc<MemStore>> = free.iter().map(|f| Arc::new(MemStore::new(*f))).collect();
    let (mut client, _) = Client::init(&dir.path().join("0"), "phone").unwrap();
    client.clock = Some(1_000_000);
    for (i, b) in boxes.iter().enumerate() {
        // the last two boxes stand in one home
        let home = i.min(free.len().saturating_sub(2));
        client.attach(100 + i as u64, "region", &format!("home{home}"), &format!("box{i}"), b.clone());
    }
    client.sync().unwrap();
    World { _dir: dir, boxes, client }
}

// a box as the add key's rule has it: nothing is changed, and nothing else asked
struct At { store: Arc<MemStore>, down: Cell<bool>, full: Cell<bool>, lost: Cell<bool>, asked: RefCell<Vec<String>> }
impl At {
    fn new(store: &Arc<MemStore>) -> At { At { store: store.clone(), down: Cell::new(false), full: Cell::new(false), lost: Cell::new(false), asked: RefCell::new(vec![]) } }
}
impl DropBox for At {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        if self.down.get() { return Err(std::io::ErrorKind::NotConnected.into()); }
        if self.full.get() { return Err(std::io::ErrorKind::PermissionDenied.into()); }
        self.asked.borrow_mut().push(name.into());
        if self.store.exists(name)? { assert!(self.store.get(name)? == bytes, "{name} sent with other bytes"); } else { self.store.put(name, bytes)?; }
        // taken, and the answer never came
        if self.lost.get() { Err(std::io::ErrorKind::TimedOut.into()) } else { Ok(()) }
    }
    fn whole(&self, name: &str, len: u64, hash: &[u8; 32]) -> std::io::Result<bool> {
        if self.down.get() { return Err(std::io::ErrorKind::NotConnected.into()); }
        Ok(self.store.get(name).is_ok_and(|b| b.len() as u64 == len && blake3::hash(&b).as_bytes() == hash))
    }
}

fn phone() -> SigningKey { SigningKey::from_bytes(&[7; 32]) }
fn bytes(n: usize) -> Vec<u8> { (0..n).map(|i| (i * 7 + i / 251) as u8).collect() }
fn begin(file: &[u8]) -> Upload {
    Upload::begin(About { name: "IMG_1.jpg".into(), kind: "image/jpeg".into(), folder: "Camera".into(), time: 1_700_000_000 }, file).unwrap()
}

impl World {
    fn inbox(&self) -> (u64, Key) { let (g, k) = self.client.ring().current(); (g, k.inbox_public()) }
    fn go(&self, u: &mut Upload, file: &[u8], at: &[At], now: u64) -> Sent {
        let (gen, inbox) = self.inbox();
        let to: Vec<(u64, &dyn DropBox)> = at.iter().enumerate().map(|(i, b)| (100 + i as u64, b as &dyn DropBox)).collect();
        u.go(&phone(), (gen, &inbox), &mut Cursor::new(file), &to, now, &mut |_| Ok(true)).unwrap()
    }
    // what an unlocked device reads of it
    fn reads(&self) -> Option<Vec<u8>> {
        let drops = self.client.drops();
        let w = drops.waiting().pop()?;
        let h = self.client.open_upload(&w, &drops.headers(&w)).ok()?;
        let mut out = vec![];
        drops.read(&h, &mut |b| { out.extend_from_slice(b); Ok(()) }).ok()?;
        assert_eq!(h.about.folder, "Camera");
        Some(out)
    }
    fn granted(&self) { let g = self.client.granting().next(&phone().public(), 0, NOW).unwrap(); assert!(!self.client.granting().put(&g).is_empty()); }
}

#[test]
fn a_file_stopped_after_every_step_is_the_file_at_every_box() {
    let w = world(&[1 << 40; 3]);
    w.granted();
    let file = bytes(2 * PART + 77);
    let at: Vec<At> = w.boxes.iter().map(At::new).collect();
    let to: Vec<(u64, &dyn DropBox)> = at.iter().enumerate().map(|(i, b)| (100 + i as u64, b as &dyn DropBox)).collect();
    let (gen, inbox) = w.inbox();
    let mut disk = begin(&file).encode();
    let mut runs = 0;
    loop {
        // the phone's job ends after one step, and a new one has only its disk
        let mut u = Upload::decode(&disk).unwrap();
        let mut next = None;
        let sent = u.go(&phone(), (gen, &inbox), &mut Cursor::new(&file), &to, NOW, &mut |u| { next = Some(u.encode()); Ok(false) }).unwrap();
        disk = next.unwrap();
        runs += 1;
        if sent == Sent::All { break; }
        assert!(w.reads().is_none(), "found before it was whole");
        assert!(runs < 10);
    }
    assert_eq!(runs, 5, "a run for each part, one to seal the header and one to send it");
    assert_eq!(w.reads().unwrap(), file);
    for b in &at { assert_eq!(b.asked.borrow().len(), 4, "a part is sent once to a box"); assert_eq!(b.asked.borrow()[3], drop_name(&phone().public(), &Upload::decode(&disk).unwrap().id(), None), "the header last"); }
}

// told to stop while the header is sealed, with every part at the boxes
#[test]
fn no_header_goes_up_once_the_phone_may_send_no_more() {
    let w = world(&[1 << 40; 3]);
    w.granted();
    let file = bytes(900);
    let at: Vec<At> = w.boxes.iter().map(At::new).collect();
    let to: Vec<(u64, &dyn DropBox)> = at.iter().enumerate().map(|(i, b)| (100 + i as u64, b as &dyn DropBox)).collect();
    let (gen, inbox) = w.inbox();
    let mut u = begin(&file);
    let mut asked = 0;
    let sent = u.go(&phone(), (gen, &inbox), &mut Cursor::new(&file), &to, NOW, &mut |_| { asked += 1; Ok(asked == 1) }).unwrap();
    assert_eq!((sent, asked), (Sent::Going, 2));
    for b in &at { assert_eq!(b.asked.borrow().len(), 1, "its one part"); }
    assert!(w.reads().is_none());
    assert_eq!(w.go(&mut u, &file, &at, NOW), Sent::All);
    assert_eq!(w.reads().unwrap(), file);
}

#[test]
fn a_sent_file_can_not_be_opened_by_the_phone_and_not_before() {
    let w = world(&[1 << 40; 3]);
    let file = bytes(900);
    let at: Vec<At> = w.boxes.iter().map(At::new).collect();
    at[2].down.set(true);
    let mut u = begin(&file);
    assert_eq!(w.go(&mut u, &file, &at, NOW), Sent::Going);
    assert_eq!(w.go(&mut u, &file, &at, NOW + 86_399), Sent::Going);
    assert!(u.opens(), "two of three, and not a day yet");
    let mut day = u.clone();
    assert_eq!(w.go(&mut day, &file, &at, NOW + 86_400), Sent::All);
    assert!(!day.opens());
    at[2].down.set(false);
    assert_eq!(w.go(&mut u, &file, &at, NOW + 10), Sent::All);
    assert!(!u.opens() && !Upload::decode(&u.encode()).unwrap().opens());
    assert_eq!(at[0].asked.borrow().len(), 2, "a box that has it is not sent it again");
    // one box is one copy: the key stays, and a second box gets it too
    let mut one = begin(&file);
    assert_eq!(w.go(&mut one, &file, &at[..1], NOW + 900_000), Sent::All);
    assert!(one.opens());
    assert_eq!(w.go(&mut one, &file, &at[..2], NOW + 900_000), Sent::All);
    assert!(!one.opens());
}

#[test]
fn a_file_changed_between_two_runs_is_given_up() {
    let w = world(&[1 << 40; 3]);
    let file = bytes(PART + 500);
    let at: Vec<At> = w.boxes.iter().map(At::new).collect();
    let mut other = file.clone();
    other[PART + 3] ^= 1;
    let longer = [&file[..], b"x"].concat();
    for now in [&other, &longer, &file[..PART].to_vec(), &file[..9].to_vec()] {
        let mut u = begin(&file);
        assert_eq!(w.go(&mut u, now, &at, NOW), Sent::Changed);
        assert!(!w.boxes.iter().any(|b| b.exists(&drop_name(&phone().public(), &u.id(), None)).unwrap()), "never with a header");
    }
}

#[test]
fn a_box_that_took_a_part_unheard_is_sent_the_same_bytes() {
    let w = world(&[1 << 40; 3]);
    w.granted();
    let file = bytes(PART + 500);
    let at: Vec<At> = w.boxes.iter().map(At::new).collect();
    let mut u = begin(&file);
    for b in &at { b.lost.set(true); }
    for _ in 0..3 {
        assert_eq!(w.go(&mut u, &file, &at, NOW), Sent::Going);
        u = Upload::decode(&u.encode()).unwrap();
    }
    at[0].lost.set(false);
    assert_eq!(w.go(&mut u, &file, &at, NOW), Sent::Going);
    for b in &at { b.lost.set(false); }
    assert_eq!(w.go(&mut u, &file, &at, NOW), Sent::All);
    assert_eq!(w.reads().unwrap(), file);
}

#[test]
fn nothing_more_is_sealed_to_a_generation_that_is_over() {
    let w = world(&[1 << 40; 3]);
    let file = bytes(500);
    let at: Vec<At> = w.boxes.iter().map(At::new).collect();
    let (gen, inbox) = w.inbox();
    let mut u = begin(&file);
    // the first box took the old header unheard, the others were away
    let run = |u: &mut Upload, gen: u64, inbox: &Key| {
        let to: Vec<(u64, &dyn DropBox)> = at.iter().enumerate().map(|(i, b)| (100 + i as u64, b as &dyn DropBox)).collect();
        u.go(&phone(), (gen, inbox), &mut Cursor::new(&file), &to, NOW, &mut |u| {
            // from the header's making on, only the first hears, and is not heard
            if u.encode().len() > 700 { at[0].lost.set(true); at[1].down.set(true); at[2].down.set(true); }
            Ok(true)
        }).unwrap()
    };
    assert_eq!(run(&mut u, gen, &inbox), Sent::Going);
    let name = drop_name(&phone().public(), &u.id(), None);
    let old = w.boxes[0].get(&name).unwrap();
    assert!(!w.boxes[1].exists(&name).unwrap());
    for b in &at { b.lost.set(false); b.down.set(false); }
    let to: Vec<(u64, &dyn DropBox)> = at.iter().enumerate().map(|(i, b)| (100 + i as u64, b as &dyn DropBox)).collect();
    let sent = u.go(&phone(), (gen + 1, &inbox), &mut Cursor::new(&file), &to, NOW, &mut |_| Ok(true)).unwrap();
    assert_eq!(sent, Sent::All);
    assert_eq!(w.boxes[0].get(&name).unwrap(), old);
    let new = w.boxes[1].get(&name).unwrap();
    assert_eq!(new[8..16], (gen + 1).to_le_bytes());
    assert_eq!(w.boxes[2].get(&name).unwrap(), new);
}

#[test]
fn a_grant_goes_one_up_on_whatever_the_boxes_or_the_phone_remember() {
    let w = world(&[100_000, 40_000, 80_000, 90_000]);
    let me = phone().public();
    let g = w.client.granting().next(&me, 0, NOW).unwrap();
    assert_eq!((g.grant.number, g.grant.ends, g.grant.gen), (1, NOW + GOOD_FOR, w.inbox().0));
    assert_eq!(g.inbox, w.inbox().1);
    // three boxes: a home each at first, though the fourth has more free
    assert_eq!(g.places, vec![100, 103, 101]);
    let half = w.boxes[1].free().unwrap() / 2;
    assert_eq!((g.grant.half, g.grant.bytes), (half, half), "half of what the fullest of them has free");
    assert_eq!(w.client.granting().put(&g).len(), 4, "every box knows the key");
    assert_eq!(Grant::open(&w.boxes[2].get(&format!("{ADDERS}/{}", commonty_storage::stripe::hex(&me))).unwrap()).unwrap(), g.grant);
    // another device's number is not this one's
    let tablet = SigningKey::from_bytes(&[8; 32]);
    let theirs = Grant { device: tablet.public(), adder: [5; 32], number: 70, ..g.grant.clone() }.sign(&tablet).unwrap();
    w.boxes[0].put(&format!("{ADDERS}/{}", commonty_storage::stripe::hex(&[5; 32])), &theirs).unwrap();
    assert_eq!(w.client.granting().next(&me, 0, NOW).unwrap().grant.number, 2, "a phone that forgot asks the boxes");
    assert_eq!(w.client.granting().next(&me, 9, NOW).unwrap().grant.number, 10, "boxes that forgot do not set it back");
    // a new key of the same phone goes on from the old one's
    assert_eq!(w.client.granting().next(&[6; 32], 0, NOW).unwrap().grant.number, 2);
    // a box that is away is not sent to, and with none there is no grant
    w.boxes[0].offline.store(true, Ordering::SeqCst);
    assert!(!w.client.granting().next(&me, 0, NOW).unwrap().places.contains(&100));
    for b in &w.boxes { b.offline.store(true, Ordering::SeqCst); }
    assert!(w.client.granting().next(&me, 0, NOW).is_err());
}

#[test]
fn a_kept_upload_that_is_damaged_is_never_taken_for_one() {
    let w = world(&[1 << 40; 3]);
    let file = bytes(PART + 500);
    let at: Vec<At> = w.boxes.iter().map(At::new).collect();
    let mut u = begin(&file);
    w.go(&mut u, &file, &at[..1], NOW);
    let b = u.encode();
    assert!(Upload::decode(&b).unwrap() == u);
    for cut in 0..b.len() { assert!(Upload::decode(&b[..cut]).is_err(), "{cut}"); }
    assert!(Upload::decode(&[&b[..], b"x"].concat()).is_err());
}

#[test]
fn a_box_with_no_room_is_told_from_one_that_is_away() {
    let w = world(&[1 << 40; 2]);
    let file = bytes(2 * PART);
    let at: Vec<At> = w.boxes.iter().map(At::new).collect();
    let mut u = begin(&file);
    at.iter().for_each(|b| b.down.set(true));
    assert_eq!(w.go(&mut u, &file, &at, NOW), Sent::Going);
    at[0].down.set(false);
    at[0].full.set(true);
    assert_eq!(w.go(&mut u, &file, &at, NOW), Sent::NoRoom);
    // one takes it: it gets further
    at[1].down.set(false);
    assert_eq!(w.go(&mut u, &file, &at, NOW), Sent::Going);
    assert_eq!((u.lacks(100), u.lacks(101)), (file.len() as u64, 0));
    assert_eq!(w.go(&mut u, &file, &at, NOW), Sent::NoRoom);
    // every part there, and no room for the header
    at[0].full.set(false);
    let (gen, inbox) = w.inbox();
    let to: Vec<(u64, &dyn DropBox)> = vec![(100, &at[0])];
    let mut u = begin(&file);
    for _ in 0..2 { u.go(&phone(), (gen, &inbox), &mut Cursor::new(&file), &to, NOW, &mut |_| Ok(false)).unwrap(); }
    at[0].full.set(true);
    assert_eq!((u.lacks(100), w.go(&mut u, &file, &at[..1], NOW)), (0, Sent::NoRoom));
}

#[test]
fn an_upload_fits_by_its_grant_and_below_nine_tenths_of_two_disks() {
    const ALL: u64 = 1 << 30;
    let w = world(&[ALL; 3]);
    let file = bytes(3 * PART);
    let u = begin(&file);
    let most = file.len() as u64;
    let fits = |most| w.client.granting().fits(&u, &[100, 101, 102], most);
    assert!(fits(most) && !fits(most - 1));
    // what a disk of ten times as much still takes: one short of the file's length, and that
    let used = |b: &MemStore| b.capacity.load(Ordering::SeqCst) - b.space().unwrap().0;
    let over = |b: &MemStore, by: u64| b.capacity.store((used(b) + most - by).div_ceil(9) * 10, Ordering::SeqCst);
    over(&w.boxes[0], 9);
    assert!(fits(most), "two others have room");
    over(&w.boxes[1], 9);
    assert!(!fits(most));
    over(&w.boxes[1], 0);
    assert!(fits(most));
    // one that does not answer says nothing against it
    over(&w.boxes[1], 9);
    w.boxes[1].offline.store(true, Ordering::SeqCst);
    assert!(fits(most));
}
