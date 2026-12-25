//! Several members on boxes that only the relay joins, one of the boxes lost:
//! what one member has to have rebuilt does not keep the others waiting
#[path = "support/relay_world.rs"]
mod relay_world;
use commonty_storage::boxes::owner_prefix;
use commonty_storage::stripe::piece_name;
use commonty_storage_net::relay_budget::{Caps, BOX};
use relay_world::{shared, World, CLOCK};
use std::sync::atomic::Ordering;

// box 3 of four is lost, a day goes by
fn a_day_without_box_3(w: &World) -> (usize, usize) {
    w.midnight();
    w.boxes[3].up.store(false, Ordering::SeqCst);
    let before = (w.lacks(0), w.lacks(1));
    w.rounds(95);
    println!("{before:?} lost, {:?} after a day", (w.lacks(0), w.lacks(1)));
    assert!(before.0 > 60 && before.1 > 0);
    (w.lacks(0), w.lacks(1))
}

#[test]
fn many_lost_pieces_of_one_member_leave_frames_for_anothers() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = shared(4, BOX, &[(100, 2, 1), (4, 2, 1)], &|_, x, j| (x + j) % 4);
    let (first, second) = a_day_without_box_3(&w);
    assert_eq!(second, 0);
    assert!(first < 65, "the first member's go on too: {first}");
}

// no box takes the first member's pieces: a folder is where each is to go
#[test]
fn a_member_whose_rebuilds_fail_holds_up_no_other() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = shared(4, BOX, &[(100, 2, 1), (4, 2, 1)], &|_, x, j| (x + j) % 4);
    let (owner, stripes) = &w.members[0];
    for (i, b) in w.boxes.iter().enumerate() {
        for st in stripes.iter().filter(|st| st.holders.iter().all(|h| h.place != w.place(i))) {
            for piece in 0..3 {
                let name = piece_name(&st.bundle, 2, 1, piece);
                std::fs::create_dir_all(b.disk.root().join(format!("{}{name}/x", owner_prefix(owner)))).unwrap();
            }
        }
    }
    let (first, second) = a_day_without_box_3(&w);
    assert!(first > 60, "none can be: {first}");
    assert_eq!(second, 0);
}

// A stripe over thirteen boxes takes more frames than a day has: it is passed
// over, and each box rebuilds the other member's
#[test]
fn a_stripe_too_wide_for_the_relay_holds_up_no_other() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    // box 1 is lost: of the wide one it had one piece, and one of each of the
    // second member's, whose other piece is on another box each
    let w = shared(14, Caps { minute: 10, day: 75 }, &[(1, 12, 1), (13, 1, 1)], &|who, x, j| match (who, j) {
        (0, _) => j,
        (_, 0) => x + usize::from(x > 0),
        _ => 1,
    });
    w.midnight();
    w.boxes[1].up.store(false, Ordering::SeqCst);
    assert_eq!((w.lacks(0), w.lacks(1)), (1, 13));
    w.rounds(95);
    assert_eq!((w.lacks(0), w.lacks(1)), (1, 0));
}
