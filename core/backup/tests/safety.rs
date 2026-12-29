//! What a computer's backup must never do: miss blocks and say nothing, come
//! back with other bytes, or let a disk go that it does not hold. From the
//! second reading of the engine; each failed on it.
// a disk here is a `Vec`, which can be read as one; a slice cannot
#![allow(clippy::ptr_arg)]
use commonty_backup::check::Expect;
use commonty_backup::image::{read_back, restore_volume, write_streams, VolumeImage};
use commonty_backup::parttable::read_table;
use commonty_backup::permit::{check_storage, confirm_skip, shown_size, BootSession, Held, InstallGate, Target};
use commonty_backup::restore::{plan, run, Step, TargetDisk};
use commonty_backup::bytes::{ReadAt, WriteAt};
use commonty_backup::snapshot::{commit, BackupKind, CheckRecord, Disk, Snapshot};
use commonty_backup::store::{BackupStore, ChunkCheck, ChunkId, ChunkRef, MemStore};
use commonty_backup::Result as Done;
use commonty_backup::usedmap::{nonzero, used_map, FsKind, NoOpener};

const MIB: u64 = 1 << 20;

// an MBR disk with one Linux partition from 1 MiB to `end`
fn disk(size: u64, end: u64, fill: u8) -> Vec<u8> {
    let mut d = vec![0u8; size as usize];
    d[440..444].copy_from_slice(&[fill; 4]);
    d[450] = 0x83;
    d[454..458].copy_from_slice(&2048u32.to_le_bytes());
    d[458..462].copy_from_slice(&(((end - MIB) / 512) as u32).to_le_bytes());
    d[510..512].copy_from_slice(&[0x55, 0xaa]);
    d[2 * MIB as usize..2 * MIB as usize + 8192].fill(fill);
    d
}

fn volume(store: &mut MemStore, d: &[u8], index: u32, fs: FsKind) -> VolumeImage {
    let t = read_table(&d.to_vec(), 512).unwrap();
    let p = &t.parts[0];
    let part = d[p.start as usize..(p.start + p.len) as usize].to_vec();
    let map = nonzero(&part, 4096).unwrap();
    let s = write_streams(store, "s", &part, &map, &[], &[]).unwrap();
    let mut v = VolumeImage::empty(fs, p.len);
    (v.disk, v.partition, v.start, v.used) = (index, Some(p.index), p.start, map.used.total());
    (v.streams, v.extents, v.dropped) = (s.streams, s.extents, s.dropped);
    v
}

fn listed(serial: &str, d: &Vec<u8>) -> Disk {
    Disk { serial: serial.into(), model: "M".into(), size: d.len() as u64, table: read_table(d, 512).unwrap() }
}

fn held<'a>(serial: &str, d: &Vec<u8>) -> Held<'a> {
    Held::holding(d.clone(), serial, "M", 512)
}

fn permitted(boot: &BootSession, store: &MemStore, serial: &str, d: &Vec<u8>) -> bool {
    check_storage(boot, store, "pc", "t", &[&held(serial, d)], &mut NoOpener).is_ok()
}

#[test]
fn a_volume_kept_as_non_zero_blocks_comes_back_the_same_on_a_used_disk() {
    let mut store = MemStore::new([1; 32]);
    let d = disk(8 * MIB, 8 * MIB, 7);
    let v = volume(&mut store, &d, 0, FsKind::Zfs);
    let part = &d[MIB as usize..];
    let mut target = vec![0xffu8; part.len()];
    restore_volume(&store, &v, &mut target).unwrap();
    let bad = read_back(&store, &v, &target).unwrap().len();
    let wrong = target.iter().zip(part).filter(|(a, b)| a != b).count();
    assert_eq!(wrong, 0, "wrong bytes, while the read-back finds {bad} bad chunks");
    // and the read-back looks at the zeros too
    target[5 * MIB as usize] = 1;
    assert!(read_back(&store, &v, &target).is_err());
}

#[test]
fn a_disk_listed_and_not_backed_up_gets_no_permit() {
    let mut store = MemStore::new([1; 32]);
    let (a, b) = (disk(8 * MIB, 8 * MIB, 7), disk(8 * MIB, 8 * MIB, 9));
    let mut s = Snapshot::new("pc", "t", BackupKind::Computer);
    s.source.disks = vec![listed("A", &a), listed("B", &b)];
    let v = volume(&mut store, &a, 0, FsKind::Ext(4));
    let want = v.covered();
    s.volumes.push(v);
    commit(&mut store, "s", &mut s, &Expect { volumes: vec![want], ..Default::default() }, 1).unwrap();
    let boot = BootSession::new();
    assert!(permitted(&boot, &store, "A", &a));
    assert!(!permitted(&boot, &store, "B", &b), "a permit for a disk with no volume in the backup");
}

