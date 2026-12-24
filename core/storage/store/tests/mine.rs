// "This box is mine": removing a box from the account drains this owner's
// pieces off it (docs/design/storage.md, Removing a box), losing nothing.
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::{finish_join, request_join, Client, Drain};
use commonty_storage::keys::{Key, Keys};
use commonty_storage::mine::{
    self, add_box, my_boxes, remove_box, rename_box, settle, MyBox, Slots, SEALED_LEN,
};
use ed25519_dalek::SigningKey;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::sync::Mutex;
use tempfile::TempDir;

struct World {
    dir: TempDir,
    c: Client,
    boxes: Vec<Arc<MemStore>>,
    master: [u8; 32],
}

fn data(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.truncate(len);
    out
}

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(
            100 + i as u64,
            &format!("region{}", i % 3),
            &format!("home{i}"),
            &format!("box{i}"),
            b.clone(),
        );
    }
}

fn world(n: usize) -> World {
    let dir = TempDir::new().unwrap();
    let (mut c, rk) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    let master = *Keys::from_recovery(&rk).unwrap().master();
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..n).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    attach(&mut c, &boxes);
    World {
        dir,
        c,
        boxes,
        master,
    }
}

// a device with nothing cached: every byte it reads comes from the boxes
fn fresh(w: &mut World) -> (TempDir, Client) {
    w.c.sync().unwrap();
    let dir = TempDir::new().unwrap();
    let mut c = Client::create(
        &dir.path().join("dev"),
        "reader",
        Keys::from_master(w.master),
    )
    .unwrap();
    c.clock = w.c.clock;
    attach(&mut c, &w.boxes);
    c.sync().unwrap();
    (dir, c)
}

fn files() -> Vec<(String, Vec<u8>)> {
    (0..6)
        .map(|i| (format!("f{i}"), data(300_000 + i * 700_000, 40 + i as u64)))
        .collect()
}

fn pieces(b: &MemStore) -> usize {
    b.list("pieces/").unwrap().len()
}

fn reads_all(w: &mut World, fs: &[(String, Vec<u8>)]) {
    let (_d, r) = fresh(w);
    for (name, f) in fs {
        assert_eq!(&r.get(name).unwrap(), f, "{name}");
    }
}

#[test]
fn removing_a_box_moves_its_pieces_and_keeps_the_ratio() {
    let mut w = world(5);
    let fs = files();
    for (name, f) in &fs {
        w.c.put(name, f).unwrap();
    }
    w.c.flush().unwrap();
    let x = (0..5).max_by_key(|i| pieces(&w.boxes[*i])).unwrap();
    let place = 100 + x as u64;
    let held = pieces(&w.boxes[x]) as u64;
    assert!(held > 0);
    let used = w.c.stored_bytes();

    w.c.set_drained(BTreeMap::from([(place, 0)])).unwrap();
    let d = w.c.drain(place).unwrap();
    assert_eq!(
        d,
        Drain {
            moved: held,
            waiting: 0,
            no_room: 0
        }
    );
    // nothing of this owner is left on it, records included
    assert_eq!(pieces(&w.boxes[x]), 0);
    assert!(w.boxes[x].list("stripes/").unwrap().is_empty());
    assert!(w.boxes[x].list("keep/").unwrap().is_empty());
    assert_eq!(w.c.held_at(place), 0);
    // the same pieces, elsewhere: usage is what it was
    assert_eq!(w.c.stored_bytes(), used);
    // every stripe still has all its pieces, each on a box of its own
    for b in w.c.cat.bundles.values() {
        let st = b.stripe.as_ref().unwrap();
        let places: BTreeSet<u64> = st.holders.iter().map(|h| h.place).collect();
        let indices: BTreeSet<u64> = st.holders.iter().map(|h| h.piece).collect();
        assert_eq!(places.len(), st.n() as usize);
        assert_eq!(indices.len(), st.n() as usize);
        assert!(!places.contains(&place));
    }
    reads_all(&mut w, &fs);
    // the spare still counts: any one other box lost, everything reads
    for other in (0..5).filter(|i| *i != x) {
        w.boxes[other].offline.store(true, Ordering::SeqCst);
        reads_all(&mut w, &fs);
        w.boxes[other].offline.store(false, Ordering::SeqCst);
    }
    // repair puts nothing back, and a new file goes elsewhere
    w.c.repair(false).unwrap();
    w.c.put("later", &data(900_000, 99)).unwrap();
    w.c.flush().unwrap();
    assert_eq!(pieces(&w.boxes[x]), 0);
    // a second run has nothing to do
    assert_eq!(w.c.drain(place).unwrap(), Drain::default());
    // and placement leaves it out after the device opens again
    let dir = w.dir.path().join("dev");
    let mut again = Client::open(&dir).unwrap();
    assert!(again.drained.contains_key(&place));
    again.clock = w.c.clock;
    attach(&mut again, &w.boxes);
    again.put("after reopening", &data(800_000, 98)).unwrap();
    again.flush().unwrap();
    assert_eq!(pieces(&w.boxes[x]), 0);
}

#[test]
fn with_nowhere_to_go_the_pieces_stay() {
    // three boxes at 2+1: every other box already holds a piece of each stripe
    let mut w = world(3);
    let fs = files();
    for (name, f) in &fs {
        w.c.put(name, f).unwrap();
    }
    w.c.flush().unwrap();
    let before: Vec<usize> = w.boxes.iter().map(|b| pieces(b)).collect();
    w.c.set_drained(BTreeMap::from([(100, 0)])).unwrap();
    let d = w.c.drain(100).unwrap();
    assert_eq!(d.moved, 0);
    assert_eq!(d.no_room, before[0] as u64);
    let after: Vec<usize> = w.boxes.iter().map(|b| pieces(b)).collect();
    assert_eq!(before, after);
    reads_all(&mut w, &fs);
    // a fourth box comes: the next run moves them there
    let more = Arc::new(MemStore::new(1 << 40));
    w.boxes.push(more.clone());
    w.c.attach(103, "region0", "home3", "box3", more.clone());
    let d = w.c.drain(100).unwrap();
    assert_eq!(d.moved, before[0] as u64);
    assert_eq!(pieces(&w.boxes[0]), 0);
    assert_eq!(pieces(&more), before[0]);
    reads_all(&mut w, &fs);
}

