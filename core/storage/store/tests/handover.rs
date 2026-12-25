// Replacing the recovery key (docs/design/storage.md, Replacing the recovery
// key): the hand-over, the old key refused, files open with the new key and
// the devices, a box that missed it, races, and a crash at every write step.
use commonty_storage::account::{Account, ACCOUNT};
use commonty_storage::boxes::{DirStore, Faults, MemStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use commonty_storage::keys::{GenKeys, KeySigner, Keys};
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

#[path = "support/first_past.rs"]
mod first_past;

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

fn rec(i: usize) -> BoxRec {
    BoxRec {
        place: i as u64 + 1,
        path: format!("mem:{}", i + 1),
        region: format!("r{i}"),
        home: format!("h{i}"),
        name: format!("b{i}"),
    }
}

fn attach<S: PieceStore + 'static>(c: &mut Client, bs: &[Arc<S>]) {
    for (i, b) in bs.iter().enumerate() {
        let r = rec(i);
        c.attach(r.place, &r.region, &r.home, &r.name, b.clone());
    }
}

fn mem(n: usize) -> Vec<Arc<MemStore>> {
    (0..n).map(|_| Arc::new(MemStore::new(1 << 40))).collect()
}

fn held(b: &dyn PieceStore) -> Account {
    Account::decode(&b.get(ACCOUNT).unwrap()).unwrap()
}

// The owner replaces the key: the old one opens and signs nothing new, the
// new one and every device read everything, and nothing after the hand-over
// is sealed to anything but the new recovery half and the devices.
#[test]
fn the_new_key_opens_everything_and_the_old_one_nothing_new() {
    let dir = TempDir::new().unwrap();
    let bs = mem(3);
    let (mut a, old_text) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    attach(&mut a, &bs);
    let old = Keys::from_recovery(&old_text).unwrap();
    let files: Vec<Vec<u8>> = (0..3).map(|i| data(200_000, 10 + i)).collect();
    for (i, f) in files.iter().enumerate() {
        a.put(&format!("f{i}"), f).unwrap();
    }
    a.sync().unwrap();
    // a second device, approved by the first
    let pd = dir.path().join("phone");
    let code = request_join(&pd, "phone", bs[0].clone(), &rec(0)).unwrap();
    a.approve(&code).unwrap();
    let (mut phone, _) = finish_join(&pd, bs[0].clone()).unwrap();
    attach(&mut phone, &bs);
    phone.sync().unwrap();
    let owner = a.owner();
    let before_gen = a.account().gen();

    let new = Keys::generate().unwrap();
    // a key that is not the root in force hands nothing over
    assert!(a
        .hand_over(&Keys::generate().unwrap(), &new, false)
        .is_err());
    let r = a.hand_over(&old, &new, false).unwrap();
    assert!(
        r.pending.is_empty() && !r.later && r.rewritten == 0,
        "{r:?}"
    );
    assert_eq!(r.gen, before_gen + 1);
    // the account keeps its name; the root in force is the new key
    for b in &bs {
        let acc = held(b.as_ref());
        assert!(acc.valid());
        assert_eq!(acc.owner, owner);
        assert_eq!(acc.root(), new.owner());
        assert!(!acc.signers().accepts(&old.owner()));
        assert!(acc.signers().accepts(&new.owner()));
    }
    assert_eq!(a.owner(), owner, "the account's name never changes");
    // every generation from the hand-over on is sealed to the new recovery
    // half and the devices only
    let acc = a.account().clone();
    let device_seals: Vec<[u8; 32]> = acc.devices().iter().map(|d| d.seal).collect();
    for l in acc.links.iter().filter(|l| l.gen >= r.gen) {
        assert_eq!(l.recovery, new.recovery_public());
        for s in &l.seals {
            assert!(s.to == new.recovery_public() || device_seals.contains(&s.to));
            assert_ne!(s.to, old.recovery_public());
        }
    }
    // the old key opens only what came before
    let old_ring = acc.ring(&old.recovery_public(), &|b| old.unseal(b));
    assert!(
        old_ring.gens.keys().all(|g| *g < r.gen),
        "{:?}",
        old_ring.gens.keys()
    );
    let new_ring = acc.ring(&new.recovery_public(), &|b| new.unseal(b));
    assert!(new_ring.gens.contains_key(&r.gen) && new_ring.gens.contains_key(&0));
    // nothing is re-encrypted (storage.md, Key hierarchy, Revoking): what
    // came before stays under its generation; every bundle under the new
    // generation or later is one the old key never opens
    for b in a.cat.bundles.values() {
        if b.gen >= r.gen {
            assert!(!old_ring.gens.contains_key(&b.gen));
        }
    }
    // the old key sets up no device any more
    let mut thief = Client::recover(&dir.path().join("thief"), "thief", &old_text).unwrap();
    attach(&mut thief, &bs);
    let e = thief.sync().unwrap_err().to_string();
    assert!(e.contains("replaced"), "{e}");
    // nor for the account by name
    let mut thief2 =
        Client::recover_account(&dir.path().join("thief2"), "thief2", &old_text, owner).unwrap();
    attach(&mut thief2, &bs);
    assert!(thief2.sync().is_err());
    assert_eq!(
        held(bs[0].as_ref()),
        acc,
        "the boxes kept the owner's chain"
    );
    // the new key does, by the account's name
    let mut rescued = Client::recover_account(
        &dir.path().join("rescue"),
        "rescue",
        &new.recovery_key(),
        owner,
    )
    .unwrap();
    attach(&mut rescued, &bs);
    rescued.sync().unwrap();
    for (i, f) in files.iter().enumerate() {
        assert_eq!(rescued.get(&format!("f{i}")).unwrap(), *f);
    }
    // the other device follows and reads everything
    phone.sync().unwrap();
    assert!(phone.ring().gens.contains_key(&r.gen));
    for (i, f) in files.iter().enumerate() {
        assert_eq!(phone.get(&format!("f{i}")).unwrap(), *f);
    }
    // the new key takes the account back, as the old one could
    let plan = a.plan_take_back().unwrap();
    assert!(a.take_back(&old, &plan).is_err());
    assert!(a.take_back(&new, &plan).is_ok());
    // stripe records count only from the new root and the devices
    let signers = a.signers();
    for b in a.cat.bundles.values() {
        if let Some(st) = &b.stripe {
            let st = a.freshest_stripe(st);
            assert!(st.valid(&signers));
            assert_ne!(st.signer, old.owner());
        }
    }
}

