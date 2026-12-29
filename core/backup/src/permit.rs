// The erase permit (device-backups.md, How the erase is held back). The box
// installer erases a disk only with a permit for that disk, and a permit is
// made in two ways only: by the checker after a full read-back of a
// committed backup passed for every chunk, or by the skip confirmation once
// every disk's size was typed back. A permit names the disk's identity, the
// backup and the check's result, and this boot's session; it is sealed with a
// key made at boot and kept in memory, so a permit from another boot cannot
// be used. Just before erasing, the disk's identity is read again.
//
// A permit is for a disk that is held (`Held`): opened once, by this program
// alone, before the check looks at it, and through that same opening erased or
// written. A disk let go in between, in which anything may have been written,
// needs a new check.
//
// "A backup of this disk" is never taken from the backup's list of disks: the
// disk itself is read and compared with it (`holds_nothing_more`). One that
// was only listed, of which a partition was left out, or that anything was
// written to since, gets no permit.

use crate::bytes::{FileDev, ReadAt, Slice, WriteAt};
use crate::check::LocalDisk;
use crate::image::holds_nothing_more;
use crate::snapshot::Snapshot;
use crate::store::{BackupStore, ChunkCheck, ChunkId, ChunkRef};
use crate::usedmap::{nonzero, Opener};
use crate::{Error, Result};

const EDGE: u64 = 16 << 20;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DiskIdentity {
    pub serial: String,
    pub model: String,
    pub size: u64,
    pub table_hash: [u8; 32],
    pub head_hash: [u8; 32],
    pub tail_hash: [u8; 32],
    // the first MiB of each partition: a filesystem written to, or only
    // mounted, says so there
    pub starts_hash: [u8; 32],
}

impl DiskIdentity {
    // read from the disk: its partition table and its first and last 16 MiB
    pub fn read(serial: &str, model: &str, dev: &dyn ReadAt, sector: u32) -> Result<Self> {
        let size = dev.size();
        let edge = EDGE.min(size);
        let hash_range = |start: u64, end: u64| -> Result<[u8; 32]> {
            let mut h = blake3::Hasher::new();
            let mut at = start;
            while at < end {
                let n = (end - at).min(1 << 20);
                h.update(&dev.read_vec(at, n as usize)?);
                at += n;
            }
            Ok(*h.finalize().as_bytes())
        };
        let mut starts = blake3::Hasher::new();
        let table_hash = match crate::parttable::read_table(dev, sector) {
            Ok(t) => {
                for p in &t.parts {
                    let end = p.start.saturating_add(p.len.min(1 << 20)).min(size);
                    starts.update(&hash_range(p.start.min(end), end)?);
                }
                t.hash()
            }
            // an unreadable table is still part of what the disk is
            Err(_) => *blake3::hash(&dev.read_vec(0, (sector as u64 * 34).min(size) as usize)?).as_bytes(),
        };
        Ok(DiskIdentity { serial: serial.into(), model: model.into(), size, table_hash, head_hash: hash_range(0, edge)?, tail_hash: hash_range(size - edge, size)?, starts_hash: *starts.finalize().as_bytes() })
    }

    fn encode(&self, h: &mut blake3::Hasher) {
        for s in [&self.serial, &self.model] {
            h.update(&(s.len() as u64).to_le_bytes());
            h.update(s.as_bytes());
        }
        h.update(&self.size.to_le_bytes());
        h.update(&self.table_hash);
        h.update(&self.head_hash);
        h.update(&self.tail_hash);
        h.update(&self.starts_hash);
    }

    // the same physical disk, whatever was written to it since
    pub fn same_disk(&self, other: &DiskIdentity) -> bool {
        self.serial == other.serial && self.model == other.model && self.size == other.size
    }
}

/// A disk that nobody else can mount or open a part of, from when it was opened
/// until this is dropped: what a permit is made for, and the only way to its
/// erase or to a restore onto it. Read, for a backup, by anyone who has it
pub struct Held<'a> {
    disk: Box<dyn Disk + 'a>,
    serial: String,
    model: String,
    sector: u32,
    // this opening, and no other of the same disk
    hold: [u8; 16],
    #[cfg(target_os = "linux")]
    file: Option<std::fs::File>,
}

/// The same opening of a held disk, for a container on it
/// (`container::Container`): nothing is looked for by a name
#[cfg(target_os = "linux")]
pub struct Handle(pub(crate) std::fs::File);

impl Held<'static> {
    /// The disk at a path, or an image file. Refused while anything on it is in
    /// use (`FileDev::open_rw`)
    pub fn open(path: &std::path::Path, serial: &str, model: &str, sector: u32) -> Result<Self> {
        let dev = FileDev::open_rw(path)?;
        #[cfg(target_os = "linux")]
        let file = dev.same()?;
        #[allow(unused_mut)]
        let mut held = Held::holding(dev, serial, model, sector);
        #[cfg(target_os = "linux")]
        {
            held.file = Some(file);
        }
        Ok(held)
    }
}

