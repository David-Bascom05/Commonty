// Checks (device-backups.md, Checks): completeness at commit, the read-back
// plans (full, the chunks a backup added, monthly samples), and marking a
// backup damaged so the next one uploads that content again. Also the
// read path for a backup on a local disk, which must reach the device and
// not the page cache.

use crate::bytes::RangeSet;
use crate::image::VolumeImage;
use crate::snapshot::{CheckKind, CheckRecord, Snapshot};
use crate::store::{BackupStore, ChunkCheck, ChunkId, ChunkRef};
use crate::tree::{Content, Entry, Kind};
use crate::{Error, Result};
use std::collections::BTreeSet;

// what the scan found, which the committed backup must match
#[derive(Default, Clone, Debug)]
pub struct Expect {
    // folder backups: files and their bytes
    pub files: Option<u64>,
    pub bytes: Option<u64>,
    // images: each volume's used map, volumes in record order, a LUKS
    // container's content right after its container
    pub volumes: Vec<RangeSet>,
}

fn refuse<T>(why: impl Into<String>) -> Result<T> {
    Err(Error::Refused(format!("the backup is incomplete: {}", why.into())))
}

fn volume_complete(v: &VolumeImage, want: Option<&RangeSet>) -> Result<()> {
    for (i, s) in v.streams.iter().enumerate() {
        if s.chunks.iter().map(|c| c.len as u64).sum::<u64>() != s.len {
            return refuse(format!("stream {i}'s chunks do not add up to its length"));
        }
        // each stream's extents cover it exactly, in order
        let mut ex: Vec<_> = v.extents.iter().filter(|e| e.stream == i as u32).collect();
        ex.sort_by_key(|e| e.stream_off);
        let mut pos = 0;
        for e in ex {
            if e.stream_off != pos || e.len == 0 {
                return refuse(format!("stream {i} has a gap or overlap in its extents"));
            }
            pos += e.len;
        }
        if pos != s.len {
            return refuse(format!("stream {i} is not covered by its extents"));
        }
    }
    if v.extents.iter().any(|e| e.stream as usize >= v.streams.len()) {
        return refuse("an extent names no stream");
    }
    let mut by_vol: Vec<_> = v.extents.iter().map(|e| (e.vol_off, e.vol_off + e.len)).collect();
    by_vol.sort();
    for w in by_vol.windows(2) {
        if w[0].1 > w[1].0 {
            return refuse("two extents cover the same blocks");
        }
    }
    if by_vol.last().is_some_and(|l| l.1 > v.size) {
        return refuse("an extent lies past the end of the volume");
    }
    if let Some(want) = want {
        let mut covered = v.covered();
        covered.union(&v.dropped_ranges());
        let mut used = want.clone();
        used.union(&v.dropped_ranges());
        if covered != used {
            return refuse("the extent map does not cover exactly the used blocks");
        }
    }
    Ok(())
}

fn tree_complete(store: &dyn BackupStore, refs: &[ChunkRef], image: Option<&VolumeImage>, files: &mut u64, bytes: &mut u64) -> Result<()> {
    crate::tree::walk(store, refs, &mut |_, e: &Entry| {
        match &e.content {
            Content::Chunks(c) => {
                if c.iter().map(|c| c.len as u64).sum::<u64>() != e.data_len() {
                    return refuse("a file's chunks do not add up to its size");
                }
                if let Some(missing) = c.iter().find(|c| !store.has(&c.id)) {
                    return Err(Error::Missing(missing.id));
                }
            }
            Content::Image(locs) => {
                let Some(v) = image else { return refuse("an image location outside an image") };
                for l in locs {
                    if v.streams.get(l.stream as usize).is_none_or(|s| l.offset + l.len > s.len) {
                        return refuse("a file's image location lies outside the streams");
                    }
                }
                if locs.iter().map(|l| l.len).sum::<u64>() != e.data_len() {
                    return refuse("a file's image locations do not add up to its size");
                }
            }
            Content::None if e.kind == Kind::File && e.size > 0 && image.is_none() => return refuse("a file without its data"),
            _ => {}
        }
        if e.kind == Kind::File {
            *files += 1;
            *bytes += e.size;
        }
        Ok(())
    })
}

