//! Work on the rows of a picture shared among the processor's cores. What comes out does not depend on how many
//! there are: each row is worked out as it is by one alone.
use std::ops::Range;

/// fewer dots than this are done sooner than a thread begins
const WORTH: usize = 1 << 17;
/// pages are drawn beside each other already
const MOST: usize = 4;

/// The rows `0..rows` in as many runs as the work on `dots` dots is worth
pub fn runs(rows: usize, dots: usize) -> Vec<Range<usize>> {
    let cores = if dots < WORTH { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get()).min(MOST) };
    let n = cores.clamp(1, rows.max(1));
    (0..n).map(|i| rows * i / n..rows * (i + 1) / n).collect()
}

/// `work` on each run of rows and its part of `out`, which has `width` bytes a row
pub fn each(out: &mut [u8], width: usize, runs: Vec<Range<usize>>, work: impl Fn(Range<usize>, &mut [u8]) + Sync) {
    let mut left = out;
    std::thread::scope(|s| {
        let last = runs.len().saturating_sub(1);
        for (i, run) in runs.into_iter().enumerate() {
            let (mine, rest) = std::mem::take(&mut left).split_at_mut(run.len() * width);
            left = rest;
            let work = &work;
            // the last one here: one thread less to begin
            if i == last { work(run, mine) } else { s.spawn(move || work(run, mine)); }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_is_worked_on_once_in_its_place() {
        assert_eq!(runs(10, 100).len(), 1);
        assert_eq!(runs(0, 1 << 20).len(), 1);
        for runs in [runs(7, 1), vec![0..2, 2..3, 3..7], runs(7, 1 << 20)] {
            let mut out = vec![0u8; 7 * 3];
            each(&mut out, 3, runs, |run, out| run.zip(out.chunks_mut(3)).for_each(|(y, row)| row.iter_mut().for_each(|o| *o += y as u8 + 1)));
            assert_eq!(out, (1..=7).flat_map(|y| [y; 3]).collect::<Vec<u8>>());
        }
    }
}
