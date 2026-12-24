//! A rebuild over the relay waits out a short pause of the box it sends to, or
//! of this box, and is finished in the same round
#[path = "support/relay_frames.rs"]
mod relay_frames;
use commonty_storage_net::wire::Op;
use relay_frames::*;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

// box 3 is gone; the first piece sent is refused, for 30 s
fn refused_once(spent: &'static str) {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let sent = AtomicU32::new(0);
    let w = world(4, 4, Arc::new(move |f| {
        let first = f.op == Op::Put && f.name.contains("/pieces/") && sent.fetch_add(1, Ordering::SeqCst) == 0;
        if first { Way::Refused { wait: 30, spent, quiet: None } } else { Way::Through }
    }));
    w.boxes[3].up.store(false, Ordering::SeqCst);
    w.days(2, |w| w.log.lock().unwrap().iter().any(|(_, way)| matches!(way, Way::Refused { .. })));
    let log = w.log.lock().unwrap();
    let at = log.iter().position(|(_, way)| matches!(way, Way::Refused { .. })).expect("a piece was sent");
    let (refused, _) = &log[at];
    let again = log[at + 1..].iter().find(|(f, _)| (f.from, f.op, &f.name) == (refused.from, refused.op, &refused.name));
    let (again, _) = again.expect("the piece is not sent again in that round");
    assert!((30..=61).contains(&(again.at - refused.at)), "after {} s", again.at - refused.at);
}

#[test]
fn a_rebuild_waits_out_the_other_boxs_pause() {
    refused_once("box");
}

#[test]
fn a_rebuild_waits_out_this_boxs_pause() {
    refused_once("");
}