#[test]
fn a_box_away_or_a_bad_copy_loses_nothing() {
    let mut w = world(5);
    let fs = files();
    for (name, f) in &fs {
        w.c.put(name, f).unwrap();
    }
    w.c.flush().unwrap();
    let x = (0..5).max_by_key(|i| pieces(&w.boxes[*i])).unwrap();
    let place = 100 + x as u64;
    let held = pieces(&w.boxes[x]) as u64;
    w.c.set_drained(BTreeMap::from([(place, 0)])).unwrap();

    // away: nothing moves, nothing goes
    w.boxes[x].offline.store(true, Ordering::SeqCst);
    let d = w.c.drain(place).unwrap();
    assert_eq!((d.moved, d.waiting), (0, held));
    w.boxes[x].offline.store(false, Ordering::SeqCst);
    assert_eq!(pieces(&w.boxes[x]) as u64, held);

    // a changed copy is not copied, and stays until it can be rebuilt
    let names = w.boxes[x].list("pieces/").unwrap();
    assert!(w.boxes[x].tamper(&names[0], 200));
    let d = w.c.drain(place).unwrap();
    assert_eq!(d.moved, held - 1);
    assert_eq!(d.waiting, 1);
    assert_eq!(pieces(&w.boxes[x]), 1);
    reads_all(&mut w, &fs);
    // the box's own check throws it away and repair rebuilds it elsewhere
    w.c.repair(false).unwrap();
    w.c.drain(place).unwrap();
    assert_eq!(pieces(&w.boxes[x]), 0);
    reads_all(&mut w, &fs);
}

#[test]
fn usage_counts_every_piece_spares_included() {
    let mut w = world(4);
    w.c.put("f", &data(2_000_000, 7)).unwrap();
    w.c.flush().unwrap();
    let st =
        w.c.cat
            .bundles
            .values()
            .next()
            .unwrap()
            .stripe
            .clone()
            .unwrap();
    assert_eq!(w.c.stored_bytes(), st.piece_len * 3);
    let on_boxes: u64 = w.boxes.iter().map(|b| b.used()).sum();
    assert!(w.c.stored_bytes() <= on_boxes);
}

// The storage Worker's slots, by its rules (workers/storage/worker.js,
// minePut): a new slot signed by the key it names, a slot changed only by
// the key it holds, one length only
type Rows = Vec<(Key, Vec<u8>)>;

#[derive(Default)]
struct Board {
    rows: Mutex<BTreeMap<Key, (Key, Vec<u8>)>>,
    // a Worker that lies: this list instead of what it holds
    lie: Mutex<Option<Rows>>,
    writes: std::sync::atomic::AtomicUsize,
}

impl Slots for Board {
    fn list(&self) -> Result<Vec<(Key, Vec<u8>)>, String> {
        if let Some(l) = self.lie.lock().unwrap().clone() {
            return Ok(l);
        }
        Ok(self
            .rows
            .lock()
            .unwrap()
            .iter()
            .map(|(id, (_, s))| (*id, s.clone()))
            .collect())
    }
    fn put(
        &self,
        by: SigningKey,
        id: &Key,
        slot: &Key,
        sealed: Option<&[u8]>,
    ) -> Result<(), String> {
        let by = by.verifying_key().to_bytes();
        let mut rows = self.rows.lock().unwrap();
        let ok = match rows.get(id) {
            Some((held, _)) => *held == by,
            None => sealed.is_some() && by == *slot,
        };
        if !ok || sealed.is_some_and(|s| s.len() != SEALED_LEN) {
            return Err("403".into());
        }
        self.writes.fetch_add(1, Ordering::SeqCst);
        match sealed {
            Some(s) => rows.insert(*id, (*slot, s.to_vec())),
            None => rows.remove(id),
        };
        Ok(())
    }
}

fn my_boxes_only(c: &Client, board: &Board) -> Vec<MyBox> {
    mine::list_boxes(c, board).unwrap()
}

fn names(boxes: &[MyBox]) -> Vec<(String, String)> {
    boxes
        .iter()
        .map(|b| (b.id.clone(), b.name.clone()))
        .collect()
}

#[test]
fn a_member_sees_exactly_their_boxes_and_others_see_nothing_of_it() {
    let board = Board::default();
    let mut a = world(4);
    let mut b = world(4);
    // what B sees, as bytes: before A has any box
    let seen = |b: &mut World| format!("{:?}", my_boxes(&mut b.c, &board).unwrap());
    let before = seen(&mut b);
    assert_eq!(
        before,
        format!("{:?}", (Vec::<MyBox>::new(), Drain::default()))
    );

    add_box(&a.c, &board, "box0", "attic").unwrap();
    a.c.clock = Some(1_000_001);
    add_box(&a.c, &board, "box1", "Garage, left shelf").unwrap();
    assert!(
        add_box(&a.c, &board, "box1", "again").is_err(),
        "one record per box"
    );
    let (mine, _) = my_boxes(&mut a.c, &board).unwrap();
    assert_eq!(
        names(&mine),
        vec![
            ("box0".into(), "attic".into()),
            ("box1".into(), "Garage, left shelf".into())
        ]
    );
    assert_eq!(mine[0].place, Some(100));
    // B sees the very same bytes whether A owns boxes or not
    assert_eq!(seen(&mut b), before);

    // B's own box: each sees exactly its own
    add_box(&b.c, &board, "box2", "cupboard").unwrap();
    assert_eq!(
        names(&my_boxes(&mut b.c, &board).unwrap().0),
        vec![("box2".into(), "cupboard".into())]
    );
    assert_eq!(my_boxes(&mut a.c, &board).unwrap().0.len(), 2);
    // and A's second device, from the same account, sees A's
    let dir = TempDir::new().unwrap();
    let mut a2 = Client::create(
        &dir.path().join("dev"),
        "second",
        Keys::from_master(a.master),
    )
    .unwrap();
    a2.clock = a.c.clock;
    attach(&mut a2, &a.boxes);
    a.c.sync().unwrap();
    a2.sync().unwrap();
    assert_eq!(names(&my_boxes(&mut a2, &board).unwrap().0), names(&mine));

    // what anyone sees at the Worker: one length, random ids, no name, no key
    let listed = board.list().unwrap();
    assert_eq!(listed.len(), 3);
    let raw: Vec<u8> = listed
        .iter()
        .flat_map(|(id, s)| [id.as_slice(), s].concat())
        .collect();
    assert!(listed.iter().all(|(_, s)| s.len() == SEALED_LEN));
    for needle in [
        a.c.owner().to_vec(),
        b.c.owner().to_vec(),
        a.c.device_key().public().to_vec(),
        b"box0".to_vec(),
        b"attic".to_vec(),
    ] {
        assert!(!raw.windows(needle.len()).any(|w| w == needle.as_slice()));
    }
    // nothing ties two of A's slots together: their keys are unrelated
    let rows = board.rows.lock().unwrap();
    let slots: BTreeSet<Key> = rows.values().map(|(k, _)| *k).collect();
    assert_eq!(slots.len(), 3);
}