impl<'a> Held<'a> {
    /// A disk that the caller holds already, on its word
    pub fn holding(disk: impl Disk + 'a, serial: &str, model: &str, sector: u32) -> Self {
        let mut hold = [0u8; 16];
        getrandom::getrandom(&mut hold).expect("the system's random source");
        Held {
            disk: Box::new(disk),
            serial: serial.into(),
            model: model.into(),
            sector,
            hold,
            #[cfg(target_os = "linux")]
            file: None,
        }
    }
    /// The disk as it is now
    pub fn id(&self) -> Result<DiskIdentity> {
        DiskIdentity::read(&self.serial, &self.model, self, self.sector)
    }
    pub fn sector(&self) -> u32 {
        self.sector
    }
    /// For a container on it; the disk stays held until this is gone too
    #[cfg(target_os = "linux")]
    pub fn handle(&self) -> Result<Handle> {
        let f = self.file.as_ref().ok_or_else(|| Error::Refused("this disk was not opened here".into()))?;
        Ok(Handle(f.try_clone()?))
    }
}

impl ReadAt for Held<'_> {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
        ReadAt::read_at(&*self.disk, off, buf)
    }
    fn size(&self) -> u64 {
        ReadAt::size(&*self.disk)
    }
}

// made once at boot; its key never leaves memory
pub struct BootSession {
    key: [u8; 32],
    id: [u8; 16],
}

impl BootSession {
    pub fn new() -> Self {
        let mut key = [0u8; 32];
        let mut id = [0u8; 16];
        getrandom::getrandom(&mut key).expect("the system's random source");
        getrandom::getrandom(&mut id).expect("the system's random source");
        BootSession { key, id }
    }
    pub fn id(&self) -> [u8; 16] {
        self.id
    }
}

impl Default for BootSession {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for BootSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "BootSession({})", crate::hex(&self.id))
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Grant {
    // a full read-back of this backup passed for every chunk
    Checked { backup: String, chunks: u64, results: [u8; 32] },
    // the member skipped the backup and typed this disk's size
    Skipped,
}

// no public constructor: only `check_storage`, `check_local` and
// `confirm_skip` return one
#[derive(Debug)]
pub struct ErasePermit {
    disk: DiskIdentity,
    grant: Grant,
    hold: [u8; 16],
    session: [u8; 16],
    seal: [u8; 32],
}

impl ErasePermit {
    fn issue(s: &BootSession, disk: DiskIdentity, hold: [u8; 16], grant: Grant) -> Self {
        let seal = Self::seal_of(&s.key, &disk, &hold, &grant, &s.id);
        ErasePermit { disk, grant, hold, session: s.id, seal }
    }

    fn seal_of(key: &[u8; 32], disk: &DiskIdentity, hold: &[u8; 16], grant: &Grant, session: &[u8; 16]) -> [u8; 32] {
        let mut h = blake3::Hasher::new_keyed(key);
        h.update(b"commonty erase permit v1");
        disk.encode(&mut h);
        h.update(hold);
        match grant {
            Grant::Checked { backup, chunks, results } => {
                h.update(&[1]);
                h.update(&(backup.len() as u64).to_le_bytes());
                h.update(backup.as_bytes());
                h.update(&chunks.to_le_bytes());
                h.update(results);
            }
            Grant::Skipped => {
                h.update(&[2]);
            }
        }
        h.update(session);
        *h.finalize().as_bytes()
    }

    pub fn disk(&self) -> &DiskIdentity {
        &self.disk
    }

    // for the install log and the box's first report: erased without a backup?
    pub fn grant(&self) -> &Grant {
        &self.grant
    }

    fn valid(&self, s: &BootSession) -> bool {
        let want = Self::seal_of(&s.key, &self.disk, &self.hold, &self.grant, &s.id);
        // constant time
        self.session == s.id && want.iter().zip(&self.seal).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0
    }
}

fn results_hash(ids: &[ChunkId], res: &[ChunkCheck]) -> [u8; 32] {
    let mut pairs: Vec<(ChunkId, u8)> = ids.iter().zip(res).map(|(i, r)| (*i, *r as u8)).collect();
    pairs.sort();
    let mut h = blake3::Hasher::new();
    for (i, r) in pairs {
        h.update(&i);
        h.update(&[r]);
    }
    *h.finalize().as_bytes()
}

fn no<T>(why: impl std::fmt::Display) -> Result<T> {
    Err(Error::Refused(format!("{why}. Nothing was erased.")))
}

