//! A rebuild whose record did not arrive, over the relay (relay_world.rs)
#[path = "support/relay_world.rs"]
mod relay_world;
use commonty_storage::boxes::PieceStore;
use commonty_storage::stripe::{stripe_name, Stripe};
use commonty_storage_core::disks::disk_place;
use commonty_storage_core::durable::Holder;
use commonty_storage_net::wire::skip;
use relay_world::{note, world, Box_, CLOCK};
use std::sync::atomic::Ordering;

#[test]
fn records_that_did_not_arrive_go_first_in_the_next_round() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(4, 40);
    assert_eq!(w.cut_off(None), 30);
    assert_eq!(w.waiting(), (30, 30));
    w.midnight();
    w.rounds(1);
    assert_eq!((w.waiting(), w.missing()), ((0, 0), 0));
}

#[test]
fn a_box_away_for_a_day_gets_its_records_when_it_is_back() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(4, 40);
    let n = w.cut_off(Some(0));
    w.boxes[0].up.store(false, Ordering::SeqCst);
    w.day();
    assert_eq!(w.waiting(), (0, n), "a note goes only when its box has the record");
    w.boxes[0].up.store(true, Ordering::SeqCst);
    w.midnight();
    w.rounds(1);
    assert_eq!(w.waiting(), (0, 0));
}

#[test]
fn a_box_taken_off_the_list_leaves_no_note() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(4, 40);
    assert!(w.cut_off(Some(0)) > 0);
    w.boxes[0].up.store(false, Ordering::SeqCst);
    // a second disk of box 0, which box 1 has not heard of since it started
    let (b, st) = (&w.boxes[1], &w.stripes[0]);
    let disk = disk_place(w.place(0), 1);
    let mut two = st.clone();
    two.rev += 5;
    two.holders.push(Holder { piece: 0, place: disk, gen: 1 });
    b.space.put(&stripe_name(&st.bundle, 2, 1), &two.encode()).unwrap();
    b.space.put(&note(disk, st), b"1").unwrap();
    w.rounds(1);
    assert!(b.space.exists(&note(disk, st)).unwrap(), "its box is on the list");
    let all = w.listed.boxes();
    // a list a day old names nobody, which says nothing
    w.listed.replace(vec![]);
    let before = w.waiting().1;
    w.boxes[1].repair.round();
    assert_eq!(w.waiting().1, before);
    w.listed.replace(all.into_iter().filter(|b| b.key != w.keys[0]).collect());
    w.rounds(1);
    assert_eq!(w.waiting().1, 0);
}

// Power goes at every step of a rebuild in turn, on every disk and in every
// frame. No record then names a box that has not got it without a note, and
// the next rounds bring all to one record, with the piece in place
#[test]
fn a_rebuild_cut_at_any_step_ends_in_one_record() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut at = 0;
    let mut noted = 0;
    loop {
        let mut w = world(4, 1);
        let st = &w.stripes[0].clone();
        let name = stripe_name(&st.bundle, 2, 1);
        let gone = (0..4).find(|i| w.place(*i) == st.holders[2].place).unwrap();
        w.boxes[gone].up.store(false, Ordering::SeqCst);
        w.midnight();
        w.power.crash_after(at);
        w.rounds(1);
        let done = !w.power.crashed();
        w.restart();
        let up: Vec<&Box_> = w.boxes.iter().filter(|b| b.up.load(Ordering::SeqCst)).collect();
        let record = |b: &Box_| b.space.get(&name).ok().map(|r| Stripe::decode(&r).unwrap());
        let target = (0..4).find(|i| st.holders.iter().all(|h| h.place != w.place(*i))).unwrap();
        let names = |r: &Stripe| r.holders.iter().any(|h| h.place == w.place(target));
        if up.iter().any(|b| record(b).is_some_and(|r| names(&r))) && record(&w.boxes[target]).is_none() {
            assert!(up.iter().any(|b| record(b).is_some_and(|r| names(&r)) && b.space.exists(&note(w.place(target), st)).unwrap()), "step {at}: a record without its note");
            noted += 1;
        }
        // a commit whose receipt was lost refuses the next claim for an hour
        let mut sum = w.rounds(1);
        if (w.waiting(), w.missing()) != ((0, 0), 0) {
            let boxes = w.listed.boxes();
            skip(3600);
            w.listed.replace(boxes);
            sum = w.rounds(2);
        }
        assert_eq!((w.waiting(), w.missing()), ((0, 0), 0), "step {at}: {sum:?}");
        let mut forms: Vec<_> = up.iter().map(|b| record(b).map(|mut r| { r.holders.sort_by_key(|h| (h.piece, h.place)); (r.rev, r.holders) })).collect();
        forms.dedup();
        assert_eq!(forms.len(), 1, "step {at}: {forms:?}");
        if done { break; }
        at += 1;
    }
    println!("{at} steps, {noted} with the record noted and not there");
    assert!(noted > 0);
}
