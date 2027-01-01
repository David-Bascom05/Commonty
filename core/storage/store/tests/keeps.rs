//! Keep records signed beside the client (keeps.rs)
use commonty_storage::boxes::{giving_way, MemStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, finish_join_seen, request_join, request_join_in, Client};
use commonty_storage::keeps::Keeps;
use commonty_storage::keys::{DeviceKey, FileDeviceKey};
use commonty_storage::stripe::{keep_name, piece_name, stripe_name, Keep};
use std::io;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

type Hook = Arc<dyn Fn(&str) -> io::Result<()> + Send + Sync>;

/// A box that takes its time, counts, and answers by a hook first
#[derive(Default)]
struct Slow {
    inner: MemStore,
    ms: AtomicU64,
    stripes: AtomicUsize,
    puts: AtomicUsize,
    hook: Mutex<Option<Hook>>,
}

impl Slow {
    fn ask(&self, name: &str) -> io::Result<&MemStore> {
        std::thread::sleep(Duration::from_millis(self.ms.load(SeqCst)));
        if name.starts_with("stripes/") {
            self.stripes.fetch_add(1, SeqCst);
        }
        let hook = self.hook.lock().unwrap().clone();
        if let Some(h) = hook {
            h(name)?;
        }
        Ok(&self.inner)
    }
    fn hook(&self, h: impl Fn(&str) -> io::Result<()> + Send + Sync + 'static) {
        *self.hook.lock().unwrap() = Some(Arc::new(h));
    }
}

impl PieceStore for Slow {
    fn put(&self, n: &str, b: &[u8]) -> io::Result<()> {
        if n.starts_with("keep/") {
            self.puts.fetch_add(1, SeqCst);
        }
        let to = self.ask("")?;
        // as a box does: never over a higher revision, whoever signed that
        let rev = |b: &[u8]| Keep::decode(b).ok().map(|k| k.rev);
        if n.starts_with("keep/") && to.get(n).ok().and_then(|o| rev(&o)) > rev(b) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "an older keep record"));
        }
        to.put(n, b)
    }
    fn get(&self, n: &str) -> io::Result<Vec<u8>> { self.ask(n)?.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> io::Result<Vec<u8>> { self.ask(n)?.get_range(n, o, l) }
    fn exists(&self, n: &str) -> io::Result<bool> { self.ask("")?.exists(n) }
    fn delete(&self, n: &str) -> io::Result<()> { self.ask("")?.delete(n) }
    fn list(&self, p: &str) -> io::Result<Vec<String>> { self.ask("")?.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> io::Result<Vec<String>> { self.ask("")?.list_page(p, a, l) }
    fn free(&self) -> io::Result<u64> { self.ask("")?.free() }
    fn space(&self) -> io::Result<(u64, u64)> { self.ask("")?.space() }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> { self.ask("")?.disks() }
    fn takes_checkpoints(&self) -> io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

struct World {
    _tmp: TempDir,
    c: Client,
    boxes: Vec<Arc<Slow>>,
}

fn attach(c: &mut Client, boxes: &[Arc<Slow>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), b.clone());
    }
}

fn boxes(n: usize) -> Vec<Arc<Slow>> {
    (0..n).map(|_| Arc::new(Slow { inner: MemStore::new(1 << 32), ..Default::default() })).collect()
}

/// `stripes` stripes on `n` boxes, no keep record signed yet
fn world(n: usize, stripes: usize) -> World {
    let tmp = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
    let boxes = boxes(n);
    attach(&mut c, &boxes);
    c.keeps_elsewhere = true;
    for i in 0..stripes {
        c.put(&format!("f{i}"), format!("file {i}").as_bytes()).unwrap();
        c.flush().unwrap();
    }
    c.sync().unwrap();
    assert_eq!(c.cat.bundles.values().filter(|b| b.stripe.is_some()).count(), stripes);
    // an upload signs one with its stripe
    for b in &boxes {
        for n in b.inner.list("keep/").unwrap() {
            b.inner.delete(&n).unwrap();
        }
    }
    World { _tmp: tmp, c, boxes }
}