#[test]
fn renaming_replaces_the_record_and_nothing_else() {
    let board = Board::default();
    let mut a = world(3);
    let mut b = world(3);
    add_box(&a.c, &board, "box0", "attic").unwrap();
    add_box(&b.c, &board, "box1", "cupboard").unwrap();
    let ids: BTreeSet<Key> = board.list().unwrap().iter().map(|(id, _)| *id).collect();
    let theirs = board.list().unwrap();
    a.c.clock = Some(1_000_050);
    let renamed = rename_box(&a.c, &board, "box0", "loft").unwrap();
    assert_eq!((renamed.name.as_str(), renamed.added), ("loft", 1_000_000));
    assert_eq!(
        names(&my_boxes(&mut a.c, &board).unwrap().0),
        vec![("box0".into(), "loft".into())]
    );
    // the same slots; A's sealed anew, B's untouched
    let after = board.list().unwrap();
    assert_eq!(
        after.iter().map(|(id, _)| *id).collect::<BTreeSet<_>>(),
        ids
    );
    let changed = after.iter().zip(&theirs).filter(|(x, y)| x != y).count();
    assert_eq!(changed, 1);
    assert_eq!(
        names(&my_boxes(&mut b.c, &board).unwrap().0),
        vec![("box1".into(), "cupboard".into())]
    );
    // a name too long, or a box not on the account, is refused
    assert!(rename_box(&a.c, &board, "box0", &"x".repeat(65)).is_err());
    assert!(rename_box(&a.c, &board, "box1", "mine now").is_err());
    // B cannot change A's slot: it holds no key for it
    let (id, _) = board
        .list()
        .unwrap()
        .into_iter()
        .find(|(id, _)| ids.contains(id))
        .unwrap();
    let forged = SigningKey::from_bytes(&[9; 32]);
    let k = forged.verifying_key().to_bytes();
    assert!(board.put(forged, &id, &k, None).is_err());
}

#[test]
fn removing_drains_the_box_and_keeps_it_out() {
    let board = Board::default();
    let mut w = world(5);
    let fs = files();
    for (name, f) in &fs {
        w.c.put(name, f).unwrap();
    }
    w.c.flush().unwrap();
    let x = (0..5).max_by_key(|i| pieces(&w.boxes[*i])).unwrap();
    let id = format!("box{x}");
    let held = pieces(&w.boxes[x]) as u64;
    add_box(&w.c, &board, &id, "old one").unwrap();
    add_box(&w.c, &board, if x == 0 { "box1" } else { "box0" }, "keeper").unwrap();
    assert_eq!(board.list().unwrap().len(), 2);

    remove_box(&mut w.c, &board, &id).unwrap();
    // off the list at once; its pieces move at the next settle (each sync)
    assert_eq!(my_boxes_only(&w.c, &board).len(), 1);
    assert_eq!(pieces(&w.boxes[x]) as u64, held);
    let d = settle(&mut w.c, &board).unwrap();
    assert_eq!(
        d,
        Drain {
            moved: held,
            waiting: 0,
            no_room: 0
        }
    );
    assert_eq!(pieces(&w.boxes[x]), 0);
    // the record stays, marked removed: off the list, and out of placement
    assert_eq!(board.list().unwrap().len(), 2);
    let (left, _) = my_boxes(&mut w.c, &board).unwrap();
    assert_eq!(
        left.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
        vec!["keeper"]
    );
    reads_all(&mut w, &fs);
    assert!(remove_box(&mut w.c, &board, &id).is_err());
}

// Taken off and put back while it still keeps pieces: one of the account's
// boxes like any other, and its pieces stay
#[test]
fn a_box_taken_off_and_added_again_is_the_accounts_and_not_leaving() {
    let board = Board::default();
    let mut w = world(3);
    w.c.set_ratio("/", 2, 1).unwrap();
    w.c.put("f", &data(600_000, 61)).unwrap();
    w.c.flush().unwrap();
    add_box(&w.c, &board, "box0", "attic").unwrap();
    let held = pieces(&w.boxes[0]);
    assert!(held > 0 && mine::leaving(&w.c, &board).unwrap().is_empty());

    remove_box(&mut w.c, &board, "box0").unwrap();
    settle(&mut w.c, &board).unwrap();
    // no box has room for its pieces: leaving, and not on the account's list,
    // which is what a claim goes by to add it again (control.rs)
    assert_eq!(mine::leaving(&w.c, &board).unwrap().iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), ["box0"]);
    assert!(mine::list_boxes(&w.c, &board).unwrap().is_empty());

    w.c.clock = w.c.clock.map(|t| t + 10);
    add_box(&w.c, &board, "box0", "attic").unwrap();
    settle(&mut w.c, &board).unwrap();
    assert_eq!(mine::list_boxes(&w.c, &board).unwrap().len(), 1);
    assert!(mine::leaving(&w.c, &board).unwrap().is_empty());
    assert!(!w.c.drained.contains_key(&100));
    assert_eq!(pieces(&w.boxes[0]), held);
}

#[test]
fn removing_a_box_that_is_away_waits_and_loses_nothing() {
    let board = Board::default();
    let mut w = world(5);
    let fs = files();
    for (name, f) in &fs {
        w.c.put(name, f).unwrap();
    }
    w.c.flush().unwrap();
    let x = (0..5).max_by_key(|i| pieces(&w.boxes[*i])).unwrap();
    let id = format!("box{x}");
    let held = pieces(&w.boxes[x]) as u64;
    add_box(&w.c, &board, &id, "away").unwrap();
    w.boxes[x].offline.store(true, Ordering::SeqCst);
    remove_box(&mut w.c, &board, &id).unwrap();
    let d = settle(&mut w.c, &board).unwrap();
    assert_eq!((d.moved, d.waiting), (0, held));
    // off the list at once, its record kept (sealed, as any)
    assert!(my_boxes(&mut w.c, &board).unwrap().0.is_empty());
    assert_eq!(board.list().unwrap().len(), 1);
    // nothing new goes there meanwhile
    w.boxes[x].offline.store(false, Ordering::SeqCst);
    w.c.put("new", &data(700_000, 77)).unwrap();
    w.c.flush().unwrap();
    assert_eq!(pieces(&w.boxes[x]) as u64, held);
    // back: the next look drains it
    let (_, d) = my_boxes(&mut w.c, &board).unwrap();
    assert_eq!(d.moved, held);
    assert_eq!(pieces(&w.boxes[x]), 0);
    assert_eq!(board.list().unwrap().len(), 1);
    reads_all(&mut w, &fs);
    // and stays out of placement at every later look, on every device
    for i in 0..3 {
        my_boxes(&mut w.c, &board).unwrap();
        w.c.put(&format!("later{i}"), &data(700_000, 80 + i))
            .unwrap();
        w.c.flush().unwrap();
    }
    assert_eq!(pieces(&w.boxes[x]), 0);
    let dir = TempDir::new().unwrap();
    let mut second = Client::create(
        &dir.path().join("dev"),
        "second",
        Keys::from_master(w.master),
    )
    .unwrap();
    second.clock = w.c.clock;
    attach(&mut second, &w.boxes);
    w.c.sync().unwrap();
    second.sync().unwrap();
    my_boxes(&mut second, &board).unwrap();
    second.put("from the second", &data(900_000, 90)).unwrap();
    // the account never reached protection: the new device is best effort too
    second.flush().unwrap();
    assert!(!second.protection_status().established);
    assert_eq!(pieces(&w.boxes[x]), 0);
    // and it can be added back
    add_box(&w.c, &board, &id, "back").unwrap();
    assert_eq!(
        names(&my_boxes(&mut w.c, &board).unwrap().0),
        vec![(id, "back".into())]
    );
}