// Whether the backup holds everything that is on the disk now. Reads the disk
// whole: its table, and of each partition every block copied, compared with
// the backup's chunks by name, and a new map for what came since
fn holds_all_of(s: &Snapshot, name: &dyn Fn(&[u8]) -> ChunkId, d: &Held, opener: &mut dyn Opener) -> Result<()> {
    let who = format!("{} {}", d.model, d.serial);
    let (table, _) = crate::computer::table_of(d, d.sector)?;
    let Some(at) = s.source.disks.iter().position(|x| x.serial == d.serial && x.model == d.model && x.size == d.size() && x.table.hash() == table.hash()) else {
        return no(format!("the backup does not cover the disk {who}"));
    };
    for r in crate::computer::regions(&table, d.size()) {
        let (index, start, len) = (r.partition, r.start, r.len);
        let part = match index {
            Some(i) => format!("partition {}", i + 1),
            None if len == d.size() => "the whole disk".into(),
            None => "what lies outside every partition".into(),
        };
        let dev = Slice { dev: d, start, len };
        let Some(v) = s.volumes.iter().find(|v| v.disk as usize == at && v.partition == index && v.start == start && v.size == len) else {
            if nonzero(&dev, 4096)?.used.is_empty() {
                continue;
            }
            return no(format!("{part} of {who} is not in the backup, and it is not empty"));
        };
        let now = crate::computer::map_region((&d.serial, &d.model), &r, &table, &dev, opener)?;
        let mut same = holds_nothing_more(name, v, &dev, &now.map)?;
        // the content of a LUKS container, through the mapping: opened then, it
        // has to be opened now, or nobody can say that it did not change
        match (&v.inner, &now.inner) {
            (None, None) => {}
            (Some(image), Some((data_offset, inner))) => {
                let place = crate::computer::place((&d.serial, &d.model), &r, *data_offset, &now.map.uuid);
                let Some(open) = opener.open_luks(&place) else { return no(format!("{part} of {who} was not opened")) };
                same &= inner.inner.is_none() && image.inner.is_none() && holds_nothing_more(name, image, &*open, &inner.map)?;
            }
            _ => return no(format!("{part} of {who} was opened for the backup and has to be opened to be checked")),
        }
        if !same {
            return no(format!("{part} of {who} is not as it was backed up: back it up again"));
        }
    }
    Ok(())
}

// the checker's end: a committed backup of these disks, holding all that is on
// them now, read back in full from the boxes, every chunk good. A backup that
// was interrupted has no committed record and gets no permit.
pub fn check_storage(s: &BootSession, store: &dyn BackupStore, device: &str, time: &str, disks: &[&Held], opener: &mut dyn Opener) -> Result<Vec<ErasePermit>> {
    let snap = match crate::snapshot::load(store, device, time) {
        Ok(s) => s,
        Err(e) => return no(format!("no finished backup to check ({e})")),
    };
    if !snap.checks.iter().any(|c| c.kind == crate::snapshot::CheckKind::Commit && c.ok) {
        return no("the backup was never committed");
    }
    // the list is not taken at its word either: what the volumes name is in it
    let ids = snap.read_chunk_list(store)?;
    if let Some(c) = snap.volumes.iter().flat_map(named).find(|c| !ids.contains(c)) {
        return no(format!("the backup's list does not name chunk {}", &crate::hex(&c)[..12]));
    }
    let ids: Vec<ChunkId> = ids.into_iter().collect();
    let res = store.verify_from_boxes(&ids)?;
    if res.len() != ids.len() {
        return no("the check did not read every chunk");
    }
    let away = res.iter().filter(|r| **r == ChunkCheck::Unknown).count();
    if away > 0 {
        return no(format!("{away} chunks could not be read now, as a box did not answer. Check again later"));
    }
    let bad = res.iter().filter(|r| **r != ChunkCheck::Good).count();
    if bad > 0 || ids.is_empty() {
        return no(format!("The check failed: {bad} chunks did not match"));
    }
    // last: the read-back may take hours, and what was written meanwhile is in
    // no backup
    let now = compared(disks, &mut |d| holds_all_of(&snap, &|b| store.name(b), d, opener))?;
    let results = results_hash(&ids, &res);
    let backup = format!("{device}/{time}");
    Ok(disks.iter().zip(now).map(|(d, id)| ErasePermit::issue(s, id, d.hold, Grant::Checked { backup: backup.clone(), chunks: ids.len() as u64, results })).collect())
}

// each disk's identity, from before it was compared
fn compared(disks: &[&Held], compare: &mut dyn FnMut(&Held) -> Result<()>) -> Result<Vec<DiskIdentity>> {
    disks.iter().map(|d| {
        let id = d.id()?;
        compare(d)?;
        Ok(id)
    }).collect()
}

// every chunk a volume needs to come back, the layers inside it included
fn named(v: &crate::image::VolumeImage) -> Vec<ChunkId> {
    let mut out: Vec<ChunkId> = v.all_chunks().map(|c| c.id).collect();
    if let Some(i) = &v.inner {
        out.extend(named(i));
    }
    out
}