// What the old root signs after the hand-over is refused, whatever order it
// arrives in: an extension, a branch, a second hand-over (the first wins).
#[test]
fn the_old_root_signs_nothing_that_counts_and_hands_over_once() {
    let old = Keys::generate().unwrap();
    let (new, other) = (Keys::generate().unwrap(), Keys::generate().unwrap());
    let dev = commonty_storage::keys::FileDeviceKey::from_secret([7; 32]);
    let me = commonty_storage::account::Member {
        id: 7,
        name: "laptop".into(),
        sign: commonty_storage::keys::KeySigner::public(&dev),
        seal: commonty_storage::keys::DeviceKey::seal_public(&dev),
    };
    let g0 = old.gen0();
    let mut base = Account::new(old.owner());
    base.append(
        old.signer(),
        0,
        old.recovery_public(),
        vec![me.clone()],
        &g0,
        None,
        &[],
    )
    .unwrap();
    let g1 = GenKeys::from_secret(g0.naming, &[1; 32]);
    let mut handed = base.clone();
    handed
        .hand_over(
            old.signer(),
            new.signer(),
            &dev,
            new.recovery_public(),
            &g1,
            &g0,
        )
        .unwrap();
    assert!(handed.replaces(&base));
    // the old root signs no link after it, of any kind
    let mut after = handed.clone();
    assert!(after
        .append(
            old.signer(),
            2,
            new.recovery_public(),
            vec![me.clone()],
            &g1,
            None,
            &[]
        )
        .is_err());
    assert!(after
        .append(
            old.signer(),
            1,
            new.recovery_public(),
            vec![me.clone()],
            &g1,
            None,
            &[]
        )
        .is_err());
    assert!(after
        .hand_over(
            old.signer(),
            other.signer(),
            &dev,
            other.recovery_public(),
            &g1,
            &g1
        )
        .is_err());
    // a thief with the old key and no device of the account: no hand-over
    // without a device of the link before to witness it
    let thief_dev = commonty_storage::keys::FileDeviceKey::from_secret([9; 32]);
    assert!(base
        .clone()
        .hand_over(
            old.signer(),
            other.signer(),
            &thief_dev,
            other.recovery_public(),
            &g1,
            &g0
        )
        .is_err());
    // so it adds a device of its own with the old root, then hands over
    // witnessed by that: a rival hand-over off the same chain
    let tm = commonty_storage::account::Member {
        id: 9,
        name: "thief".into(),
        sign: commonty_storage::keys::KeySigner::public(&thief_dev),
        seal: commonty_storage::keys::DeviceKey::seal_public(&thief_dev),
    };
    let mut race = base.clone();
    race.append(
        old.signer(),
        1,
        old.recovery_public(),
        vec![tm.clone()],
        &g1,
        Some(&g0),
        &[],
    )
    .unwrap();
    race.hand_over(
        old.signer(),
        other.signer(),
        &thief_dev,
        other.recovery_public(),
        &g1,
        &g1,
    )
    .unwrap();
    // wherever it arrived first, the owner's witnessed hand-over replaces it
    assert!(handed.replaces(&race), "the owner wins a box the thief reached first");
    for _ in 0..5 {
        let d = race.devices().to_vec();
        let g = race.gen();
        race.append(
            other.signer(),
            g,
            other.recovery_public(),
            d,
            &g1,
            None,
            &[],
        )
        .unwrap();
        assert!(
            !race.replaces(&handed),
            "the first hand-over a box took wins"
        );
    }
    // an old-root take-back off the base, longer: refused too
    let mut back = base.clone();
    for g in 1..8 {
        back.append(
            old.signer(),
            g,
            old.recovery_public(),
            vec![me.clone()],
            &g1,
            None,
            &[],
        )
        .unwrap();
    }
    assert!(back.replaces(&base) && !back.replaces(&handed));
    // the new root's own links and take-backs after it are taken
    let mut on = handed.clone();
    on.append(
        new.signer(),
        5,
        new.recovery_public(),
        vec![me.clone()],
        &g1,
        None,
        &[],
    )
    .unwrap();
    assert!(on.replaces(&handed));
    // a hand-over to a key that was a root, or that names a device, is refused
    let mut again = handed.clone();
    assert!(again
        .hand_over(
            new.signer(),
            old.signer(),
            &dev,
            old.recovery_public(),
            &g1,
            &g1
        )
        .is_err());
    let devkey = dev.signing_key();
    assert!(base
        .clone()
        .hand_over(
            old.signer(),
            &devkey,
            &dev,
            new.recovery_public(),
            &g1,
            &g0
        )
        .is_err());
    // the chain round-trips with its hand-over
    assert_eq!(Account::decode(&handed.encode()).unwrap(), handed);
    // a hand-over's new root must have signed it too
    let mut forged = handed.clone();
    if let Some(h) = forged.links[1].hand_over.as_mut() {
        h.proof = [0; 64];
    }
    assert!(!forged.valid());
    // and its witness
    let mut forged = handed.clone();
    if let Some(h) = forged.links[1].hand_over.as_mut() {
        h.witnessed = [0; 64];
    }
    assert!(!forged.valid());
}

