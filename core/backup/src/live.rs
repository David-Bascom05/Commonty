// A live Linux image without a block snapshot (device-backups.md, Taking an
// image, Linux): the used blocks are read live, then with the filesystem
// frozen for at most 10 seconds the map and metadata are read again, with
// every block of a file whose times changed since the read began; what does
// not fit in the window is read in the next round, up to three. The backup
// says whether it settled ("taken live" otherwise).

use crate::bytes::RangeSet;
use crate::Result;

pub const FREEZE_LIMIT: f64 = 10.0;
pub const ROUNDS: u32 = 3;
// read in pieces this large, so the window is checked often
const PIECE: u64 = 16 << 20;

pub trait LiveFs {
    fn now(&mut self) -> f64;
    // the used-block map, as the filesystem's records say now
    fn used(&mut self) -> Result<RangeSet>;
    // the filesystem's metadata blocks, read again in every frozen round
    fn metadata(&mut self) -> Result<RangeSet>;
    // the blocks of files whose times changed since `t`
    fn changed_since(&mut self, t: f64) -> Result<RangeSet>;
    fn read(&mut self, r: &RangeSet) -> Result<()>;
    fn freeze(&mut self) -> Result<()>;
    fn thaw(&mut self) -> Result<()>;
}

#[derive(Debug, PartialEq, Eq)]
pub struct LiveResult {
    pub settled: bool,
    pub rounds: u32,
    pub used: RangeSet,
}

// reads `todo` piece by piece until the deadline; returns what is left
fn read_until(fs: &mut dyn LiveFs, todo: &RangeSet, deadline: f64) -> Result<RangeSet> {
    let mut left = todo.clone();
    for (a, b) in todo.iter() {
        let mut at = a;
        while at < b {
            if fs.now() >= deadline {
                return Ok(left);
            }
            let end = (at + PIECE).min(b);
            fs.read(&RangeSet::from_ranges([(at, end)]))?;
            left.remove(at, end);
            at = end;
        }
    }
    Ok(left)
}

pub fn take_live(fs: &mut dyn LiveFs) -> Result<LiveResult> {
    let mut since = fs.now();
    let mut used = fs.used()?;
    fs.read(&used)?;
    let mut carried = RangeSet::new();
    for round in 1..=ROUNDS {
        fs.freeze()?;
        let frozen = (|| -> Result<(RangeSet, RangeSet, f64)> {
            let start = fs.now();
            let now_used = fs.used()?;
            let mut todo = fs.metadata()?;
            todo.union(&fs.changed_since(since)?);
            todo.union(&carried);
            // blocks newly in use since the live read
            let mut grown = now_used.clone();
            grown.subtract(&used);
            todo.union(&grown);
            let todo = todo.intersection(&now_used);
            let left = read_until(fs, &todo, start + FREEZE_LIMIT)?;
            Ok((now_used, left, start))
        })();
        // thawed whatever happened inside the window
        fs.thaw()?;
        let (now_used, left, start) = frozen?;
        used = now_used;
        if left.is_empty() {
            return Ok(LiveResult { settled: true, rounds: round, used });
        }
        carried = left;
        since = start;
    }
    Ok(LiveResult { settled: false, rounds: ROUNDS, used })
}

#[cfg(test)]
mod tests {
    use super::*;

    // a filesystem on a clock: reading takes time at `speed` bytes a second,
    // and while thawed `write_rate` bytes of files change every second
    struct FakeFs {
        clock: f64,
        speed: f64,
        write_rate: f64,
        frozen: bool,
        used: RangeSet,
        changes: Vec<(f64, u64, u64)>,
        next_write: u64,
        frozen_time: f64,
        thaws: u32,
        freezes: u32,
        size: u64,
    }

    impl FakeFs {
        fn new(speed: f64, write_rate: f64, size: u64) -> Self {
            FakeFs { clock: 0.0, speed, write_rate, frozen: false, used: RangeSet::from_ranges([(0, size)]), changes: vec![], next_write: 0, frozen_time: 0.0, thaws: 0, freezes: 0, size }
        }
        fn advance(&mut self, secs: f64) {
            if !self.frozen && self.write_rate > 0.0 {
                let n = (secs * self.write_rate) as u64;
                let at = self.next_write % self.size;
                self.changes.push((self.clock + secs, at, (at + n).min(self.size)));
                self.next_write += n + (1 << 20);
            }
            if self.frozen {
                self.frozen_time += secs;
            }
            self.clock += secs;
        }
    }

    impl LiveFs for FakeFs {
        fn now(&mut self) -> f64 {
            self.clock
        }
        fn used(&mut self) -> Result<RangeSet> {
            Ok(self.used.clone())
        }
        fn metadata(&mut self) -> Result<RangeSet> {
            Ok(RangeSet::from_ranges([(0, 8 << 20)]))
        }
        fn changed_since(&mut self, t: f64) -> Result<RangeSet> {
            Ok(RangeSet::from_ranges(self.changes.iter().filter(|c| c.0 > t).map(|c| (c.1, c.2))))
        }
        fn read(&mut self, r: &RangeSet) -> Result<()> {
            let secs = r.total() as f64 / self.speed;
            self.advance(secs);
            Ok(())
        }
        fn freeze(&mut self) -> Result<()> {
            assert!(!self.frozen);
            self.frozen = true;
            self.freezes += 1;
            Ok(())
        }
        fn thaw(&mut self) -> Result<()> {
            assert!(self.frozen);
            self.frozen = false;
            self.thaws += 1;
            Ok(())
        }
    }

    #[test]
    fn quiet_machine_settles() {
        // 200 MB/s, a few hundred kB written a second
        let mut fs = FakeFs::new(200e6, 300e3, 2 << 30);
        let r = take_live(&mut fs).unwrap();
        assert!(r.settled);
        assert_eq!(r.rounds, 1);
        assert_eq!(fs.freezes, fs.thaws);
    }

    #[test]
    fn live_image_marks_unsettled() {
        // a busy machine: more is written while reading than a window can re-read
        let mut fs = FakeFs::new(100e6, 400e6, 8 << 30);
        let r = take_live(&mut fs).unwrap();
        assert!(!r.settled, "a busy machine is marked taken live");
        assert_eq!(r.rounds, ROUNDS);
        assert_eq!(fs.freezes, ROUNDS);
        assert_eq!(fs.thaws, ROUNDS);
        // never frozen longer than the window and one piece
        assert!(fs.frozen_time <= ROUNDS as f64 * (FREEZE_LIMIT + PIECE as f64 / 100e6) + 1.0, "{}", fs.frozen_time);
    }

    #[test]
    fn settles_in_a_later_round() {
        // the first window cannot take everything written during the live read, the second can
        let mut fs = FakeFs::new(100e6, 60e6, 2 << 30);
        let r = take_live(&mut fs).unwrap();
        assert!(r.settled && r.rounds > 1, "{r:?}");
    }
}
