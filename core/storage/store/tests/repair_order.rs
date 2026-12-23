// A box lost while others hold 10,000 stripes: what it leaves with no spare
// piece is taken first and at once. 32 stripes a round, five minutes apart,
// reached the last of them after a day (docs/design/storage.md, Repair: ten
// minutes)
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::pipeline;
use commonty_storage::repair::{endangered, run_box_batch, run_box_stripes, Fleet, FullCheck, Helpers, LocalArbiter, Quiet, Throttle};
use commonty_storage::stripe::{piece_name, stripe_name, Stripe};
use commonty_storage_core::durable::Holder;
use commonty_storage_core::place::Place;
use commonty_storage_core::repair::URGENT_AFTER;
use std::collections::BTreeSet;
use std::sync::Arc;
use tempfile::TempDir;

const STRIPES: u64 = 10_000;
const BATCH: usize = 32;
const ROUND: u64 = 300;

#[test]
fn stripes_with_no_spare_are_rebuilt_first_and_within_minutes_on_a_full_box() {
    let dir = TempDir::new().unwrap();
    let (c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    let (key, owner) = (c.device_key(), c.signers());
    let stores: Vec<Arc<MemStore>> = (0..5).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    // four boxes; one in ten stripes is 2+2 and keeps a spare with one lost
    for i in 0..STRIPES {
        let (k, m) = if i % 10 == 0 { (2usize, 2usize) } else { (2, 1) };
        let bytes = i.to_le_bytes().repeat(8);
        let bundle = *blake3::hash(&bytes).as_bytes();
        let (piece_len, files) = pipeline::pieces(&bundle, &bytes, k, m).unwrap();
        let mut st = Stripe {
            bundle,
            k: k as u32,
            m: m as u32,
            len: bytes.len() as u64,
            piece_len,
            fingerprints: files.iter().map(|f| f.fingerprint).collect(),
            roots: files.iter().map(|f| f.root).collect(),
            rev: 1,
            holders: (0..(k + m) as u64).map(|p| Holder { piece: p, place: 1 + (i + p) % 4, gen: 0 }).collect(),
            signer: [0; 32],
            signature: [0; 64],
        };
        st.sign(key.as_ref());
        for h in &st.holders {
            let s = &stores[h.place as usize - 1];
            s.put(&piece_name(&bundle, st.k, st.m, h.piece as u32), &files[h.piece as usize].file).unwrap();
            s.put(&stripe_name(&bundle, st.k, st.m), &st.encode()).unwrap();
        }
    }
    // the box at place 4 is lost; the one at 5 has room
    let lost = 4u64;
    let fleet = |me: u64| {
        let order: Vec<u64> = std::iter::once(me).chain((1..=5).filter(|p| *p != me)).collect();
        Fleet {
            places: order.iter().map(|p| Place { id: *p, region: *p, home: *p, box_id: *p, free: 1 << 40, up: *p != lost }).collect(),
            stores: order.iter().map(|p| (*p != lost).then(|| stores[*p as usize - 1].clone() as Arc<dyn PieceStore>)).collect(),
        }
    };
    let bare = || -> usize {
        let mut n = 0;
        for name in stores[lost as usize - 1].list("stripes/").unwrap() {
            let newest = stores.iter().enumerate().filter(|(i, _)| *i as u64 + 1 != lost)
                .filter_map(|(_, s)| Stripe::decode(&s.get(&name).ok()?).ok()).max_by_key(|s| s.rev).unwrap();
            let there: BTreeSet<u64> = newest.holders.iter().filter(|h| h.place != lost).map(|h| h.piece).collect();
            n += (there.len() == newest.k as usize) as usize;
        }
        n
    };
    let at_risk = bare();
    assert!(at_risk > STRIPES as usize / 2, "{at_risk}");

    // what each box finds by its own records, and that between them it is all
    let silent = BTreeSet::from([lost]);
    let found: Vec<_> = [1u64, 2, 3].iter().map(|me| (*me, endangered(&fleet(*me), 0, &silent).unwrap())).collect();
    assert_eq!(found.iter().map(|(_, e)| e.bare.len()).sum::<usize>(), at_risk, "each one box's to do");
    assert!(found.iter().map(|(_, e)| e.spare.len()).sum::<usize>() > 0);

    // with no fifth box there is nowhere to put a piece: said, not asked about
    let mut four = fleet(1);
    (four.places, four.stores) = four.places.into_iter().zip(four.stores).filter(|(p, _)| p.id != 5).unzip();
    let nowhere = endangered(&four, 0, &silent).unwrap();
    assert!(nowhere.homeless + nowhere.bare.len() > 0);

    let arbiter = LocalArbiter::from_seed([7; 32]);
    let (throttle, quiet) = (Throttle::new(0), Quiet::default());
    let silence = |p: u64| if p == lost { URGENT_AFTER } else { 0 };
    // the clock: ten minutes until the box counts as gone, then a second
    // between batches; the boxes work side by side
    let mut slowest = 0;
    for (me, e) in &found {
        let f = fleet(*me);
        let mut t = URGENT_AFTER;
        for batch in e.bare.chunks(BATCH) {
            let h = Helpers { arbiter: &arbiter, throttle: &throttle, now: t, full: FullCheck { since: t, every: u64::MAX }, quiet: &quiet };
            let r = run_box_stripes(&f, 0, &owner, &silence, &h, batch);
            assert_eq!(r.rebuilt, batch.len(), "{r:?}");
            t += 1;
        }
        slowest = slowest.max(t);
    }
    assert_eq!(bare(), 0, "every stripe has a spare again");
    assert!(slowest <= URGENT_AFTER + 5 * 60, "{slowest} s after the loss");

    // the look at every stripe alone, as it was: a batch a round
    let f = fleet(1);
    let (mut after, mut t) = (String::new(), URGENT_AFTER);
    loop {
        let h = Helpers { arbiter: &arbiter, throttle: &throttle, now: t, full: FullCheck { since: t, every: u64::MAX }, quiet: &quiet };
        let (_, next, done, _, _) = run_box_batch(&f, 0, &owner, &silence, &h, &after, BATCH, u64::MAX).unwrap();
        if done { break; }
        (after, t) = (next, t + ROUND);
    }
    assert!(t > 12 * 3600, "the control: a batch a round takes {t} s");
}