// A box that missed the hand-over: the old key still works there until it
// has the link; then nothing the old root signed counts, and a branch the old
// root made there meanwhile is taken back by the owner with the new key.
#[test]
fn a_box_that_missed_the_hand_over_refuses_the_old_root_once_it_has_it() {
    let dir = TempDir::new().unwrap();
    let bs = mem(3);
    let (mut a, old_text) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    attach(&mut a, &bs);
    a.put("f", &data(100_000, 3)).unwrap();
    a.sync().unwrap();
    let old = Keys::from_recovery(&old_text).unwrap();
    let new = Keys::generate().unwrap();
    // the third box is away
    let mut near = Client::open(&dir.path().join("laptop")).unwrap();
    drop(a);
    attach(&mut near, &bs[..2]);
    near.hand_over(&old, &new, false).unwrap();
    assert!(!held(bs[2].as_ref()).signers().accepts(&new.owner()));
    // meanwhile a thief with the old key adds a device of theirs there
    let mut thief = Client::recover(&dir.path().join("thief"), "thief", &old_text).unwrap();
    attach(&mut thief, &bs[2..]);
    thief.sync().unwrap();
    let theirs = held(bs[2].as_ref());
    assert!(theirs.member(&thief.device_key().public()).is_some());
    // the box comes back: the owner's hand-over, witnessed by the laptop (a
    // device vouched for where the chains part), replaces the thief's branch,
    // which only the old root signed, at the laptop's next sync; from then the
    // old root and the thief are out
    let mut a = Client::open(&dir.path().join("laptop")).unwrap();
    attach(&mut a, &bs);
    a.sync().unwrap();
    assert!(a.account_pending().is_empty(), "the owner's chain took the box back");
    assert_eq!(a.plan_take_back().unwrap().forks, 0);
    let now = held(bs[2].as_ref());
    assert_eq!(now.root(), new.owner());
    assert!(!now.signers().accepts(&old.owner()));
    assert!(!now.signers().accepts(&thief.device_key().public()));
    assert!(thief.sync().is_err());
    // and the old root's chain is never taken again by it
    assert!(!theirs.replaces(&now));
}

