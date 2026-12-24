//! A rebuild whose record did not arrive, over the relay (relay_world.rs)
#[path = "support/relay_world.rs"]
mod relay_world;
use commonty_storage::boxes::PieceStore;
use commonty_storage::stripe::{stripe_name, Stripe};
use commonty_storage_core::disks::disk_place;
use commonty_storage_core::durable::Holder;
use commonty_storage_net::wire::{now, skip};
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

// A box long away is asked once an hour (resource.rs, PEER_HOUR), and not for
// up to half an hour after an ask that failed (backoff.rs, CAP): that long
// after it is back, one round gives it all, on the same day
#[test]
fn a_box_long_away_gets_its_records_when_it_is_back() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(4, 40);
    w.midnight();
    let n = w.cut_off(Some(0));
    w.boxes[0].up.store(false, Ordering::SeqCst);
    let day = now() / 86_400;
    w.rounds(48);
    assert_eq!(w.waiting(), (0, n), "a note goes only when its box has the record");
    w.boxes[0].up.store(true, Ordering::SeqCst);
    skip(3600 + 1800);
    w.rounds(1);
    assert_eq!((w.waiting(), now() / 86_400), ((0, 0), day));
}

// An answer that comes too late costs its round and the quarter hour until the
// box is asked again (repair.rs, AGAIN), not the day
#[test]
fn an_answer_too_late_once_costs_a_round() {
    let _one = CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(4, 40);
    w.midnight();
    w.rounds(1);
    let day = now() / 86_400;
    let n = w.cut_off(Some(0));
    // box 0's alone: a round that happens to look at a stripe box 3 held
    // rebuilds it, and leaves a note for box 3, which is off
    let its = || w.boxes.iter().map(|b| b.space.list(&format!("unsent/{}/", w.place(0))).unwrap().len()).sum::<usize>();
    w.boxes[0].late.store(true, Ordering::SeqCst);
    w.rounds(1);
    assert_eq!(its(), n, "no answer, no note goes");
    w.boxes[0].late.store(false, Ordering::SeqCst);
    // the next round begins a quarter hour after the last, to the second
    skip(60);
    w.rounds(1);
    assert_eq!((its(), w.waiting().0, now() / 86_400), (0, 0, day));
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
