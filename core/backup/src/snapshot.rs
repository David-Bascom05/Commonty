// The snapshot record (device-backups.md, What a backup is): sealed in the
// member's personal space at .commonty/backups/<device>/<time>. It names the
// device, the kind, the source machine, one root tree per folder or one
// volume image per partition, its parent, the exclusions and the checks it
// passed. Beside it, the backup's full chunk list, a chunked file of its own
// that cleanup reads before freeing anything.

use crate::enc::{Reader, Writer};
use crate::image::VolumeImage;
use crate::parttable::PartitionTable;
use crate::store::{get_all, put_bytes, read_refs, write_refs, BackupStore, ChunkId, ChunkRef};
use crate::{corrupt, Error, Result};
use std::collections::BTreeSet;

const MAGIC: &[u8] = b"commonty-backup";
pub const VERSION: u16 = 1;
const LIST_MAGIC: &[u8] = b"commonty-chunk-list";
const CHECK_MAGIC: &[u8; 8] = b"CTYBCHK1";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BackupKind {
    Computer,
    Folders,
    Phone,
}

// a firmware boot entry as efibootmgr lists it
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BootEntry {
    pub number: u16,
    pub label: String,
    // the EFI system partition's unique GUID
    pub partition: [u8; 16],
    pub loader: String,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Disk {
    pub serial: String,
    pub model: String,
    pub size: u64,
    pub table: PartitionTable,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Source {
    pub system: String,
    pub version: String,
    pub machine: String,
    pub disks: Vec<Disk>,
    // what encryption was found (BitLocker, LUKS with its UUID and cipher; never a key)
    pub encryption: Vec<String>,
    pub boot_current: Option<u16>,
    pub boot_order: Vec<u16>,
    pub boot_entries: Vec<BootEntry>,
    // the layout as shown to the member: fstab, crypttab, LVM
    pub layout: String,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FolderRoot {
    pub path: Vec<u8>,
    pub tree: Vec<ChunkRef>,
    pub files: u64,
    pub bytes: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CheckKind {
    Commit,
    Full,
    Added,
    Monthly,
    RestoreTest,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CheckRecord {
    pub kind: CheckKind,
    pub when: u64,
    pub ok: bool,
    pub bad: Vec<ChunkId>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Snapshot {
    pub device: String,
    // the record's name, sortable (RFC 3339 UTC)
    pub time: String,
    pub kind: BackupKind,
    pub started: u64,
    pub took_secs: u64,
    pub source: Source,
    pub roots: Vec<FolderRoot>,
    pub volumes: Vec<VolumeImage>,
    pub parent: Option<String>,
    pub exclusions: Vec<Vec<u8>>,
    // what was to be in the backup and is not, and why: files that could not
    // be read, or did not hold still
    pub left_out: Vec<(Vec<u8>, String)>,
    pub checks: Vec<CheckRecord>,
    // a live Linux image whose frozen re-read rounds settled
    pub settled: bool,
    pub on_demand: bool,
    pub pinned: bool,
    // chunks a check found damaged: the next backup uploads them again
    pub damaged: Vec<ChunkId>,
    // what the scan counted, which the commit check compares
    pub scanned_files: u64,
    pub scanned_bytes: u64,
    pub chunk_list: Vec<ChunkRef>,
}

fn kind_code(k: CheckKind) -> u8 {
    match k {
        CheckKind::Commit => 0,
        CheckKind::Full => 1,
        CheckKind::Added => 2,
        CheckKind::Monthly => 3,
        CheckKind::RestoreTest => 4,
    }
}

impl CheckRecord {
    fn write(&self, w: &mut Writer) {
        w.u8(kind_code(self.kind)).u64(self.when).bool(self.ok).list(&self.bad, |w, b| {
            w.raw(b);
        });
    }

    fn read(r: &mut Reader) -> Result<Self> {
        let kind = match r.u8()? {
            0 => CheckKind::Commit,
            1 => CheckKind::Full,
            2 => CheckKind::Added,
            3 => CheckKind::Monthly,
            4 => CheckKind::RestoreTest,
            _ => return corrupt("check kind"),
        };
        Ok(CheckRecord { kind, when: r.u64()?, ok: r.bool()?, bad: r.list(|r| r.array())? })
    }

    /// As a file of its own, for a store that keeps checks beside the record
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.raw(CHECK_MAGIC).u16(VERSION);
        self.write(&mut w);
        w.buf
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b);
        r.magic(CHECK_MAGIC)?;
        if r.u16()? != VERSION {
            return corrupt("check of an unknown version");
        }
        let c = Self::read(&mut r)?;
        r.done()?;
        Ok(c)
    }
}

impl Snapshot {
    pub fn new(device: &str, time: &str, kind: BackupKind) -> Self {
        Snapshot {
            device: device.into(),
            time: time.into(),
            kind,
            started: 0,
            took_secs: 0,
            source: Source::default(),
            roots: vec![],
            volumes: vec![],
            parent: None,
            exclusions: vec![],
            left_out: vec![],
            checks: vec![],
            settled: true,
            on_demand: true,
            pinned: false,
            damaged: vec![],
            scanned_files: 0,
            scanned_bytes: 0,
            chunk_list: vec![],
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.raw(MAGIC).u16(VERSION);
        w.str(&self.device).str(&self.time);
        w.u8(match self.kind {
            BackupKind::Computer => 0,
            BackupKind::Folders => 1,
            BackupKind::Phone => 2,
        });
        w.u64(self.started).u64(self.took_secs);
        let s = &self.source;
        w.str(&s.system).str(&s.version).str(&s.machine);
        w.list(&s.disks, |w, d| {
            w.str(&d.serial).str(&d.model).u64(d.size);
            d.table.write(w);
        });
        w.list(&s.encryption, |w, e| {
            w.str(e);
        });
        w.opt(&s.boot_current, |w, b| {
            w.u16(*b);
        });
        w.list(&s.boot_order, |w, b| {
            w.u16(*b);
        });
        w.list(&s.boot_entries, |w, b| {
            w.u16(b.number).str(&b.label).raw(&b.partition).str(&b.loader);
        });
        w.str(&s.layout);
        w.list(&self.roots, |w, r| {
            w.bytes(&r.path);
            write_refs(w, &r.tree);
            w.u64(r.files).u64(r.bytes);
        });
        w.list(&self.volumes, |w, v| v.write(w));
        w.opt(&self.parent, |w, p| {
            w.str(p);
        });
        w.list(&self.exclusions, |w, e| {
            w.bytes(e);
        });
        w.list(&self.left_out, |w, (path, why)| {
            w.bytes(path).str(why);
        });
        w.list(&self.checks, |w, c| c.write(w));
        w.bool(self.settled).bool(self.on_demand).bool(self.pinned);
        w.list(&self.damaged, |w, b| {
            w.raw(b);
        });
        w.u64(self.scanned_files).u64(self.scanned_bytes);
        write_refs(&mut w, &self.chunk_list);
        w.buf
    }

    pub fn decode(b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b);
        r.magic(MAGIC)?;
        if r.u16()? != VERSION {
            return corrupt("backup record of an unknown version");
        }
        let device = r.str()?;
        let time = r.str()?;
        let kind = match r.u8()? {
            0 => BackupKind::Computer,
            1 => BackupKind::Folders,
            2 => BackupKind::Phone,
            _ => return corrupt("backup kind"),
        };
        let started = r.u64()?;
        let took_secs = r.u64()?;
        let source = Source {
            system: r.str()?,
            version: r.str()?,
            machine: r.str()?,
            disks: r.list(|r| Ok(Disk { serial: r.str()?, model: r.str()?, size: r.u64()?, table: PartitionTable::read(r)? }))?,
            encryption: r.list(|r| r.str())?,
            boot_current: r.opt(|r| r.u16())?,
            boot_order: r.list(|r| r.u16())?,
            boot_entries: r.list(|r| Ok(BootEntry { number: r.u16()?, label: r.str()?, partition: r.array()?, loader: r.str()? }))?,
            layout: r.str()?,
        };
        let roots = r.list(|r| Ok(FolderRoot { path: r.bytes()?, tree: read_refs(r)?, files: r.u64()?, bytes: r.u64()? }))?;
        let volumes = r.list(VolumeImage::read)?;
        let parent = r.opt(|r| r.str())?;
        let exclusions = r.list(|r| r.bytes())?;
        let left_out = r.list(|r| Ok((r.bytes()?, r.str()?)))?;
        let checks = r.list(CheckRecord::read)?;
        let (settled, on_demand, pinned) = (r.bool()?, r.bool()?, r.bool()?);
        let damaged = r.list(|r| r.array())?;
        let (scanned_files, scanned_bytes) = (r.u64()?, r.u64()?);
        let chunk_list = read_refs(&mut r)?;
        r.done()?;
        Ok(Snapshot { device, time, kind, started, took_secs, source, roots, volumes, parent, exclusions, left_out, checks, settled, on_demand, pinned, damaged, scanned_files, scanned_bytes, chunk_list })
    }

    // the newest check that read everything back and passed
    pub fn fully_checked(&self) -> bool {
        self.checks.iter().any(|c| matches!(c.kind, CheckKind::Full | CheckKind::RestoreTest) && c.ok) && self.damaged.is_empty()
    }

    pub fn is_damaged(&self) -> bool {
        !self.damaged.is_empty()
    }

    // every chunk the backup names, read from its trees and images (not the
    // stored chunk list): what the chunk list must contain
    pub fn collect_chunks(&self, store: &dyn BackupStore) -> Result<BTreeSet<ChunkId>> {
        let mut out = BTreeSet::new();
        for r in &self.roots {
            crate::tree::tree_chunks(store, &r.tree, &mut out)?;
        }
        fn vol(store: &dyn BackupStore, v: &VolumeImage, out: &mut BTreeSet<ChunkId>) -> Result<()> {
            out.extend(v.all_chunks().map(|c| c.id));
            if let Some(i) = &v.index {
                crate::tree::tree_chunks(store, i, out)?;
            }
            if let Some(inner) = &v.inner {
                vol(store, inner, out)?;
            }
            Ok(())
        }
        for v in &self.volumes {
            vol(store, v, &mut out)?;
        }
        Ok(out)
    }

    // the stored chunk list, which cleanup reads; its own chunks are named by
    // the record
    pub fn read_chunk_list(&self, store: &dyn BackupStore) -> Result<BTreeSet<ChunkId>> {
        let mut set = decode_chunk_list(&get_all(store, &self.chunk_list)?)?;
        set.extend(self.chunk_list.iter().map(|c| c.id));
        Ok(set)
    }
}

pub fn encode_chunk_list(ids: &BTreeSet<ChunkId>) -> Vec<u8> {
    let mut w = Writer::new();
    w.raw(LIST_MAGIC).u16(VERSION).u64(ids.len() as u64);
    for id in ids {
        w.raw(id);
    }
    w.buf
}

pub fn decode_chunk_list(b: &[u8]) -> Result<BTreeSet<ChunkId>> {
    let mut r = Reader::new(b);
    r.magic(LIST_MAGIC)?;
    if r.u16()? != VERSION {
        return corrupt("chunk list of an unknown version");
    }
    let n = r.u64()?;
    let mut out = BTreeSet::new();
    let mut prev: Option<ChunkId> = None;
    for _ in 0..n {
        let id: ChunkId = r.array()?;
        if prev.is_some_and(|p| p >= id) {
            return corrupt("chunk list out of order");
        }
        prev = Some(id);
        out.insert(id);
    }
    r.done()?;
    Ok(out)
}

// commits a backup: the completeness check, the chunk list written, every
// chunk confirmed stored, then the record; the upload's pins go only after
// the record names its chunks. A backup that fails is not committed.
pub fn commit(store: &mut dyn BackupStore, session: &str, snap: &mut Snapshot, expect: &crate::check::Expect, now: u64) -> Result<()> {
    crate::check::completeness(&*store, snap, expect)?;
    let ids = snap.collect_chunks(&*store)?;
    snap.chunk_list = put_bytes(store, session, &encode_chunk_list(&ids))?;
    for id in ids.iter().chain(snap.chunk_list.iter().map(|c| &c.id)) {
        if !store.has(id) {
            return Err(Error::Refused("a chunk of the backup is not stored yet".into()));
        }
    }
    snap.checks.push(CheckRecord { kind: CheckKind::Commit, when: now, ok: true, bad: vec![] });
    store.put_record(&snap.device, &snap.time, &snap.encode())?;
    store.unpin(session)?;
    Ok(())
}

// a committed backup, with the checks made of it since
pub fn load(store: &dyn BackupStore, device: &str, time: &str) -> Result<Snapshot> {
    let s = Snapshot::decode(&store.get_record(device, time)?)?;
    if s.device != device || s.time != time {
        return corrupt("backup record names another backup");
    }
    Ok(with_checks(s, store.checks(device, time)?))
}

// a record as it was committed, with the checks kept beside it
pub fn with_checks(mut s: Snapshot, later: Vec<CheckRecord>) -> Snapshot {
    s.checks.extend(later);
    s.checks.sort_by_key(|c| c.when);
    s.damaged = damaged(&s.checks);
    s
}

// the chunks a check found bad and none has found good since: only a check of
// every chunk says that of one
fn damaged(checks: &[CheckRecord]) -> Vec<ChunkId> {
    let mut bad = std::collections::BTreeSet::new();
    for c in checks {
        if c.ok && matches!(c.kind, CheckKind::Full | CheckKind::RestoreTest) {
            bad.clear();
        }
        bad.extend(c.bad.iter().copied());
    }
    bad.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parttable::{Partition, TableKind};

    pub fn sample() -> Snapshot {
        let mut s = Snapshot::new("laptop", "2026-12-20T10:00:00Z", BackupKind::Computer);
        s.source.system = "Windows".into();
        s.source.disks.push(Disk {
            serial: "S1".into(),
            model: "NVMe".into(),
            size: 1 << 30,
            table: PartitionTable { kind: TableKind::Gpt, sector: 512, disk_size: 1 << 30, disk_guid: [1; 16], parts: vec![Partition { index: 0, start: 1 << 20, len: 1 << 29, type_guid: [2; 16], guid: [3; 16], name: "EFI".into(), attrs: 0, mbr_type: 0 }], raw: vec![(0, vec![1, 2, 3])] },
        });
        s.source.boot_entries.push(BootEntry { number: 1, label: "Windows Boot Manager".into(), partition: [3; 16], loader: "\\EFI\\Microsoft\\Boot\\bootmgfw.efi".into() });
        s.source.boot_order = vec![1];
        s.source.boot_current = Some(1);
        s.parent = Some("2026-12-13T10:00:00Z".into());
        s.exclusions = vec![b"pagefile.sys".to_vec()];
        s.left_out = vec![(b"/home/x/open.db".to_vec(), "changed while it was read".into())];
        s.checks.push(CheckRecord { kind: CheckKind::Full, when: 5, ok: true, bad: vec![] });
        s.volumes.push(VolumeImage::empty(crate::usedmap::FsKind::Ntfs, 1 << 29));
        s
    }

    #[test]
    fn record_round_trips_and_is_deterministic() {
        let s = sample();
        let b = s.encode();
        assert_eq!(Snapshot::decode(&b).unwrap(), s);
        assert_eq!(Snapshot::decode(&b).unwrap().encode(), b);
        let mut bad = b.clone();
        bad[15] = 9;
        assert!(Snapshot::decode(&bad).is_err());
        assert!(Snapshot::decode(&b[..b.len() - 1]).is_err());
    }

    #[test]
    fn chunk_list_round_trips() {
        let ids: BTreeSet<ChunkId> = (0..100u8).map(|i| [i; 32]).collect();
        assert_eq!(decode_chunk_list(&encode_chunk_list(&ids)).unwrap(), ids);
    }
}
