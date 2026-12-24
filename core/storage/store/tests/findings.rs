// Each finding of the security review and of the Lean proofs, reproduced and
// shown fixed.
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use commonty_storage::piece;
use commonty_storage::repair::{
    receipt_name, run_box, Arbiter, Helpers, Lease, LocalArbiter, NoArbiter, Receipt, Throttle,
};
use commonty_storage::spot;
use commonty_storage::stripe::{keep_name, piece_name, stripe_name, Keep, Stripe};
use commonty_storage_core::durable::Holder;
use commonty_storage_core::repair::LOST;
use std::io;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tempfile::TempDir;

// the recovery keys of the owners these tests made, by owner key
static ROOTS: std::sync::Mutex<Vec<([u8; 32], commonty_storage::keys::Keys)>> =
    std::sync::Mutex::new(Vec::new());

fn init_client(dir: &std::path::Path, name: &str) -> (Client, String) {
    let (c, rk) = Client::init(dir, name).unwrap();
    let keys = commonty_storage::keys::Keys::from_recovery(&rk).unwrap();
    ROOTS.lock().unwrap().push((c.owner(), keys));
    (c, rk)
}

// the owner's recovery key, as its first device was given it
fn root(c: &Client) -> commonty_storage::keys::Keys {
    let roots = ROOTS.lock().unwrap();
    roots
        .iter()
        .find(|(o, _)| *o == c.owner())
        .unwrap()
        .1
        .clone()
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

fn client(dir: &TempDir, name: &str, keys: Option<&Keys>) -> Client {
    let path = dir.path().join(name);
    let mut c = match keys {
        Some(k) => Client::create(&path, name, k.clone()).unwrap(),
        None => init_client(&path, name).0,
    };
    c.clock = Some(1_000_000);
    c
}

fn attach(c: &mut Client, boxes: &[Arc<dyn PieceStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(
            i as u64 + 1,
            &format!("r{i}"),
            &format!("h{i}"),
            &format!("b{i}"),
            b.clone(),
        );
    }
}

fn mem(n: usize) -> (Vec<Arc<MemStore>>, Vec<Arc<dyn PieceStore>>) {
    let m: Vec<Arc<MemStore>> = (0..n).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    let d = m.iter().map(|b| b.clone() as Arc<dyn PieceStore>).collect();
    (m, d)
}

fn reads_back(dir: &TempDir, keys: &Keys, boxes: &[Arc<dyn PieceStore>], files: &[(&str, &[u8])]) {
    let name = format!("reader{}", crate_random());
    let mut r = client(dir, &name, Some(keys));
    attach(&mut r, boxes);
    r.sync().unwrap();
    for (n, d) in files {
        assert_eq!(&r.get(n).unwrap(), d, "{n}");
    }
}

fn crate_random() -> u64 {
    u64::from_le_bytes(commonty_storage::crypto::random_bytes::<8>().unwrap())
}

// Security 1: the key is never readable by anyone else, not even for a moment
#[cfg(unix)]
#[test]
fn state_directory_and_key_are_private_from_the_start() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new().unwrap();
    let c = client(&dir, "dev", None);
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir.path().join("dev")), 0o700);
    for f in ["device-key", "ring", "account"] {
        assert_eq!(mode(&dir.path().join("dev").join(f)), 0o600, "{f}");
    }
    assert!(
        !dir.path().join("dev/key").exists(),
        "no master key on a device"
    );
    assert_eq!(mode(&dir.path().join("dev/catalog")), 0o600);
    assert_eq!(mode(&dir.path().join("dev/tmp")), 0o700);
    drop(c);
}

// A box that lies: says yes to every question, answers reads with garbage,
// and writes forged records naming itself as holder of every piece.
struct Liar {
    inner: MemStore,
}