// the same for a backup on a local disk: synced, caches dropped, every chunk
// read from the device itself
#[allow(clippy::too_many_arguments)]
pub fn check_local(
    s: &BootSession,
    disk: &mut dyn LocalDisk,
    backup: &str,
    snapshot: &Snapshot,
    chunks: &[(ChunkRef, u64)],
    name: &dyn Fn(&[u8]) -> ChunkId,
    disks: &[&Held],
    opener: &mut dyn Opener,
) -> Result<Vec<ErasePermit>> {
    let ids: std::collections::BTreeSet<ChunkId> = chunks.iter().map(|c| c.0.id).collect();
    if snapshot.volumes.iter().flat_map(named).any(|c| !ids.contains(&c)) {
        return no("not every chunk of the backup is on the disk that holds it");
    }
    let bad = crate::check::check_local(disk, chunks, name)?;
    if !bad.is_empty() || chunks.is_empty() {
        return no(format!("The check failed: {} chunks did not match", bad.len()));
    }
    // last, as in `check_storage`
    let now = compared(disks, &mut |d| holds_all_of(snapshot, name, d, opener))?;
    let ids: Vec<ChunkId> = ids.into_iter().collect();
    let results = results_hash(&ids, &vec![ChunkCheck::Good; ids.len()]);
    Ok(disks.iter().zip(now).map(|(d, id)| ErasePermit::issue(s, id, d.hold, Grant::Checked { backup: backup.into(), chunks: ids.len() as u64, results })).collect())
}

// a size as the warning shows it: decimal, as disks are sold ("512 GB")
pub fn shown_size(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 1000.0 {
        format!("{:.1} TB", gb / 1000.0).replace(".0 TB", " TB")
    } else if gb >= 10.0 {
        format!("{} GB", gb.round() as u64)
    } else {
        format!("{:.1} GB", gb).replace(".0 GB", " GB")
    }
}

fn normal(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_uppercase()
}

// the skip confirmation: one typed answer per disk to erase, each equal to
// the size shown for that disk; then permits for exactly those disks
pub fn confirm_skip(s: &BootSession, disks: &[&Held], typed: &[String]) -> Result<Vec<ErasePermit>> {
    if disks.is_empty() {
        return Err(Error::Refused("no disk was named".into()));
    }
    if typed.len() != disks.len() {
        return Err(Error::Refused("type the size of every disk to erase".into()));
    }
    for (d, t) in disks.iter().zip(typed) {
        if normal(t) != normal(&shown_size(d.size())) {
            return Err(Error::Refused(format!("the size typed for {} is not {}", d.model, shown_size(d.size()))));
        }
    }
    disks.iter().map(|d| Ok(ErasePermit::issue(s, d.id()?, d.hold, Grant::Skipped))).collect()
}

// a backup target may not be among the disks to erase, by identity, not name
pub fn check_backup_target(target: &DiskIdentity, to_erase: &[DiskIdentity]) -> Result<()> {
    if to_erase.iter().any(|d| d.same_disk(target)) {
        return Err(Error::Refused("the disk holding the backup cannot be erased".into()));
    }
    Ok(())
}

// whether what is on the disk may go, by this permit, as the disk is now
fn may_go(s: &BootSession, permit: &ErasePermit, disk: &Held, backup_targets: &[DiskIdentity]) -> Result<DiskIdentity> {
    let now = disk.id()?;
    if !permit.valid(s) {
        return Err(Error::Refused("this permit was not made in this boot".into()));
    }
    if backup_targets.iter().any(|t| t.same_disk(&now)) {
        return Err(Error::Refused("this disk holds the backup and cannot be erased".into()));
    }
    if !permit.disk.same_disk(&now) {
        return Err(Error::Refused("the permit is for another disk".into()));
    }
    if now != permit.disk {
        return Err(Error::Refused("the disk changed since it was checked; check it again".into()));
    }
    // what was written in the middle of it, or in an encrypted partition, is
    // not in its identity: it cannot have been, while the disk was held
    if permit.hold != disk.hold {
        return Err(Error::Refused("the disk was let go since it was checked; check it again".into()));
    }
    Ok(now)
}

/// `how` erases it, through the opening the permit was made for: nobody looks
/// for the disk by its name again, which may be another's by then
pub fn erase(s: &BootSession, disk: &mut Held, permit: &ErasePermit, backup_targets: &[DiskIdentity], how: &mut dyn FnMut(&mut dyn Disk) -> Result<()>) -> Result<()> {
    may_go(s, permit, disk, backup_targets)?;
    how(&mut *disk.disk)
}

// A disk that a restore may write over: there is no other way to one than a
// permit for it, as it is when the restore begins
pub struct Target<'a> {
    disk: &'a mut dyn Disk,
    id: DiskIdentity,
    sector: u32,
}

impl<'a> Target<'a> {
    pub fn new(s: &BootSession, permit: ErasePermit, disk: &'a mut Held, backup_targets: &[DiskIdentity]) -> Result<Target<'a>> {
        let id = may_go(s, &permit, disk, backup_targets)?;
        Ok(Target { sector: disk.sector, disk: &mut *disk.disk, id })
    }

    // for the steps `restore::run` leaves to its caller
    pub fn disk(&mut self) -> &mut dyn Disk {
        &mut *self.disk
    }

    pub fn sector(&self) -> u32 {
        self.sector
    }

    // as the disk was when the restore began
    pub fn id(&self) -> &DiskIdentity {
        &self.id
    }
}

// both a write target and its read-back
pub trait Disk: ReadAt + WriteAt {}
impl<T: ReadAt + WriteAt> Disk for T {}

pub(crate) struct AsRead<'a>(pub &'a dyn Disk);