fn dirs(root: &Path, faults: Option<&Arc<Faults>>) -> Vec<Arc<DirStore>> {
    (0..3)
        .map(|i| {
            let s = DirStore::create(&root.join(format!("box{i}"))).unwrap();
            Arc::new(match faults {
                Some(f) => s.with_faults(f.clone()),
                None => s,
            })
        })
        .collect()
}

// one run of the hand-over crashing after `steps` write steps; true if it crashed
fn crash_run(steps: u64) -> bool {
    let tmp = TempDir::new().unwrap();
    let faults = Arc::new(Faults::default());
    let bs = dirs(tmp.path(), Some(&faults));
    let dev = tmp.path().join("dev");
    let (mut c, old_text) = Client::init(&dev, "laptop").unwrap();
    attach(&mut c, &bs);
    let files: Vec<Vec<u8>> = (0..2).map(|i| data(150_000, 20 + i)).collect();
    for (i, f) in files.iter().enumerate() {
        c.put(&format!("f{i}"), f).unwrap();
        c.flush().unwrap();
    }
    c.sync().unwrap();
    let owner = c.owner();
    let old = Keys::from_recovery(&old_text).unwrap();
    let new = Keys::generate().unwrap();
    c.faults = Some(faults.clone());
    faults.crash_after(steps);
    let result = c.hand_over(&old, &new, false);
    let crashed = faults.crashed();
    assert!(
        result.is_ok() || crashed,
        "an error without a crash: {result:?}"
    );
    drop(c);

    // the machine comes back
    faults.disarm();
    let bs = dirs(tmp.path(), None);
    let handed = bs.iter().any(|b| {
        b.get(ACCOUNT)
            .ok()
            .and_then(|x| Account::decode(&x).ok())
            .is_some_and(|a| a.root() == new.owner())
    });
    let mut c = Client::open(&dev).unwrap();
    attach(&mut c, &bs);
    c.sync().unwrap();
    for (i, f) in files.iter().enumerate() {
        assert_eq!(c.get(&format!("f{i}")).unwrap(), *f);
    }
    if std::env::var("CRASH_DEBUG").is_ok() {
        eprintln!(
            "steps {steps}: crashed {crashed} handed {handed} result {:?}",
            result.as_ref().map(|_| ())
        );
    }
    let (good, gone) = if handed { (&new, &old) } else { (&old, &new) };
    if handed {
        // re-signing finished at that sync; the old key opens no generation
        // from the hand-over on (older bundles stay as they were)
        assert!(!tmp.path().join("dev/resync").exists());
        let old_ring = c.account().ring(&old.recovery_public(), &|b| old.unseal(b));
        assert!(!old_ring.gens.contains_key(&c.ring().current().0));
        let signers = c.signers();
        for b in c.cat.bundles.values() {
            if let Some(st) = &b.stripe {
                assert!(c.freshest_stripe(st).valid(&signers));
            }
        }
    }
    // the key in force reads everything; the other sets up nothing
    let mut r = Client::recover_account(&tmp.path().join("good"), "r", &good.recovery_key(), owner)
        .unwrap();
    attach(&mut r, &bs);
    r.sync().unwrap();
    for (i, f) in files.iter().enumerate() {
        assert_eq!(r.get(&format!("f{i}")).unwrap(), *f);
    }
    let mut w = Client::recover_account(&tmp.path().join("gone"), "w", &gone.recovery_key(), owner)
        .unwrap();
    attach(&mut w, &bs);
    assert!(w.sync().is_err());
    crashed
}

