// The erase permit (device-backups.md, How the erase is held back). The box
// installer erases a disk only with a permit for that disk, and a permit is
// made in two ways only: by the checker after a full read-back of a
// committed backup passed for every chunk, or by the skip confirmation once
// every disk's size was typed back. A permit names the disk's identity, the
// backup and the check's result, and this boot's session; it is sealed with a
// key made at boot and kept in memory, so a permit from another boot cannot
// be used. Just before erasing, the disk's identity is read again.
//
// "A backup of this disk" is never taken from the backup's list of disks: the
// disk itself is read and compared with it (`holds_nothing_more`). One that
// was only listed, of which a partition was left out, or that anything was
// written to since, gets no permit.

use crate::bytes::{ReadAt, Slice, WriteAt};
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
    session: [u8; 16],
    seal: [u8; 32],
}

impl ErasePermit {
    fn issue(s: &BootSession, disk: DiskIdentity, grant: Grant) -> Self {
        let seal = Self::seal_of(&s.key, &disk, &grant, &s.id);
        ErasePermit { disk, grant, session: s.id, seal }
    }

    fn seal_of(key: &[u8; 32], disk: &DiskIdentity, grant: &Grant, session: &[u8; 16]) -> [u8; 32] {
        let mut h = blake3::Hasher::new_keyed(key);
        h.update(b"commonty erase permit v1");
        disk.encode(&mut h);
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
        let want = Self::seal_of(&s.key, &self.disk, &self.grant, &s.id);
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

// a disk to erase, as it is now
pub struct Candidate<'a> {
    pub id: DiskIdentity,
    pub dev: &'a dyn ReadAt,
    pub sector: u32,
}

fn no<T>(why: impl std::fmt::Display) -> Result<T> {
    Err(Error::Refused(format!("{why}. Nothing was erased.")))
}

// Whether the backup holds everything that is on the disk now. Reads the disk
// whole: its table, and of each partition every block copied, compared with
// the backup's chunks by name, and a new map for what came since
fn holds_all_of(s: &Snapshot, name: &dyn Fn(&[u8]) -> ChunkId, d: &Candidate, opener: &mut dyn Opener) -> Result<()> {
    let who = format!("{} {}", d.id.model, d.id.serial);
    let (table, _) = crate::computer::table_of(d.dev, d.sector)?;
    let Some(at) = s.source.disks.iter().position(|x| x.serial == d.id.serial && x.model == d.id.model && x.size == d.dev.size() && x.table.hash() == table.hash()) else {
        return no(format!("the backup does not cover the disk {who}"));
    };
    for r in crate::computer::regions(&table, d.dev.size()) {
        let (index, start, len) = (r.partition, r.start, r.len);
        let part = match index {
            Some(i) => format!("partition {}", i + 1),
            None if len == d.dev.size() => "the whole disk".into(),
            None => "what lies outside every partition".into(),
        };
        let dev = Slice { dev: d.dev, start, len };
        let Some(v) = s.volumes.iter().find(|v| v.disk as usize == at && v.partition == index && v.start == start && v.size == len) else {
            if nonzero(&dev, 4096)?.used.is_empty() {
                continue;
            }
            return no(format!("{part} of {who} is not in the backup, and it is not empty"));
        };
        let now = crate::computer::map_region((&d.id.serial, &d.id.model), &r, &table, &dev, opener)?;
        let mut same = holds_nothing_more(name, v, &dev, &now.map)?;
        // the content of a LUKS container, through the mapping: opened then, it
        // has to be opened now, or nobody can say that it did not change
        match (&v.inner, &now.inner) {
            (None, None) => {}
            (Some(image), Some((data_offset, inner))) => {
                let place = crate::computer::place((&d.id.serial, &d.id.model), &r, *data_offset, &now.map.uuid);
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
pub fn check_storage(s: &BootSession, store: &dyn BackupStore, device: &str, time: &str, disks: &[Candidate], opener: &mut dyn Opener) -> Result<Vec<ErasePermit>> {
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
    for d in disks {
        holds_all_of(&snap, &|b| store.name(b), d, opener)?;
    }
    let results = results_hash(&ids, &res);
    let backup = format!("{device}/{time}");
    Ok(disks.iter().map(|d| ErasePermit::issue(s, d.id.clone(), Grant::Checked { backup: backup.clone(), chunks: ids.len() as u64, results })).collect())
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
    disks: &[Candidate],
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
    for d in disks {
        holds_all_of(snapshot, name, d, opener)?;
    }
    let ids: Vec<ChunkId> = ids.into_iter().collect();
    let results = results_hash(&ids, &vec![ChunkCheck::Good; ids.len()]);
    Ok(disks.iter().map(|d| ErasePermit::issue(s, d.id.clone(), Grant::Checked { backup: backup.into(), chunks: ids.len() as u64, results })).collect())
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
pub fn confirm_skip(s: &BootSession, disks: &[DiskIdentity], typed: &[String]) -> Result<Vec<ErasePermit>> {
    if disks.is_empty() {
        return Err(Error::Refused("no disk was named".into()));
    }
    if typed.len() != disks.len() {
        return Err(Error::Refused("type the size of every disk to erase".into()));
    }
    for (d, t) in disks.iter().zip(typed) {
        if normal(t) != normal(&shown_size(d.size)) {
            return Err(Error::Refused(format!("the size typed for {} is not {}", d.model, shown_size(d.size))));
        }
    }
    Ok(disks.iter().map(|d| ErasePermit::issue(s, d.clone(), Grant::Skipped)).collect())
}

// a backup target may not be among the disks to erase, by identity, not name
pub fn check_backup_target(target: &DiskIdentity, to_erase: &[DiskIdentity]) -> Result<()> {
    if to_erase.iter().any(|d| d.same_disk(target)) {
        return Err(Error::Refused("the disk holding the backup cannot be erased".into()));
    }
    Ok(())
}

// the only way the install engine reaches a disk's erase
pub trait DiskLayer {
    fn identity(&mut self, disk: &str) -> Result<DiskIdentity>;
    // what of it is in use, if anything is: a mounted filesystem, swap, an open
    // volume or container, on any partition. An error is no "nothing"
    fn in_use(&mut self, disk: &str) -> Result<Option<String>>;
    fn erase(&mut self, disk: &str) -> Result<()>;
}

// whether what is on the disk may go, by this permit, as the disk is now
fn may_go(s: &BootSession, permit: &ErasePermit, now: &DiskIdentity, backup_targets: &[DiskIdentity]) -> Result<()> {
    if !permit.valid(s) {
        return Err(Error::Refused("this permit was not made in this boot".into()));
    }
    if backup_targets.iter().any(|t| t.same_disk(now)) {
        return Err(Error::Refused("this disk holds the backup and cannot be erased".into()));
    }
    if !permit.disk.same_disk(now) {
        return Err(Error::Refused("the permit is for another disk".into()));
    }
    if *now != permit.disk {
        return Err(Error::Refused("the disk changed since it was checked; check it again".into()));
    }
    Ok(())
}

pub fn erase(s: &BootSession, layer: &mut dyn DiskLayer, disk: &str, permit: &ErasePermit, backup_targets: &[DiskIdentity]) -> Result<()> {
    // before its identity: what is not in use then is what is looked at
    if let Some(what) = layer.in_use(disk)? {
        return no(format!("{what} is in use on this disk"));
    }
    let now = layer.identity(disk)?;
    may_go(s, permit, &now, backup_targets)?;
    layer.erase(disk)
}

// A disk that a restore may write over: there is no other way to one than a
// permit for it, as it is when the restore begins
pub struct Target<'a> {
    disk: &'a mut dyn Disk,
    id: DiskIdentity,
    sector: u32,
}

impl<'a> Target<'a> {
    pub fn new(s: &BootSession, permit: ErasePermit, serial: &str, model: &str, sector: u32, disk: &'a mut dyn Disk, backup_targets: &[DiskIdentity]) -> Result<Target<'a>> {
        let now = DiskIdentity::read(serial, model, &AsRead(&*disk), sector)?;
        may_go(s, &permit, &now, backup_targets)?;
        Ok(Target { disk, id: now, sector })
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
    pub fn erase_disk(&mut self, layer: &mut dyn DiskLayer, disk: &str, backup_targets: &[DiskIdentity]) -> Result<&Grant> {
        let now = layer.identity(disk)?;
        let Some(p) = self.permits.iter().find(|p| p.disk.same_disk(&now)) else {
            return Err(Error::Refused("no erase permit for this disk: back it up and check it first".into()));
        };
        erase(self.session, layer, disk, p, backup_targets)?;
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
    use std::collections::HashMap;

    struct FakeDisk {
        serial: String,
        model: String,
        data: Vec<u8>,
    }

    // a disk layer that counts writes: any write before a permit fails a test
    #[derive(Default)]
    struct FakeDisks {
        mounted: Option<String>,
        disks: HashMap<String, FakeDisk>,
        writes: u64,
    }

    impl FakeDisks {
        fn add(&mut self, name: &str, serial: &str, size: usize, fill: u8) {
            let mut data = crate::parttable::tests::make_gpt(size as u64, &[(2048, 4095, ESP_TYPE, [fill; 16])], [fill; 16]);
            // in the partition, and in none of the disk's edges alone
            data[(1 << 20) + 5000] = fill;
            data[3 << 20] = fill;
            self.disks.insert(name.into(), FakeDisk { serial: serial.into(), model: "Disk".into(), data });
        }
        fn id(&self, name: &str) -> DiskIdentity {
            let d = &self.disks[name];
            DiskIdentity::read(&d.serial, &d.model, &d.data, 512).unwrap()
        }
    }

    impl DiskLayer for FakeDisks {
        fn identity(&mut self, disk: &str) -> Result<DiskIdentity> {
            Ok(self.id(disk))
        }
        fn in_use(&mut self, disk: &str) -> Result<Option<String>> {
            Ok(self.mounted.as_ref().filter(|m| m.starts_with(disk)).cloned())
        }
        fn erase(&mut self, disk: &str) -> Result<()> {
            self.writes += 1;
            self.disks.get_mut(disk).unwrap().data.fill(0);
            Ok(())
        }
    }

    fn check(s: &BootSession, store: &MemStore, time: &str, disks: &FakeDisks, names: &[&str]) -> Result<Vec<ErasePermit>> {
        let c: Vec<Candidate> = names.iter().map(|n| Candidate { id: disks.id(n), dev: &disks.disks[*n].data, sector: 512 }).collect();
        check_storage(s, store, "pc", time, &c, &mut NoOpener)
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
            s.source.disks.push(Disk { serial: d.serial.clone(), model: d.model.clone(), size: d.data.len() as u64, table: read_table(&d.data, 512).unwrap() });
        }
        for (at, n) in names.iter().enumerate() {
            let d = &disks.disks[*n].data;
            let table = read_table(d, 512).unwrap();
            let d = &disks.disks[*n];
            for r in crate::computer::regions(&table, d.data.len() as u64) {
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

    #[test]
    fn a_mounted_disk_is_not_erased_whatever_permit_it_has() {
        let (mut disks, mut store) = setup();
        let t = backed_up(&mut store, &disks, &["sda"]);
        let s = BootSession::new();
        let permits = check(&s, &store, &t, &disks, &["sda"]).unwrap();
        disks.mounted = Some("sda1".into());
        let e = erase(&s, &mut disks, "sda", &permits[0], &[]).unwrap_err().to_string();
        assert!(e.contains("sda1 is in use") && disks.writes == 0, "{e}");
        disks.mounted = None;
        erase(&s, &mut disks, "sda", &permits[0], &[]).unwrap();
    }

    #[test]
    fn checked_permit_erases_only_its_disk() {
        let (mut disks, mut store) = setup();
        let t = backed_up(&mut store, &disks, &["sda"]);
        let s = BootSession::new();
        let permits = check(&s, &store, &t, &disks, &["sda"]).unwrap();
        assert!(matches!(permits[0].grant(), Grant::Checked { .. }));
        let usb = disks.id("usb");
        erase(&s, &mut disks, "sda", &permits[0], &[usb]).unwrap();
        assert_eq!(disks.writes, 1);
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
        let (mut disks, mut store) = setup();
        disks.disks.get_mut("sda").unwrap().data[1 << 20..2 << 20].fill(0);
        let t = backed_up_leaving(&mut store, &disks, &["sda", "sdb"], &|n, _| n == "sda");
        check(&BootSession::new(), &store, &t, &disks, &["sda"]).unwrap();
    }

    // anything in a partition that is another now than it was: a block that
    // was copied, one that was empty, and one the filesystem called free
    #[test]
    fn a_disk_written_to_after_its_backup_gets_no_permit() {
        let s = BootSession::new();
        for at in [(1 << 20) + 5000, (1 << 20) + 300_000, (2 << 20) - 1] {
            let (mut disks, mut store) = setup();
            let t = backed_up(&mut store, &disks, &["sda"]);
            check(&s, &store, &t, &disks, &["sda"]).unwrap();
            disks.disks.get_mut("sda").unwrap().data[at] ^= 0x55;
            let err = check(&s, &store, &t, &disks, &["sda"]).unwrap_err().to_string();
            assert!(err.contains("not as it was backed up"), "{err}");
        }
        // a FAT filesystem of which a free cluster was taken since
        let (mut disks, mut store) = setup();
        let fat = crate::usedmap::fat::tests::small(1 << 20);
        disks.disks.get_mut("sda").unwrap().data[1 << 20..2 << 20].copy_from_slice(&fat);
        let t = backed_up(&mut store, &disks, &["sda"]);
        check(&s, &store, &t, &disks, &["sda"]).unwrap();
        let g = crate::usedmap::fat::geometry(&fat).unwrap();
        let free = (1 << 20) + (g.data_start() + 100 * g.cluster_bytes()) as usize;
        disks.disks.get_mut("sda").unwrap().data[free..free + 9].copy_from_slice(b"deleted, ");
        check(&s, &store, &t, &disks, &["sda"]).expect("what is left of a deleted file is nothing to keep");
        crate::usedmap::fat::tests::take(&mut disks.disks.get_mut("sda").unwrap().data[1 << 20..2 << 20], 100);
        assert!(check(&s, &store, &t, &disks, &["sda"]).is_err());
    }

    #[test]
    fn wipe_refused_without_permit() {
        let (mut disks, mut store) = setup();
        backed_up(&mut store, &disks, &["sda"]);
        let s = BootSession::new();
        // the install engine holds permits per disk; with none there is nothing to erase with
        let mut gate = InstallGate::new(&s);
        assert!(gate.erase_disk(&mut disks, "sda", &[]).is_err());
        // a backup of a different disk gives no permit for this one
        assert!(check(&s, &store, "t1", &disks, &["sdb"]).is_err());
        assert_eq!(disks.writes, 0);
    }

    #[test]
    fn wipe_refused_when_check_fails() {
        let (mut disks, mut store) = setup();
        let t = backed_up(&mut store, &disks, &["sda"]);
        let snap = crate::snapshot::load(&store, "pc", &t).unwrap();
        let id = snap.volumes[0].streams[0].chunks[0].id;
        store.alter(&id, 0);
        store.alter(&id, 1);
        let s = BootSession::new();
        let err = check(&s, &store, &t, &disks, &["sda"]).unwrap_err();
        assert!(err.to_string().contains("1 chunks did not match"), "{err}");
        let mut gate = InstallGate::new(&s);
        assert!(gate.erase_disk(&mut disks, "sda", &[]).is_err());
        assert_eq!(disks.writes, 0);
    }

    #[test]
    fn wipe_refused_after_interrupted_backup() {
        let (mut disks, mut store) = setup();
        // chunks uploaded and pinned, but the record never committed
        put_bytes(&mut store, "t1", &disks.disks["sda"].data[..1 << 20]).unwrap();
        let s = BootSession::new();
        assert!(check(&s, &store, "t1", &disks, &["sda"]).is_err());
        // nor a record written by hand without the commit check
        let mut snap = Snapshot::new("pc", "t2", BackupKind::Computer);
        snap.source.disks.push(Disk { serial: "A1".into(), model: "Disk".into(), size: 4 << 20, table: read_table(&disks.disks["sda"].data, 512).unwrap() });
        store.put_record("pc", "t2", &snap.encode()).unwrap();
        assert!(check(&s, &store, "t2", &disks, &["sda"]).is_err());
        let mut gate = InstallGate::new(&s);
        assert!(gate.erase_disk(&mut disks, "sda", &[]).is_err());
        assert_eq!(disks.writes, 0);
    }

    #[test]
    fn permit_for_other_disk_refused() {
        let (mut disks, mut store) = setup();
        let t = backed_up(&mut store, &disks, &["sda"]);
        let s = BootSession::new();
        let permits = check(&s, &store, &t, &disks, &["sda"]).unwrap();
        assert!(erase(&s, &mut disks, "sdb", &permits[0], &[]).is_err());
        assert_eq!(disks.writes, 0);
    }

    #[test]
    fn permit_from_other_boot_refused() {
        let (mut disks, mut store) = setup();
        let t = backed_up(&mut store, &disks, &["sda"]);
        let earlier = BootSession::new();
        let permits = check(&earlier, &store, &t, &disks, &["sda"]).unwrap();
        let now = BootSession::new();
        assert!(erase(&now, &mut disks, "sda", &permits[0], &[]).is_err());
        // nor with its fields changed to this boot's session
        let mut forged = ErasePermit { disk: permits[0].disk.clone(), grant: permits[0].grant.clone(), session: now.id(), seal: permits[0].seal };
        assert!(erase(&now, &mut disks, "sda", &forged, &[]).is_err());
        forged.grant = Grant::Skipped;
        assert!(erase(&now, &mut disks, "sda", &forged, &[]).is_err());
        assert_eq!(disks.writes, 0);
    }

    #[test]
    fn disk_changed_after_check_refuses_wipe() {
        let (mut disks, mut store) = setup();
        let t = backed_up(&mut store, &disks, &["sda"]);
        let s = BootSession::new();
        let permits = check(&s, &store, &t, &disks, &["sda"]).unwrap();
        // something wrote to the disk after the check (not us)
        disks.disks.get_mut("sda").unwrap().data[3 << 20] ^= 0xff;
        let err = erase(&s, &mut disks, "sda", &permits[0], &[]).unwrap_err();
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
        let permits = confirm_skip(&s, &[disks.id("usb")], &[shown_size(4 << 20)]).unwrap();
        let usb = disks.id("usb");
        assert!(erase(&s, &mut disks, "usb", &permits[0], &[usb]).is_err());
        assert_eq!(disks.writes, 0);
    }

    #[test]
    fn skip_needs_every_disk_confirmed() {
        let (mut disks, _) = setup();
        let s = BootSession::new();
        let both = [disks.id("sda"), disks.id("sdb")];
        let size = shown_size(4 << 20);
        assert!(confirm_skip(&s, &both, std::slice::from_ref(&size)).is_err());
        assert!(confirm_skip(&s, &both, &[size.clone(), "5 GB".into()]).is_err());
        assert!(confirm_skip(&s, &both, &[]).is_err());
        assert!(confirm_skip(&s, &[], &[]).is_err());
        assert_eq!(disks.writes, 0);
        let permits = confirm_skip(&s, &both, &[size.clone(), size.to_lowercase().replace(' ', "")]).unwrap();
        assert_eq!(permits.len(), 2);
        assert!(permits.iter().all(|p| *p.grant() == Grant::Skipped));
        erase(&s, &mut disks, "sda", &permits[0], &[]).unwrap();
        erase(&s, &mut disks, "sdb", &permits[1], &[]).unwrap();
        assert_eq!(disks.writes, 2);
    }

    #[test]
    fn skip_permit_covers_only_named_disks() {
        let (mut disks, _) = setup();
        let s = BootSession::new();
        let permits = confirm_skip(&s, &[disks.id("sda")], &[shown_size(4 << 20)]).unwrap();
        assert_eq!(permits.len(), 1);
        assert!(erase(&s, &mut disks, "sdb", &permits[0], &[]).is_err());
        let mut gate = InstallGate::new(&s);
        gate.add(permits);
        assert!(gate.erase_disk(&mut disks, "sdb", &[]).is_err());
        assert_eq!(disks.writes, 0);
        gate.erase_disk(&mut disks, "sda", &[]).unwrap();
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