fn run(k: &Keeps, at_once: usize) {
    std::thread::scope(|sc| {
        for _ in 0..at_once {
            sc.spawn(|| while k.step() {});
        }
    });
    k.save();
}

fn records(boxes: &[Arc<Slow>]) -> Vec<Vec<(String, Vec<u8>)>> {
    boxes.iter().map(|b| b.inner.list("keep/").unwrap().into_iter().map(|n| (n.clone(), b.inner.get(&n).unwrap())).collect()).collect()
}

/// A second copy of the first piece of every other stripe, on a box that
/// already has another, the first one damaged: the record has to choose
fn doubled(w: &World) {
    for st in w.c.cat.bundles.values().filter_map(|b| b.stripe.clone()).step_by(2) {
        let h = st.holders[0];
        let to = st.holders.iter().map(|h| h.place).find(|p| *p != h.place).unwrap();
        let name = piece_name(&st.bundle, st.k, st.m, h.piece as u32);
        let bytes = w.boxes[h.place as usize - 1].inner.get(&name).unwrap();
        if bytes == b"damaged" {
            continue;
        }
        w.boxes[to as usize - 1].inner.put(&name, &bytes).unwrap();
        w.boxes[h.place as usize - 1].inner.put(&name, b"damaged").unwrap();
        let mut more = st.clone();
        more.holders.push(commonty_storage_core::durable::Holder { place: to, ..h });
        more.rev += 1;
        more.sign(w.c.device_key().as_ref());
        for b in &w.boxes {
            b.inner.put(&stripe_name(&st.bundle, st.k, st.m), &more.encode()).unwrap();
        }
    }
}

#[test]
fn many_at_once_sign_what_one_by_one_does() {
    let mut w = world(3, 24);
    run(&w.c.keeps_due(), 1);
    doubled(&w);
    let other = boxes(3);
    for (a, b) in w.boxes.iter().zip(&other) {
        for n in a.inner.list("").unwrap() {
            b.inner.put(&n, &a.inner.get(&n).unwrap()).unwrap();
        }
    }
    let before = records(&w.boxes);
    assert!(w.c.sign_keeps() > 0);
    let serial = records(&w.boxes);
    assert_ne!(before, serial);
    std::fs::remove_file(w.c.dir().join("keeps-signed")).unwrap();
    attach(&mut w.c, &other);
    run(&w.c.keeps_due(), 8);
    assert_eq!(records(&other), serial);
}

#[test]
fn a_sync_leaves_them_and_a_pass_ends_soon() {
    let mut w = world(3, 300);
    for b in &w.boxes {
        b.ms.store(20, SeqCst);
    }
    let began = Instant::now();
    w.c.sync().unwrap();
    assert!(began.elapsed() < Duration::from_secs(2), "a sync took {:?}", began.elapsed());
    let due = w.c.read_copy().keeps_due();
    assert_eq!(due.due(), 300);
    run(&due, 8);
    assert_eq!((due.done(), due.signed()), (300, 300));
    assert_eq!(w.c.read_copy().keeps_due().due(), 0);
}

/// What a new device asks of its boxes before it has the list of files on its
/// disk, joining as the app does
fn asked_before_the_list(stripes: usize) -> usize {
    let mut w = world(3, stripes);
    let there = w._tmp.path().join("phone");
    let mailbox: Arc<dyn PieceStore> = Arc::new(MemStore::new(1 << 20));
    let key: Arc<dyn DeviceKey> = Arc::new(FileDeviceKey::from_secret([9; 32]));
    let code = request_join_in(&there, "phone", key.as_ref(), mailbox.as_ref()).unwrap();
    w.c.approve_in(&code, Some(mailbox.clone())).unwrap();
    let whole = std::fs::metadata(w.c.dir().join("catalog")).unwrap().len();
    let asked = Arc::new(AtomicUsize::new(0));
    for b in &w.boxes {
        let (asked, list) = (asked.clone(), there.join("catalog"));
        b.hook(move |_| {
            if std::fs::metadata(&list).map_or(0, |m| m.len()) < whole / 2 {
                asked.fetch_add(1, SeqCst);
            }
            Ok(())
        });
    }
    let boxes = w.boxes.clone();
    let connect = move |b: &BoxRec, _| boxes.get(b.place as usize - 1).map(|b| b.clone() as Arc<dyn PieceStore>);
    let (mut phone, _, _) = finish_join_seen(&there, key, mailbox.as_ref(), &connect, None, &mut None).unwrap();
    phone.keeps_elsewhere = true;
    phone.sync().unwrap();
    assert_eq!(phone.list().len(), stripes);
    asked.load(SeqCst)
}

