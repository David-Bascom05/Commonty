use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

// The first number from `from` on that `run` says is past the end, every one
// before it run. Each is a world of its own that mostly waits: a few at a time
pub fn first_past(from: usize, run: impl Fn(usize) -> bool + Sync) -> usize {
    let (next, past) = (AtomicUsize::new(from), AtomicUsize::new(usize::MAX));
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| loop {
                let n = next.fetch_add(1, SeqCst);
                if n >= past.load(SeqCst) {
                    break;
                }
                if !run(n) {
                    past.fetch_min(n, SeqCst);
                }
            });
        }
    });
    past.into_inner()
}