#[test]
fn after_a_revoke_records_move_to_the_new_generation() {
    let board = Board::default();
    let dir = TempDir::new().unwrap();
    let mut w = world(3);
    let d = dir.path().join("phone");
    let code = request_join(&d, "phone", w.boxes[0].clone(), &w.c.cat.boxes[0].clone()).unwrap();
    w.c.approve(&code).unwrap();
    let (mut phone, _) = finish_join(&d, w.boxes[0].clone()).unwrap();
    phone.clock = w.c.clock;
    attach(&mut phone, &w.boxes);
    phone.sync().unwrap();
    w.c.sync().unwrap();
    // the phone added it, under generation 0
    add_box(&phone, &board, "box0", "attic").unwrap();
    // the laptop takes it while the phone is in
    assert_eq!(my_boxes(&mut w.c, &board).unwrap().0.len(), 1);
    let before = board.list().unwrap();
    let stolen = phone.ring().clone();
    w.c.revoke("phone").unwrap();
    assert_eq!(w.c.ring().current().0, 1);
    // the laptop still sees it, and seals it again under generation 1
    let (mine, _) = my_boxes(&mut w.c, &board).unwrap();
    assert_eq!(names(&mine), vec![("box0".into(), "attic".into())]);
    let after = board.list().unwrap();
    assert_eq!(after.len(), 1);
    assert_ne!(after, before);
    let o = mine::open_every(w.c.ring(), w.c.account(), &after, &BTreeSet::new());
    assert_eq!(
        (o[0].gen, o[0].stale, o[0].rec.signer),
        (1, false, w.c.device_key().public())
    );
    // the phone's keys neither open it nor change it any more
    assert!(mine::open_every(&stolen, phone.account(), &after, &BTreeSet::new()).is_empty());
    let old = mine::slot_key(&stolen.gens[&0], &after[0].0);
    let k = old.verifying_key().to_bytes();
    assert!(board.put(old, &after[0].0, &k, None).is_err());
}

#[test]
fn a_revoked_device_adds_nothing_after() {
    let board = Board::default();
    let dir = TempDir::new().unwrap();
    let mut w = world(3);
    let d = dir.path().join("phone");
    let code = request_join(&d, "phone", w.boxes[0].clone(), &w.c.cat.boxes[0].clone()).unwrap();
    w.c.approve(&code).unwrap();
    let (mut phone, _) = finish_join(&d, w.boxes[0].clone()).unwrap();
    phone.clock = w.c.clock;
    attach(&mut phone, &w.boxes);
    phone.sync().unwrap();
    w.c.sync().unwrap();
    w.c.revoke("phone").unwrap();
    // the phone, cut off, still holds generation 0 and its own key: what it
    // writes now is never one the laptop took while it was in
    add_box(&phone, &board, "box1", "planted").unwrap();
    assert_eq!(board.list().unwrap().len(), 1);
    assert!(my_boxes(&mut w.c, &board).unwrap().0.is_empty());
    // nor does the laptop sign it again for it
    let o = mine::open_every(
        phone.ring(),
        phone.account(),
        &board.list().unwrap(),
        &BTreeSet::new(),
    );
    assert_eq!(o[0].gen, 0);
}

#[test]
fn the_workers_list_never_undoes_a_removal() {
    let board = Board::default();
    let mut w = world(5);
    let fs = files();
    for (name, f) in &fs {
        w.c.put(name, f).unwrap();
    }
    w.c.flush().unwrap();
    add_box(&w.c, &board, "box0", "attic").unwrap();
    let live = board.list().unwrap();
    w.c.clock = Some(1_000_100);
    remove_box(&mut w.c, &board, "box0").unwrap();
    settle(&mut w.c, &board).unwrap();
    assert!(w.c.drained.contains_key(&100));
    assert_eq!(pieces(&w.boxes[0]), 0);
    // the Worker leaves the record out: still drained
    *board.lie.lock().unwrap() = Some(vec![]);
    settle(&mut w.c, &board).unwrap();
    assert!(w.c.drained.contains_key(&100));
    // it brings back the record from before the removal: still drained
    *board.lie.lock().unwrap() = Some(live.clone());
    settle(&mut w.c, &board).unwrap();
    assert!(w.c.drained.contains_key(&100));
    w.c.put("new", &data(800_000, 66)).unwrap();
    w.c.flush().unwrap();
    assert_eq!(pieces(&w.boxes[0]), 0);
    // the member adds it back: a newer record reopens it
    *board.lie.lock().unwrap() = None;
    w.c.clock = Some(1_000_200);
    add_box(&w.c, &board, "box0", "attic again").unwrap();
    settle(&mut w.c, &board).unwrap();
    assert!(!w.c.drained.contains_key(&100));
    reads_all(&mut w, &fs);
}

#[test]
fn a_stale_holder_in_the_list_does_not_block_the_move() {
    // four boxes at 2+1: one place is free for each stripe, but the list
    // still names a copy there that repair has removed
    let mut w = world(4);
    let fs = files();
    for (name, f) in &fs {
        w.c.put(name, f).unwrap();
    }
    w.c.flush().unwrap();
    let x = (0..4).max_by_key(|i| pieces(&w.boxes[*i])).unwrap();
    let place = 100 + x as u64;
    let held = pieces(&w.boxes[x]) as u64;
    for b in w.c.cat.bundles.values_mut() {
        let st = b.stripe.as_mut().unwrap();
        let free = (100..104)
            .find(|p| !st.holders.iter().any(|h| h.place == *p))
            .unwrap();
        st.holders.push(commonty_storage_core::durable::Holder {
            piece: 0,
            place: free,
            gen: 0,
        });
    }
    w.c.set_drained(BTreeMap::from([(place, 0)])).unwrap();
    let d = w.c.drain(place).unwrap();
    assert_eq!((d.moved, d.no_room), (held, 0));
    assert_eq!(pieces(&w.boxes[x]), 0);
    reads_all(&mut w, &fs);
}

#[test]
fn repair_never_rebuilds_onto_a_drained_box() {
    let mut w = world(5);
    let fs = files();
    for (name, f) in &fs {
        w.c.put(name, f).unwrap();
    }
    w.c.flush().unwrap();
    let x = (0..5).min_by_key(|i| pieces(&w.boxes[*i])).unwrap();
    let held = pieces(&w.boxes[x]);
    w.c.set_drained(BTreeMap::from([(100 + x as u64, 0)])).unwrap();
    // another box lost: its pieces are rebuilt, none of them on the drained one
    let y = (0..5).filter(|i| *i != x).max_by_key(|i| pieces(&w.boxes[*i])).unwrap();
    w.boxes[y].offline.store(true, Ordering::SeqCst);
    let r = w.c.repair(true).unwrap();
    assert!(r.rebuilt > 0, "{r:?}");
    assert_eq!(pieces(&w.boxes[x]), held);
    // and new files go elsewhere too
    w.c.put("later", &data(900_000, 97)).unwrap();
    w.c.flush().unwrap();
    assert_eq!(pieces(&w.boxes[x]), held);
    w.boxes[y].offline.store(false, Ordering::SeqCst);
    reads_all(&mut w, &fs);
}