impl ReadAt for AsRead<'_> {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
        ReadAt::read_at(self.0, off, buf)
    }
    fn size(&self) -> u64 {
        ReadAt::size(self.0)
    }
}

// what the install engine holds: the permits it was given, one per disk
pub struct InstallGate<'a> {
    session: &'a BootSession,
    permits: Vec<ErasePermit>,
}

impl<'a> InstallGate<'a> {
    pub fn new(session: &'a BootSession) -> Self {
        InstallGate { session, permits: vec![] }
    }
    // a newer permit for a disk takes the place of the older: that one was for
    // the disk as it was then
    pub fn add(&mut self, permits: Vec<ErasePermit>) {
        for p in permits {
            self.permits.retain(|old| !old.disk.same_disk(&p.disk));
            self.permits.push(p);
        }
    }
    pub fn erase_disk(&mut self, disk: &mut Held, backup_targets: &[DiskIdentity], how: &mut dyn FnMut(&mut dyn Disk) -> Result<()>) -> Result<&Grant> {
        let now = disk.id()?;
        let Some(p) = self.permits.iter().find(|p| p.disk.same_disk(&now)) else {
            return Err(Error::Refused("no erase permit for this disk: back it up and check it first".into()));
        };
        erase(self.session, disk, p, backup_targets, how)?;
        Ok(&p.grant)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::Expect;
    use crate::parttable::{read_table, ESP_TYPE};
    use crate::snapshot::{commit, BackupKind, Disk, Snapshot};
    use crate::image::{write_streams, VolumeImage};
    use crate::store::{put_bytes, MemStore};
    use crate::usedmap::NoOpener;
    use std::cell::{RefCell, RefMut};
    use std::collections::HashMap;
    use std::rc::Rc;

    struct FakeDisk {
        serial: String,
        model: String,
        data: Bytes,
    }

    // a disk's bytes, which others write to as well
    #[derive(Clone)]
    struct Bytes(Rc<RefCell<Vec<u8>>>);
    impl ReadAt for Bytes {
        fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
            self.0.borrow().read_at(off, buf)
        }
        fn size(&self) -> u64 {
            self.0.borrow().len() as u64
        }
    }
    impl WriteAt for Bytes {
        fn write_at(&mut self, off: u64, data: &[u8]) -> std::io::Result<()> {
            self.0.borrow_mut().write_at(off, data)
        }
        fn size(&self) -> u64 {
            self.0.borrow().len() as u64
        }
    }

    // disks that count erases: any before a permit fails a test
    #[derive(Default)]
    struct FakeDisks {
        disks: HashMap<String, FakeDisk>,
        writes: u64,
    }

