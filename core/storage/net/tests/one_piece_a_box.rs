//! Of two boxes that rebuild pieces of one stripe at the same moment, a box
//! takes one's (docs/design/storage.md, a box that falls silent)
#[path = "support/relay_frames.rs"]
mod relay_frames;
use commonty_storage::boxes::PieceStore;
use commonty_storage::repair::{good_piece, LocalArbiter};
use commonty_storage::stripe::{piece_name, stripe_name};
use commonty_storage_core::durable::Holder;
use commonty_storage_net::relay_budget::{Caps, RelayBudget};
use commonty_storage_net::wire::{skip, Op};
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

// Box 3 holds piece 1, which box 1 holds too: a double. It takes piece 2, as
// when no other box has room (docs/design/storage.md); while piece 1 is there
// alone, it does not
#[test]
fn a_box_with_only_a_double_takes_another_piece() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let w = lost_two(2, Arc::new(|_| Way::Through));
    let to = w.boxes[3].repair.my_place();
    for (x, double) in [(0, true), (1, false)] {
        let mut st = w.stripes[x].clone();
        let name = piece_name(&st.bundle, 2, 2, 1);
        w.boxes[3].space.put(&name, &w.boxes[1].space.get(&name).unwrap()).unwrap();
        st.holders.retain(|h| double || h.piece != 1);
        st.holders.push(Holder { piece: 1, place: to, gen: 1 });
        st.rev += 1;
        w.boxes[3].space.put(&stripe_name(&st.bundle, 2, 2), &st.encode()).unwrap();
        assert_eq!(sends(&w, 0, x, 2).is_ok(), double, "stripe {x}");
    }
}