// a phone that joined the laptop's account, under generation 0
fn with_phone(w: &mut World, dir: &TempDir) -> Client {
    let d = dir.path().join("phone");
    let code = request_join(&d, "phone", w.boxes[0].clone(), &w.c.cat.boxes[0].clone()).unwrap();
    w.c.approve(&code).unwrap();
    let (mut phone, _) = finish_join(&d, w.boxes[0].clone()).unwrap();
    phone.clock = w.c.clock;
    attach(&mut phone, &w.boxes);
    phone.sync().unwrap();
    w.c.sync().unwrap();
    phone
}

#[test]
fn a_stolen_phone_cannot_take_or_delete_a_slot() {
    for take in [false, true] {
        let board = Board::default();
        let dir = TempDir::new().unwrap();
        let mut w = world(3);
        let phone = with_phone(&mut w, &dir);
        add_box(&phone, &board, "box0", "attic").unwrap();
        add_box(&w.c, &board, "box1", "shed").unwrap();
        assert_eq!(my_boxes(&mut w.c, &board).unwrap().0.len(), 2);
        let stolen = phone.ring().clone();
        w.c.revoke("phone").unwrap();
        // before the laptop seals them again, the phone, with generation 0's
        // slot keys, deletes both slots, or takes them with a record of its own
        for (id, _) in board.list().unwrap() {
            let old = mine::slot_key(&stolen.gens[&0], &id);
            if take {
                let mine_now = SigningKey::from_bytes(&[9; 32]);
                let planted =
                    mine::record(&phone.owner(), &mine_now, "box2", "planted", 1, 1).unwrap();
                let sealed = mine::seal(&stolen.gens[&0], &id, &planted).unwrap();
                let k = mine_now.verifying_key().to_bytes();
                board.put(old, &id, &k, Some(&sealed)).unwrap();
            } else {
                let k = old.verifying_key().to_bytes();
                board.put(old, &id, &k, None).unwrap();
            }
        }
        // the laptop writes both again from its own copy, in new slots
        // under generation 1
        let (mine, _) = my_boxes(&mut w.c, &board).unwrap();
        assert_eq!(
            names(&mine),
            vec![("box0".into(), "attic".into()), ("box1".into(), "shed".into())],
            "take {take}"
        );
        let listed = board.list().unwrap();
        let o = mine::open_every(w.c.ring(), w.c.account(), &listed, &BTreeSet::new());
        assert_eq!(o.len(), 2);
        for r in &o {
            assert_eq!((r.gen, r.stale), (1, false));
            // the phone's keys neither change nor delete the new slots
            let old = mine::slot_key(&stolen.gens[&0], &r.id);
            let k = old.verifying_key().to_bytes();
            assert!(board.put(old, &r.id, &k, None).is_err());
        }
        // another device of the account, set up later, sees them too
        let (_d, mut later) = fresh(&mut w);
        assert_eq!(names(&my_boxes(&mut later, &board).unwrap().0), names(&mine));
    }
}

#[test]
fn each_slot_is_written_again_once_a_day() {
    let board = Board::default();
    let mut w = world(3);
    add_box(&w.c, &board, "box0", "attic").unwrap();
    my_boxes(&mut w.c, &board).unwrap();
    let writes = || board.writes.load(Ordering::SeqCst);
    let before = writes();
    my_boxes(&mut w.c, &board).unwrap();
    assert_eq!(writes(), before, "not again within the day");
    w.c.clock = Some(1_000_000 + mine::REFRESH);
    my_boxes(&mut w.c, &board).unwrap();
    assert_eq!(writes(), before + 1);
    // the same bytes, in the same slot
    assert_eq!(board.list().unwrap().len(), 1);
    // a slot the Worker dropped (left alone too long) comes back from the copy
    board.rows.lock().unwrap().clear();
    assert_eq!(names(&my_boxes(&mut w.c, &board).unwrap().0), vec![("box0".into(), "attic".into())]);
    assert_eq!(board.list().unwrap().len(), 1);
}

// A copy on the drained box that no holder list names (a rebuild onto it whose
// commit failed) goes too, once its piece is whole where the stripe lists it;
// one whose listed copy is gone stays (seen as a flake in storage-boxes).
#[test]
fn draining_drops_copies_no_list_names_only_when_whole_elsewhere() {
    use commonty_storage::stripe::piece_name;
    let mut w = world(5);
    let fs = files();
    for (name, f) in &fs {
        w.c.put(name, f).unwrap();
    }
    w.c.flush().unwrap();
    let x = (0..5).min_by_key(|i| pieces(&w.boxes[*i])).unwrap();
    let place = 100 + x as u64;
    // a stripe not on x, two of its pieces copied onto x behind its records' back
    let st = w
        .c
        .cat
        .bundles
        .values()
        .filter_map(|b| b.stripe.clone())
        .find(|st| !st.holders.iter().any(|h| h.place == place) && st.holders.len() >= 2)
        .expect("a stripe off the box");
    let mut strays = Vec::new();
    for h in st.holders.iter().take(2) {
        let name = piece_name(&st.bundle, st.k, st.m, h.piece as u32);
        let from = &w.boxes[(h.place - 100) as usize];
        w.boxes[x].put(&name, &from.get(&name).unwrap()).unwrap();
        strays.push((name, (h.place - 100) as usize));
    }
    // the second piece's listed copy is lost: its stray is all there is of it
    let (lost, lost_box) = &strays[1];
    let kept_bytes = w.boxes[*lost_box].get(lost).unwrap();
    w.boxes[*lost_box].delete(lost).unwrap();

    w.c.set_drained(BTreeMap::from([(place, 0)])).unwrap();
    w.c.drain(place).unwrap();
    let left: BTreeSet<String> = w.boxes[x].list("pieces/").unwrap().into_iter().collect();
    assert!(!left.contains(&strays[0].0), "a stray whole elsewhere goes");
    assert!(left.contains(lost), "a stray that is the only copy stays");
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(w.boxes[x].get(lost).unwrap(), kept_bytes);
}

// A rebuild onto the drained box the device's catalog has not heard of (its
// records list the box, the catalog does not): the next drain moves it too.
#[test]
fn draining_moves_a_rebuild_the_catalog_missed() {
    let mut w = world(5);
    let fs = files();
    for (name, f) in &fs {
        w.c.put(name, f).unwrap();
    }
    w.c.flush().unwrap();
    let x = (0..5).max_by_key(|i| pieces(&w.boxes[*i])).unwrap();
    let place = 100 + x as u64;
    // the catalog forgets that one stripe has a piece on x; the boxes' records still say so
    let id = *w
        .c
        .cat
        .bundles
        .iter()
        .find(|(_, b)| b.stripe.as_ref().is_some_and(|st| st.holders.iter().any(|h| h.place == place)))
        .unwrap()
        .0;
    let st = w.c.cat.bundles.get_mut(&id).unwrap().stripe.as_mut().unwrap();
    st.holders.retain(|h| h.place != place);
    w.c.set_drained(BTreeMap::from([(place, 0)])).unwrap();
    w.c.drain(place).unwrap();
    w.c.drain(place).unwrap();
    assert_eq!(pieces(&w.boxes[x]), 0);
    reads_all(&mut w, &fs);
}

