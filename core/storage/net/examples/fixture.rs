// Bytes made by the Rust side, for the storage Worker's tests to read:
// `cargo run --example fixture > workers/storage/fixture.json`
use commonty_storage::account::{Account, ACCOUNT};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::keys::{FileDeviceKey, Keys};
use commonty_storage::repair::{receipt_name, Arbiter, Lease, LocalArbiter};
use commonty_storage::spot;
use commonty_storage::stripe::Stripe;
use commonty_storage_net::server::spot_body;
use commonty_storage_net::wire::{hex, Answer, Op, Request};
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::sync::Arc;

fn main() {
    let vectors: Vec<_> = [
        0usize, 1, 63, 64, 65, 1023, 1024, 1025, 2048, 2049, 3072, 4097, 8193, 65536, 102400,
    ]
    .iter()
    .map(|&n| {
        let input: Vec<u8> = (0..n).map(|i| (i % 251) as u8).collect();
        json!({ "len": n, "hash": hex(blake3::hash(&input).as_bytes()) })
    })
    .collect();

    let dir = tempfile::TempDir::new().unwrap();
    let keys = Keys::from_master([9; 32]);
    let mut c = Client::create(&dir.path().join("dev"), "fixture", keys.clone()).unwrap();
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, b) in boxes.iter().enumerate() {
        c.attach(
            100 + i as u64,
            &format!("r{i}"),
            &format!("h{i}"),
            &format!("b{i}"),
            b.clone(),
        );
    }
    // bytes that do not compress, so the pieces have several blocks
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    let data: Vec<u8> = (0..300_000u32)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect();
    c.put("file", &data).unwrap();
    c.flush().unwrap();
    let store = &boxes[0];
    let name = store.list("stripes/").unwrap()[0].clone();
    // the record as the root key signs it (devices sign theirs; the account
    // fixtures below show how a device's signature comes to count)
    let mut st = Stripe::decode(&store.get(&name).unwrap()).unwrap();
    st.sign(keys.signer());
    let record = st.encode();

    // the account with a second device, then with it revoked by the first
    let mut phone = Client::create(&dir.path().join("phone"), "phone", keys.clone()).unwrap();
    for (i, b) in boxes.iter().enumerate() {
        phone.attach(
            100 + i as u64,
            &format!("r{i}"),
            &format!("h{i}"),
            &format!("b{i}"),
            b.clone(),
        );
    }
    phone.sync().unwrap();
    let two = store.get(ACCOUNT).unwrap();
    c.sync().unwrap();
    c.revoke("phone").unwrap();
    let revoked = store.get(ACCOUNT).unwrap();
    // the recovery key replaced: a hand-over to a new root; and a second
    // hand-over the old root makes off the revoked chain, which a holder of
    // the first must refuse
    let handed_keys = Keys::from_master([7; 32]);
    c.hand_over(&keys, &handed_keys, false).unwrap();
    let handed = store.get(ACCOUNT).unwrap();
    // the chain from a checkpoint the new root signs, and another root's
    // checkpoint for this owner far past it (storage.md, Checkpoints)
    let (checkpointed, foreign) = {
        use commonty_storage::account::{Checkpoint, Link, Sealed};
        use commonty_storage::keys::{seal_to, KeySigner};
        let mut a = Account::decode(&handed).unwrap();
        let ring = a.ring(&handed_keys.recovery_public(), &|b| handed_keys.unseal(b));
        a.checkpoint(handed_keys.signer(), &ring).unwrap();
        let cp = a.compacted();
        let mallory = Keys::from_master([66; 32]);
        let last = cp.links[0].clone();
        let mut seals: Vec<_> = last.devices.iter().map(|d| d.seal).chain([mallory.recovery_public()]).collect();
        seals.sort();
        let mut forged = Account { owner: cp.owner, start: 1 << 30, before: [1; 32], links: vec![] };
        let mut l = Link {
            gen: 0,
            recovery: mallory.recovery_public(),
            devices: last.devices.clone(),
            seals: seals.iter().map(|t| Sealed { to: *t, sealed: seal_to(t, &mallory.gen0().to_bytes()).unwrap() }).collect(),
            prev: vec![],
            signer: mallory.owner(),
            hand_over: None,
            checkpoint: Some(Checkpoint {
                root: mallory.owner(),
                vouched: { let mut v: Vec<_> = last.devices.iter().map(|d| d.sign).collect(); v.sort(); v },
                roots: { let mut r = vec![mallory.owner(), cp.owner]; r.sort(); r },
                devices: { let mut v: Vec<_> = last.devices.iter().map(|d| d.sign).collect(); v.sort(); v },
                archive: vec![],
            }),
            protected: false,
            temporary: vec![],
            signature: [0; 64],
        };
        l.signature = KeySigner::sign(mallory.signer(), &forged.link_message(0, &l));
        forged.links.push(l);
        assert!(forged.valid() && cp.valid());
        (cp.encode(), forged.encode())
    };
    let thief_keys = Keys::from_master([6; 32]);
    let mut race = commonty_storage::account::Account::decode(&revoked).unwrap();
    let any = commonty_storage::keys::GenKeys::from_secret([0; 32], &[3; 32]);
    // the thief has no device of the account: it adds one of its own with
    // the old root and has it witness its hand-over
    let thief_dev = FileDeviceKey::from_secret([5; 32]);
    let tm = commonty_storage::account::Member {
        id: 5,
        name: "thief".into(),
        sign: commonty_storage::keys::KeySigner::public(&thief_dev),
        seal: commonty_storage::keys::DeviceKey::seal_public(&thief_dev),
    };
    let g = race.gen() + 1;
    race.append(keys.signer(), g, keys.recovery_public(), vec![tm], &any, Some(&any), &[])
        .unwrap();
    race.hand_over(
        keys.signer(),
        thief_keys.signer(),
        &thief_dev,
        thief_keys.recovery_public(),
        &any,
        &any,
    )
    .unwrap();
    // a second owner's account
    let other = Keys::from_master([8; 32]);
    let mut o = Client::create(&dir.path().join("other"), "other", other.clone()).unwrap();
    let ob = Arc::new(MemStore::new(1 << 40));
    o.attach(1, "r", "h", "b", ob.clone());
    o.put("theirs", &data[..100_000]).unwrap();
    o.sync().unwrap();
    let other_account = ob.get(ACCOUNT).unwrap();
    // its stripe record, as its root signs it, for a lease in its space
    let other_name = ob.list("stripes/").unwrap()[0].clone();
    let mut ost = Stripe::decode(&ob.get(&other_name).unwrap()).unwrap();
    ost.sign(other.signer());
    let other_lease = hex(&Lease::of(other.owner(), &ost, 0).unwrap().id);
    let device_seed = |d: &str| {
        let secret: [u8; 32] = std::fs::read(dir.path().join(d).join("device-key"))
            .unwrap()
            .try_into()
            .unwrap();
        hex(&FileDeviceKey::from_secret(secret).signing_key().to_bytes())
    };
    let piece = st.holders.iter().find(|h| h.place == 100).unwrap().piece as u32;
    let leaf = 2;
    let ans = spot::answer(store.as_ref(), &st, piece, leaf).unwrap();
    assert!(spot::check(&st, piece, leaf, &ans));

    let caller = SigningKey::from_bytes(&[1; 32]);
    let boxkey = SigningKey::from_bytes(&[3; 32]);
    let mut req = Request::new(
        Op::Spot,
        &name,
        piece as u64,
        leaf,
        boxkey.verifying_key().to_bytes(),
        vec![],
    );
    let frame = req.seal(&caller, 1_800_000_000).unwrap();
    let id = commonty_storage_net::wire::request_id(&frame).unwrap();
    let answer = Answer::ok(spot_body(&ans)).seal(&boxkey, &id);

    let arb = LocalArbiter::from_seed([42; 32]);
    let lease = Lease::of(keys.owner(), &st, 1).unwrap();
    assert!(arb.claim(&lease, 1, 12_345_678_901_234_567_890, 0, 0));
    let receipt = arb.commit(&lease, 1, 0).unwrap();

    let cases: Vec<_> = race_cases()
        .into_iter()
        .map(|(name, held, new)| {
            json!({ "name": name, "held": hex(&held.encode()), "new": hex(&new.encode()),
                    "takes": new.replaces(&held) })
        })
        .collect();
    let out = json!({
        "races": cases,
        "blake3": vectors,
        "owner": hex(&keys.owner()),
        "recovery": keys.recovery_key(),
        "owner_seed": hex(&commonty_storage_net::config::owner_signer(&keys).to_bytes()),
        "account": { "two": hex(&two), "revoked": hex(&revoked),
                     "handed": hex(&handed), "race": hex(&race.encode()),
                     "checkpointed": hex(&checkpointed), "foreign": hex(&foreign),
                     "handed_root_seed": hex(&commonty_storage_net::config::owner_signer(&handed_keys).to_bytes()),
                     "laptop_seed": device_seed("dev"), "phone_seed": device_seed("phone"),
                     "other_owner": hex(&other.owner()), "other": hex(&other_account),
                     "other_root_seed": hex(&commonty_storage_net::config::owner_signer(&other).to_bytes()),
                     "other_recovery": other.recovery_key(),
                     "other_seed": device_seed("other"),
                     "other_stripe": { "name": other_name, "record": hex(&ost.encode()), "lease": other_lease } },
        "stripe": { "name": name, "record": hex(&record), "piece": piece, "leaf": leaf,
                    "id": hex(&commonty_storage::repair::piece_id(&st.fingerprints[piece as usize])),
                    "root": hex(&st.roots[piece as usize]), "piece_len": st.piece_len.to_string(),
                    "spot": hex(&spot_body(&ans)), "blocks": spot::blocks_in(&st),
                    "spots": (0..spot::blocks_in(&st)).map(|l| hex(&spot_body(&spot::answer(store.as_ref(), &st, piece, l).unwrap()))).collect::<Vec<_>>() },
        "request": { "frame": hex(&frame), "id": hex(&id), "caller": hex(&caller.verifying_key().to_bytes()),
                     "box": hex(&boxkey.verifying_key().to_bytes()), "answer": hex(&answer) },
        "receipt": { "seed": hex(&[42; 32]), "key": hex(&arb.key()), "lease": hex(&lease.id), "root": hex(&lease.root), "piece_len": lease.piece_len.to_string(),
                     "place": "12345678901234567890", "gen": receipt.gen, "bytes": hex(&receipt.encode()),
                     "name": receipt_name(&st.bundle, st.k, st.m, 1) },
    });
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
}