// at commit: every used extent of every volume covered once by its extent
// map, every tree entry's chunks named and stored, the sums as scanned
pub fn completeness(store: &dyn BackupStore, s: &Snapshot, expect: &Expect) -> Result<()> {
    let mut flat: Vec<&VolumeImage> = Vec::new();
    for v in &s.volumes {
        flat.push(v);
        let mut inner = v.inner.as_deref();
        while let Some(i) = inner {
            flat.push(i);
            inner = i.inner.as_deref();
        }
    }
    if !expect.volumes.is_empty() && expect.volumes.len() != flat.len() {
        return refuse("a volume is missing from the image");
    }
    for (i, v) in flat.iter().enumerate() {
        volume_complete(v, expect.volumes.get(i))?;
        for c in v.all_chunks() {
            if !store.has(&c.id) {
                return Err(Error::Missing(c.id));
            }
        }
        if let Some(idx) = &v.index {
            tree_complete(store, idx, Some(v), &mut 0, &mut 0)?;
        }
    }
    let (mut files, mut bytes) = (0, 0);
    for r in &s.roots {
        let (mut f, mut b) = (0, 0);
        tree_complete(store, &r.tree, None, &mut f, &mut b)?;
        if (f, b) != (r.files, r.bytes) {
            return refuse(format!("{} does not hold what its root says", String::from_utf8_lossy(&r.path)));
        }
        files += f;
        bytes += b;
    }
    if expect.files.is_some_and(|n| n != files) || expect.bytes.is_some_and(|n| n != bytes) {
        return refuse("the files stored are not the files scanned");
    }
    Ok(())
}

// which read-back a committed backup gets
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReadBackPlan {
    Full,
    Added,
}

// in full after the first computer backup and after any the member marks to
// keep; otherwise the chunks it added
pub fn plan_for(s: &Snapshot, first_computer_backup: bool) -> ReadBackPlan {
    if first_computer_backup || s.pinned {
        ReadBackPlan::Full
    } else {
        ReadBackPlan::Added
    }
}

pub fn chunks_to_read(store: &dyn BackupStore, s: &Snapshot, plan: ReadBackPlan, parent: Option<&Snapshot>) -> Result<Vec<ChunkId>> {
    let all = s.read_chunk_list(store)?;
    Ok(match (plan, parent) {
        (ReadBackPlan::Added, Some(p)) => {
            let old = p.read_chunk_list(store)?;
            all.difference(&old).copied().collect()
        }
        _ => all.into_iter().collect(),
    })
}

// a small deterministic generator for samples, seeded from the OS each month
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: &[u8]) -> Self {
        let h = blake3::hash(seed);
        Rng(u64::from_le_bytes(h.as_bytes()[..8].try_into().unwrap()) | 1)
    }
    pub fn from_os() -> Self {
        let mut s = [0u8; 32];
        getrandom::getrandom(&mut s).expect("the system's random source");
        Self::new(&s)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n.max(1)
    }
}

pub struct MonthlyPlan {
    pub chunks: Vec<ChunkId>,
    // (backup index, path, entry) of the files to restore to memory
    pub files: Vec<(usize, Vec<Vec<u8>>, Entry)>,
}

// monthly: a random 1% of every chunk any backup names, and 20 random files
pub fn plan_monthly(store: &dyn BackupStore, backups: &[Snapshot], rng: &mut Rng) -> Result<MonthlyPlan> {
    let mut all = BTreeSet::new();
    let mut files = Vec::new();
    for (i, s) in backups.iter().enumerate() {
        all.extend(s.read_chunk_list(store)?);
        for r in &s.roots {
            crate::tree::walk(store, &r.tree, &mut |p, e| {
                if e.kind == Kind::File && matches!(e.content, Content::Chunks(_)) {
                    files.push((i, p.to_vec(), e.clone()));
                }
                Ok(())
            })?;
        }
    }
    let all: Vec<ChunkId> = all.into_iter().collect();
    let want = all.len().div_ceil(100);
    let mut picked = BTreeSet::new();
    while picked.len() < want {
        picked.insert(all[rng.below(all.len() as u64) as usize]);
    }
    let mut chosen = Vec::new();
    while chosen.len() < 20 && !files.is_empty() {
        let i = rng.below(files.len() as u64) as usize;
        chosen.push(files.swap_remove(i));
    }
    Ok(MonthlyPlan { chunks: picked.into_iter().collect(), files: chosen })
}