// Moving a piece off a removed box never puts it on a box that may hold a
// piece of the same stripe: one an old record names, whose copy is there but
// damaged, or which does not answer, counts as holding it (fail closed). With
// no other box, the piece waits on the removed box ("no room elsewhere")
#[test]
fn a_box_that_may_hold_a_piece_of_the_stripe_never_takes_another() {
    use commonty_storage::stripe::{piece_name, stripe_name};
    use commonty_storage_core::durable::Holder;
    for damaged in [true, false] {
        let mut w = world(4);
        w.c.set_ratio("/", 2, 1).unwrap();
        w.c.put("f", &data(600_000, 61)).unwrap();
        w.c.flush().unwrap();
        let st = w.c.cat.bundles.values().next().unwrap().stripe.clone().unwrap();
        let free = (0..4).find(|i| !st.holders.iter().any(|h| h.place == 100 + *i as u64)).unwrap();
        let other = st.holders[0];
        let gone = st.holders.iter().find(|h| h.place != other.place).unwrap().place;
        // a copy of another piece on the free box, and a record naming it there
        let pname = piece_name(&st.bundle, st.k, st.m, other.piece as u32);
        let mut copy = w.boxes[(other.place - 100) as usize].get(&pname).unwrap();
        if damaged {
            let at = copy.len() / 2;
            copy[at] ^= 0xff;
        }
        w.boxes[free].put(&pname, &copy).unwrap();
        let mut old = st.clone();
        old.holders.push(Holder { piece: other.piece, place: 100 + free as u64, gen: 0 });
        old.sign(w.c.device_key().as_ref());
        w.boxes[free].put(&stripe_name(&st.bundle, st.k, st.m), &old.encode()).unwrap();
        let before = w.boxes[free].list("pieces/").unwrap().len();
        // the whole copy's box does not answer
        if !damaged {
            w.boxes[free].offline.store(true, Ordering::SeqCst);
        }
        w.c.set_drained(BTreeMap::from([(gone, 0)])).unwrap();
        let d = w.c.drain(gone).unwrap();
        assert_eq!((d.moved, d.no_room), (0, 1), "damaged {damaged}: {d:?}");
        w.boxes[free].offline.store(false, Ordering::SeqCst);
        assert_eq!(w.boxes[free].list("pieces/").unwrap().len(), before, "a second piece of the stripe on one box");
        assert!(w.c.held_at(gone) > 0);
    }
}

// A piece whose other copy is on a box with another piece of the stripe is
// moved off a removed box like an only copy, or waits there for a box with room
#[test]
fn removing_a_box_never_leaves_two_pieces_on_one() {
    use commonty_storage::stripe::{piece_name, stripe_name, Stripe};
    use commonty_storage_core::durable::Holder;
    let mut w = world(4);
    w.c.set_ratio("/", 2, 1).unwrap();
    w.c.put("f", &data(600_000, 61)).unwrap();
    w.c.flush().unwrap();
    let mut st = w.c.cat.bundles.values().next().unwrap().stripe.clone().unwrap();
    let free = (0..4).find(|i| !st.holders.iter().any(|h| h.place == 100 + *i as u64)).unwrap();
    let (gone, lost) = (st.holders[0], st.holders[1]);
    // the free box holds both, and the second's own box is off
    for h in [gone, lost] {
        let name = piece_name(&st.bundle, st.k, st.m, h.piece as u32);
        w.boxes[free].put(&name, &w.boxes[(h.place - 100) as usize].get(&name).unwrap()).unwrap();
        st.holders.push(Holder { piece: h.piece, place: 100 + free as u64, gen: 1 });
    }
    st.rev += 1;
    st.sign(w.c.device_key().as_ref());
    for b in &w.boxes {
        b.put(&stripe_name(&st.bundle, st.k, st.m), &st.encode()).unwrap();
    }
    w.boxes[(lost.place - 100) as usize].offline.store(true, Ordering::SeqCst);
    w.c.set_drained(BTreeMap::from([(gone.place, 0)])).unwrap();
    let d = w.c.drain(gone.place).unwrap();
    assert_eq!((d.moved, d.no_room), (0, 1), "{d:?}");
    assert_eq!(pieces(&w.boxes[(gone.place - 100) as usize]), 1);
    let more = Arc::new(MemStore::new(1 << 40));
    w.c.attach(104, "region1", "home4", "box4", more.clone());
    let d = w.c.drain(gone.place).unwrap();
    assert_eq!((d.moved, d.no_room), (1, 0), "{d:?}");
    assert_eq!((pieces(&more), pieces(&w.boxes[(gone.place - 100) as usize])), (1, 0));
    assert_eq!(w.c.held_at(gone.place), 0);

    // the removed box is wiped and gone, then the one that was off is back
    // with its old record: all end on the new one, each piece on its own box
    let name = stripe_name(&st.bundle, st.k, st.m);
    let (left, back) = (w.boxes[(gone.place - 100) as usize].clone(), w.boxes[(lost.place - 100) as usize].clone());
    for n in left.list("").unwrap() {
        left.delete(&n).unwrap();
    }
    left.offline.store(true, Ordering::SeqCst);
    let new = w.boxes.iter().chain([&more]).filter(|b| !Arc::ptr_eq(b, &left)).cloned().collect::<Vec<_>>();
    back.offline.store(false, Ordering::SeqCst);
    let read = |b: &Arc<MemStore>| Stripe::decode(&b.get(&name).unwrap()).unwrap();
    assert!(read(&back).rev < read(&more).rev && read(&back).holders.iter().any(|h| h.place == gone.place));
    w.c.repair(false).unwrap();
    w.c.sync().unwrap();
    w.c.drain(gone.place).unwrap();
    let last = read(&more);
    assert!(!last.holders.iter().any(|h| h.place == gone.place), "{:?}", last.holders);
    for b in &new {
        assert_eq!((read(b).rev, read(b).holders), (last.rev, last.holders.clone()));
    }
    let on = |i: u64| new.iter().enumerate().filter(|(_, b)| b.exists(&piece_name(&st.bundle, st.k, st.m, i as u32)).unwrap()).map(|(at, _)| at).collect::<Vec<_>>();
    let (a, b, c) = (on(0), on(1), on(2));
    assert!(a.iter().any(|x| b.iter().any(|y| c.iter().any(|z| x != y && y != z && x != z))), "{a:?} {b:?} {c:?}");
    assert_eq!(w.c.get("f").unwrap(), data(600_000, 61));
}