#[test]
fn a_crash_at_any_step_of_the_hand_over_leaves_one_key_that_opens_everything() {
    let steps = first_past::first_past(0, |step| {
        assert!(step < 2000, "the hand-over never finished");
        crash_run(step as u64)
    });
    assert!(
        steps > 20,
        "only {steps} write steps: the faults are not wired in"
    );
}

// The race: a thief with the old key and no device of the account hands over
// on a box that missed the owner's hand-over (adding a device of its own to
// witness it). When the owner's devices reach that box, the owner's witnessed
// hand-over replaces it, with no take-back; the thief's never comes back.
#[test]
fn the_owners_hand_over_wins_a_box_a_thief_reached_first() {
    let dir = TempDir::new().unwrap();
    let bs = mem(3);
    let (mut a, old_text) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    attach(&mut a, &bs);
    a.put("f", &data(100_000, 4)).unwrap();
    a.sync().unwrap();
    drop(a);
    let old = Keys::from_recovery(&old_text).unwrap();
    let new = Keys::generate().unwrap();
    // the third box is away during the owner's hand-over
    let mut near = Client::open(&dir.path().join("laptop")).unwrap();
    attach(&mut near, &bs[..2]);
    near.hand_over(&old, &new, false).unwrap();
    drop(near);
    // the thief, on the third box: its own device by the old root, then its hand-over
    let stale = held(bs[2].as_ref());
    let thief_root = Keys::generate().unwrap();
    let thief_dev = commonty_storage::keys::FileDeviceKey::from_secret([31; 32]);
    let tm = commonty_storage::account::Member {
        id: 31,
        name: "thief".into(),
        sign: commonty_storage::keys::KeySigner::public(&thief_dev),
        seal: commonty_storage::keys::DeviceKey::seal_public(&thief_dev),
    };
    let any = GenKeys::from_secret([0; 32], &[3; 32]);
    let mut rival = stale.clone();
    let g = rival.gen() + 1;
    rival
        .append(old.signer(), g, old.recovery_public(), vec![tm], &any, Some(&any), &[])
        .unwrap();
    rival
        .hand_over(old.signer(), thief_root.signer(), &thief_dev, thief_root.recovery_public(), &any, &any)
        .unwrap();
    assert!(rival.replaces(&stale));
    bs[2].put(ACCOUNT, &rival.encode()).unwrap();
    // the owner's laptop reaches it: its chain replaces the thief's at once
    let mut a = Client::open(&dir.path().join("laptop")).unwrap();
    attach(&mut a, &bs);
    a.sync().unwrap();
    assert!(a.account_pending().is_empty(), "every box holds the owner's hand-over");
    let now = held(bs[2].as_ref());
    assert_eq!(now.root(), new.owner());
    assert!(!now.signers().accepts(&thief_root.owner()));
    assert!(!now.signers().accepts(&commonty_storage::keys::KeySigner::public(&thief_dev)));
    // and the thief's chain, however long it grows, never replaces it
    let mut longer = rival.clone();
    for _ in 0..5 {
        let d = longer.devices().to_vec();
        longer
            .append(thief_root.signer(), longer.gen(), thief_root.recovery_public(), d, &any, None, &[])
            .unwrap();
        assert!(!longer.replaces(&now));
    }
    assert_eq!(a.get("f").unwrap(), data(100_000, 4));
}