#[test]
fn a_new_device_has_its_list_after_as_few_questions_however_much_there_is() {
    let (few, many) = (asked_before_the_list(30), asked_before_the_list(300));
    assert!((1..60).contains(&few) && few == many, "{few} questions with 30, {many} with 300");
}

#[test]
fn a_pass_that_stops_goes_on_where_it_was() {
    let w = world(4, 20);
    let first = w.c.read_copy().keeps_due();
    for _ in 0..7 {
        assert!(first.step());
    }
    first.save();
    let rest = w.c.read_copy().keeps_due();
    assert_eq!(rest.due(), 13);
    run(&rest, 4);
    assert_eq!(w.c.read_copy().keeps_due().due(), 0);
    // the box away, then back: the stripes with a piece there, no other
    let there = w.c.cat.bundles.values().filter_map(|b| b.stripe.as_ref()).filter(|s| s.holders.iter().any(|h| h.place == 1)).count();
    w.boxes[0].inner.offline.store(true, SeqCst);
    let away = w.c.read_copy().keeps_due();
    assert_eq!(away.due(), there);
    run(&away, 4);
    w.boxes[0].inner.offline.store(false, SeqCst);
    assert_eq!(w.c.read_copy().keeps_due().due(), there);
}

/// One piece asked for and not answered, the box there otherwise: nothing is
/// signed for that stripe, and it is done at the next pass
#[test]
fn nothing_is_signed_on_no_answer() {
    let w = world(3, 1);
    run(&w.c.keeps_due(), 1);
    doubled(&w);
    let before = records(&w.boxes);
    let silent: fn() -> io::Error = || io::Error::new(io::ErrorKind::TimedOut, "no answer");
    for (kind, no) in [("pieces/", silent), ("keep/", silent), ("pieces/", giving_way), ("keep/", giving_way)] {
        for b in &w.boxes {
            b.hook(move |n| if n.starts_with(kind) { Err(no()) } else { Ok(()) });
        }
        let _ = std::fs::remove_file(w.c.dir().join("keeps-signed"));
        let k = w.c.keeps_due();
        run(&k, 1);
        assert_eq!((k.due(), k.done()), (1, 0), "{kind}");
        assert_eq!(records(&w.boxes), before);
    }
    for b in &w.boxes {
        *b.hook.lock().unwrap() = None;
    }
    let k = w.c.keeps_due();
    run(&k, 1);
    assert_eq!((k.due(), k.done(), k.signed()), (1, 1, 1));
}

/// A record written while a pass works the stripe out stands
#[test]
fn a_newer_record_is_never_replaced() {
    let w = world(3, 1);
    run(&w.c.keeps_due(), 1);
    doubled(&w);
    let st = w.c.cat.bundles.values().find_map(|b| b.stripe.clone()).unwrap();
    let name = keep_name(&st.bundle, st.k, st.m);
    let mut newer = Keep::decode(&w.boxes[0].inner.get(&name).unwrap()).unwrap();
    newer.rev += 1;
    newer.sign(w.c.device_key().as_ref());
    let bytes = newer.encode();
    let all = w.boxes.clone();
    let (n, b) = (name.clone(), bytes.clone());
    for s in &w.boxes {
        let (all, n, b) = (all.clone(), n.clone(), b.clone());
        // it lands as the pass reads the pieces, its own word already read
        s.hook(move |asked| {
            if asked.starts_with("pieces/") {
                for s in &all {
                    s.inner.put(&n, &b).unwrap();
                }
            }
            Ok(())
        });
    }
    std::fs::remove_file(w.c.dir().join("keeps-signed")).unwrap();
    let k = w.c.keeps_due();
    run(&k, 1);
    assert_eq!((k.due(), k.done()), (1, 0));
    for s in &w.boxes {
        assert_eq!(s.inner.get(&name).unwrap(), bytes);
        *s.hook.lock().unwrap() = None;
    }
    assert_eq!(w.c.keeps_due().due(), 1);
}