// Chains racing hand-overs, honest and adversarial, with what the Rust rule
// says of each: the storage Worker must say the same
fn race_cases() -> Vec<(&'static str, Account, Account)> {
    use commonty_storage::account::Member;
    use commonty_storage::keys::{DeviceKey, GenKeys, KeySigner};
    let root = Keys::from_master([21; 32]);
    let any = GenKeys::from_secret([0; 32], &[4; 32]);
    let dev = |n: u8| FileDeviceKey::from_secret([n; 32]);
    let member = |k: &FileDeviceKey, id: u64| Member {
        id,
        name: format!("d{id}"),
        sign: k.public(),
        seal: k.seal_public(),
    };
    let (a, b, t, n9) = (dev(31), dev(32), dev(37), dev(39));
    let (am, bm, tm, nm) = (member(&a, 31), member(&b, 32), member(&t, 37), member(&n9, 39));
    let rec = root.recovery_public();
    let (n1, n2, thief) = (
        Keys::from_master([22; 32]),
        Keys::from_master([23; 32]),
        Keys::from_master([24; 32]),
    );
    let first = |ms: Vec<Member>| {
        let mut c = Account::new(root.owner());
        c.append(root.signer(), 0, rec, ms, &any, None, &[]).unwrap();
        c
    };
    let hand = |c: &Account, by: &Keys, to: &Keys, w: &FileDeviceKey| {
        let mut c = c.clone();
        c.hand_over(by.signer(), to.signer(), w, to.recovery_public(), &any, &any).unwrap();
        c
    };
    let set = |c: &Account, by: &dyn KeySigner, ms: Vec<Member>, rec| {
        let mut c = c.clone();
        let g = c.gen() + 1;
        c.append(by, g, rec, ms, &any, Some(&any), &[]).unwrap();
        c
    };
    let base = first(vec![am.clone()]);
    let mut base2 = base.clone();
    base2.append(&a, 0, rec, vec![am.clone(), bm.clone()], &any, None, &[bm.seal]).unwrap();
    // the owner's hand-over; the thief's: the old root takes every device away,
    // lists its own, hands over (nothing vouched in its branch)
    let owner = hand(&base, &root, &n1, &a);
    let rival = hand(&set(&base, root.signer(), vec![tm.clone()], rec), &root, &thief, &t);
    // the review's H1: a fork before the owner's last link, two hand-overs
    let owner2 = hand(&base2, &root, &n1, &b);
    let deep = hand(
        &hand(&set(&set(&base, root.signer(), vec![tm.clone()], rec), root.signer(), vec![tm.clone()], rec), &root, &thief, &t),
        &thief,
        &n2,
        &t,
    );
    // a revoked device and the old key, against a revoke a vouched device made
    let two = first(vec![am.clone(), bm.clone()]);
    let revoked = hand(&set(&two, &a, vec![am.clone()], rec), &root, &n1, &a);
    let stolen = hand(&two, &root, &thief, &b);
    // every device lost: the recovery key lists a new device and hands over
    let recovered = hand(&set(&base, root.signer(), vec![nm.clone()], rec), &root, &n1, &n9);
    // a device vouched at the fork approved another, which witnessed: kept
    let c3 = dev(33);
    let cm = member(&c3, 33);
    let mut approved = two.clone();
    approved
        .append(&a, 0, rec, vec![am.clone(), bm.clone(), cm.clone()], &any, None, &[cm.seal])
        .unwrap();
    let approved = hand(&approved, &root, &n1, &c3);
    let lost = hand(&base, &root, &thief, &a);
    let mut marked = base.clone();
    marked.mark_protected(&a).unwrap();
    vec![
        ("stolen device over an approved witness", approved.clone(), hand(&two, &root, &thief, &b)),
        ("old key over an approved witness", approved, hand(&set(&two, root.signer(), vec![tm.clone()], rec), &root, &thief, &t)),
        ("old key over the recovery path", recovered.clone(), rival.clone()),
        ("a lost device and the old key over the recovery path", recovered.clone(), lost),
        ("owner over thief", rival.clone(), owner.clone()),
        ("thief over owner", owner.clone(), rival.clone()),
        ("owner over an earlier fork with two hand-overs", deep.clone(), owner2.clone()),
        ("an earlier fork over the owner", owner2, deep),
        ("stolen device over a vouched revoke", revoked.clone(), stolen.clone()),
        ("vouched revoke over a stolen device", stolen, revoked),
        ("the recovery key alone, every device lost", base.clone(), recovered),
        ("owner over the root taking every device away", rival, owner.clone()),
        // a device's protection mark taken over the chain before it; the root
        // branching off before the mark, longer but unmarked, never replaces it
        ("protection marked by a device", base.clone(), marked.clone()),
        ("an unmarked root branch over the mark", marked, set(&set(&base, root.signer(), vec![am.clone()], rec), root.signer(), vec![am.clone()], rec)),
    ]
}