// The thief moves first: with the old key alone it takes every device away
// on every box (a link the root alone signs) and hands over to a key of its
// own, witnessed by a device of its own. The owner's device does not follow
// that chain; it replaces the key from its own, and every box takes the
// owner's hand-over by the race.
#[test]
fn a_thief_who_strips_every_device_first_still_loses_to_the_owner() {
    let dir = TempDir::new().unwrap();
    let bs = mem(3);
    let (mut a, old_text) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    attach(&mut a, &bs);
    a.put("f", &data(100_000, 5)).unwrap();
    a.sync().unwrap();
    let old = Keys::from_recovery(&old_text).unwrap();
    let base = held(bs[0].as_ref());
    let thief_root = Keys::generate().unwrap();
    let thief_dev = commonty_storage::keys::FileDeviceKey::from_secret([32; 32]);
    let tm = commonty_storage::account::Member {
        id: 32,
        name: "thief".into(),
        sign: KeySigner::public(&thief_dev),
        seal: commonty_storage::keys::DeviceKey::seal_public(&thief_dev),
    };
    let any = GenKeys::from_secret([0; 32], &[4; 32]);
    let mut rival = base.clone();
    let g = rival.gen() + 1;
    rival
        .append(old.signer(), g, old.recovery_public(), vec![tm], &any, Some(&any), &[])
        .unwrap();
    assert!(rival.strips_vouched(&base, &KeySigner::public(&*a.device_key())));
    rival
        .hand_over(old.signer(), thief_root.signer(), &thief_dev, thief_root.recovery_public(), &any, &any)
        .unwrap();
    for b in &bs {
        assert!(rival.replaces(&held(b.as_ref())));
        b.put(ACCOUNT, &rival.encode()).unwrap();
    }
    // the owner's device does not follow it
    let _ = a.sync();
    assert!(a.stripped);
    assert_eq!(a.account().root(), old.owner());
    // and answers it from its own chain: every box takes that by the race
    let new = Keys::generate().unwrap();
    a.hand_over(&old, &new, false).unwrap();
    for b in &bs {
        let now = held(b.as_ref());
        assert_eq!(now.root(), new.owner());
        assert!(!now.signers().accepts(&KeySigner::public(&thief_dev)));
        assert!(!rival.replaces(&now));
    }
    assert_eq!(a.get("f").unwrap(), data(100_000, 5));
}

// The old key alone grows the chain with links that change nothing until it
// nears the most a box takes, or takes this device away while another
// vouched one stays: the device does not follow either, and its hand-over
// from its own chain wins every box
#[test]
fn a_thief_who_fills_the_chain_or_drops_this_device_still_loses_to_the_owner() {
    let one = |case: usize| {
        let drop_me = case == 1;
        let fork = case == 2;
        let dir = TempDir::new().unwrap();
        let bs = mem(3);
        let (mut a, old_text) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
        attach(&mut a, &bs);
        a.put("f", &data(50_000, 6)).unwrap();
        a.sync().unwrap();
        // a second vouched device, approved by this one
        let pd = dir.path().join("phone");
        let code = request_join(&pd, "phone", bs[0].clone(), &rec(0)).unwrap();
        a.approve(&code).unwrap();
        let (mut p, _) = finish_join(&pd, bs[0].clone()).unwrap();
        attach(&mut p, &bs);
        a.sync().unwrap();
        p.sync().unwrap();
        let old = Keys::from_recovery(&old_text).unwrap();
        let base = held(bs[0].as_ref());
        let me = KeySigner::public(&*a.device_key());
        let any = GenKeys::from_secret([0; 32], &[5; 32]);
        let mut rival = base.clone();
        let g = rival.gen();
        if fork {
            // the old root signs the chain again from its second link on, and
            // takes every device away, longer than the owner's
            rival = base.resigned_from(1, old.signer());
            let g = rival.gen();
            rival.append(old.signer(), g + 1, old.recovery_public(), vec![], &any, Some(&any), &[]).unwrap();
            for _ in 0..3 {
                rival.append(old.signer(), g + 1, old.recovery_public(), vec![], &any, None, &[]).unwrap();
            }
            assert!(rival.links.len() > base.links.len() && rival.common(&base) < base.links.len());
        } else if drop_me {
            let keep: Vec<_> = rival.devices().iter().filter(|d| d.sign != me).cloned().collect();
            rival.append(old.signer(), g + 1, old.recovery_public(), keep, &any, Some(&any), &[]).unwrap();
        } else {
            let keep = rival.devices().to_vec();
            while rival.links.len() <= commonty_storage::account::MOST_LINKS - commonty_storage::account::HEADROOM {
                rival.append(old.signer(), g, old.recovery_public(), keep.clone(), &any, None, &[]).unwrap();
            }
        }
        assert!(rival.strips_vouched(&base, &me), "{case}");
        for b in &bs {
            b.put(ACCOUNT, &rival.encode()).unwrap();
        }
        let _ = a.sync();
        assert!(a.stripped, "{case}");
        let new = Keys::generate().unwrap();
        a.hand_over(&old, &new, false).unwrap();
        for b in &bs {
            let now = held(b.as_ref());
            assert_eq!(now.root(), new.owner(), "{case}");
            assert!(now.links.len() < commonty_storage::account::MOST_LINKS);
        }
        assert_eq!(a.get("f").unwrap(), data(50_000, 6));
    };
    let one = &one;
    std::thread::scope(|s| (0..3).for_each(|case| drop(s.spawn(move || one(case)))));
}