#[test]
fn a_disk_written_to_since_its_backup_gets_no_permit() {
    let mut store = MemStore::new([1; 32]);
    let mut a = disk(8 * MIB, 8 * MIB, 7);
    let mut s = Snapshot::new("pc", "t", BackupKind::Computer);
    s.source.disks = vec![listed("A", &a)];
    let v = volume(&mut store, &a, 0, FsKind::Ext(4));
    s.volumes.push(v);
    commit(&mut store, "s", &mut s, &Expect::default(), 1).unwrap();
    assert!(permitted(&BootSession::new(), &store, "A", &a));
    a[4 * MIB as usize..5 * MIB as usize].fill(3);
    assert!(!permitted(&BootSession::new(), &store, "A", &a), "a permit, and the backup lacks what was written since");
}

// a store whose read-back takes long enough for a program to write to the disk
struct Slow<'a>(MemStore, &'a Live);
struct Live(std::cell::RefCell<Vec<u8>>);

impl ReadAt for Live {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
        self.0.borrow().read_at(off, buf)
    }
    fn size(&self) -> u64 {
        self.0.borrow().len() as u64
    }
}

// written to by others although it is held, as nothing keeps a program that may
// from doing so
impl WriteAt for &Live {
    fn write_at(&mut self, off: u64, data: &[u8]) -> std::io::Result<()> {
        self.0.borrow_mut().write_at(off, data)
    }
    fn size(&self) -> u64 {
        ReadAt::size(*self)
    }
}

#[rustfmt::skip]
impl BackupStore for Slow<'_> {
    fn name(&self, d: &[u8]) -> ChunkId { self.0.name(d) }
    fn has(&self, id: &ChunkId) -> bool { self.0.has(id) }
    fn put_chunk(&mut self, s: &str, d: &[u8]) -> Done<ChunkRef> { self.0.put_chunk(s, d) }
    fn fetch(&self, id: &ChunkId, s: usize) -> Done<Option<Vec<u8>>> { self.0.fetch(id, s) }
    fn put_record(&mut self, d: &str, t: &str, b: &[u8]) -> Done<()> { self.0.put_record(d, t, b) }
    fn get_record(&self, d: &str, t: &str) -> Done<Vec<u8>> { self.0.get_record(d, t) }
    fn list_records(&self, d: &str) -> Done<Vec<String>> { self.0.list_records(d) }
    fn delete_record(&mut self, d: &str, t: &str) -> Done<()> { self.0.delete_record(d, t) }
    fn put_check(&mut self, d: &str, t: &str, c: &CheckRecord) -> Done<()> { self.0.put_check(d, t, c) }
    fn checks(&self, d: &str, t: &str) -> Done<Vec<CheckRecord>> { self.0.checks(d, t) }
    fn unpin(&mut self, s: &str) -> Done<()> { self.0.unpin(s) }
    fn forget(&mut self, id: &ChunkId) -> Done<()> { self.0.forget(id) }
    fn verify_from_boxes(&self, ids: &[ChunkId]) -> Done<Vec<ChunkCheck>> {
        let done = self.0.verify_from_boxes(ids);
        self.1.0.borrow_mut()[5 * MIB as usize] = 9;
        done
    }
}

#[test]
fn a_disk_written_to_during_the_read_back_gets_no_permit() {
    let mut store = MemStore::new([1; 32]);
    let a = disk(8 * MIB, 8 * MIB, 7);
    let mut s = Snapshot::new("pc", "t", BackupKind::Computer);
    s.source.disks = vec![listed("A", &a)];
    let v = volume(&mut store, &a, 0, FsKind::Ext(4));
    s.volumes.push(v);
    commit(&mut store, "s", &mut s, &Expect::default(), 1).unwrap();
    assert!(permitted(&BootSession::new(), &store, "A", &a));
    let live = Live(a.into());
    let asked = [&Held::holding(&live, "A", "M", 512)];
    assert!(check_storage(&BootSession::new(), &Slow(store, &live), "pc", "t", &asked, &mut NoOpener).is_err());
}