fn read(b: &Slow, name: &str) -> Keep {
    Keep::decode(&b.inner.get(name).unwrap()).unwrap()
}

/// What a box makes up, whatever revision it names, stops no decision on the
/// others and raises no revision; there the stripe stays due
#[test]
fn a_made_up_record_stops_nothing() {
    let w = world(3, 2);
    run(&w.c.keeps_due(), 1);
    let sts: Vec<_> = w.c.cat.bundles.values().filter_map(|b| b.stripe.clone()).collect();
    let name = |i: usize| keep_name(&sts[i].bundle, sts[i].k, sts[i].m);
    let mut unsigned = read(&w.boxes[0], &name(0));
    unsigned.rev = u64::MAX;
    // the owner's own word, of another stripe
    let mut other = read(&w.boxes[0], &name(1));
    other.rev = u64::MAX - 1;
    other.sign(w.c.device_key().as_ref());
    for made_up in [unsigned.encode(), other.encode()] {
        doubled(&w);
        w.boxes[0].inner.put(&name(0), &made_up).unwrap();
        std::fs::remove_file(w.c.dir().join("keeps-signed")).unwrap();
        let k = w.c.keeps_due();
        run(&k, 1);
        assert_eq!((k.due(), k.done(), k.waiting()), (2, 1, 0), "not done where a box did not take it");
        // once more by what the box holds now, then with the hourly round
        let k = w.c.keeps_due();
        run(&k, 1);
        assert_eq!((k.due(), k.done(), k.waiting()), (1, 0, 1));
        assert_eq!(w.c.keeps_due().due(), 0, "it came back at every sync");
        for b in &w.boxes[1..] {
            let kp = read(b, &name(0));
            assert!(kp.valid(&w.c.signers()) && kp.bundle == sts[0].bundle && kp.rev < 10, "revision {}", kp.rev);
        }
    }
}

/// A record of a signer the account does not have (one revoked, or of a
/// branch taken back) decides nothing, and is gone above; one that came
/// while the stripe was worked out is met at the next pass
#[test]
fn a_record_of_no_present_signer_is_gone_above() {
    let w = world(3, 1);
    run(&w.c.keeps_due(), 1);
    let st = w.c.cat.bundles.values().find_map(|b| b.stripe.clone()).unwrap();
    let name = keep_name(&st.bundle, st.k, st.m);
    let theirs = |rev: u64| {
        let mut kp = read(&w.boxes[0], &name);
        kp.rev = rev;
        kp.kept.truncate(1);
        kp.sign(&ed25519_dalek::SigningKey::from_bytes(&[7; 32]));
        assert!(!kp.valid(&w.c.signers()));
        kp.encode()
    };
    let before = read(&w.boxes[1], &name).kept;
    let again = || std::fs::remove_file(w.c.dir().join("keeps-signed")).unwrap();
    w.boxes[0].inner.put(&name, &theirs(50)).unwrap();
    again();
    let k = w.c.keeps_due();
    run(&k, 1);
    assert_eq!(k.done(), 1);
    let now = read(&w.boxes[0], &name);
    assert!(now.valid(&w.c.signers()) && now.rev == 51 && now.kept == before, "{now:?}");
    // it comes after the box was read for the decision: a box refuses ours
    let (inner, late, n) = (w.boxes[0].clone(), theirs(90), name.clone());
    let reads = AtomicUsize::new(0);
    w.boxes[0].hook(move |asked| {
        if asked == n && reads.fetch_add(1, SeqCst) == 1 {
            inner.inner.put(&n, &late).unwrap();
        }
        Ok(())
    });
    again();
    let k = w.c.keeps_due();
    run(&k, 1);
    assert_eq!((k.due(), k.done()), (1, 0), "done though the box kept the other");
    *w.boxes[0].hook.lock().unwrap() = None;
    let k = w.c.keeps_due();
    run(&k, 1);
    assert_eq!((k.due(), k.done()), (1, 1));
    let now = read(&w.boxes[0], &name);
    assert!(now.valid(&w.c.signers()) && now.rev == 91 && now.kept == before, "{now:?}");
}