// Every device lost: the recovery key alone sets up a new device, which reads
// every file, approves another, revokes the lost one and replaces the key (no
// device another vouched for is left, so the new device witnesses). The new
// key and the devices read everything; the old key sets up nothing; the
// hand-over vouches for its witness alone (the other device is approved again),
// so the next replacement needs a vouched device.
#[test]
fn every_device_lost_the_recovery_key_alone_recovers_everything() {
    let dir = TempDir::new().unwrap();
    let bs:Vec<_>=(0..3).map(|_|Arc::new(MemStore::retaining(1<<40))).collect();
    let (mut a, old_text) = Client::init(&dir.path().join("lost"), "lost").unwrap();
    attach(&mut a, &bs);
    let files: Vec<Vec<u8>> = (0..3).map(|i| data(120_000, 50 + i)).collect();
    for (i, f) in files.iter().enumerate() {
        a.put(&format!("f{i}"), f).unwrap();
    }
    a.sync().unwrap();
    let owner = a.owner();
    drop(a);
    // a new device from the recovery key alone
    let mut b = Client::recover(&dir.path().join("b"), "b", &old_text).unwrap();
    attach(&mut b, &bs);
    b.sync().unwrap();
    for (i, f) in files.iter().enumerate() {
        assert_eq!(b.get(&format!("f{i}")).unwrap(), *f);
    }
    // it keeps using the account: saves, approves another device
    b.put("new", b"written after the loss").unwrap();
    b.sync().unwrap();
    let cd = dir.path().join("c");
    let code = request_join(&cd, "c", bs[0].clone(), &rec(0)).unwrap();
    b.approve(&code).unwrap();
    let (mut c, _) = finish_join(&cd, bs[0].clone()).unwrap();
    attach(&mut c, &bs);
    c.sync().unwrap();
    assert_eq!(c.get("f1").unwrap(), files[1]);
    // the lost device is still vouched for: this one cannot witness a hand-over yet
    let old = Keys::from_recovery(&old_text).unwrap();
    let new = Keys::generate().unwrap();
    assert!(b.hand_over(&old, &new, false).is_err());
    // it revokes the lost device; nothing vouched is left, so it may
    b.sync().unwrap();
    b.revoke("lost").unwrap();
    assert!(b.account().vouched().is_empty());
    let r = b.hand_over(&old, &new, false).unwrap();
    // the witness alone is vouched for and kept: any other device (one an old
    // key holder could have listed) gets nothing new until approved again
    assert_eq!(r.dropped, vec!["c".to_string()]);
    assert_eq!(b.account().vouched(), vec![KeySigner::public(&*b.device_key())]);
    let cd2 = dir.path().join("c2");
    let code = request_join(&cd2, "c2", bs[0].clone(), &rec(0)).unwrap();
    b.approve(&code).unwrap();
    let (mut c, _) = finish_join(&cd2, bs[0].clone()).unwrap();
    attach(&mut c, &bs);
    b.sync().unwrap();
    assert_eq!(b.account().vouched().len(), 2, "approved by a vouched device, it is vouched");
    // the new key and both devices read everything; the old key nothing
    let mut fresh = Client::recover_account(&dir.path().join("fresh"), "fresh", &new.recovery_key(), owner).unwrap();
    attach(&mut fresh, &bs);
    fresh.sync().unwrap();
    c.sync().unwrap();
    for cl in [&fresh, &c] {
        for (i, f) in files.iter().enumerate() {
            assert_eq!(cl.get(&format!("f{i}")).unwrap(), *f);
        }
        assert_eq!(cl.get("new").unwrap(), b"written after the loss");
    }
    let mut stale = Client::recover_account(&dir.path().join("stale"), "stale", &old_text, owner).unwrap();
    attach(&mut stale, &bs);
    assert!(stale.sync().is_err());
    // the next replacement: from a vouched device, as any
    let newer = Keys::generate().unwrap();
    c.hand_over(&new, &newer, false).unwrap();
}