#[test]
fn a_disk_checked_again_after_a_change_can_be_erased() {
    let boot = BootSession::new();
    let live = Live(disk(8 * MIB, 8 * MIB, 7).into());
    let mut a = Held::holding(&live, "A", "M", 512);
    let size = shown_size(8 * MIB);
    let mut gate = InstallGate::new(&boot);
    gate.add(confirm_skip(&boot, &[&a], std::slice::from_ref(&size)).unwrap());
    // near its end, and in no partition's first MiB
    live.0.borrow_mut()[5 * MIB as usize] = 1;
    let mut erased = 0;
    let mut erase = |_: &mut dyn commonty_backup::permit::Disk| {
        erased += 1;
        Ok(())
    };
    assert!(gate.erase_disk(&mut a, &[], &mut erase).is_err());
    gate.add(confirm_skip(&boot, &[&a], &[size]).unwrap());
    gate.erase_disk(&mut a, &[], &mut erase).unwrap();
    assert_eq!(erased, 1);
}

fn shrunk(late: bool) -> Result<(bool, Option<Step>), String> {
    let mut store = MemStore::new([1; 32]);
    let mut d = disk(64 * MIB, 64 * MIB, 7);
    if late {
        d[60 * MIB as usize..60 * MIB as usize + 4096].fill(5);
    }
    let mut s = Snapshot::new("pc", "t", BackupKind::Computer);
    s.source.disks = vec![listed("A", &d)];
    let mut v = volume(&mut store, &d, 0, FsKind::Ext(4));
    // a filesystem that says what is free, as one that can be shrunk does
    v.dropped.clear();
    s.volumes.push(v);
    let size = 48 * MIB;
    let to = TargetDisk { serial: "T".into(), model: "M".into(), size };
    let p = plan(&s, 0, &to, &[], 8 << 30, true).unwrap();
    let mut target = vec![0u8; size as usize];
    let boot = BootSession::new();
    let mut held = Held::holding(&mut target, "T", "M", 512);
    let permit = confirm_skip(&boot, &[&held], &[shown_size(size)]).unwrap().remove(0);
    let mut t = Target::new(&boot, permit, &mut held, &[]).unwrap();
    let ran = run(&store, &s, &p, 0, &mut t).map_err(|e| e.to_string())?;
    drop(held);
    Ok((target[510] == 0x55, ran.waits.map(|i| p.steps[i].clone())))
}

#[test]
fn onto_a_smaller_disk_the_table_waits_for_the_shrink() {
    let (table, waits) = shrunk(false).unwrap();
    assert!(matches!(waits, Some(Step::Shrink { .. })), "{waits:?}");
    assert!(!table, "the smaller table is written while the filesystem has its old size");
}

#[test]
fn onto_a_smaller_disk_a_volume_left_to_the_caller_is_not_read_back_before() {
    let (table, waits) = shrunk(true).unwrap();
    assert!(matches!(waits, Some(Step::WriteVolume { .. })) && !table, "{waits:?}");
}

#[test]
fn a_signature_left_from_before_does_not_decide_what_is_kept() {
    let mut d = vec![0u8; 8 << 20];
    d[4086..4096].copy_from_slice(b"SWAPSPACE2");
    d[128 << 10..(128 << 10) + 8].copy_from_slice(&0x00bab10cu64.to_le_bytes());
    d[4 << 20..(4 << 20) + 4096].fill(9);
    let m = used_map(&d).unwrap();
    assert!(m.used.contains_range(4 << 20, (4 << 20) + 4096), "taken for {:?}", m.fs);
}

// one group of 1 KiB blocks; block 40 was allocated in the journal only
#[test]
fn a_filesystem_with_a_journal_to_replay_is_not_taken_from_its_bitmap_alone() {
    let mut d = vec![0u8; 64 << 10];
    let mut put = |o: usize, v: u32| d[o..o + 4].copy_from_slice(&v.to_le_bytes());
    for (o, v) in [(0, 16), (4, 64), (20, 1), (32, 8192), (40, 16), (56, 0xef53), (76, 1), (88, 128), (92, 4), (96, 0x44)] {
        put(1024 + o, v);
    }
    for (o, v) in [(0, 3), (4, 4), (8, 5)] {
        put(2048 + o, v);
    }
    d[3 << 10] = 0x7f;
    d[40 << 10..41 << 10].fill(9);
    let m = used_map(&d).unwrap();
    assert!(m.used.contains_range(40 << 10, 41 << 10), "taken for {:?}", m.fs);
    // put away in order, its bitmap is believed
    d[1024 + 58] = 1;
    d[1024 + 96] = 0x40;
    let m = used_map(&d).unwrap();
    assert!(!m.used.contains_range(40 << 10, 41 << 10) && m.note.is_empty(), "{}", m.note);
}
