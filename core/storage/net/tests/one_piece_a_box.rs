//! Of two boxes that rebuild pieces of one stripe at the same moment, a box
//! takes one's (docs/design/storage.md, a box that falls silent)
#[path = "support/relay_frames.rs"]
mod relay_frames;
use commonty_storage::boxes::PieceStore;
use commonty_storage::keys::Keys;
use commonty_storage::repair::{good_piece, receipt_name, Arbiter, Lease, LocalArbiter};
use commonty_storage::stripe::{keep_name, piece_name, stripe_name, Keep};
use commonty_storage_core::durable::Holder;
use commonty_storage_net::relay_budget::{Caps, RelayBudget};
use commonty_storage_net::wire::{now, skip, Op};
use relay_frames::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn on(w: &World, b: usize, x: usize) -> Vec<u32> {
    (0..4).filter(|p| good_piece(&w.boxes[b].space, &w.stripes[x], *p).is_some()).collect()
}

// Boxes 0 and 1 hold pieces 0 and 1; pieces 2 and 3 are gone with boxes 4 and
// 5; each, told to by hand, sends one to box 3
fn sends(w: &World, from: usize, x: usize, piece: u32) -> std::io::Result<()> {
    let st = &w.stripes[x];
    let file = w.boxes[if piece == 2 { 4 } else { 5 }].space.get(&piece_name(&st.bundle, 2, 2, piece)).unwrap();
    let much = Arc::new(RelayBudget::new(Caps { minute: 1000, day: 100_000 }));
    w.send(from, 3, &piece_name(&st.bundle, 2, 2, piece), &file, &much)
}
fn lost_two(n: u32, policy: Policy) -> World {
    set(6, n, policy, Arc::new(LocalArbiter::from_seed([42; 32])), &|_, j| [0, 1, 4, 5][j], Setting { m: 2, ..Setting::default() })
}

#[test]
fn a_box_takes_one_of_two_pieces_that_come_at_once() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let w = lost_two(12, Arc::new(|_| Way::Through));
    let mut first = vec![];
    for x in 0..12 {
        let (a, b) = std::thread::scope(|s| {
            let a = s.spawn(|| sends(&w, 0, x, 2).is_ok());
            let b = s.spawn(|| sends(&w, 1, x, 3).is_ok());
            (a.join().unwrap(), b.join().unwrap())
        });
        assert!(a != b, "stripe {x}: piece 2 taken: {a}, piece 3 taken: {b}");
        // the one that was let in may be sent again
        assert!(if a { sends(&w, 0, x, 2) } else { sends(&w, 1, x, 3) }.is_ok());
        first.push(a);
    }
    // no record ever came for the first: the other piece does not wait for good
    let second = |x: usize| if first[x] { sends(&w, 1, x, 3) } else { sends(&w, 0, x, 2) };
    skip(20 * 60 - 120);
    assert!(second(0).is_err());
    skip(180);
    assert!(second(1).is_ok());
}

// the other box's round falls inside the first one's, and each sees another of
// the two empty boxes with the most room
#[test]
fn no_box_ends_with_two_pieces_of_a_stripe() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let cell: Arc<std::sync::OnceLock<std::sync::Weak<World>>> = Arc::default();
    let (inner, busy) = (cell.clone(), AtomicBool::new(false));
    let room = tempfile::tempdir().unwrap();
    let filler = room.path().join("filler");
    let w = Arc::new(lost_two(60, Arc::new(move |f| {
        // box 0 sees more room on box 3, box 1 on box 2
        if f.op == Op::Free {
            if [(0, 3), (1, 2)].contains(&(f.from, f.to)) {
                let _ = std::fs::remove_file(&filler);
            } else if !filler.exists() {
                std::fs::write(&filler, vec![1u8; 4 << 20]).unwrap();
            }
        }
        // while a piece of box 0 is on its way, box 1 has its round
        if f.from == 0 && f.op == Op::Put && f.name.contains("/pieces/") && !busy.swap(true, Ordering::SeqCst) {
            if let Some(w) = inner.get().and_then(|w| w.upgrade()) {
                w.boxes[1].repair.round();
            }
            busy.store(false, Ordering::SeqCst);
        }
        Way::Through
    })));
    assert!(cell.set(Arc::downgrade(&w)).is_ok());
    for i in [4, 5] {
        w.boxes[i].up.store(false, Ordering::SeqCst);
    }
    let doubled = std::cell::RefCell::new(std::collections::BTreeSet::new());
    let mut whole = None;
    for day in 0..12 {
        w.days_from(0, 1, |w| {
            for x in 0..60 {
                if (0..4).any(|b| on(w, b, x).len() > 1) { doubled.borrow_mut().insert(x); }
            }
            w.unlisted() == 0
        });
        if w.unlisted() == 0 { whole = Some(day + 1); break; }
    }
    println!("whole after {whole:?} days; two pieces on one box in {} of 60", doubled.borrow().len());
    assert!(whole.is_some(), "{} pieces not back", w.unlisted());
    assert!(doubled.borrow().is_empty(), "two pieces on one box: {} of 60 stripes", doubled.borrow().len());
}