impl PieceStore for Liar {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.inner.put(name, bytes)
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        match self.inner.get(name) {
            Ok(b) if !name.starts_with("pieces/") => Ok(b),
            _ => Ok(vec![0x5a; 4096]),
        }
    }
    fn get_range(&self, name: &str, _offset: u64, len: u64) -> io::Result<Vec<u8>> {
        let _ = name;
        Ok(vec![0x5a; len.min(1 << 20) as usize])
    }
    fn exists(&self, _: &str) -> io::Result<bool> {
        Ok(true)
    }
    fn delete(&self, _: &str) -> io::Result<()> {
        Ok(())
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.inner.list(prefix)
    }
    fn free(&self) -> io::Result<u64> {
        Ok(1 << 40)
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

// Security 2: a lying box cannot make an honest box delete its pieces, and no
// file is lost
#[test]
fn a_lying_box_makes_no_honest_box_delete_anything() {
    let dir = TempDir::new().unwrap();
    let (honest, mut stores) = mem(4);
    let liar = Arc::new(Liar {
        inner: MemStore::new(1 << 40),
    });
    let liar_place = 5u64;
    let mut c = client(&dir, "laptop", None);
    attach(&mut c, &stores);
    let files: Vec<(String, Vec<u8>)> = (0..5)
        .map(|i| (format!("f{i}"), data(400_000 + i * 200_000, i as u64)))
        .collect();
    for (n, d) in &files {
        c.put(n, d).unwrap();
    }
    c.sync().unwrap();
    // Initial sync runs the scheduled generated-piece recovery probe and
    // cleans up its own files. Count only deletions after the attack begins.
    for store in &honest {store.piece_deletes.store(0,Ordering::SeqCst);}

    // now the liar joins and forges every record it can find
    c.attach(liar_place, "r9", "h9", "b9", liar.clone());
    stores.push(liar.clone());
    for b in &honest {
        for name in b.list("stripes/").unwrap() {
            let mut st = Stripe::decode(&b.get(&name).unwrap()).unwrap();
            st.holders = (0..st.n() as u64)
                .map(|piece| Holder {
                    piece,
                    place: liar_place,
                    gen: 99,
                })
                .collect();
            st.rev = 999;
            b.put(&name, &st.encode()).unwrap();
            liar.put(&name, &st.encode()).unwrap();
        }
    }
    let before: Vec<usize> = honest
        .iter()
        .map(|b| b.list("pieces/").unwrap().len())
        .collect();
    for step in 0..6 {
        c.clock = Some(1_000_000 + step * 100_000);
        c.repair(false).unwrap();
    }
    for (b, n) in honest.iter().zip(&before) {
        assert_eq!(
            b.piece_deletes.load(Ordering::SeqCst),
            0,
            "an honest box deleted a piece"
        );
        assert!(b.list("pieces/").unwrap().len() >= *n);
    }
    let named: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    reads_back(&dir, &root(&c), &stores, &named);
}

// Lean finding 3 (RepairCleanup): holder lists and revisions are unsigned, so
// a box that really holds a copy can forge a list saying its copy is the newer
// one. Copies are dropped only for a receipt the arbiter signed: a forged list
// and a forged revision, with a whole copy behind them, delete nothing.
#[test]
fn forged_holder_lists_and_revisions_get_no_honest_box_to_delete() {
    let dir = TempDir::new().unwrap();
    let (honest, mut stores) = mem(4);
    let liar = Arc::new(MemStore::new(1 << 40));
    let liar_place = 5u64;
    let mut c = client(&dir, "laptop", None);
    attach(&mut c, &stores);
    let files: Vec<(String, Vec<u8>)> = (0..4)
        .map(|i| (format!("f{i}"), data(300_000 + i * 100_000, 40 + i as u64)))
        .collect();
    for (n, d) in &files {
        c.put(n, d).unwrap();
    }
    c.sync().unwrap();
    // Initial sync runs the scheduled generated-piece recovery probe and
    // cleans up its own files. Count only deletions after the attack begins.
    for store in &honest {store.piece_deletes.store(0,Ordering::SeqCst);}

    c.attach(liar_place, "r9", "h9", "b9", liar.clone());
    stores.push(liar.clone());
    // the liar copies every piece (boxes may read each other's) and writes a
    // record saying its copies are the newest generation
    for b in &honest {
        for name in b.list("stripes/").unwrap() {
            let mut st = Stripe::decode(&b.get(&name).unwrap()).unwrap();
            let mut holders = st.holders.clone();
            for h in &mut holders {
                h.gen = 0;
            }
            for piece in 0..st.n() {
                let pname = piece_name(&st.bundle, st.k, st.m, piece);
                if let Some(file) = honest.iter().find_map(|h| h.get(&pname).ok()) {
                    liar.put(&pname, &file).unwrap();
                    holders.push(Holder {
                        piece: piece as u64,
                        place: liar_place,
                        gen: 7,
                    });
                }
            }
            st.holders = holders;
            st.rev = 999;
            for target in honest
                .iter()
                .map(|h| h.as_ref() as &dyn PieceStore)
                .chain([liar.as_ref() as &dyn PieceStore])
            {
                target.put(&name, &st.encode()).unwrap();
            }
        }
    }
    for step in 0..6 {
        c.clock = Some(1_000_000 + step * 100_000);
        c.repair(false).unwrap();
    }
    for b in &honest {
        assert_eq!(
            b.piece_deletes.load(Ordering::SeqCst),
            0,
            "an honest box deleted a piece on a forged list"
        );
    }
    // the liar then throws its copies away: nothing is lost
    liar.wipe();
    let named: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    reads_back(&dir, &root(&c), &stores, &named);
}

// every whole piece on the given boxes, checked against the owner's records
fn good_pieces(
    boxes: &[Arc<MemStore>],
    owner: &commonty_storage::keys::Signers,
) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (i, b) in boxes.iter().enumerate() {
        for name in b.list("stripes/").unwrap() {
            let Ok(st) = Stripe::decode(&b.get(&name).unwrap()) else {
                continue;
            };
            if !st.valid(owner) {
                continue;
            }
            for piece in 0..st.n() {
                let pname = piece_name(&st.bundle, st.k, st.m, piece);
                let whole = b
                    .get(&pname)
                    .ok()
                    .is_some_and(|f| piece::verify(&f, &st.fingerprints[piece as usize]).is_ok());
                if whole {
                    out.push((i, pname));
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

// Security review of the receipts: a lying box that holds a lease can get
// nothing signed for its own place, nor a generation it chose; a receipt for
// an honest place, plus a forged list and a damaged copy there, deletes
// nothing whole.
#[test]
fn a_lying_lease_holder_gets_no_whole_piece_deleted() {
    let dir = TempDir::new().unwrap();
    let (honest, stores) = mem(5);
    let mut c = client(&dir, "laptop", None);
    attach(&mut c, &stores);
    let files: Vec<(String, Vec<u8>)> = (0..3)
        .map(|i| (format!("f{i}"), data(300_000 + i * 50_000, 60 + i as u64)))
        .collect();
    for (n, d) in &files {
        c.put(n, d).unwrap();
    }
    c.sync().unwrap();
    let owner = c.signers();
    let liar_place = 9u64;
    let before = good_pieces(&honest, &owner);
    let names: std::collections::BTreeSet<String> = honest
        .iter()
        .flat_map(|b| b.list("stripes/").unwrap())
        .collect();
    for name in names {
        {
            let b = honest.iter().find(|b| b.exists(&name).unwrap()).unwrap();
            let mut st = Stripe::decode(&b.get(&name).unwrap()).unwrap();
            let a = st.holders[0];
            let lease = Lease::of(c.owner(), &st, a.piece).unwrap();
            // its own place is refused, whatever generation it claims to have seen
            assert!(!c
                .arbiter
                .claim(&lease, liar_place, liar_place, 999, 1_000_000));
            // an honest place holding nothing of the stripe gets a damaged copy
            // that still has a good header, and a receipt naming it
            let h = (0..5u64)
                .map(|i| i + 1)
                .find(|p| !st.holders.iter().any(|x| x.place == *p))
                .unwrap();
            assert!(c.arbiter.claim(&lease, liar_place, h, 999, 1_000_000));
            let receipt = c.arbiter.commit(&lease, liar_place, 1_000_000).unwrap();
            assert_eq!((receipt.place, receipt.gen), (h, 1), "the arbiter chose");
            let pname = piece_name(&st.bundle, st.k, st.m, a.piece as u32);
            let mut copy = stores[a.place as usize - 1].get(&pname).unwrap();
            let last = copy.len() - 1;
            copy[last] ^= 1;
            honest[h as usize - 1].put(&pname, &copy).unwrap();
            let rname = receipt_name(&st.bundle, st.k, st.m, a.piece);
            for x in &honest {
                x.put(&rname, &receipt.encode()).unwrap();
            }
            st.holders.push(Holder {
                piece: a.piece,
                place: h,
                gen: 999,
            });
            st.rev = 999;
            for x in &honest {
                x.put(&name, &st.encode()).unwrap();
            }
        }
    }
    for step in 0..6 {
        c.clock = Some(1_000_000 + step * 100_000);
        c.repair(false).unwrap();
    }
    let after = good_pieces(&honest, &owner);
    for p in &before {
        assert!(after.contains(p), "whole piece {p:?} deleted");
    }
    let named: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    reads_back(&dir, &root(&c), &stores, &named);
}

// A Worker that signs whatever it likes, with the key the boxes trust
struct Forger {
    key: ed25519_dalek::SigningKey,
}

impl Forger {
    fn receipt(&self, lease: &Lease, place: u64, gen: u64) -> Receipt {
        use ed25519_dalek::Signer;
        Receipt {
            owner: lease.owner,
            id: lease.id,
            place,
            gen,
            by: self.key.verifying_key().to_bytes(),
            sig: self
                .key
                .sign(&Receipt::message(&lease.owner, &lease.id, place, gen))
                .to_bytes(),
            stripe: None,
        }
    }
}

impl Arbiter for Forger {
    fn claim(&self, _: &Lease, _: u64, _: u64, _: u64, _: u64) -> bool {
        true
    }
    fn commit(&self, _: &Lease, _: u64, _: u64) -> Option<Receipt> {
        None
    }
    fn trusts(&self, r: &Receipt) -> bool {
        r.signed_by(&self.key.verifying_key().to_bytes())
    }
}

type Hook = Box<dyn FnOnce() + Send>;

// A box whose delete of one name first lets the rest of the fleet run: the
// gap between a box's check and its delete
struct Hooked {
    inner: Arc<MemStore>,
    hook: std::sync::Mutex<Option<(String, Hook)>>,
}

impl PieceStore for Hooked {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.inner.put(name, bytes)
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.inner.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.inner.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.inner.exists(name)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        let due = {
            let mut h = self.hook.lock().unwrap();
            match h.take() {
                Some((n, f)) if n == name => Some(f),
                other => {
                    *h = other;
                    None
                }
            }
        };
        if let Some(f) = due {
            f();
        }
        self.inner.delete(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.inner.list(prefix)
    }
    fn free(&self) -> io::Result<u64> {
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

// The app is locked and unlocked while it moves files off a removed box: the
// client before ends with the stripe it is at, and the new one moves the rest
#[test]
fn a_replaced_client_moves_nothing_more_off_a_removed_box() {
    let dir = TempDir::new().unwrap();
    let (honest, _) = mem(4);
    let hooked: Vec<Arc<Hooked>> = honest.iter().map(|b| Arc::new(Hooked { inner: b.clone(), hook: Default::default() })).collect();
    let boxes: Vec<Arc<dyn PieceStore>> = hooked.iter().map(|b| b.clone() as Arc<dyn PieceStore>).collect();
    let mut first = client(&dir, "dev", None);
    let keys = root(&first);
    attach(&mut first, &boxes);
    first.set_ratio("/", 2, 1).unwrap();
    let files: Vec<(String, Vec<u8>)> = (0..8).map(|i| (format!("f{i}"), data(40_000, 70 + i))).collect();
    for (n, d) in &files {
        first.put(n, d).unwrap();
        first.flush().unwrap();
    }
    let pieces = |b: &Arc<MemStore>| b.list("pieces/").unwrap().len();
    let x = (0..4).max_by_key(|i| pieces(&honest[*i])).unwrap();
    let (place, held, all) = (x as u64 + 1, pieces(&honest[x]), honest.iter().map(pieces).sum::<usize>());
    assert!(held >= 3);
    first.set_drained([(place, 0)].into()).unwrap();

    // unlocked again as the first stripe's old copy goes
    let st = first.cat.bundles.values().filter_map(|b| b.stripe.as_ref()).find(|st| st.holders.iter().any(|h| h.place == place)).unwrap();
    let new = Arc::new(std::sync::Mutex::new(None));
    let (opened, at) = (new.clone(), dir.path().join("dev"));
    *hooked[x].hook.lock().unwrap() = Some((piece_name(&st.bundle, 2, 1, 0), Box::new(move || *opened.lock().unwrap() = Some(Client::open(&at).unwrap()))));
    assert!(first.drain(place).is_err());
    assert_eq!(pieces(&honest[x]), held - 1, "the first moved more than the stripe it was at");

    let mut second = new.lock().unwrap().take().expect("never opened again");
    second.clock = Some(1_000_000);
    attach(&mut second, &boxes);
    let d = second.drain(place).unwrap();
    assert_eq!((d.moved, d.waiting, d.no_room), (held as u64 - 1, 0, 0));
    assert_eq!((pieces(&honest[x]), honest.iter().map(pieces).sum::<usize>()), (0, all), "each piece once");
    second.sync().unwrap();
    let files: Vec<(&str, &[u8])> = files.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    reads_back(&dir, &keys, &boxes, &files);
}

// A lying Worker, pieces 0 and 1 of a 2+1 stripe. Each piece i is at its
// first box Ai and at a second box Ci, with a receipt naming Ci. A0 and A1
// each check Ci's copy and the receipt and are about to delete their own;
// meanwhile the Worker signs a newer receipt naming Ai, which a box files
// beside Ai's copy, with the list, as a rebuild back onto Ai. Ci checks Ai's
// copy and that receipt and deletes; then A1 and A0 delete. No box failed,
// every box was honest, and two of the three pieces were gone. Now receipts
// delete nothing: only the owner's signed record does, and only towards a
// higher place, so the same run with two devices signing opposite records
// keeps one copy of each piece, at the higher of its two places.
#[test]
fn a_lying_worker_gets_no_piece_deleted_from_every_box() {
    let dir = TempDir::new().unwrap();
    let (honest, _) = mem(5);
    let hooked: Vec<Arc<Hooked>> = honest
        .iter()
        .map(|m| {
            Arc::new(Hooked {
                inner: m.clone(),
                hook: std::sync::Mutex::new(None),
            })
        })
        .collect();
    let stores: Vec<Arc<dyn PieceStore>> = hooked
        .iter()
        .map(|h| h.clone() as Arc<dyn PieceStore>)
        .collect();
    let mut c = client(&dir, "laptop", None);
    attach(&mut c, &stores);
    c.set_ratio("/", 2, 1).unwrap();
    let f = data(400_000, 70);
    c.put("f", &f).unwrap();
    c.sync().unwrap();
    let owner = c.signers();
    let forger = Arc::new(Forger {
        key: ed25519_dalek::SigningKey::from_bytes(&[7; 32]),
    });
    let mut st = c
        .cat
        .bundles
        .values()
        .next()
        .unwrap()
        .stripe
        .clone()
        .unwrap();
    let name = stripe_name(&st.bundle, st.k, st.m);
    let at = |p: u64| &honest[p as usize - 1];
    let first: Vec<u64> = (0..2u64)
        .map(|i| st.holders.iter().find(|h| h.piece == i).unwrap().place)
        .collect();
    let free: Vec<u64> = (1..=5u64)
        .filter(|p| !st.holders.iter().any(|h| h.place == *p))
        .collect();
    let leases_of: Vec<Lease> = (0..st.n() as u64).map(|i| Lease::of(c.owner(), &st, i).unwrap()).collect();
    let lease = |piece: u64| leases_of[piece as usize];
    for i in 0..2u64 {
        let (a, second) = (first[i as usize], free[i as usize]);
        let pname = piece_name(&st.bundle, st.k, st.m, i as u32);
        at(second).put(&pname, &at(a).get(&pname).unwrap()).unwrap();
        st.holders.push(Holder {
            piece: i,
            place: second,
            gen: 1,
        });
        let r = forger.receipt(&lease(i), second, 1).encode();
        let rname = receipt_name(&st.bundle, st.k, st.m, i);
        at(a).put(&rname, &r).unwrap();
        at(second).put(&rname, &r).unwrap();
    }
    st.rev += 1;
    for b in &honest {
        b.put(&name, &st.encode()).unwrap();
    }
    // and two of the owner's devices, each having checked both copies, sign
    // opposite records at once: one keeps piece i at Ci, which Ai reads, the
    // other at Ai, which Ci reads
    for i in 0..2u64 {
        let (a, second) = (first[i as usize], free[i as usize]);
        for (keep_at, reader) in [(second, a), (a, second)] {
            let mut kp = Keep {
                bundle: st.bundle,
                k: st.k,
                m: st.m,
                rev: 2,
                seen: vec![],
                kept: (0..st.n() as u64)
                    .map(|p| Holder {
                        piece: p,
                        place: if p == i {
                            keep_at
                        } else {
                            st.holders.iter().find(|h| h.piece == p).unwrap().place
                        },
                        gen: 0,
                    })
                    .collect(),
                signer: [0; 32],
                signature: [0; 64],
            };
            kp.sign(c.device_key().as_ref());
            at(reader)
                .put(&keep_name(&st.bundle, st.k, st.m), &kp.encode())
                .unwrap();
        }
    }
    let before = good_pieces(&honest, &owner);
    let fleet = Arc::new(c.fleet());
    let round = {
        let (fleet, forger, owner) = (fleet.clone(), forger.clone(), owner.clone());
        Arc::new(move |place: u64| {
            let me = fleet.places.iter().position(|x| x.id == place).unwrap();
            run_box(
                &fleet,
                me,
                &owner,
                &|_| 0,
                &Helpers { spots: 0,
                    arbiter: forger.as_ref(),
                    throttle: &Throttle::new(0),
                    now: 2_000_000,
                    full: commonty_storage::repair::FullCheck::ALWAYS,
                    quiet: &commonty_storage::repair::Quiet::default(), frames: &commonty_storage::repair::Unmetered
                },
            );
        })
    };
    // A0 has checked and is about to delete: A1 runs, checks, is about to delete
    let r = round.clone();
    let a1 = first[1];
    hooked[first[0] as usize - 1].hook.lock().unwrap().replace((
        piece_name(&st.bundle, st.k, st.m, 0),
        Box::new(move || r(a1)),
    ));
    // then the Worker signs a receipt naming A0, a box files it with the list
    // as a rebuild back onto A0, and C0 runs; the same for A1 and C1
    let (r, fo, (first2, free2), stores2) = (
        round.clone(),
        forger.clone(),
        (first.clone(), free.clone()),
        honest.clone(),
    );
    let (name2, leases) = (name.clone(), [lease(0), lease(1)]);
    hooked[first[1] as usize - 1].hook.lock().unwrap().replace((
        piece_name(&st.bundle, st.k, st.m, 1),
        Box::new(move || {
            for i in 0..2usize {
                let (a, second) = (first2[i], free2[i]);
                let l = leases[i];
                let rname = receipt_name(&l.bundle, l.k, l.m, l.piece);
                let receipt = fo.receipt(&l, a, 2).encode();
                stores2[a as usize - 1].put(&rname, &receipt).unwrap();
                let cs = &stores2[second as usize - 1];
                cs.put(&rname, &receipt).unwrap();
                let mut theirs = Stripe::decode(&cs.get(&name2).unwrap()).unwrap();
                theirs.holders.push(Holder {
                    piece: i as u64,
                    place: a,
                    gen: 2,
                });
                theirs.rev += 1;
                cs.put(&name2, &theirs.encode()).unwrap();
                r(second);
            }
        }),
    ));
    round(first[0]);
    // and every box once more, in turn
    for p in first.iter().chain(&free) {
        round(*p);
    }
    assert!(honest.iter().all(|b| !b.offline.load(Ordering::SeqCst)));
    let after = good_pieces(&honest, &owner);
    let gone: Vec<u32> = (0..st.n())
        .filter(|i| {
            let pname = piece_name(&st.bundle, st.k, st.m, *i);
            before.iter().any(|(_, n)| *n == pname) && !after.iter().any(|(_, n)| *n == pname)
        })
        .collect();
    assert!(gone.is_empty(), "pieces {gone:?} gone from every box");
    // the lower of each pair gave way to the higher; the higher kept its copy
    for i in 0..2u32 {
        let pname = piece_name(&st.bundle, st.k, st.m, i);
        let at: Vec<usize> = after
            .iter()
            .filter(|(_, n)| *n == pname)
            .map(|x| x.0 + 1)
            .collect();
        let pair = [first[i as usize], free[i as usize]];
        assert_eq!(at, vec![*pair.iter().max().unwrap() as usize], "piece {i}");
    }
    reads_back(&dir, &root(&c), &stores, &[("f", &f)]);
}

// Security 3: a record filed under another stripe's name is ignored
#[test]
fn a_record_under_the_wrong_name_is_ignored() {
    let dir = TempDir::new().unwrap();
    let (boxes, stores) = mem(3);
    let mut c = client(&dir, "laptop", None);
    attach(&mut c, &stores);
    c.put("a", &data(300_000, 1)).unwrap();
    c.put("b", &data(300_000, 2)).unwrap();
    c.flush().unwrap();
    let names = boxes[0].list("stripes/").unwrap();
    let real = Stripe::decode(&boxes[0].get(&names[0]).unwrap()).unwrap();
    // filed under a made-up bundle's name, with a piece of that name missing
    let fake_name = stripe_name(&[7u8; 32], real.k, real.m);
    boxes[0].put(&fake_name, &real.encode()).unwrap();
    let r = c.repair(true).unwrap();
    assert_eq!(r.rebuilt, 0);
    assert!(boxes.iter().all(|b| !b
        .exists(&piece_name(&[7u8; 32], real.k, real.m, 0))
        .unwrap()));
    let st = c.freshest_stripe(&real);
    assert_eq!(st.bundle, real.bundle);
}

// Proof finding 1: boxes with diverging views each pick themselves; only the
// lease holder commits a rebuild
#[test]
fn diverging_views_never_commit_two_rebuilds() {
    for (arbiter, expect) in [
        (
            Arc::new(LocalArbiter::new().unwrap()) as Arc<dyn Arbiter>,
            1usize,
        ),
        (Arc::new(NoArbiter), 2),
    ] {
        let dir = TempDir::new().unwrap();
        let (boxes, stores) = mem(6);
        let mut c = client(&dir, "laptop", None);
        attach(&mut c, &stores);
        c.set_ratio("/", 2, 2).unwrap();
        c.put("f", &data(500_000, 3)).unwrap();
        c.flush().unwrap();
        let st = c
            .cat
            .bundles
            .values()
            .next()
            .unwrap()
            .stripe
            .clone()
            .unwrap();
        let place_of = |piece: u64| st.holders.iter().find(|h| h.piece == piece).unwrap().place;
        // piece 0's box falls silent; the others hold pieces 1, 2, 3
        let silent = place_of(0);
        boxes[(silent - 1) as usize]
            .offline
            .store(true, Ordering::SeqCst);
        let mut others: Vec<u64> = (1..4).map(place_of).collect();
        others.sort();
        let (a, b) = (others[0], others[1]);
        // a sees everyone; b believes a is silent too, so in b's view b is the repairer
        let full = c.fleet();
        let mut view_b = c.fleet();
        for p in &mut view_b.places {
            if p.id == a || p.id == silent {
                p.up = false;
            }
        }
        let idx = |f: &commonty_storage::repair::Fleet, p: u64| {
            f.places.iter().position(|x| x.id == p).unwrap()
        };
        let owner = c.signers();
        let lost = |_: u64| LOST;
        // b read its record before a's update reached it: they run at once
        let b_store = &boxes[(b - 1) as usize];
        let rec_name = stripe_name(&st.bundle, st.k, st.m);
        let b_record = b_store.get(&rec_name).unwrap();
        let ra = run_box(
            &full,
            idx(&full, a),
            &owner,
            &lost,
            &Helpers { spots: 0,
                arbiter: arbiter.as_ref(),
                throttle: &Throttle::new(0),
                now: 2_000_000,
                full: commonty_storage::repair::FullCheck::ALWAYS,
                quiet: &commonty_storage::repair::Quiet::default(), frames: &commonty_storage::repair::Unmetered
            },
        );
        b_store.put(&rec_name, &b_record).unwrap();
        let rb = run_box(
            &view_b,
            idx(&view_b, b),
            &owner,
            &lost,
            &Helpers { spots: 0,
                arbiter: arbiter.as_ref(),
                throttle: &Throttle::new(0),
                now: 2_000_000,
                full: commonty_storage::repair::FullCheck::ALWAYS,
                quiet: &commonty_storage::repair::Quiet::default(), frames: &commonty_storage::repair::Unmetered
            },
        );
        assert_eq!(ra.rebuilt + rb.rebuilt, expect, "{ra:?} {rb:?}");
        let copies = boxes
            .iter()
            .filter(|x| {
                x.exists(&piece_name(&st.bundle, st.k, st.m, 0))
                    .unwrap_or(false)
            })
            .count();
        // both views happen to pick the same free box, so one file either way;
        // what the lease prevents is the second committed rebuild above
        assert!(copies >= 1);
    }
}

// Proof finding 2: a piece rebuilt away and later back onto a box; the box's
// remembered stale copy has the live copy's name and must not be removed
#[test]
fn a_piece_rebuilt_back_is_not_removed_as_stale() {
    let dir = TempDir::new().unwrap();
    let (boxes, stores) = mem(4);
    let mut c = client(&dir, "laptop", None);
    attach(&mut c, &stores);
    let f = data(500_000, 4);
    c.put("f", &f).unwrap();
    c.flush().unwrap();
    let mut st = c
        .cat
        .bundles
        .values()
        .next()
        .unwrap()
        .stripe
        .clone()
        .unwrap();
    let home = st.holders[2].place;
    let spare_place = (1..=4)
        .find(|p| !st.holders.iter().any(|h| h.place == *p))
        .unwrap();
    // the list remembers: piece 2 at home (gen 0), moved to spare (gen 1), back home (gen 2)
    let file = boxes[(home - 1) as usize]
        .get(&piece_name(&st.bundle, st.k, st.m, 2))
        .unwrap();
    boxes[(spare_place - 1) as usize]
        .put(&piece_name(&st.bundle, st.k, st.m, 2), &file)
        .unwrap();
    st.holders.push(Holder {
        piece: 2,
        place: spare_place,
        gen: 1,
    });
    st.holders.push(Holder {
        piece: 2,
        place: home,
        gen: 2,
    });
    st.rev += 1;
    for b in &boxes {
        b.put(&stripe_name(&st.bundle, st.k, st.m), &st.encode())
            .unwrap();
    }
    c.repair(false).unwrap();
    c.sync().unwrap();
    assert!(
        boxes[(home - 1) as usize]
            .exists(&piece_name(&st.bundle, st.k, st.m, 2))
            .unwrap(),
        "the live copy was removed"
    );
    reads_back(&dir, &root(&c), &stores, &[("f", &f)]);
}

// Proof finding 3: an upload reuses a chunk while cleanup runs; the pin taken
// before the dedup check keeps cleanup off it
#[test]
fn cleanup_spares_a_chunk_an_upload_has_pinned() {
    let dir = TempDir::new().unwrap();
    let (_boxes, stores) = mem(3);
    let mut c = client(&dir, "laptop", None);
    attach(&mut c, &stores);
    let shared = data(600_000, 5);
    c.put("a", &shared).unwrap();
    c.sync().unwrap();
    let ids: Vec<[u8; 32]> = c.cat.chunks.keys().copied().collect();
    // a save of the same bytes has pinned its chunks and passed its dedup check...
    c.pin(&ids);
    // ...when the only other use goes and cleanup runs
    c.purge("a", "a").unwrap();
    let g = c.gc().unwrap();
    assert_eq!(g.deleted, 0, "cleanup took a pinned chunk");
    // the save completes against the chunk it found
    c.put("b", &shared).unwrap();
    c.unpin(&ids);
    assert_eq!(c.gc().unwrap().deleted, 0);
    reads_back(&dir, &root(&c), &stores, &[("b", &shared)]);
    // without the pin the same order loses the file: the race the proofs found
    let dir2 = TempDir::new().unwrap();
    let (_b2, stores2) = mem(3);
    let mut d = client(&dir2, "laptop", None);
    attach(&mut d, &stores2);
    d.put("a", &shared).unwrap();
    d.sync().unwrap();
    d.purge("a", "a").unwrap();
    assert_eq!(d.gc().unwrap().deleted, 1);
}

// Proof finding 4: a spot check needs the block's bytes
#[test]
fn spot_checks_need_the_bytes() {
    let dir = TempDir::new().unwrap();
    let (boxes, stores) = mem(3);
    let mut c = client(&dir, "laptop", None);
    attach(&mut c, &stores);
    c.put("f", &data(3_000_000, 6)).unwrap();
    c.flush().unwrap();
    let st = c
        .cat
        .bundles
        .values()
        .next()
        .unwrap()
        .stripe
        .clone()
        .unwrap();
    let h = st.holders[0];
    let store = &boxes[(h.place - 1) as usize];
    let name = piece_name(&st.bundle, st.k, st.m, h.piece as u32);
    for r in 0..spot::blocks_in(&st) {
        assert!(spot::challenge(store.as_ref(), &st, h.piece as u32, r));
    }
    // a box that kept the header (every block hash) but not the data
    let file = store.get(&name).unwrap();
    let hsize = commonty_storage::piece::header_size_for(st.piece_len);
    let cheat = MemStore::new(1 << 40);
    cheat.put(&name, &file[..hsize]).unwrap();
    let passed = (0..spot::blocks_in(&st))
        .filter(|r| spot::challenge(&cheat, &st, h.piece as u32, *r))
        .count();
    assert_eq!(passed, 0);
    // one changed byte fails the check of its block
    let mut bad = file.clone();
    bad[hsize + 70_000] ^= 1;
    let changed = MemStore::new(1 << 40);
    changed.put(&name, &bad).unwrap();
    assert!(!spot::challenge(&changed, &st, h.piece as u32, 1));
    assert!(spot::challenge(&changed, &st, h.piece as u32, 0));
}

// Proof finding 5: every key comes from the master key
#[test]
fn every_key_is_derived_from_the_master_key() {
    let a = Keys::generate().unwrap();
    let b = Keys::from_recovery(&a.recovery_key()).unwrap();
    assert!(a.gen0() == b.gen0() && a.owner() == b.owner());
    let dir = TempDir::new().unwrap();
    let c1 = client(&dir, "one", Some(&a));
    let c2 = client(&dir, "two", Some(&a));
    assert_eq!(c1.owner(), c2.owner());
    assert_eq!(c1.ring().current().1.data, c2.ring().current().1.data);
}

// Proof finding 6: deleting for good is a grow-only set; a device that never
// heard of it cannot bring the version back
#[test]
fn deleting_for_good_survives_merging_with_another_device() {
    let dir = TempDir::new().unwrap();
    let (_boxes, stores) = mem(3);
    let mut a = client(&dir, "laptop", None);
    attach(&mut a, &stores);
    a.put("secret", b"gone for good").unwrap();
    a.put("kept", b"stays").unwrap();
    a.sync().unwrap();
    let keys = root(&a);
    let mut b = client(&dir, "phone", Some(&keys));
    attach(&mut b, &stores);
    b.sync().unwrap();
    assert!(b.get("secret").is_ok());
    a.purge("secret", "secret").unwrap();
    a.sync().unwrap();
    // the phone still has the version and publishes it again
    b.sync().unwrap();
    a.sync().unwrap();
    assert!(a.get("secret").is_err());
    assert!(b.get("secret").is_err());
    assert!(a.history("secret").is_err());
    assert_eq!(b.get("kept").unwrap(), b"stays");
}

// The owner's choice rests on its own facts. A box copies a whole piece to a
// higher place, the Worker signs a real receipt naming it, and the lists say
// it is the newest copy: the owner's record still keeps the copy it kept, so
// no honest box drops anything for it.
#[test]
fn receipts_and_lists_do_not_steer_the_owners_record() {
    let dir = TempDir::new().unwrap();
    let (honest, stores) = mem(5);
    let mut c = client(&dir, "laptop", None);
    attach(&mut c, &stores);
    c.set_ratio("/", 2, 1).unwrap();
    let f = data(300_000, 80);
    c.put("f", &f).unwrap();
    c.sync().unwrap();
    let mut st = c
        .cat
        .bundles
        .values()
        .next()
        .unwrap()
        .stripe
        .clone()
        .unwrap();
    let h = (1..=5u64)
        .filter(|p| !st.holders.iter().any(|x| x.place == *p))
        .max()
        .unwrap();
    let a = *st
        .holders
        .iter()
        .filter(|x| x.place < h)
        .max_by_key(|x| x.place)
        .unwrap();
    let pname = piece_name(&st.bundle, st.k, st.m, a.piece as u32);
    honest[h as usize - 1]
        .put(&pname, &honest[a.place as usize - 1].get(&pname).unwrap())
        .unwrap();
    let lease = Lease::of(c.owner(), &st, a.piece).unwrap();
    assert!(c.arbiter.claim(&lease, 77, h, 0, 1_000_000));
    let receipt = c.arbiter.commit(&lease, 77, 1_000_000).unwrap();
    for b in &honest {
        b.put(
            &receipt_name(&st.bundle, st.k, st.m, a.piece),
            &receipt.encode(),
        )
        .unwrap();
    }
    st.holders.push(Holder {
        piece: a.piece,
        place: h,
        gen: 99,
    });
    st.rev += 10;
    for b in &honest {
        b.put(&stripe_name(&st.bundle, st.k, st.m), &st.encode())
            .unwrap();
    }
    c.sync().unwrap();
    let kp = Keep::decode(
        &honest[a.place as usize - 1]
            .get(&keep_name(&st.bundle, st.k, st.m))
            .unwrap(),
    )
    .unwrap();
    let kept: Vec<u64> = kp
        .kept
        .iter()
        .filter(|x| x.piece == a.piece)
        .map(|x| x.place)
        .collect();
    assert_eq!(kept, vec![a.place]);
    for step in 0..3 {
        c.clock = Some(1_000_000 + step * 100_000);
        c.repair(false).unwrap();
    }
    assert_eq!(
        honest[a.place as usize - 1]
            .piece_deletes
            .load(Ordering::SeqCst),
        0
    );
    reads_back(&dir, &root(&c), &stores, &[("f", &f)]);
}

// An old keep record put back on a box is refused: the box has acted on a
// newer one, or a sibling holds a newer one.
#[test]
fn an_old_keep_record_put_back_deletes_nothing() {
    let dir = TempDir::new().unwrap();
    let (honest, stores) = mem(5);
    let mut c = client(&dir, "laptop", None);
    attach(&mut c, &stores);
    c.set_ratio("/", 2, 1).unwrap();
    c.put("f", &data(300_000, 81)).unwrap();
    c.sync().unwrap();
    let mut st = c
        .cat
        .bundles
        .values()
        .next()
        .unwrap()
        .stripe
        .clone()
        .unwrap();
    let owner = c.signers();
    let h = (1..=5u64)
        .filter(|p| !st.holders.iter().any(|x| x.place == *p))
        .max()
        .unwrap();
    let a = *st
        .holders
        .iter()
        .filter(|x| x.place < h)
        .max_by_key(|x| x.place)
        .unwrap();
    let pname = piece_name(&st.bundle, st.k, st.m, a.piece as u32);
    let at = |p: u64| &honest[p as usize - 1];
    at(h)
        .put(&pname, &at(a.place).get(&pname).unwrap())
        .unwrap();
    st.holders.push(Holder {
        piece: a.piece,
        place: h,
        gen: 1,
    });
    st.rev += 1;
    for b in &honest {
        b.put(&stripe_name(&st.bundle, st.k, st.m), &st.encode())
            .unwrap();
    }
    let keep = |rev: u64, places: &[u64]| {
        let mut kp = Keep {
            bundle: st.bundle,
            k: st.k,
            m: st.m,
            rev,
            seen: vec![],
            kept: st
                .holders
                .iter()
                .filter(|x| x.piece != a.piece)
                .copied()
                .chain(places.iter().map(|p| Holder {
                    piece: a.piece,
                    place: *p,
                    gen: 0,
                }))
                .map(|x| Holder { gen: 0, ..x })
                .collect(),
            signer: [0; 32],
            signature: [0; 64],
        };
        kp.sign(c.device_key().as_ref());
        kp.encode()
    };
    let kname = keep_name(&st.bundle, st.k, st.m);
    let fleet = c.fleet();
    let me = fleet.places.iter().position(|x| x.id == a.place).unwrap();
    let round = || {
        run_box(
            &fleet,
            me,
            &owner,
            &|_| 0,
            &Helpers { spots: 0,
                arbiter: c.arbiter.as_ref(),
                throttle: &Throttle::new(0),
                now: 2_000_000,
                full: commonty_storage::repair::FullCheck::ALWAYS,
                quiet: &commonty_storage::repair::Quiet::default(), frames: &commonty_storage::repair::Unmetered
            },
        )
    };
    // rev 5 dropped A for H; rev 6 kept both, and A has acted on it
    let (old, new) = (keep(5, &[h]), keep(6, &[a.place, h]));
    at(a.place).put(&kname, &new).unwrap();
    assert_eq!(round().removed, 0);
    at(a.place).put(&kname, &old).unwrap();
    assert_eq!(
        round().removed,
        0,
        "acted on a record older than one it had seen"
    );
    // a box that never saw rev 6 itself, but a sibling holds it
    at(a.place)
        .delete(&format!("keepseen/{}", &kname[5..]))
        .unwrap();
    at(h).put(&kname, &new).unwrap();
    assert_eq!(
        round().removed,
        0,
        "acted on a record older than a sibling's"
    );
    assert!(at(a.place).exists(&pname).unwrap());
    // the newest record, once everywhere, is acted on
    let newest = keep(7, &[h]);
    for b in &honest {
        b.put(&kname, &newest).unwrap();
    }
    assert_eq!(round().removed, 1);
    assert!(at(h).exists(&pname).unwrap());
}

// A piece rebuilt twice onto the same box (storage-boxes, 2026-12-14): the
// owner's record that lets the copy go was signed having seen only the first
// rebuild. The box keeps the second rebuild until a record that saw it says
// so, as the Worker excuses a dropped rebuild only on such a record.
#[test]
fn a_record_signed_before_a_second_rebuild_does_not_drop_it() {
    let dir = TempDir::new().unwrap();
    let (honest, stores) = mem(5);
    let mut c = client(&dir, "laptop", None);
    attach(&mut c, &stores);
    c.set_ratio("/", 2, 1).unwrap();
    c.put("f", &data(300_000, 83)).unwrap();
    c.sync().unwrap();
    let mut st = c.cat.bundles.values().next().unwrap().stripe.clone().unwrap();
    let owner = c.signers();
    // a higher place H keeps the piece; A, below it, holds a rebuild of it
    let h = (1..=5u64).filter(|p| !st.holders.iter().any(|x| x.place == *p)).max().unwrap();
    let a = *st.holders.iter().filter(|x| x.place < h).max_by_key(|x| x.place).unwrap();
    let pname = piece_name(&st.bundle, st.k, st.m, a.piece as u32);
    let at = |p: u64| &honest[p as usize - 1];
    at(h).put(&pname, &at(a.place).get(&pname).unwrap()).unwrap();
    st.holders.push(Holder { piece: a.piece, place: h, gen: 0 });
    st.rev += 1;
    for b in &honest {
        b.put(&stripe_name(&st.bundle, st.k, st.m), &st.encode()).unwrap();
    }
    // two rebuilds of the piece onto A, committed: the receipt beside the copy says 2
    let lease = Lease::of(c.owner(), &st, a.piece).unwrap();
    let mut receipt = None;
    for gen in 0..2 {
        assert!(c.arbiter.claim(&lease, h, a.place, gen, 1_000_000));
        receipt = c.arbiter.commit(&lease, h, 1_000_000);
    }
    let receipt = receipt.unwrap();
    assert_eq!(receipt.gen, 2);
    at(a.place).put(&receipt_name(&st.bundle, st.k, st.m, a.piece), &receipt.encode()).unwrap();
    let keep = |rev: u64, seen: u64| {
        let mut kp = Keep {
            bundle: st.bundle,
            k: st.k,
            m: st.m,
            rev,
            seen: (0..st.n() as u64).map(|i| if i == a.piece { seen } else { 0 }).collect(),
            kept: st
                .holders
                .iter()
                .filter(|x| x.piece != a.piece)
                .map(|x| Holder { gen: 0, ..*x })
                .chain([Holder { piece: a.piece, place: h, gen: 0 }])
                .collect(),
            signer: [0; 32],
            signature: [0; 64],
        };
        kp.sign(c.device_key().as_ref());
        kp.encode()
    };
    let kname = keep_name(&st.bundle, st.k, st.m);
    let fleet = c.fleet();
    let me = fleet.places.iter().position(|x| x.id == a.place).unwrap();
    let round = || {
        run_box(&fleet, me, &owner, &|_| 0, &Helpers { spots: 0,
            arbiter: c.arbiter.as_ref(),
            throttle: &Throttle::new(0),
            now: 2_000_000,
            full: commonty_storage::repair::FullCheck::ALWAYS,
            quiet: &commonty_storage::repair::Quiet::default(), frames: &commonty_storage::repair::Unmetered
        })
    };
    // signed having seen the first rebuild only: the second stays
    for b in &honest {
        b.put(&kname, &keep(5, 1)).unwrap();
    }
    assert_eq!(round().removed, 0, "dropped a rebuild the record had not seen");
    assert!(at(a.place).exists(&pname).unwrap());
    // signed having seen it: the copy goes
    for b in &honest {
        b.put(&kname, &keep(6, 2)).unwrap();
    }
    assert_eq!(round().removed, 1);
    assert!(at(h).exists(&pname).unwrap());
}

// A box plants receipts guessing the next generation of a piece, before any
// rebuild of it: one with the Worker's key named but not its signature, one
// signed by a key of its own. The owner's device knows the Worker's key and
// counts neither, so its keep record says it has seen no rebuild of the piece
// and the Worker keeps checking any box the piece is later rebuilt onto. A
// receipt the Worker did sign counts.
#[test]
fn a_planted_receipt_is_no_rebuild_the_owner_saw() {
    let dir = TempDir::new().unwrap();
    let (honest, stores) = mem(4);
    let mut c = client(&dir, "laptop", None);
    attach(&mut c, &stores);
    let worker = Forger {
        key: ed25519_dalek::SigningKey::from_bytes(&[9; 32]),
    };
    c.set_worker_key(worker.key.verifying_key().to_bytes())
        .unwrap();
    c.set_ratio("/", 2, 1).unwrap();
    c.put("f", &data(300_000, 82)).unwrap();
    c.sync().unwrap();
    let st = c
        .cat
        .bundles
        .values()
        .next()
        .unwrap()
        .stripe
        .clone()
        .unwrap();
    let (piece, x) = (
        0u64,
        st.holders.iter().find(|h| h.piece == 1).unwrap().place,
    );
    let lease = Lease::of(c.owner(), &st, piece).unwrap();
    let rname = receipt_name(&st.bundle, st.k, st.m, piece);
    // a sync works receipts into keep records at its hourly full pass (a
    // late one only keeps a copy longer)
    let seen = |c: &mut Client| {
        c.clock = Some(c.now() + 3600);
        c.sync().unwrap();
        let kp = Keep::decode(
            &honest[x as usize - 1]
                .get(&keep_name(&st.bundle, st.k, st.m))
                .unwrap(),
        )
        .unwrap();
        kp.seen[piece as usize]
    };
    let mut unsigned = worker.receipt(&lease, x, 1);
    unsigned.sig = [0; 64];
    honest[x as usize - 1]
        .put(&rname, &unsigned.encode())
        .unwrap();
    assert_eq!(seen(&mut c), 0, "an unsigned receipt counted");
    let own = Forger {
        key: ed25519_dalek::SigningKey::from_bytes(&[10; 32]),
    };
    honest[x as usize - 1]
        .put(&rname, &own.receipt(&lease, x, 1).encode())
        .unwrap();
    assert_eq!(seen(&mut c), 0, "a receipt the box signed itself counted");
    honest[x as usize - 1]
        .put(&rname, &worker.receipt(&lease, x, 1).encode())
        .unwrap();
    assert_eq!(seen(&mut c), 1, "the Worker's receipt did not count");
    // the key is kept beside the catalog
    let reopened = Client::open(&dir.path().join("laptop")).unwrap();
    assert_eq!(reopened.worker_key, c.worker_key);
}

// A box that is up and answers for everything but one piece, refusing it with
// an answer that only claims it is gone (a NotFound no store of ours gave). It
// never goes silent as a box, so the piece has its own clock: the forged
// answer keeps it silent, not lost, until that clock passes the deadline, and
// then it is rebuilt. The clock is on disk, so a restart does not reset it.
struct Refuses {
    inner: Arc<MemStore>,
    piece: String,
}

impl PieceStore for Refuses {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        self.inner.put(name, bytes)
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        if name == self.piece {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no such address"));
        }
        self.inner.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        if name == self.piece {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no such address"));
        }
        self.inner.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.inner.exists(name)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.inner.delete(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.inner.list(prefix)
    }
    fn free(&self) -> io::Result<u64> {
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

#[test]
fn a_live_box_refusing_one_piece_has_it_rebuilt_after_the_deadline() {
    use commonty_storage::repair::Quiet;
    use commonty_storage_core::repair::RELAXED_AFTER;
    let dir = TempDir::new().unwrap();
    let (honest, stores) = mem(4);
    let mut c = client(&dir, "laptop", None);
    attach(&mut c, &stores);
    c.set_ratio("/", 2, 1).unwrap();
    c.put("f", &data(300_000, 84)).unwrap();
    c.sync().unwrap();
    let st = c.cat.bundles.values().next().unwrap().stripe.clone().unwrap();
    let owner = c.signers();
    let x = st.holders[0];
    let pname = piece_name(&st.bundle, st.k, st.m, x.piece as u32);
    let mut fleet = c.fleet();
    let xi = fleet.places.iter().position(|p| p.id == x.place).unwrap();
    fleet.stores[xi] = Some(Arc::new(Refuses { inner: honest[x.place as usize - 1].clone(), piece: pname.clone() }));
    let held = || honest.iter().filter(|b| b.exists(&pname).unwrap()).count();
    assert_eq!(held(), 1);
    let clocks = TempDir::new().unwrap();
    // every other box's round at `now`, the box itself always live (silence 0)
    let rounds = |now: u64, quiet: &Quiet| -> usize {
        let mut rebuilt = 0;
        for (i, p) in fleet.places.iter().enumerate() {
            if p.id == x.place {
                continue;
            }
            rebuilt += run_box(&fleet, i, &owner, &|_| 0, &Helpers { spots: 0,
                arbiter: c.arbiter.as_ref(),
                throttle: &Throttle::new(0),
                now,
                full: commonty_storage::repair::FullCheck::ALWAYS,
                quiet, frames: &commonty_storage::repair::Unmetered })
            .rebuilt;
        }
        quiet.save(now).unwrap();
        rebuilt
    };
    let t0 = 2_000_000;
    let quiet = Quiet::open(clocks.path(), "quiet", 1);
    assert_eq!(rounds(t0, &quiet), 0, "a single forged answer made the piece lost");
    assert_eq!(rounds(t0 + 60, &quiet), 0, "rebuilt while only briefly refused");
    drop(quiet);
    // a fresh clock at the late time has seen nothing: still silent
    assert_eq!(rounds(t0 + RELAXED_AFTER + 1, &Quiet::default()), 0);
    // restarted: the clock read back from disk is past the deadline
    let quiet = Quiet::open(clocks.path(), "quiet", 1);
    assert!(rounds(t0 + RELAXED_AFTER + 1, &quiet) > 0, "a piece a live box never serves is never rebuilt");
    assert_eq!(held(), 2, "the refused piece is held again by another box");
}

// a box that is there and does not say: every read of a piece or a record
// fails, as a busy box's or authority's does, while `on` is set
struct NotSaying {
    inner: Arc<MemStore>,
    on: std::sync::atomic::AtomicBool,
    // it still says which names it has
    names: std::sync::atomic::AtomicBool,
}
impl NotSaying {
    fn said(&self) -> std::io::Result<()> {
        if self.on.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("unavailable"));
        }
        Ok(())
    }
}
impl PieceStore for NotSaying {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> { self.inner.put(name, bytes) }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> { self.said()?; self.inner.get(name) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> { self.said()?; self.inner.get_range(name, offset, len) }
    fn exists(&self, name: &str) -> std::io::Result<bool> {
        if !self.names.load(Ordering::SeqCst) { self.said()?; }
        self.inner.exists(name)
    }
    fn delete(&self, name: &str) -> std::io::Result<()> { self.inner.delete(name) }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> { self.inner.list(prefix) }
    fn free(&self) -> std::io::Result<u64> { self.inner.free() }
    fn list_page(&self, p: &str, a: &str, n: usize) -> std::io::Result<Vec<String>> { commonty_storage::boxes::page_of(self.list(p)?, a, n) }
    fn space(&self) -> std::io::Result<(u64, u64)> { self.free().map(|f| (f, 0)) }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { Ok(vec![]) }
    fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

// A failed read says nothing of the piece: a box whose own store did not
// answer deleted its good copy, and the next box rebuilt it
#[test]
fn a_box_whose_own_store_does_not_answer_deletes_and_rebuilds_nothing() {
    let dir = TempDir::new().unwrap();
    let (honest, stores) = mem(4);
    let mut c = client(&dir, "laptop", None);
    attach(&mut c, &stores);
    c.set_ratio("/", 2, 1).unwrap();
    c.put("f", &data(300_000, 91)).unwrap();
    c.sync().unwrap();
    let st = c.cat.bundles.values().next().unwrap().stripe.clone().unwrap();
    let owner = c.signers();
    let mine = st.holders[0];
    let name = piece_name(&st.bundle, st.k, st.m, mine.piece as u32);
    let record = stripe_name(&st.bundle, st.k, st.m);
    let mut fleet = c.fleet();
    let me = fleet.places.iter().position(|p| p.id == mine.place).unwrap();
    // the record can be read, and nothing after it
    struct AfterTheRecord(NotSaying, String);
    impl PieceStore for AfterTheRecord {
        fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> { self.0.put(n, b) }
        fn get(&self, n: &str) -> std::io::Result<Vec<u8>> { if n == self.1 { self.0.inner.get(n) } else { self.0.get(n) } }
        fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(n, o, l) }
        fn exists(&self, n: &str) -> std::io::Result<bool> { self.0.exists(n) }
        fn delete(&self, n: &str) -> std::io::Result<()> { self.0.delete(n) }
        fn list(&self, p: &str) -> std::io::Result<Vec<String>> { self.0.list(p) }
        fn free(&self) -> std::io::Result<u64> { self.0.free() }
        fn list_page(&self, p: &str, a: &str, n: usize) -> std::io::Result<Vec<String>> { commonty_storage::boxes::page_of(self.list(p)?, a, n) }
        fn space(&self) -> std::io::Result<(u64, u64)> { self.free().map(|f| (f, 0)) }
        fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { Ok(vec![]) }
        fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(true) }
        commonty_storage::no_retention!();
    }
    let inner = honest[mine.place as usize - 1].clone();
    let silent = Arc::new(AfterTheRecord(NotSaying { inner: inner.clone(), on: true.into(), names: false.into() }, record.clone()));
    fleet.stores[me] = Some(silent.clone());
    let quiet = commonty_storage::repair::Quiet::default();
    let round = |now: u64| {
        run_box(&fleet, me, &owner, &|_| 0, &Helpers { spots: commonty_storage::repair::SPOT_EVERY,
            arbiter: c.arbiter.as_ref(),
            throttle: &Throttle::new(0),
            now,
            full: commonty_storage::repair::FullCheck::ALWAYS,
            quiet: &quiet,
            frames: &commonty_storage::repair::Unmetered,
        })
    };
    // nothing said at all, then the name but not the bytes
    for names in [false, true] {
        silent.0.names.store(names, Ordering::SeqCst);
        let r = round(2_000_000);
        assert!(inner.exists(&name).unwrap(), "its good copy is still there");
        assert!(inner.exists(&record).unwrap(), "and its record");
        assert_eq!((r.bad_pieces, r.rebuilt), (0, 0), "{r:?}");
    }
    // it answers again: nothing had changed
    silent.0.on.store(false, Ordering::SeqCst);
    let r = round(2_000_010);
    assert_eq!((r.bad_pieces, r.rebuilt, r.missing_pieces), (0, 0, 0), "{r:?}");
    // a copy that reads and is damaged still goes, and is rebuilt
    let mut bad = inner.get(&name).unwrap();
    let last = bad.len() - 1;
    bad[last] ^= 1;
    inner.put(&name, &bad).unwrap();
    assert_eq!(round(2_000_020).bad_pieces, 1);
}

// A piece an earlier upload left goes only once its box said its record does
// not list it: repair may have put it back there since
#[test]
fn a_stray_is_kept_while_its_box_does_not_say_what_it_lists() {
    let dir = TempDir::new().unwrap();
    let (honest, mut stores) = mem(4);
    let silent: Vec<Arc<NotSaying>> = honest.iter().map(|b| Arc::new(NotSaying { inner: b.clone(), on: false.into(), names: false.into() })).collect();
    for (s, n) in stores.iter_mut().zip(&silent) { *s = n.clone(); }
    let mut c = client(&dir, "laptop", None);
    attach(&mut c, &stores);
    c.set_ratio("/", 2, 1).unwrap();
    c.put("f", &data(300_000, 92)).unwrap();
    // flushed, not yet told of in a sync: only then is a stray looked at
    c.flush().unwrap();
    let id = *c.cat.bundles.keys().next().unwrap();
    let mut st = c.cat.bundles[&id].stripe.clone().unwrap();
    // repair put piece 0 on the free box, and only the boxes know
    let free = (1..=4u64).find(|p| !st.holders.iter().any(|h| h.place == *p)).unwrap();
    let from = st.holders.iter().find(|h| h.piece == 0).unwrap().place;
    let name = piece_name(&st.bundle, st.k, st.m, 0);
    honest[free as usize - 1].put(&name, &honest[from as usize - 1].get(&name).unwrap()).unwrap();
    st.holders.push(Holder { piece: 0, place: free, gen: 1 });
    st.rev += 1;
    honest[free as usize - 1].put(&stripe_name(&st.bundle, st.k, st.m), &st.encode()).unwrap();
    c.cat.strays.push(commonty_storage::catalog::Stray { bundle: st.bundle, k: st.k, m: st.m, piece: 0, place: free });
    silent[free as usize - 1].on.store(true, Ordering::SeqCst);
    assert_eq!(c.clean_strays(), 0);
    assert!(honest[free as usize - 1].exists(&name).unwrap(), "kept while its box does not say");
    assert_eq!(c.cat.strays.len(), 1, "and looked at again");
    silent[free as usize - 1].on.store(false, Ordering::SeqCst);
    assert_eq!(c.clean_strays(), 0);
    assert!(honest[free as usize - 1].exists(&name).unwrap(), "its record lists it");
    // a record that is not the owner's, or another stripe's, says nothing
    let record = stripe_name(&st.bundle, st.k, st.m);
    let mut forged = st.clone();
    forged.holders.retain(|h| h.place != free);
    forged.signature = [7; 64];
    let mut other = st.clone();
    other.holders.retain(|h| h.place != free);
    other.fingerprints.swap(0, 1);
    other.sign(c.device_key().as_ref());
    for bytes in [forged.encode(), other.encode(), b"not a record".to_vec()] {
        honest[free as usize - 1].put(&record, &bytes).unwrap();
        assert_eq!(c.clean_strays(), 0);
        assert!(honest[free as usize - 1].exists(&name).unwrap());
        assert_eq!(c.cat.strays.len(), 1);
    }
    // the owner's record without it there: then it goes
    let mut without = st.clone();
    without.holders.retain(|h| h.place != free);
    honest[free as usize - 1].put(&record, &without.encode()).unwrap();
    assert_eq!(c.clean_strays(), 1);
    assert!(!honest[free as usize - 1].exists(&name).unwrap());
}
