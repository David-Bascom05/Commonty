// The staging file of the live rounds (device-backups.md, Taking an image,
// Linux). A running filesystem is read once; the blocks the frozen rounds read
// again are kept here, and the image is made from the live device with these
// patched over it, so the disk is read once and not twice.
//
//   sealed   every record is sealed by the caller's `Seal` before it reaches
//            the file (the client's own key), so the file never holds a
//            block in the clear; it also lives in the app's own folder, on
//            the disk the app's key protects
//   bounded  a round that would pass the bound is refused with the size it
//            needs, before it is written; the backup then says "taken live"
//            and is not left half done
//   cleaned  the file is removed when it is done with, and any left by a
//            crash is removed at the next start, before a new one is made

use commonty_backup::bytes::{RangeSet, ReadAt};
use commonty_backup::{Error, Result};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

// the client's sealing of a record; `open` fails for anything not sealed by `seal`
pub trait Seal {
    fn seal(&self, plain: &[u8]) -> Vec<u8>;
    fn open(&self, sealed: &[u8]) -> Option<Vec<u8>>;
}

const SUFFIX: &str = ".stage";

pub struct Staging<'a> {
    path: PathBuf,
    file: std::fs::File,
    seal: &'a dyn Seal,
    limit: u64,
    held: u64,
    // where each staged range of the volume lies in the file: volume offset -> (file offset, sealed length, plain length)
    at: BTreeMap<u64, (u64, u64, u64)>,
}

impl<'a> Staging<'a> {
    // removes what a crash left in `dir`, then makes a new file there
    pub fn open(dir: &Path, name: &str, limit: u64, seal: &'a dyn Seal) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        for e in std::fs::read_dir(dir)? {
            let e = e?;
            if e.file_name().to_str().is_some_and(|n| n.ends_with(SUFFIX)) {
                std::fs::remove_file(e.path())?;
            }
        }
        let path = dir.join(format!("{name}{SUFFIX}"));
        let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path)?;
        Ok(Staging { path, file, seal, limit, held: 0, at: BTreeMap::new() })
    }

    pub fn held(&self) -> u64 {
        self.held
    }

    // keeps `plain`, which lies at `off` on the volume, replacing what was staged there
    pub fn put(&mut self, off: u64, plain: &[u8]) -> Result<()> {
        if self.held + plain.len() as u64 > self.limit {
            return Err(Error::Refused(format!(
                "the blocks read again need {} of room; the room kept for them is {}",
                commonty_backup::permit::shown_size(self.held + plain.len() as u64),
                commonty_backup::permit::shown_size(self.limit)
            )));
        }
        let sealed = self.seal.seal(plain);
        let end = self.file.seek(SeekFrom::End(0))?;
        self.file.write_all(&sealed)?;
        self.file.flush()?;
        // a later put over the same start supersedes it
        if let Some((_, _, old)) = self.at.insert(off, (end, sealed.len() as u64, plain.len() as u64)) {
            self.held -= old;
        }
        self.held += plain.len() as u64;
        Ok(())
    }

    fn get(&self, off: u64, file_at: u64, sealed_len: u64) -> Result<Vec<u8>> {
        let mut f = &self.file;
        f.seek(SeekFrom::Start(file_at))?;
        let mut b = vec![0u8; sealed_len as usize];
        f.read_exact(&mut b)?;
        self.seal.open(&b).ok_or_else(|| Error::Corrupt(format!("the staged blocks at {off} did not open")))
    }

    // what the staged blocks cover
    pub fn covered(&self) -> RangeSet {
        RangeSet::from_ranges(self.at.iter().map(|(o, (_, _, n))| (*o, o + n)))
    }

    // the live device with the staged blocks over it
    pub fn patched<'b>(&'b self, live: &'b dyn ReadAt) -> Patched<'b, 'a> {
        Patched { live, staging: self }
    }
}

impl Drop for Staging<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub struct Patched<'b, 'a> {
    live: &'b dyn ReadAt,
    staging: &'b Staging<'a>,
}