/// The last record keeps a piece on a box the stripe's own list does not name
/// (yet): what that box holds is read before the decision, so the new record
/// goes above it there too, and rests on the newest decision
#[test]
fn a_box_only_the_last_record_names_is_read_first() {
    for theirs_counts in [false, true] {
        let w = world(8, 1);
        run(&w.c.keeps_due(), 1);
        let st = w.c.cat.bundles.values().find_map(|b| b.stripe.clone()).unwrap();
        let name = keep_name(&st.bundle, st.k, st.m);
        let first = st.holders[0];
        let out = (1..=8).rev().find(|p| *p > first.place && !st.holders.iter().any(|h| h.place == *p)).expect("a box without a piece");
        let piece = piece_name(&st.bundle, st.k, st.m, first.piece as u32);
        let bytes = w.boxes[first.place as usize - 1].inner.get(&piece).unwrap();
        w.boxes[out as usize - 1].inner.put(&piece, &bytes).unwrap();
        let mut kp = read(&w.boxes[first.place as usize - 1], &name);
        kp.rev = 10;
        kp.kept.push(commonty_storage_core::durable::Holder { place: out, ..first });
        kp.sign(w.c.device_key().as_ref());
        for h in &st.holders {
            w.boxes[h.place as usize - 1].inner.put(&name, &kp.encode()).unwrap();
        }
        let mut newer = kp.clone();
        newer.rev = 40;
        // that box's own word: only it still keeps the first piece
        newer.kept.retain(|h| h.piece != first.piece || h.place == out);
        match theirs_counts {
            true => newer.sign(w.c.device_key().as_ref()),
            false => newer.sign(&ed25519_dalek::SigningKey::from_bytes(&[7; 32])),
        }
        w.boxes[out as usize - 1].inner.put(&name, &newer.encode()).unwrap();
        std::fs::remove_file(w.c.dir().join("keeps-signed")).unwrap();
        let k = w.c.keeps_due();
        run(&k, 1);
        assert_eq!((k.due(), k.done()), (1, 1), "signer of the account: {theirs_counts}");
        for p in st.holders.iter().map(|h| h.place).chain([out]) {
            let now = read(&w.boxes[p as usize - 1], &name);
            assert!(now.valid(&w.c.signers()) && now.rev == 41, "box {p}: revision {}", now.rev);
            assert!(now.kept.iter().any(|h| h.piece == first.piece && h.place == out));
        }
        assert_eq!(w.c.keeps_due().due(), 0);
    }
}