// Piece 2 is on box 3 with its receipt and the record that says so. Box 1 may
// have picked box 3 for piece 3 before it heard: refused all the same. Once
// box 3 let piece 2 go, nothing is in the way
#[test]
fn a_piece_keeps_another_out_until_it_is_let_go() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let w = lost_two(1, Arc::new(|_| Way::Through));
    let much = Arc::new(RelayBudget::new(Caps { minute: 1000, day: 100_000 }));
    let (mut st, arbiter) = (w.stripes[0].clone(), LocalArbiter::from_seed([42; 32]));
    let there = piece_name(&st.bundle, 2, 2, 2);
    let (from, to) = (w.boxes[0].repair.my_place(), w.boxes[3].repair.my_place());
    assert!(sends(&w, 0, 0, 2).is_ok());
    assert!(sends(&w, 1, 0, 3).is_err(), "it waits for its record");
    let lease = Lease::of(Keys::from_master([7; 32]).owner(), &st, 2).unwrap();
    assert!(arbiter.claim(&lease, from, to, 0, now()).granted());
    let receipt = arbiter.commit(&lease, from, now()).unwrap();
    st.holders.push(Holder { piece: 2, place: to, gen: receipt.gen });
    w.send(0, 3, &stripe_name(&st.bundle, 2, 2), &st.encode(), &much).unwrap();
    w.send(0, 3, &receipt_name(&st.bundle, 2, 2, 2), &receipt.encode(), &much).unwrap();
    assert_eq!(on(&w, 3, 0), [2]);
    assert!(sends(&w, 1, 0, 3).is_err(), "box 1 may not have heard");
    w.boxes[3].space.delete(&there).unwrap();
    assert!(sends(&w, 1, 0, 3).is_ok());
    assert!(sends(&w, 0, 0, 2).is_err(), "now the other way round");
}

// Four boxes, 2+1. One is lost and comes back, the copies made meanwhile are
// let go, and then another is lost: its pieces are back as soon as the first's
// were
#[test]
fn a_second_loss_is_made_good_as_fast_as_the_first() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let keys = Keys::from_master([7; 32]);
    let mut late = vec![];
    for (x, y) in [(0, 1), (3, 2)] {
        skip(DAY);
        let w = set(4, 4, Arc::new(|_| Way::Through), Arc::new(LocalArbiter::from_seed([42; 32])), &|s, j| (j + s) % 4,
            Setting { direct: Some(Arc::new(|_| {})), ..Setting::default() });
        let pieces = |b: usize, s: usize| (0..3).filter(|p| good_piece(&w.boxes[b].space, &w.stripes[s], *p).is_some()).count();
        let lose = |b: usize, every: u64| {
            w.on(60, now() + 60, |_| false);
            w.boxes[b].up.store(false, Ordering::SeqCst);
            let began = now();
            w.on(every, began + 3600, |w| w.missing() == 0);
            assert_eq!(w.missing(), 0, "boxes {x} then {y}: {b}'s pieces not back in an hour");
            now() - began
        };
        let first = lose(x, 180);
        w.boxes[x].up.store(true, Ordering::SeqCst);
        // as the owner's device decides: of two copies the one at the higher place
        for st in &w.stripes {
            let kept = (0..3).map(|p| {
                let has = w.boxes.iter().filter(|b| good_piece(&b.space, st, p).is_some());
                Holder { piece: p as u64, place: has.map(|b| b.repair.my_place()).max().unwrap(), gen: 0 }
            });
            let mut k = Keep { bundle: st.bundle, k: 2, m: 1, rev: 1, seen: vec![99; 3], kept: kept.collect(), signer: [0; 32], signature: [0; 64] };
            k.sign(keys.signer());
            w.boxes.iter().for_each(|b| b.space.put(&keep_name(&st.bundle, 2, 1), &k.encode()).unwrap());
        }
        let copies = |w: &World| (0..w.stripes.len()).map(|s| (0..4).map(|b| pieces(b, s)).sum::<usize>()).sum::<usize>();
        w.on(60, now() + 600, |w| copies(w) == 12);
        assert_eq!(copies(&w), 12, "boxes {x} then {y}: the copies stay");
        let second = lose(y, 60);
        assert!((0..4).all(|b| b == y || (0..4).all(|s| pieces(b, s) < 2)), "two pieces on one box");
        println!("boxes {x} then {y}: {first} s, then {second} s");
        // the copies were made two minutes before: a box that still counts them
        // refuses for 18 more
        if second > 900 { late.push((x, y, first, second)); }
    }
    assert!(late.is_empty(), "{late:?}");
}