#[derive(Debug, Default)]
pub struct ReadBack {
    pub checked: u64,
    pub bad: Vec<ChunkId>,
    // could not be asked for now: neither good nor bad
    pub unknown: Vec<ChunkId>,
}

pub fn read_back(store: &dyn BackupStore, ids: &[ChunkId]) -> Result<ReadBack> {
    let res = store.verify_from_boxes(ids)?;
    if res.len() != ids.len() {
        return Err(Error::Store("read-back returned a different number of results".into()));
    }
    let mut out = ReadBack::default();
    for (id, r) in ids.iter().zip(&res) {
        match r {
            ChunkCheck::Unknown => out.unknown.push(*id),
            ChunkCheck::Good => out.checked += 1,
            ChunkCheck::Bad | ChunkCheck::Missing => {
                out.checked += 1;
                out.bad.push(*id);
            }
        }
    }
    Ok(out)
}

// files restored to memory: every chunk checked against its keyed hash
pub fn restore_files_to_memory(store: &dyn BackupStore, files: &[(usize, Vec<Vec<u8>>, Entry)]) -> Vec<Vec<Vec<u8>>> {
    let mut failed = Vec::new();
    for (_, p, e) in files {
        let mut out = Vec::new();
        if crate::tree::read_file(store, e, &mut out).is_err() || out.len() as u64 != e.size {
            failed.push(p.clone());
        }
    }
    failed
}

// Records the check, beside the backup's record and not in it. A backup with
// chunks no repair could make whole is damaged, and those chunks are forgotten
// so the next backup uploads their content again. A check that could not ask
// for some, and found none bad, is no check: nothing is recorded, and false
pub fn record_check(store: &mut dyn BackupStore, s: &mut Snapshot, kind: CheckKind, rb: &ReadBack, now: u64) -> Result<bool> {
    if rb.bad.is_empty() && !rb.unknown.is_empty() {
        return Ok(false);
    }
    store.put_check(&s.device, &s.time, &CheckRecord { kind, when: now, ok: rb.bad.is_empty(), bad: rb.bad.clone() })?;
    for id in &rb.bad {
        store.forget(id)?;
    }
    *s = crate::snapshot::load(&*store, &s.device, &s.time)?;
    Ok(true)
}

// a backup kept on a local disk (the USB stick, another disk), read for its
// check from the device itself
pub trait LocalDisk {
    fn sync(&mut self) -> std::io::Result<()>;
    fn drop_caches(&mut self) -> std::io::Result<()>;
    // a read that bypasses the page cache (O_DIRECT)
    fn read_direct(&mut self, off: u64, buf: &mut [u8]) -> std::io::Result<()>;
}

// synced, caches dropped, then every chunk read from the device and compared
// with its keyed name; returns the chunks that did not match
pub fn check_local(disk: &mut dyn LocalDisk, chunks: &[(ChunkRef, u64)], name: &dyn Fn(&[u8]) -> ChunkId) -> Result<Vec<ChunkId>> {
    disk.sync()?;
    disk.drop_caches()?;
    let mut bad = Vec::new();
    for (c, off) in chunks {
        let mut buf = vec![0u8; c.len as usize];
        if disk.read_direct(*off, &mut buf).is_err() || name(&buf) != c.id {
            bad.push(c.id);
        }
    }
    Ok(bad)
}

#[cfg(target_os = "linux")]
pub mod direct {
    use std::io;
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;

    const ALIGN: usize = 4096;

    // a file or device read with O_DIRECT through aligned buffers
    pub struct DirectFile {
        cached: std::fs::File,
        direct: std::fs::File,
    }