impl ReadAt for Patched<'_, '_> {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
        self.live.read_at(off, buf)?;
        let end = off + buf.len() as u64;
        for (o, (fo, sl, pl)) in self.staging.at.range(..end) {
            if o + pl <= off {
                continue;
            }
            let plain = self.staging.get(*o, *fo, *sl).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
            let (a, b) = ((*o).max(off), (o + pl).min(end));
            buf[(a - off) as usize..(b - off) as usize].copy_from_slice(&plain[(a - o) as usize..(b - o) as usize]);
        }
        Ok(())
    }
    fn size(&self) -> u64 {
        self.live.size()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // a stand-in for the client's sealing: not secret, only to show the file is not the plain bytes
    struct Xor(u8);
    impl Seal for Xor {
        fn seal(&self, p: &[u8]) -> Vec<u8> {
            p.iter().map(|b| b ^ self.0).chain([0x5a]).collect()
        }
        fn open(&self, s: &[u8]) -> Option<Vec<u8>> {
            let (last, body) = s.split_last()?;
            (*last == 0x5a).then(|| body.iter().map(|b| b ^ self.0).collect())
        }
    }

    fn tmp() -> tempfile::TempDir {
        let base = option_env!("CARGO_TARGET_TMPDIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        std::fs::create_dir_all(&base).unwrap();
        tempfile::tempdir_in(base).unwrap()
    }

    #[test]
    fn staged_blocks_are_patched_over_the_live_device_and_never_in_the_clear() {
        let d = tmp();
        let seal = Xor(0x33);
        let mut s = Staging::open(d.path(), "vol", 1 << 20, &seal).unwrap();
        let live = vec![1u8; 100];
        s.put(10, &[9; 5]).unwrap();
        s.put(50, &[7; 20]).unwrap();
        let p = s.patched(&live);
        let got = p.read_vec(0, 100).unwrap();
        assert_eq!(&got[..10], &[1; 10]);
        assert_eq!(&got[10..15], &[9; 5]);
        assert_eq!(&got[15..50], &[1; 35]);
        assert_eq!(&got[50..70], &[7; 20]);
        // a read that starts inside a staged range and ends past it
        assert_eq!(p.read_vec(12, 6).unwrap(), [9, 9, 9, 1, 1, 1]);
        assert_eq!(s.covered(), RangeSet::from_ranges([(10, 15), (50, 70)]));
        // the file holds no block in the clear
        let raw = std::fs::read(d.path().join("vol.stage")).unwrap();
        assert!(!raw.windows(5).any(|w| w == [9; 5]) && !raw.windows(20).any(|w| w == [7; 20]));
    }

    #[test]
    fn a_later_put_replaces_an_earlier_one_and_counts_once() {
        let d = tmp();
        let seal = Xor(1);
        let mut s = Staging::open(d.path(), "vol", 1 << 20, &seal).unwrap();
        s.put(0, &[1; 10]).unwrap();
        s.put(0, &[2; 10]).unwrap();
        assert_eq!(s.held(), 10);
        assert_eq!(s.patched(&vec![0u8; 20]).read_vec(0, 10).unwrap(), [2; 10]);
    }

    #[test]
    fn passing_the_bound_is_refused_with_the_room_needed_before_anything_is_written() {
        let d = tmp();
        let seal = Xor(1);
        let mut s = Staging::open(d.path(), "vol", 100, &seal).unwrap();
        s.put(0, &[1; 60]).unwrap();
        let before = std::fs::metadata(d.path().join("vol.stage")).unwrap().len();
        let e = s.put(100, &[2; 50]).unwrap_err().to_string();
        assert!(e.contains("need") && e.contains("room kept"), "{e}");
        assert_eq!(std::fs::metadata(d.path().join("vol.stage")).unwrap().len(), before);
        assert_eq!(s.held(), 60);
        // what was kept still reads
        assert_eq!(s.patched(&vec![0u8; 200]).read_vec(0, 60).unwrap(), [1; 60]);
    }

    #[test]
    fn the_file_goes_when_it_is_done_and_a_crashs_leftover_goes_at_the_next_start() {
        let d = tmp();
        let seal = Xor(1);
        {
            let mut s = Staging::open(d.path(), "vol", 100, &seal).unwrap();
            s.put(0, &[1; 8]).unwrap();
            assert!(d.path().join("vol.stage").exists());
        }
        assert!(!d.path().join("vol.stage").exists());
        // a crash leaves files behind (nothing runs Drop)
        std::fs::write(d.path().join("old.stage"), b"sealed bytes").unwrap();
        std::fs::write(d.path().join("keep.txt"), b"not ours").unwrap();
        let _s = Staging::open(d.path(), "vol", 100, &seal).unwrap();
        assert!(!d.path().join("old.stage").exists());
        assert!(d.path().join("keep.txt").exists());
    }

    #[test]
    fn a_staged_record_that_was_changed_on_disk_does_not_open() {
        let d = tmp();
        let seal = Xor(1);
        let mut s = Staging::open(d.path(), "vol", 100, &seal).unwrap();
        s.put(0, &[5; 8]).unwrap();
        let mut f = std::fs::OpenOptions::new().write(true).open(d.path().join("vol.stage")).unwrap();
        f.seek(SeekFrom::Start(8)).unwrap();
        f.write_all(&[0]).unwrap();
        assert!(s.patched(&vec![0u8; 8]).read_vec(0, 8).is_err());
    }
}