/// Two records of one revision that say different things: the one on a box the
/// stripe lists counts, not that of a box only it names
#[test]
fn of_two_of_one_revision_a_listed_boxs_counts() {
    let w = world(8, 1);
    run(&w.c.keeps_due(), 1);
    let st = w.c.cat.bundles.values().find_map(|b| b.stripe.clone()).unwrap();
    let name = keep_name(&st.bundle, st.k, st.m);
    let first = st.holders[0];
    let out = (1..=8).rev().find(|p| *p > first.place && !st.holders.iter().any(|h| h.place == *p)).unwrap();
    let piece = piece_name(&st.bundle, st.k, st.m, first.piece as u32);
    let bytes = w.boxes[first.place as usize - 1].inner.get(&piece).unwrap();
    w.boxes[out as usize - 1].inner.put(&piece, &bytes).unwrap();
    w.boxes[first.place as usize - 1].inner.put(&piece, b"damaged").unwrap();
    let mut kp = read(&w.boxes[first.place as usize - 1], &name);
    kp.rev = 10;
    // without the only whole copy
    let mut without = kp.clone();
    without.sign(w.c.device_key().as_ref());
    w.boxes[out as usize - 1].inner.put(&name, &without.encode()).unwrap();
    kp.kept.push(commonty_storage_core::durable::Holder { place: out, ..first });
    kp.sign(w.c.device_key().as_ref());
    for h in &st.holders {
        w.boxes[h.place as usize - 1].inner.put(&name, &kp.encode()).unwrap();
    }
    std::fs::remove_file(w.c.dir().join("keeps-signed")).unwrap();
    let k = w.c.keeps_due();
    run(&k, 1);
    assert_eq!((k.due(), k.done()), (1, 1));
    for p in st.holders.iter().map(|h| h.place).chain([out]) {
        let now = read(&w.boxes[p as usize - 1], &name);
        let at: Vec<u64> = now.kept.iter().filter(|h| h.piece == first.piece).map(|h| h.place).collect();
        assert_eq!((now.rev, at), (11, vec![out]), "box {p}");
    }
}

/// A device taken off the account signed with a revision near the last there
/// is: it is replaced, and so is what replaced it
#[test]
fn a_removed_devices_huge_revision_is_replaced() {
    let mut w = world(3, 1);
    let there = w._tmp.path().join("phone");
    let place = BoxRec { place: 1, path: "mem:1".into(), region: "r0".into(), home: "h0".into(), name: "b0".into() };
    let code = request_join(&there, "phone", w.boxes[0].clone(), &place).unwrap();
    w.c.approve(&code).unwrap();
    let (phone, _) = finish_join(&there, w.boxes[0].clone()).unwrap();
    run(&w.c.keeps_due(), 1);
    let st = w.c.cat.bundles.values().find_map(|b| b.stripe.clone()).unwrap();
    let name = keep_name(&st.bundle, st.k, st.m);
    let before = read(&w.boxes[0], &name).kept;
    for rev in [1 << 50, u64::MAX] {
        let mut theirs = read(&w.boxes[0], &name);
        theirs.rev = rev;
        theirs.kept.truncate(1);
        theirs.sign(phone.device_key().as_ref());
        w.boxes[0].inner.put(&name, &theirs.encode()).unwrap();
        if w.c.account().member(&theirs.signer).is_some() {
            w.c.revoke("phone").unwrap();
        }
        assert!(!theirs.valid(&w.c.signers()));
        for _ in 0..2 {
            std::fs::remove_file(w.c.dir().join("keeps-signed")).unwrap();
            let k = w.c.keeps_due();
            run(&k, 1);
            assert_eq!((k.due(), k.done()), (1, 1));
            for b in &w.boxes {
                let now = read(b, &name);
                assert!(now.valid(&w.c.signers()) && now.kept == before, "{now:?}");
            }
            assert_eq!(read(&w.boxes[0], &name).rev, rev.saturating_add(1));
        }
    }
}

/// A box that answers nothing it is asked for a stripe: the others' stripes
/// are done, its copies stay kept, and the next pass begins with what failed
#[test]
fn a_silent_box_ends_no_pass() {
    let w = world(3, 30);
    run(&w.c.keeps_due(), 1);
    doubled(&w);
    std::fs::remove_file(w.c.dir().join("keeps-signed")).unwrap();
    w.boxes[0].hook(|n| if n.is_empty() { Ok(()) } else { Err(io::Error::new(io::ErrorKind::TimedOut, "no answer")) });
    let kept_there = |w: &World| -> usize {
        let b = &w.boxes[1].inner;
        b.list("keep/").unwrap().iter().map(|n| Keep::decode(&b.get(n).unwrap()).unwrap().kept.iter().filter(|h| h.place == 1).count()).sum()
    };
    let before = kept_there(&w);
    let k = w.c.keeps_due();
    run(&k, 1);
    assert_eq!((k.due(), k.done()), (30, 27));
    assert!(kept_there(&w) >= before, "a copy on the silent box was let go");
    // the silent box is left out for a while: only what failed is due
    assert_eq!(w.c.keeps_due().due(), 3);
    // it answers again, and its pause is over
    *w.boxes[0].hook.lock().unwrap() = None;
    let mut w = w;
    w.c.clock = Some(w.c.now() + 61);
    let next = w.c.keeps_due();
    assert_eq!(next.due(), 30);
    for _ in 0..3 {
        assert!(next.step());
    }
    next.save();
    let text = std::fs::read_to_string(w.c.dir().join("keeps-signed")).unwrap();
    assert_eq!(text.lines().count(), 30, "the three that failed were not first");
}