    impl DirectFile {
        pub fn open(path: &std::path::Path) -> io::Result<Self> {
            let cached = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
            let direct = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECT).open(path)?;
            Ok(DirectFile { cached, direct })
        }
    }

    struct Aligned {
        ptr: *mut u8,
        layout: std::alloc::Layout,
    }

    impl Aligned {
        fn new(len: usize) -> Self {
            let layout = std::alloc::Layout::from_size_align(len.max(ALIGN), ALIGN).unwrap();
            let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
            assert!(!ptr.is_null(), "out of memory");
            Aligned { ptr, layout }
        }
        fn slice(&mut self) -> &mut [u8] {
            unsafe { std::slice::from_raw_parts_mut(self.ptr, self.layout.size()) }
        }
    }

    impl Drop for Aligned {
        fn drop(&mut self) {
            unsafe { std::alloc::dealloc(self.ptr, self.layout) }
        }
    }

    impl super::LocalDisk for DirectFile {
        fn sync(&mut self) -> io::Result<()> {
            self.cached.sync_all()
        }
        fn drop_caches(&mut self) -> io::Result<()> {
            // this file's pages, and all clean pages when we are root (the USB)
            unsafe { libc::posix_fadvise(self.cached.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED) };
            let _ = std::fs::write("/proc/sys/vm/drop_caches", "1");
            Ok(())
        }
        fn read_direct(&mut self, off: u64, buf: &mut [u8]) -> io::Result<()> {
            let start = off / ALIGN as u64 * ALIGN as u64;
            let end = (off + buf.len() as u64).div_ceil(ALIGN as u64) * ALIGN as u64;
            let mut a = Aligned::new((end - start) as usize);
            let s = a.slice();
            let mut done = 0;
            while done < s.len() {
                let n = unsafe { libc::pread(self.direct.as_raw_fd(), s[done..].as_mut_ptr() as *mut libc::c_void, s.len() - done, (start + done as u64) as libc::off_t) };
                if n < 0 {
                    return Err(io::Error::last_os_error());
                }
                if n == 0 {
                    break;
                }
                done += n as usize;
            }
            let from = (off - start) as usize;
            if done < from + buf.len() {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "short read"));
            }
            buf.copy_from_slice(&s[from..from + buf.len()]);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::write_streams;
    use crate::snapshot::{commit, BackupKind};
    use crate::store::MemStore;
    use crate::tree::TreeWriter;

    fn folder_backup(store: &mut MemStore, time: &str, files: &[(&str, &[u8])]) -> Snapshot {
        let mut s = Snapshot::new("pc", time, BackupKind::Folders);
        let root = {
            let mut tw = TreeWriter::new(store, time);
            let mut es = Vec::new();
            for (n, d) in files {
                let mut e = Entry::new(n.as_bytes(), Kind::File);
                e.size = d.len() as u64;
                es.push(tw.file(e, &mut &d[..]).unwrap());
            }
            tw.root(es).unwrap()
        };
        let bytes = files.iter().map(|f| f.1.len() as u64).sum();
        s.roots.push(crate::snapshot::FolderRoot { path: b"/home".to_vec(), tree: root, files: files.len() as u64, bytes });
        let expect = Expect { files: Some(files.len() as u64), bytes: Some(bytes), volumes: vec![] };
        commit(store, time, &mut s, &expect, 1).unwrap();
        s
    }

    #[test]
    fn commit_needs_the_scan_to_match() {
        let mut store = MemStore::new([1; 32]);
        let s = folder_backup(&mut store, "t1", &[("a", b"hello"), ("b", b"world!")]);
        assert!(store.pins.is_empty(), "pins dropped once the record names the chunks");
        let mut again = s.clone();
        again.time = "t2".into();
        let wrong = Expect { files: Some(3), ..Default::default() };
        assert!(commit(&mut store, "t2", &mut again, &wrong, 2).is_err());
        assert_eq!(store.list_records("pc").unwrap(), vec!["t1".to_string()]);
        // a chunk missing: not committed
        let first = match &crate::tree::read_tree(&store, &s.roots[0].tree).unwrap()[0].content {
            Content::Chunks(c) => c[0].id,
            _ => unreachable!(),
        };
        store.chunks.remove(&first);
        let mut third = s.clone();
        third.time = "t3".into();
        assert!(commit(&mut store, "t3", &mut third, &Expect::default(), 3).is_err());
    }

    #[test]
    fn commit_needs_every_used_extent_once() {
        let mut store = MemStore::new([2; 32]);
        let dev: Vec<u8> = (0..1 << 20).map(|i| (i % 251) as u8).collect();
        let used = RangeSet::from_ranges([(0, 4096), (65536, 200_000)]);
        let st = write_streams(&mut store, "x", &dev, &crate::usedmap::UsedMap::plain(crate::usedmap::FsKind::Unknown, dev.len() as u64, used.clone()), &[], &[]).unwrap();
        let mut v = VolumeImage::empty(crate::usedmap::FsKind::Unknown, dev.len() as u64);
        v.streams = st.streams;
        v.extents = st.extents;
        let mut s = Snapshot::new("pc", "t1", BackupKind::Computer);
        s.volumes.push(v.clone());
        let ok = Expect { volumes: vec![used.clone()], ..Default::default() };
        completeness(&store, &s, &ok).unwrap();
        let mut more = used.clone();
        more.insert(500_000, 504_096);
        assert!(completeness(&store, &s, &Expect { volumes: vec![more], ..Default::default() }).is_err());
        // an overlap
        let mut bad = s.clone();
        let mut e = bad.volumes[0].extents[0];
        e.vol_off += 1;
        bad.volumes[0].extents.push(e);
        assert!(completeness(&store, &bad, &ok).is_err());
    }

    // A box that does not answer says nothing of a backup: it is not damaged,
    // and not checked either
    #[test]
    fn a_box_that_is_away_damages_no_backup() {
        let mut store = MemStore::new([3; 32]);
        let mut s = folder_backup(&mut store, "t1", &[("a", &[1u8; 3000]), ("b", b"x")]);
        let ids = chunks_to_read(&store, &s, ReadBackPlan::Full, None).unwrap();
        store.away.insert(ids[0]);
        let rb = read_back(&store, &ids).unwrap();
        assert_eq!((rb.bad.len(), rb.unknown.len()), (0, 1));
        assert!(!record_check(&mut store, &mut s, CheckKind::Full, &rb, 2).unwrap());
        let now = crate::snapshot::load(&store, "pc", "t1").unwrap();
        assert!(!now.is_damaged() && !now.fully_checked());
        store.away.clear();
        let rb = read_back(&store, &ids).unwrap();
        assert!(record_check(&mut store, &mut s, CheckKind::Full, &rb, 3).unwrap() && s.fully_checked());
    }

    // A check is written beside the record: what another device wrote of the
    // backup meanwhile, a pin or a check of its own, stays
    #[test]
    fn a_check_takes_nothing_from_what_was_written_meanwhile() {
        let mut store = MemStore::new([3; 32]);
        let mut mine = folder_backup(&mut store, "t1", &[("a", &[1u8; 3000])]);
        let mut theirs = mine.clone();
        theirs.pinned = true;
        store.put_record("pc", "t1", &theirs.encode()).unwrap();
        let ids = chunks_to_read(&store, &mine, ReadBackPlan::Full, None).unwrap();
        let rb = read_back(&store, &ids).unwrap();
        record_check(&mut store, &mut theirs, CheckKind::Monthly, &rb, 2).unwrap();
        record_check(&mut store, &mut mine, CheckKind::Full, &rb, 3).unwrap();
        let now = crate::snapshot::load(&store, "pc", "t1").unwrap();
        assert!(now.pinned && now.fully_checked());
        assert_eq!(now.checks.iter().map(|c| c.when).collect::<Vec<_>>(), [1, 2, 3]);
    }

    #[test]
    fn readback_plans_and_damage() {
        let mut store = MemStore::new([3; 32]);
        let a = folder_backup(&mut store, "t1", &[("a", &[1u8; 300_000]), ("b", b"x")]);
        let mut b = folder_backup(&mut store, "t2", &[("a", &[1u8; 300_000]), ("c", &[2u8; 1000])]);
        assert_eq!(plan_for(&b, false), ReadBackPlan::Added);
        assert_eq!(plan_for(&a, true), ReadBackPlan::Full);
        let added = chunks_to_read(&store, &b, ReadBackPlan::Added, Some(&a)).unwrap();
        let full = chunks_to_read(&store, &b, ReadBackPlan::Full, None).unwrap();
        assert!(added.len() < full.len());
        // the big file is shared, so not in what b added
        let big = match &crate::tree::read_tree(&store, &a.roots[0].tree).unwrap()[0].content {
            Content::Chunks(c) => c[0].id,
            _ => unreachable!(),
        };
        assert!(!added.contains(&big) && full.contains(&big));
        // every copy of a chunk bad: damaged, and forgotten so it is uploaded again
        let target = added[0];
        store.alter(&target, 0);
        store.alter(&target, 1);
        let rb = read_back(&store, &added).unwrap();
        assert_eq!(rb.bad, vec![target]);
        record_check(&mut store, &mut b, CheckKind::Added, &rb, 9).unwrap();
        assert!(b.is_damaged() && !b.fully_checked());
        assert!(!store.has(&target));
        let stored = crate::snapshot::load(&store, "pc", "t2").unwrap();
        assert_eq!(stored.damaged, vec![target]);
        let mut rng = Rng::new(b"month");
        let m = plan_monthly(&store, std::slice::from_ref(&a), &mut rng).unwrap();
        assert_eq!(m.chunks.len(), a.read_chunk_list(&store).unwrap().len().div_ceil(100));
        assert_eq!(m.files.len(), 2);
        assert!(restore_files_to_memory(&store, &m.files).is_empty());
    }

    // a disk whose page cache still holds the right bytes while the device
    // itself returns other ones
    struct CachedDisk {
        device: Vec<u8>,
        cache: Option<Vec<u8>>,
        log: Vec<&'static str>,
    }

    impl LocalDisk for CachedDisk {
        fn sync(&mut self) -> std::io::Result<()> {
            self.log.push("sync");
            Ok(())
        }
        fn drop_caches(&mut self) -> std::io::Result<()> {
            self.log.push("drop");
            Ok(())
        }
        fn read_direct(&mut self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
            self.log.push("read");
            buf.copy_from_slice(&self.device[off as usize..off as usize + buf.len()]);
            Ok(())
        }
    }

    #[test]
    fn check_reads_device_not_cache() {
        let store = MemStore::new([4; 32]);
        let good = vec![5u8; 8192];
        let c = ChunkRef { id: store.name(&good), len: 8192 };
        let mut device = good.clone();
        device[100] ^= 1;
        let mut disk = CachedDisk { device, cache: Some(good.clone()), log: vec![] };
        let bad = check_local(&mut disk, &[(c, 0)], &|d| store.name(d)).unwrap();
        assert_eq!(bad, vec![c.id], "the damaged device is seen through the good cache");
        assert_eq!(disk.log, vec!["sync", "drop", "read"]);
        assert!(disk.cache.is_some());
        disk.device = good;
        assert!(check_local(&mut disk, &[(c, 0)], &|d| store.name(d)).unwrap().is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn direct_reads_reach_the_file() {
        let dir = tempfile::tempdir_in(std::env::var_os("CARGO_TARGET_TMPDIR").unwrap_or_else(|| std::env::temp_dir().into_os_string())).unwrap();
        let p = dir.path().join("disk");
        let data: Vec<u8> = (0..20000u32).map(|i| i as u8).collect();
        std::fs::write(&p, &data).unwrap();
        let mut f = match direct::DirectFile::open(&p) {
            Ok(f) => f,
            Err(e) => return eprintln!("skipped: O_DIRECT not offered here ({e})"),
        };
        let mut buf = vec![0u8; 5000];
        match f.read_direct(1234, &mut buf) {
            Ok(()) => assert_eq!(buf, data[1234..6234]),
            Err(e) => eprintln!("skipped: O_DIRECT reads refused here ({e})"),
        }
    }
}
