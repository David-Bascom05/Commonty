//! A disk put together from snapshots of its volumes, for `computer::save`: on
//! Windows there are such snapshots, but only of NTFS and ReFS volumes, never of
//! a whole disk (docs/design/device-backups.md, Taking an image, Windows).
//!
//! What a volume's snapshot does not say is in use reads as zeros, so that
//! nobody's deleted files are copied and nothing reads as something it was not.
//! All that is in no snapshot (the partition table, the boot partition, what lies
//! between partitions) is read twice before, and has to be the same both times
//! and ever after: it is small and hardly ever written.
use crate::bytes::{RangeSet, ReadAt};
use crate::{Error, Result};

const BLOCK: u64 = 1 << 20;
const TRIES: u32 = 5;

/// A volume's snapshot, and where on the disk the volume lies
pub struct Piece {
    pub start: u64,
    pub dev: Box<dyn ReadAt>,
    /// of the volume, what is in no use, or is not to be kept
    pub free: RangeSet,
}

pub struct Pieced {
    disk: Box<dyn ReadAt>,
    pieces: Vec<Piece>,
    // of each block of the disk, what of it is in no snapshot
    rest: Vec<[u8; 32]>,
}

impl Pieced {
    pub fn new(disk: Box<dyn ReadAt>, mut pieces: Vec<Piece>) -> Result<Self> {
        pieces.sort_by_key(|p| p.start);
        let mut at = 0;
        for p in &pieces {
            if p.start < at {
                return Err(Error::Refused("two volumes lie on one another".into()));
            }
            at = p.start.checked_add(p.dev.size()).filter(|e| *e <= disk.size()).ok_or_else(|| Error::Refused("a volume is longer than its disk".into()))?;
        }
        let mut out = Pieced { disk, pieces, rest: vec![] };
        for _ in 0..TRIES {
            let one = out.look()?;
            // twice: what is written while it is read is not the same both times
            if one == out.look()? {
                out.rest = one;
                return Ok(out);
            }
        }
        Err(Error::Refused("the boot partition or the partition table is written to all the while. Nothing was saved; it is tried again at the next time".into()))
    }

    fn look(&self) -> Result<Vec<[u8; 32]>> {
        let size = self.disk.size();
        (0..size.div_ceil(BLOCK)).map(|n| Ok(self.block(n)?.1)).collect()
    }

    // block n of the disk with zeros where a snapshot is, and its name. One that
    // is all in a snapshot is not read
    fn block(&self, n: u64) -> Result<(Vec<u8>, [u8; 32])> {
        let (a, b) = (n * BLOCK, ((n + 1) * BLOCK).min(self.disk.size()));
        let mut rest = RangeSet::from_ranges([(a, b)]);
        for p in &self.pieces {
            rest.remove(p.start, p.start + p.dev.size());
        }
        if rest.is_empty() {
            return Ok((vec![], [0; 32]));
        }
        let mut data = vec![0; (b - a) as usize];
        for (x, y) in rest.iter() {
            self.disk.read_at(x, &mut data[(x - a) as usize..(y - a) as usize])?;
        }
        let name = *blake3::hash(&data).as_bytes();
        Ok((data, name))
    }
}

