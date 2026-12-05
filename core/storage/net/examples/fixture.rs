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
    let other_lease = format!("{}.{}-{}.0", hex(&ost.bundle), ost.k, ost.m);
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
    let lease = Lease {
        owner: keys.owner(),
        bundle: st.bundle,
        k: st.k,
        m: st.m,
        piece: 1,
    };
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
                     "handed_root_seed": hex(&commonty_storage_net::config::owner_signer(&handed_keys).to_bytes()),
                     "laptop_seed": device_seed("dev"), "phone_seed": device_seed("phone"),
                     "other_owner": hex(&other.owner()), "other": hex(&other_account),
                     "other_root_seed": hex(&commonty_storage_net::config::owner_signer(&other).to_bytes()),
                     "other_seed": device_seed("other"),
                     "other_stripe": { "name": other_name, "record": hex(&ost.encode()), "lease": other_lease } },
        "stripe": { "name": name, "record": hex(&record), "piece": piece, "leaf": leaf,
                    "spot": hex(&spot_body(&ans)), "blocks": spot::blocks_in(&st),
                    "spots": (0..spot::blocks_in(&st)).map(|l| hex(&spot_body(&spot::answer(store.as_ref(), &st, piece, l).unwrap()))).collect::<Vec<_>>() },
        "request": { "frame": hex(&frame), "id": hex(&id), "caller": hex(&caller.verifying_key().to_bytes()),
                     "box": hex(&boxkey.verifying_key().to_bytes()), "answer": hex(&answer) },
        "receipt": { "seed": hex(&[42; 32]), "key": hex(&arb.key()), "lease": format!("{}.{}-{}.1", hex(&st.bundle), st.k, st.m),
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
    let (a, b, t) = (dev(31), dev(32), dev(37));
    let (am, bm, tm) = (member(&a, 31), member(&b, 32), member(&t, 37));
    let rec = root.recovery_public();
    let mut base = Account::new(root.owner());
    base.append(root.signer(), 0, rec, vec![am.clone(), bm.clone()], &any, None, &[])
        .unwrap();
    let (n1, n2, thief) = (Keys::from_master([22; 32]), Keys::from_master([23; 32]), Keys::from_master([24; 32]));
    let hand = |c: &Account, by: &Keys, to: &Keys, w: &FileDeviceKey| {
        let mut c = c.clone();
        c.hand_over(by.signer(), to.signer(), w, to.recovery_public(), &any, &any).unwrap();
        c
    };
    let add = |c: &Account, by: &dyn KeySigner, ms: Vec<Member>, rec| {
        let mut c = c.clone();
        let g = c.gen() + 1;
        c.append(by, g, rec, ms, &any, Some(&any), &[]).unwrap();
        c
    };
    // the owner's hand-over, and a thief's: its own device, then its hand-over
    let owner = hand(&base, &root, &n1, &a);
    let rival = hand(&add(&base, root.signer(), vec![tm.clone()], rec), &root, &thief, &t);
    // the owner handed over twice; an old-root hand-over off the base witnessed by b
    let twice = hand(&owner, &n1, &n2, &a);
    let old = hand(&base, &root, &thief, &b);
    // a revoked device b and the old key, against a revoke and a thief
    let revoked = add(&base, &a, vec![am.clone()], rec);
    let after = hand(&add(&revoked, root.signer(), vec![am.clone(), tm.clone()], rec), &root, &thief, &t);
    // a deeper fork: the owner's device added b first
    let one = {
        let mut c = Account::new(root.owner());
        c.append(root.signer(), 0, rec, vec![am.clone()], &any, None, &[]).unwrap();
        c
    };
    let mut grown = one.clone();
    grown.append(&a, 0, rec, vec![am.clone(), bm.clone()], &any, None, &[bm.seal]).unwrap();
    let thief_on_grown = hand(&add(&grown, root.signer(), vec![tm.clone()], rec), &root, &thief, &t);
    let deep = hand(&one, &root, &n1, &a);
    let owner_on_grown = hand(&grown, &root, &n1, &a);
    vec![
        ("owner over thief", rival.clone(), owner.clone()),
        ("thief over owner", owner.clone(), rival),
        ("old fork over two hand-overs", twice, old.clone()),
        ("old fork over a witnessed hand-over", owner, old),
        ("removed device", after, hand(&base, &root, &thief, &b)),
        ("deeper fork", thief_on_grown.clone(), deep),
        ("owner at the true fork", thief_on_grown, owner_on_grown),
    ]
}