// With every other box off nothing goes from the one being removed
#[test]
fn a_removed_box_keeps_its_piece_until_enough_others_know() {
    use commonty_storage::stripe::piece_name;
    let mut w = world(4);
    w.c.set_ratio("/", 2, 1).unwrap();
    w.c.put("f", &data(600_000, 61)).unwrap();
    w.c.flush().unwrap();
    let st = w.c.cat.bundles.values().next().unwrap().stripe.clone().unwrap();
    let gone = st.holders[0];
    for h in &st.holders[1..] {
        w.boxes[(h.place - 100) as usize].offline.store(true, Ordering::SeqCst);
    }
    w.c.set_drained(BTreeMap::from([(gone.place, 0)])).unwrap();
    let d = w.c.drain(gone.place).unwrap();
    assert_eq!(d.waiting, 1, "{d:?}");
    let name = piece_name(&st.bundle, st.k, st.m, gone.piece as u32);
    assert!(w.boxes[(gone.place - 100) as usize].exists(&name).unwrap());
    assert!(w.c.held_at(gone.place) > 0);
    // they are back: it moves
    for b in &w.boxes {
        b.offline.store(false, Ordering::SeqCst);
    }
    w.c.drain(gone.place).unwrap();
    assert!(!w.boxes[(gone.place - 100) as usize].exists(&name).unwrap());
    assert_eq!(w.c.held_at(gone.place), 0);
}

// The owner's keep record keeps a piece on a box of its own when one has a
// whole copy, not on a higher box already keeping another piece of the
// stripe: two pieces there is no spread, and the recovery commit put the
// piece back on its own box round after round (storage-expiry)
#[test]
fn a_keep_record_keeps_each_piece_on_a_box_of_its_own() {
    use commonty_storage::stripe::{keep_name, piece_name, stripe_name, Keep};
    use commonty_storage_core::durable::Holder;
    let mut w = world(4);
    w.c.set_ratio("/", 2, 1).unwrap();
    w.c.put("f", &data(600_000, 62)).unwrap();
    w.c.flush().unwrap();
    let mut st = w.c.cat.bundles.values().next().unwrap().stripe.clone().unwrap();
    // a copy of a lower box's piece goes on the highest holder too
    let hi = *st.holders.iter().max_by_key(|h| h.place).unwrap();
    let lo = *st.holders.iter().filter(|h| h.place < hi.place).min_by_key(|h| h.place).unwrap();
    let pname = piece_name(&st.bundle, st.k, st.m, lo.piece as u32);
    let copy = w.boxes[(lo.place - 100) as usize].get(&pname).unwrap();
    w.boxes[(hi.place - 100) as usize].put(&pname, &copy).unwrap();
    st.holders.push(Holder { piece: lo.piece, place: hi.place, gen: 0 });
    st.rev += 1;
    st.sign(w.c.device_key().as_ref());
    for b in &w.boxes {
        let _ = b.put(&stripe_name(&st.bundle, st.k, st.m), &st.encode());
    }
    // the lower box away: the record keeps both copies of its piece
    w.boxes[(lo.place - 100) as usize].offline.store(true, Ordering::SeqCst);
    w.c.sign_keeps();
    w.boxes[(lo.place - 100) as usize].offline.store(false, Ordering::SeqCst);
    // back: one copy is kept, on the box holding no other piece
    w.c.sign_keeps();
    let kp = Keep::decode(&w.boxes[(lo.place - 100) as usize].get(&keep_name(&st.bundle, st.k, st.m)).unwrap()).unwrap();
    let at: Vec<u64> = kp.kept.iter().filter(|h| h.piece == lo.piece).map(|h| h.place).collect();
    assert_eq!(at, vec![lo.place], "piece {} kept at {at:?}", lo.piece);
}

// A box that counts the keep records asked of it
#[derive(Default)]
struct Counting {
    inner: MemStore,
    keeps: std::sync::atomic::AtomicUsize,
    // there, and too busy to serve what it holds
    busy: std::sync::atomic::AtomicBool,
}

impl PieceStore for Counting {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        self.inner.put(name, bytes)
    }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> {
        if name.starts_with("keep/") {
            self.keeps.fetch_add(1, Ordering::SeqCst);
        }
        if self.busy.load(Ordering::SeqCst) {
            return Err(std::io::Error::new(std::io::ErrorKind::WouldBlock, "the box stayed busy"));
        }
        self.inner.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> {
        self.inner.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> std::io::Result<bool> {
        self.inner.exists(name)
    }
    fn delete(&self, name: &str) -> std::io::Result<()> {
        self.inner.delete(name)
    }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> {
        self.inner.list(prefix)
    }
    fn free(&self) -> std::io::Result<u64> {
        if self.inner.offline.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("away"));
        }
        self.inner.free()
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        self.free().map(|f| (f, 0))
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}

// A box back from away and too busy to serve a read has not lost its copy: the
// record then kept only the rebuilt one, on a lower box, which nobody may drop
// for, so both stayed for good (storage-mixed, under load). Both are kept, and
// the next sync looks again, though nothing it knows of changed
#[test]
fn a_box_too_busy_to_serve_its_copy_keeps_it_in_the_record() {
    use commonty_storage::stripe::{keep_name, piece_name, stripe_name, Keep};
    use commonty_storage_core::durable::Holder;
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<Counting>> = (0..4).map(|_| Arc::new(Counting { inner: MemStore::new(1 << 40), ..Default::default() })).collect();
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{}", i % 3), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
    c.set_ratio("/", 2, 1).unwrap();
    // a stripe whose highest box is above the one holding none of it
    let mut n = 0;
    let (mut st, hi, free) = loop {
        c.put(&format!("f{n}"), &data(200_000, 300 + n)).unwrap();
        c.flush().unwrap();
        n += 1;
        let found = c.cat.bundles.values().filter_map(|b| b.stripe.clone()).find_map(|st| {
            let hi = *st.holders.iter().max_by_key(|h| h.place)?;
            let free = (100..104).find(|p| !st.holders.iter().any(|h| h.place == *p))?;
            (free < hi.place).then_some((st, hi, free))
        });
        if let Some(f) = found { break f; }
        assert!(n < 64, "no such stripe");
    };
    c.sync().unwrap();
    let at = |p: u64| &boxes[(p - 100) as usize];
    let kept = |c: &Client| -> BTreeSet<u64> {
        let _ = c;
        let name = keep_name(&st.bundle, st.k, st.m);
        let newest = boxes.iter().filter_map(|b| Keep::decode(&b.inner.get(&name).ok()?).ok()).max_by_key(|k| k.rev).unwrap();
        newest.kept.iter().filter(|h| h.piece == hi.piece).map(|h| h.place).collect()
    };
    assert_eq!(kept(&c), BTreeSet::from([hi.place]));
    // its piece rebuilt on the lower box while it was away
    at(hi.place).inner.offline.store(true, Ordering::SeqCst);
    let name = piece_name(&st.bundle, st.k, st.m, hi.piece as u32);
    at(hi.place).inner.offline.store(false, Ordering::SeqCst);
    let bytes = at(hi.place).inner.get(&name).unwrap();
    at(hi.place).inner.offline.store(true, Ordering::SeqCst);
    at(free).inner.put(&name, &bytes).unwrap();
    let mut listed = st.clone();
    listed.holders.push(Holder { piece: hi.piece, place: free, gen: 1 });
    listed.rev += 1;
    for b in &boxes { let _ = b.inner.put(&stripe_name(&st.bundle, st.k, st.m), &listed.encode()); }
    c.clock = Some(1_000_060);
    c.sync().unwrap();
    assert_eq!(kept(&c), BTreeSet::from([hi.place, free]), "away: both");
    // back, and busy
    at(hi.place).inner.offline.store(false, Ordering::SeqCst);
    at(hi.place).inner.put(&stripe_name(&st.bundle, st.k, st.m), &listed.encode()).unwrap();
    at(hi.place).busy.store(true, Ordering::SeqCst);
    c.clock = Some(1_000_120);
    let _ = c.sync();
    assert_eq!(kept(&c), BTreeSet::from([hi.place, free]), "busy: still both");
    // a minute later it serves again: one is kept, the higher
    at(hi.place).busy.store(false, Ordering::SeqCst);
    c.clock = Some(1_000_180);
    c.sync().unwrap();
    assert_eq!(kept(&c), BTreeSet::from([hi.place]), "one copy, on the higher box");
    st.rev = listed.rev;
}