    impl FakeDisks {
        fn add(&mut self, name: &str, serial: &str, size: usize, fill: u8) {
            let mut data = crate::parttable::tests::make_gpt(size as u64, &[(2048, 4095, ESP_TYPE, [fill; 16])], [fill; 16]);
            // in the partition, and in none of the disk's edges alone
            data[(1 << 20) + 5000] = fill;
            data[3 << 20] = fill;
            self.disks.insert(name.into(), FakeDisk { serial: serial.into(), model: "Disk".into(), data: Bytes(Rc::new(RefCell::new(data))) });
        }
        fn data(&self, name: &str) -> RefMut<'_, Vec<u8>> {
            self.disks[name].data.0.borrow_mut()
        }
        fn hold(&self, name: &str) -> Held<'static> {
            let d = &self.disks[name];
            Held::holding(d.data.clone(), &d.serial, &d.model, 512)
        }
        fn id(&self, name: &str) -> DiskIdentity {
            self.hold(name).id().unwrap()
        }
        fn erase(&mut self, s: &BootSession, disk: &mut Held, permit: &ErasePermit, targets: &[DiskIdentity]) -> Result<()> {
            erase(s, disk, permit, targets, &mut |d| {
                self.writes += 1;
                let all = vec![0; ReadAt::size(d) as usize];
                Ok(d.write_at(0, &all)?)
            })
        }
    }

    fn check(s: &BootSession, store: &MemStore, time: &str, disks: &FakeDisks, names: &[&str]) -> Result<Vec<ErasePermit>> {
        let held: Vec<Held> = names.iter().map(|n| disks.hold(n)).collect();
        checked(s, store, time, &held.iter().collect::<Vec<_>>())
    }

    fn checked(s: &BootSession, store: &MemStore, time: &str, held: &[&Held]) -> Result<Vec<ErasePermit>> {
        check_storage(s, store, "pc", time, held, &mut NoOpener)
    }

    fn untouched(_: &mut dyn super::Disk) -> Result<()> {
        panic!("erased")
    }

    fn setup() -> (FakeDisks, MemStore) {
        let mut disks = FakeDisks::default();
        disks.add("sda", "A1", 4 << 20, 1);
        disks.add("sdb", "B2", 4 << 20, 2);
        disks.add("usb", "U3", 4 << 20, 3);
        (disks, MemStore::new([5; 32]))
    }

    // a committed backup of the disks named: every partition of each and what
    // lies outside them, but the partitions `leaving` says
    fn backed_up(store: &mut MemStore, disks: &FakeDisks, names: &[&str]) -> String {
        backed_up_leaving(store, disks, names, &|_, _| false)
    }

    fn backed_up_leaving(store: &mut MemStore, disks: &FakeDisks, names: &[&str], leaving: &dyn Fn(&str, u32) -> bool) -> String {
        let mut s = Snapshot::new("pc", "t1", BackupKind::Computer);
        for n in names {
            let d = &disks.disks[*n];
            s.source.disks.push(Disk { serial: d.serial.clone(), model: d.model.clone(), size: ReadAt::size(&d.data), table: read_table(&d.data, 512).unwrap() });
        }
        for (at, n) in names.iter().enumerate() {
            let d = &disks.disks[*n];
            let table = read_table(&d.data, 512).unwrap();
            for r in crate::computer::regions(&table, ReadAt::size(&d.data)) {
                if r.partition.is_some_and(|i| leaving(n, i)) {
                    continue;
                }
                let dev = Slice { dev: &d.data, start: r.start, len: r.len };
                let map = crate::computer::map_region((&d.serial, &d.model), &r, &table, &dev, &mut NoOpener).unwrap().map;
                let st = write_streams(store, "t1", &dev, &map, &[], &[]).unwrap();
                let mut v = VolumeImage::empty(map.fs, r.len);
                (v.disk, v.partition, v.start) = (at as u32, r.partition, r.start);
                (v.streams, v.extents, v.dropped) = (st.streams, st.extents, st.dropped);
                s.volumes.push(v);
            }
        }
        commit(store, "t1", &mut s, &Expect::default(), 1).unwrap();
        "t1".into()
    }

    // Somebody opened the encrypted partition after the check, wrote in it and
    // closed it: nothing of that is at the disk's edges or a partition's start
    #[test]
    fn a_disk_let_go_after_its_check_is_not_erased() {
        let mut disks = FakeDisks::default();
        disks.add("sda", "A1", 48 << 20, 1);
        let whole = crate::parttable::tests::make_gpt(48 << 20, &[(2048, 81919, ESP_TYPE, [1; 16])], [1; 16]);
        disks.data("sda").copy_from_slice(&whole);
        let mut store = MemStore::new([5; 32]);
        let t = backed_up(&mut store, &disks, &["sda"]);
        let s = BootSession::new();
        for write in [true, false] {
            let held = disks.hold("sda");
            let id = held.id().unwrap();
            let mut permits = checked(&s, &store, &t, &[&held]).unwrap();
            drop(held);
            disks.data("sda")[24 << 20] ^= write as u8;
            let mut held = disks.hold("sda");
            assert_eq!(held.id().unwrap(), id, "nothing to see at the edges");
            let e = disks.erase(&s, &mut held, &permits[0], &[]).unwrap_err().to_string();
            assert!(e.contains("let go") && disks.writes == 0, "{e}");
            // nor written over by a restore
            assert!(Target::new(&s, permits.remove(0), &mut held, &[]).is_err());
            disks.data("sda")[24 << 20] ^= write as u8;
        }
        let mut held = disks.hold("sda");
        let permits = checked(&s, &store, &t, &[&held]).unwrap();
        disks.erase(&s, &mut held, &permits[0], &[]).unwrap();
    }

    #[test]
    fn checked_permit_erases_only_its_disk() {
        let (mut disks, mut store) = setup();
        let t = backed_up(&mut store, &disks, &["sda"]);
        let s = BootSession::new();
        let mut sda = disks.hold("sda");
        let permits = checked(&s, &store, &t, &[&sda]).unwrap();
        assert!(matches!(permits[0].grant(), Grant::Checked { .. }));
        let usb = disks.id("usb");
        disks.erase(&s, &mut sda, &permits[0], &[usb]).unwrap();
        assert_eq!(disks.writes, 1);
        assert!(disks.data("sda").iter().all(|b| *b == 0) && disks.data("sdb").iter().any(|b| *b != 0));
    }

    // named in the backup's list of disks, and nothing of it, or not all, kept
    #[test]
    fn a_disk_that_is_only_listed_gets_no_permit() {
        let s = BootSession::new();
        for left_out in ["sda", "sdb"] {
            let (disks, mut store) = setup();
            let t = backed_up_leaving(&mut store, &disks, &["sda", "sdb"], &|n, _| n == left_out);
            let err = check(&s, &store, &t, &disks, &[left_out]).unwrap_err().to_string();
            assert!(err.contains("partition 1") && err.contains("not in the backup"), "{err}");
            assert!(check(&s, &store, &t, &disks, &["sda", "sdb"]).is_err(), "one of the two is enough");
            let kept = if left_out == "sda" { "sdb" } else { "sda" };
            check(&s, &store, &t, &disks, &[kept]).unwrap();
        }
    }

    // a partition with nothing in it needs no backup
    #[test]
    fn an_empty_partition_may_be_left_out() {
        let (disks, mut store) = setup();
        disks.data("sda")[1 << 20..2 << 20].fill(0);
        let t = backed_up_leaving(&mut store, &disks, &["sda", "sdb"], &|n, _| n == "sda");
        check(&BootSession::new(), &store, &t, &disks, &["sda"]).unwrap();
    }

    // anything in a partition that is another now than it was: a block that
    // was copied, one that was empty, and one the filesystem called free
    #[test]
    fn a_disk_written_to_after_its_backup_gets_no_permit() {
        let s = BootSession::new();
        for at in [(1 << 20) + 5000, (1 << 20) + 300_000, (2 << 20) - 1] {
            let (disks, mut store) = setup();
            let t = backed_up(&mut store, &disks, &["sda"]);
            check(&s, &store, &t, &disks, &["sda"]).unwrap();
            disks.data("sda")[at] ^= 0x55;
            let err = check(&s, &store, &t, &disks, &["sda"]).unwrap_err().to_string();
            assert!(err.contains("not as it was backed up"), "{err}");
        }
        // a FAT filesystem of which a free cluster was taken since
        let (disks, mut store) = setup();
        let fat = crate::usedmap::fat::tests::small(1 << 20);
        disks.data("sda")[1 << 20..2 << 20].copy_from_slice(&fat);
        let t = backed_up(&mut store, &disks, &["sda"]);
        check(&s, &store, &t, &disks, &["sda"]).unwrap();
        let g = crate::usedmap::fat::geometry(&fat).unwrap();
        let free = (1 << 20) + (g.data_start() + 100 * g.cluster_bytes()) as usize;
        disks.data("sda")[free..free + 9].copy_from_slice(b"deleted, ");
        check(&s, &store, &t, &disks, &["sda"]).expect("what is left of a deleted file is nothing to keep");
        crate::usedmap::fat::tests::take(&mut disks.data("sda")[1 << 20..2 << 20], 100);
        assert!(check(&s, &store, &t, &disks, &["sda"]).is_err());
    }

    #[test]
    fn wipe_refused_without_permit() {
        let (disks, mut store) = setup();
        backed_up(&mut store, &disks, &["sda"]);
        let s = BootSession::new();
        // the install engine holds permits per disk; with none there is nothing to erase with
        let mut gate = InstallGate::new(&s);
        assert!(gate.erase_disk(&mut disks.hold("sda"), &[], &mut untouched).is_err());
        // a backup of a different disk gives no permit for this one
        assert!(check(&s, &store, "t1", &disks, &["sdb"]).is_err());
        assert_eq!(disks.writes, 0);
    }

    #[test]
    fn wipe_refused_when_check_fails() {
        let (disks, mut store) = setup();
        let t = backed_up(&mut store, &disks, &["sda"]);
        let snap = crate::snapshot::load(&store, "pc", &t).unwrap();
        let id = snap.volumes[0].streams[0].chunks[0].id;
        store.alter(&id, 0);
        store.alter(&id, 1);
        let s = BootSession::new();
        let err = check(&s, &store, &t, &disks, &["sda"]).unwrap_err();
        assert!(err.to_string().contains("1 chunks did not match"), "{err}");
        let mut gate = InstallGate::new(&s);
        assert!(gate.erase_disk(&mut disks.hold("sda"), &[], &mut untouched).is_err());
        assert_eq!(disks.writes, 0);
    }

    #[test]
    fn wipe_refused_after_interrupted_backup() {
        let (disks, mut store) = setup();
        // chunks uploaded and pinned, but the record never committed
        put_bytes(&mut store, "t1", &disks.data("sda")[..1 << 20]).unwrap();
        let s = BootSession::new();
        assert!(check(&s, &store, "t1", &disks, &["sda"]).is_err());
        // nor a record written by hand without the commit check
        let mut snap = Snapshot::new("pc", "t2", BackupKind::Computer);
        snap.source.disks.push(Disk { serial: "A1".into(), model: "Disk".into(), size: 4 << 20, table: read_table(&disks.disks["sda"].data, 512).unwrap() });
        store.put_record("pc", "t2", &snap.encode()).unwrap();
        assert!(check(&s, &store, "t2", &disks, &["sda"]).is_err());
        let mut gate = InstallGate::new(&s);
        assert!(gate.erase_disk(&mut disks.hold("sda"), &[], &mut untouched).is_err());
        assert_eq!(disks.writes, 0);
    }

    #[test]
    fn permit_for_other_disk_refused() {
        let (mut disks, mut store) = setup();
        let t = backed_up(&mut store, &disks, &["sda"]);
        let s = BootSession::new();
        let permits = check(&s, &store, &t, &disks, &["sda"]).unwrap();
        assert!(disks.erase(&s, &mut disks.hold("sdb"), &permits[0], &[]).is_err());
        assert_eq!(disks.writes, 0);
    }

    #[test]
    fn permit_from_other_boot_refused() {
        let (mut disks, mut store) = setup();
        let t = backed_up(&mut store, &disks, &["sda"]);
        let earlier = BootSession::new();
        let mut sda = disks.hold("sda");
        let permits = checked(&earlier, &store, &t, &[&sda]).unwrap();
        let now = BootSession::new();
        assert!(disks.erase(&now, &mut sda, &permits[0], &[]).is_err());
        // nor with its fields changed to this boot's session
        let mut forged = ErasePermit { disk: permits[0].disk.clone(), grant: permits[0].grant.clone(), hold: permits[0].hold, session: now.id(), seal: permits[0].seal };
        assert!(disks.erase(&now, &mut sda, &forged, &[]).is_err());
        forged.grant = Grant::Skipped;
        assert!(disks.erase(&now, &mut sda, &forged, &[]).is_err());
        assert_eq!(disks.writes, 0);
    }

    #[test]
    fn disk_changed_after_check_refuses_wipe() {
        let (mut disks, mut store) = setup();
        let t = backed_up(&mut store, &disks, &["sda"]);
        let s = BootSession::new();
        let mut sda = disks.hold("sda");
        let permits = checked(&s, &store, &t, &[&sda]).unwrap();
        // something wrote to the disk after the check (not us)
        disks.data("sda")[3 << 20] ^= 0xff;
        let err = disks.erase(&s, &mut sda, &permits[0], &[]).unwrap_err();
        assert!(err.to_string().contains("changed"), "{err}");
        assert_eq!(disks.writes, 0);
    }

    #[test]
    fn backup_target_cannot_be_wiped() {
        let (mut disks, _) = setup();
        let s = BootSession::new();
        // choosing the backup's disk among those to erase is refused
        assert!(check_backup_target(&disks.id("usb"), &[disks.id("sda"), disks.id("usb")]).is_err());
        check_backup_target(&disks.id("usb"), &[disks.id("sda")]).unwrap();
        // and even a permit for it does not erase it while it holds the backup
        let mut held = disks.hold("usb");
        let permits = confirm_skip(&s, &[&held], &[shown_size(4 << 20)]).unwrap();
        let usb = disks.id("usb");
        assert!(disks.erase(&s, &mut held, &permits[0], &[usb]).is_err());
        assert_eq!(disks.writes, 0);
    }

    #[test]
    fn skip_needs_every_disk_confirmed() {
        let (mut disks, _) = setup();
        let s = BootSession::new();
        let (mut sda, mut sdb) = (disks.hold("sda"), disks.hold("sdb"));
        let both = [&sda, &sdb];
        let size = shown_size(4 << 20);
        assert!(confirm_skip(&s, &both, std::slice::from_ref(&size)).is_err());
        assert!(confirm_skip(&s, &both, &[size.clone(), "5 GB".into()]).is_err());
        assert!(confirm_skip(&s, &both, &[]).is_err());
        assert!(confirm_skip(&s, &[], &[]).is_err());
        assert_eq!(disks.writes, 0);
        let permits = confirm_skip(&s, &both, &[size.clone(), size.to_lowercase().replace(' ', "")]).unwrap();
        assert_eq!(permits.len(), 2);
        assert!(permits.iter().all(|p| *p.grant() == Grant::Skipped));
        disks.erase(&s, &mut sda, &permits[0], &[]).unwrap();
        disks.erase(&s, &mut sdb, &permits[1], &[]).unwrap();
        assert_eq!(disks.writes, 2);
    }

    #[test]
    fn skip_permit_covers_only_named_disks() {
        let (mut disks, _) = setup();
        let s = BootSession::new();
        let mut sda = disks.hold("sda");
        let permits = confirm_skip(&s, &[&sda], &[shown_size(4 << 20)]).unwrap();
        assert_eq!(permits.len(), 1);
        assert!(disks.erase(&s, &mut disks.hold("sdb"), &permits[0], &[]).is_err());
        let mut gate = InstallGate::new(&s);
        gate.add(permits);
        assert!(gate.erase_disk(&mut disks.hold("sdb"), &[], &mut untouched).is_err());
        assert_eq!(disks.writes, 0);
        gate.erase_disk(&mut sda, &[], &mut |_| {
            disks.writes += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(disks.writes, 1);
    }

    #[test]
    fn sizes_show_as_sold() {
        assert_eq!(shown_size(512_110_190_592), "512 GB");
        assert_eq!(shown_size(2_000_398_934_016), "2 TB");
        assert_eq!(shown_size(1_500_000_000), "1.5 GB");
        assert_eq!(shown_size(4 << 20), "0 GB");
    }
}
