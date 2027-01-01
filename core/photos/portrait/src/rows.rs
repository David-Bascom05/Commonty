//! Work on a picture's rows, a part to a thread.

/// Rows of `out`, each `wide` long, made by `f` from its number on a few
/// threads when there is enough to do.
pub(crate) fn rows<T: Send>(out: &mut [T], wide: usize, work: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    // a thread costs about as much to start as a million sums
    let many = std::thread::available_parallelism().map_or(1, usize::from).min(8).min(work / 3_000_000 + 1);
    let high = out.len() / wide.max(1);
    if many < 2 || high < 2 { out.chunks_exact_mut(wide.max(1)).enumerate().for_each(|(y, r)| f(y, r)); return; }
    let part = high.div_ceil(many);
    std::thread::scope(|s| { for (n, rows) in out.chunks_mut(part * wide).enumerate() { let f = &f; s.spawn(move || rows.chunks_exact_mut(wide).enumerate().for_each(|(y, r)| f(n * part + y, r))); } });
}