impl ReadAt for Pieced {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
        let end = off.checked_add(buf.len() as u64).filter(|e| *e <= self.size()).ok_or(std::io::ErrorKind::UnexpectedEof)?;
        buf.fill(0);
        let mut rest = RangeSet::from_ranges([(off, end)]);
        for p in &self.pieces {
            let (a, b) = (p.start.max(off), (p.start + p.dev.size()).min(end));
            if a >= b {
                continue;
            }
            rest.remove(a, b);
            let mut used = RangeSet::from_ranges([(a - p.start, b - p.start)]);
            used.subtract(&p.free.intersect(a - p.start, b - p.start));
            for (x, y) in used.iter() {
                let at = |v: u64| (v + p.start - off) as usize;
                p.dev.read_at(x, &mut buf[at(x)..at(y)])?;
            }
        }
        let blocks: std::collections::BTreeSet<u64> = rest.iter().flat_map(|(a, b)| a / BLOCK..=(b - 1) / BLOCK).collect();
        for n in blocks {
            let (data, name) = self.block(n).map_err(|e| std::io::Error::other(e.to_string()))?;
            if name != self.rest[n as usize] {
                return Err(std::io::Error::other("the boot partition or the partition table changed while the disk was read. Nothing was saved; it is tried again at the next time"));
            }
            for (a, b) in rest.intersect(n * BLOCK, (n + 1) * BLOCK).iter() {
                buf[(a - off) as usize..(b - off) as usize].copy_from_slice(&data[(a - n * BLOCK) as usize..(b - n * BLOCK) as usize]);
            }
        }
        Ok(())
    }
    fn size(&self) -> u64 {
        self.disk.size()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    const MIB: usize = 1 << 20;

    // a disk's bytes, which something writes to as it is read, for so many reads
    // and at that place
    type Written = Rc<RefCell<(Vec<u8>, u32, usize)>>;
    struct Busy(Written);
    impl ReadAt for Busy {
        fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
            let mut d = self.0.borrow_mut();
            d.0.read_at(off, buf)?;
            if d.1 > 0 {
                d.1 -= 1;
                let at = d.2;
                d.0[at] = d.0[at].wrapping_add(1);
            }
            Ok(())
        }
        fn size(&self) -> u64 {
            self.0.borrow().0.len() as u64
        }
    }

    // 8 MiB with a volume at 2.5 to 6 MiB whose snapshot is another than what
    // is on the disk now
    fn made_up(writes: u32, at: usize) -> (Written, Result<Pieced>) {
        let d = Rc::new(RefCell::new(((0..8 * MIB).map(|i| (i / 777) as u8 | 1).collect(), writes, at)));
        let piece = Piece { start: 5 * MIB as u64 / 2, dev: Box::new(vec![9u8; 7 * MIB / 2]), free: RangeSet::from_ranges([(MIB as u64, 2 * MIB as u64)]) };
        let p = Pieced::new(Box::new(Busy(d.clone())), vec![piece]);
        (d, p)
    }

    #[test]
    fn volumes_come_from_their_snapshots_and_the_rest_from_the_disk() {
        let (d, p) = made_up(0, 0);
        let p = p.unwrap();
        let mut want = d.borrow().0.clone();
        want[5 * MIB / 2..6 * MIB].fill(9);
        want[7 * MIB / 2..9 * MIB / 2].fill(0);
        assert!(p.read_vec(0, 8 * MIB).unwrap() == want);
        for (a, n) in [(5 * MIB / 2 - 3, 7), (6 * MIB - 1, 2), (7 * MIB / 2 - 1, MIB + 2), (8 * MIB - 1, 1), (0, 1)] {
            assert_eq!(p.read_vec(a as u64, n).unwrap(), want[a..a + n]);
        }
        // the volume is written on, which its snapshot does not see
        d.borrow_mut().0[3 * MIB] ^= 1;
        assert!(p.read_vec(0, 8 * MIB).unwrap() == want);
        assert!(p.read_vec(8 * MIB as u64, 1).is_err());
    }

    #[test]
    fn what_is_in_no_snapshot_has_to_hold_still() {
        // written to for a while, and then not
        assert!(made_up(12, 7).1.is_ok());
        let e = made_up(1000, 7).1.err().unwrap().to_string();
        assert!(e.contains("all the while"), "{e}");
        // what is in one does not matter
        assert!(made_up(1000, 4 * MIB).1.is_ok());
        // and written later: known at the next read of that block, and no other
        let (d, p) = made_up(0, 0);
        let p = p.unwrap();
        d.borrow_mut().0[7 * MIB + 5] ^= 1;
        assert!(p.read_vec(0, 7 * MIB).is_ok());
        assert!(p.read_vec(7 * MIB as u64 + 100, 1).unwrap_err().to_string().contains("changed"));
    }

    #[test]
    fn volumes_that_do_not_fit_are_refused() {
        let piece = |start: u64, n: usize| Piece { start, dev: Box::new(vec![0u8; n]), free: RangeSet::new() };
        let disk = || Box::new(vec![1u8; MIB]);
        assert!(Pieced::new(disk(), vec![piece(0, 4096), piece(4095, 512)]).is_err());
        assert!(Pieced::new(disk(), vec![piece(4096, MIB)]).is_err());
        assert!(Pieced::new(disk(), vec![piece(u64::MAX, 512)]).is_err());
        assert!(Pieced::new(disk(), vec![piece(4096, 512), piece(0, 4096)]).is_ok());
    }
}