// A lost recovery key replaced from a device (accounts.md, Losing things):
// a vouched device hands over without the old key, the chain stays the
// owner's, the new key opens every generation and the old one nothing new;
// a device following the chain takes it only where its users log says so;
// a device the recovery key alone added cannot
#[test]
fn a_vouched_device_hands_over_a_lost_recovery_key() {
    let dir = TempDir::new().unwrap();
    let bs = mem(3);
    let (mut a, old_text) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    attach(&mut a, &bs);
    let old = Keys::from_recovery(&old_text).unwrap();
    a.put("f", &data(150_000, 3)).unwrap();
    a.sync().unwrap();
    let pd = dir.path().join("phone");
    let code = request_join(&pd, "phone", bs[0].clone(), &rec(0)).unwrap();
    a.approve(&code).unwrap();
    let (mut phone, _) = finish_join(&pd, bs[0].clone()).unwrap();
    attach(&mut phone, &bs);
    phone.sync().unwrap();
    // the phone knows no root to stand on yet: a device's hand-over is
    // refused, fail closed; then its users log holds the old root
    phone.root_anchor = None;

    let new = Keys::generate().unwrap();
    let before = a.account().gen();
    let acc_before = a.account().clone();
    let r = a.hand_over_by_device(&new, false).unwrap();
    assert_eq!(r.gen, before + 1);
    for b in &bs {
        let acc = held(b.as_ref());
        assert!(acc.valid());
        assert_eq!(acc.root(), new.owner());
        assert!(!acc.signers().accepts(&old.owner()));
    }
    let acc = a.account().clone();
    let new_ring = acc.ring(&new.recovery_public(), &|b| new.unseal(b));
    assert!((0..=r.gen).all(|g| new_ring.gens.contains_key(&g)), "{:?}", new_ring.gens.keys());
    let old_ring = acc.ring(&old.recovery_public(), &|b| old.unseal(b));
    assert!(old_ring.gens.keys().all(|g| *g < r.gen));
    assert_eq!(a.get("f").unwrap(), data(150_000, 3));
    // the phone keeps its chain until its users log holds the new root
    phone.sync().unwrap();
    assert_eq!(phone.account().root(), old.owner(), "no anchor: refused");
    phone.root_anchor = Some(old.owner());
    phone.sync().unwrap();
    assert_eq!(phone.account().root(), old.owner(), "the log still holds the old root");
    phone.root_anchor = Some(new.owner());
    phone.sync().unwrap();
    assert_eq!(phone.account().root(), new.owner());
    assert_eq!(phone.get("f").unwrap(), data(150_000, 3));
    // the rule itself: a device's hand-over is followed only at the anchor;
    // with none, only by a device that holds no chain at all
    use commonty_storage::client::follows_device_hand_over as follows;
    let handed = a.account().clone();
    let empty = Account::new(handed.owner);
    assert!(follows(&empty, &handed, None), "a device being approved, no anchor yet");
    assert!(!follows(&empty, &handed, Some(old.owner())), "an anchor known is always enforced");
    assert!(follows(&empty, &handed, Some(new.owner())));
    assert!(!follows(&acc_before, &handed, None), "a chain held and no anchor: refused");
    assert!(!follows(&acc_before, &handed, Some(old.owner())));
    assert!(follows(&acc_before, &handed, Some(new.owner())));
    // the new key signs from now on, the old one nothing
    let again = Keys::generate().unwrap();
    assert!(a.hand_over(&old, &again, false).is_err());
    a.hand_over(&new, &again, false).unwrap();
    assert_eq!(a.account().root(), again.owner());
}

#[test]
fn a_device_the_recovery_key_alone_added_hands_nothing_over() {
    let dir = TempDir::new().unwrap();
    let bs = mem(3);
    let (mut a, text) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    attach(&mut a, &bs);
    a.sync().unwrap();
    // a device set up from the recovery key alone is not vouched for
    let keys = Keys::from_recovery(&text).unwrap();
    let mut b = Client::create(&dir.path().join("found"), "found", keys).unwrap();
    attach(&mut b, &bs);
    b.sync().unwrap();
    assert!(b.account().member(&b.device_key().public()).is_some());
    let e = b.hand_over_by_device(&Keys::generate().unwrap(), false).unwrap_err();
    assert!(e.to_string().contains("approved"), "{e}");
    // nor does a chain a device signed that way check out
    let mut forged = b.account().clone();
    let secret = [7u8; 32];
    let keys = GenKeys::from_secret([0; 32], &secret);
    let _ = forged.hand_over_by_device(Keys::generate().unwrap().signer(), b.device_key().as_ref(), [9; 32], &keys, &keys);
    assert!(!forged.valid() || forged.links.len() == b.account().links.len());
}