/// A box emptied while a pass that began before works a stripe out on its
/// older copy: the new record stands on every box, and names the new place
#[test]
fn a_pass_does_not_win_over_a_box_emptied_meanwhile() {
    for at in ["stripes/", "pieces/", "keep/"] {
        let mut w = world(6, 1);
        run(&w.c.keeps_due(), 1);
        doubled(&w);
        std::fs::remove_file(w.c.dir().join("keeps-signed")).unwrap();
        let st = w.c.cat.bundles.values().find_map(|b| b.stripe.clone()).unwrap();
        let name = keep_name(&st.bundle, st.k, st.m);
        // a piece is read only where the record has to choose: `doubled`'s copy
        let from = if at == "pieces/" { st.holders.iter().map(|h| h.place).find(|p| *p != st.holders[0].place).unwrap() } else { st.holders[2].place };
        let ((out, is_out), (go, wait)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
        let wait = Mutex::new(Some((out, wait)));
        // the pass stops in this call until the box is empty
        w.boxes[from as usize - 1].hook(move |n| {
            if n.starts_with(at) {
                let first = wait.lock().unwrap().take();
                if let Some((out, wait)) = first {
                    out.send(()).unwrap();
                    let _ = wait.recv();
                }
            }
            Ok(())
        });
        // as the app empties one: it takes nothing new from then on
        w.c.set_drained([(from, 1)].into()).unwrap();
        let pass = w.c.read_copy().keeps_due();
        std::thread::scope(|sc| {
            sc.spawn(|| run(&pass, 1));
            is_out.recv_timeout(Duration::from_secs(30)).expect("the pass did not ask this box");
            w.c.drain(from).unwrap();
            drop(go);
        });
        let now = w.c.cat.bundles.values().find_map(|b| b.stripe.clone()).unwrap();
        assert!(now.holders.iter().all(|h| h.place != from), "{at}: not emptied");
        let newest = w.boxes.iter().filter_map(|b| Keep::decode(&b.inner.get(&name).ok()?).ok()).max_by_key(|k| k.rev).unwrap();
        for h in &now.holders {
            let there = read(&w.boxes[h.place as usize - 1], &name);
            assert_eq!(there.rev, newest.rev, "{at}: an older decision at place {}", h.place);
        }
        for i in 0..now.n() as u64 {
            let good = |p: u64| {
                let b = w.boxes[p as usize - 1].inner.get(&piece_name(&now.bundle, now.k, now.m, i as u32));
                b.is_ok_and(|b| b != b"damaged")
            };
            assert!(newest.kept.iter().any(|h| h.piece == i && h.place != from && good(h.place)), "{at}: piece {i} kept nowhere");
        }
    }
}

/// What an earlier version left in the marks' file is no mark: every stripe
/// is due once, and none at the next look
#[test]
fn an_earlier_versions_marks_make_all_due_once() {
    let w = world(3, 5);
    let mut old = "1000000\n1 2 3 @00\n".to_string();
    for st in w.c.cat.bundles.values().filter_map(|b| b.stripe.as_ref()) {
        old.push_str(&format!("{} {}\n", keep_name(&st.bundle, st.k, st.m), "ab".repeat(16)));
    }
    std::fs::write(w.c.dir().join("keeps-signed"), old).unwrap();
    let k = w.c.keeps_due();
    assert_eq!(k.due(), 5);
    run(&k, 2);
    assert_eq!(w.c.keeps_due().due(), 0);
}