// A box that gave its piece of a stripe up is still listed for it here: it
// comes last for another piece of the stripe, so the record keeps that piece
// where it was, a box of its own, and every turn and device says the same
#[test]
fn a_box_listed_for_another_piece_of_the_stripe_comes_last() {
    use commonty_storage::stripe::{keep_name, piece_name, stripe_name, Keep};
    use commonty_storage_core::durable::Holder;
    let mut w = world(4);
    w.c.set_ratio("/", 2, 1).unwrap();
    w.c.put("f", &data(600_000, 63)).unwrap();
    w.c.flush().unwrap();
    let mut st = w.c.cat.bundles.values().next().unwrap().stripe.clone().unwrap();
    w.c.sign_keeps();
    // another device of the owner, off while all of this happens: its catalog
    // and all it ever read are from before
    let (_dir, mut away) = fresh(&mut w);
    let at = |p: u64| (p - 100) as usize;
    let gave = *st.holders.iter().max_by_key(|h| h.place).unwrap();
    let low = *st.holders.iter().min_by_key(|h| h.place).unwrap();
    let free = (100..104).find(|p| !st.holders.iter().any(|h| h.place == *p)).unwrap();
    let copy = |w: &World, piece: u64, from: u64, to: u64| {
        let name = piece_name(&st.bundle, st.k, st.m, piece as u32);
        let bytes = w.boxes[at(from)].get(&name).unwrap();
        w.boxes[at(to)].put(&name, &bytes).unwrap();
        name
    };
    // its piece rebuilt on the free box while it was away, and given up
    let name = copy(&w, gave.piece, gave.place, free);
    w.boxes[at(gave.place)].delete(&name).unwrap();
    // then another box away, whose piece is rebuilt onto it
    copy(&w, low.piece, low.place, gave.place);
    let sent = |w: &World, st: &commonty_storage::stripe::Stripe| {
        for b in &w.boxes {
            b.put(&stripe_name(&st.bundle, st.k, st.m), &st.encode()).unwrap();
        }
    };
    st.holders.retain(|h| h.piece != gave.piece);
    st.holders.push(Holder { piece: gave.piece, place: free, gen: 1 });
    st.rev += 1;
    sent(&w, &st);
    w.c.sign_keeps();
    st.holders.push(Holder { piece: low.piece, place: gave.place, gen: 1 });
    st.rev += 1;
    sent(&w, &st);
    w.boxes[at(low.place)].offline.store(true, Ordering::SeqCst);
    w.c.sign_keeps();
    w.boxes[at(low.place)].offline.store(false, Ordering::SeqCst);
    w.c.sign_keeps();
    let kept = |w: &World| -> Vec<u64> {
        let kp = Keep::decode(&w.boxes[at(gave.place)].get(&keep_name(&st.bundle, st.k, st.m)).unwrap()).unwrap();
        kp.kept.iter().filter(|h| h.piece == low.piece).map(|h| h.place).collect()
    };
    assert_eq!(kept(&w), vec![low.place], "one copy, on the box that holds no other piece");
    let all = Keep::decode(&w.boxes[at(gave.place)].get(&keep_name(&st.bundle, st.k, st.m)).unwrap()).unwrap().kept;
    let places: BTreeSet<u64> = all.iter().map(|h| h.place).collect();
    assert_eq!((all.len(), places.len()), (3, 3), "every piece, each on a box of its own: {all:?}");
    // the device that was away judges by the newest record the boxes hold,
    // not by what it last knew; the two in turn never swap the choice
    for turn in 0..10 {
        away.sign_keeps();
        assert_eq!(kept(&w), vec![low.place], "the device back from away, turn {turn}");
        w.c.sign_keeps();
        assert_eq!(kept(&w), vec![low.place], "this one, turn {turn}");
    }
}

// Every sync worked out every stripe's keep record, a dozen requests a
// stripe: a device back after a week spent its catch-up on them
// (storage-speed-net). A sync works out only stripes new or changed since,
// and all of them again when a box goes away or comes back, or an hour on
#[test]
fn a_sync_works_out_keep_records_only_for_what_changed() {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<Counting>> =
        (0..4).map(|_| Arc::new(Counting { inner: MemStore::new(1 << 40), ..Default::default() })).collect();
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{}", i % 3), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
    c.set_ratio("/", 2, 1).unwrap();
    for i in 0..6 {
        c.put(&format!("f{i}"), &data(200_000, 200 + i)).unwrap();
        c.flush().unwrap();
    }
    c.sync().unwrap();
    let asked = |boxes: &[Arc<Counting>]| -> usize { boxes.iter().map(|b| b.keeps.swap(0, Ordering::SeqCst)).sum() };
    asked(&boxes);
    c.clock = Some(1_000_060);
    c.sync().unwrap();
    assert_eq!(asked(&boxes), 0, "nothing changed: no keep record asked");
    // a new stripe: at most its record
    c.put("new", &data(200_000, 299)).unwrap();
    c.flush().unwrap();
    asked(&boxes);
    c.clock = Some(1_000_120);
    c.sync().unwrap();
    let one = asked(&boxes);
    assert!(one <= 2 * 4, "{one} keep records asked for one new stripe");
    let all = 7 * 2 * 3;
    // a box away: every stripe again
    boxes[0].inner.offline.store(true, Ordering::SeqCst);
    c.clock = Some(1_000_180);
    c.sync().unwrap();
    assert!(asked(&boxes) >= 7 * 2, "a box away: every stripe's record worked out again");
    boxes[0].inner.offline.store(false, Ordering::SeqCst);
    c.clock = Some(1_000_240);
    c.sync().unwrap();
    asked(&boxes);
    // an hour on: every stripe again
    c.clock = Some(1_000_240 + 3600);
    c.sync().unwrap();
    let again = asked(&boxes);
    assert!(again >= 7 * 2 && again <= all * 2, "an hour on: every stripe's record worked out again ({again})");
}
