//! The disks of a running Windows as they were at one moment, by its Volume
//! Shadow Copy service (docs/design/device-backups.md, Taking an image,
//! Windows). One set of snapshots of every NTFS and ReFS volume on them, as a
//! copy backup, with the writers (databases, the registry) asked to put
//! themselves in order. They are gone when this is dropped, or this program ends.
//!
//! `IVssBackupComponents` is a C++ class and in no Rust library: its table of
//! methods is written out here, as in Microsoft's `vsbackup.h`.
//!
//! Needs administrator rights.
use crate::bytes::{RangeSet, ReadAt};
use crate::pieced::{Piece, Pieced};
use crate::{Error, Result};
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{ERROR_HANDLE_EOF, ERROR_MORE_DATA, INVALID_HANDLE_VALUE, RPC_E_CHANGED_MODE};
use windows_sys::Win32::Storage::FileSystem::{FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, GetVolumeInformationW, GetVolumeNameForVolumeMountPointW, FILE_READ_ATTRIBUTES, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS};
use windows_sys::Win32::System::Com::{CoInitializeEx, CoInitializeSecurity, CoUninitialize, COINIT_MULTITHREADED};
use windows_sys::Win32::System::Ioctl::{FSCTL_ALLOW_EXTENDED_DASD_IO, FSCTL_GET_RETRIEVAL_POINTERS, FSCTL_GET_VOLUME_BITMAP, IOCTL_DISK_GET_LENGTH_INFO};
use windows_sys::Win32::System::IO::DeviceIoControl;

fn refused<T>(why: impl std::fmt::Display) -> Result<T> {
    Err(Error::Refused(why.to_string()))
}

fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

fn narrow(w: &[u16]) -> String {
    String::from_utf16_lossy(&w[..w.iter().position(|c| *c == 0).unwrap_or(w.len())])
}

// a disk, a volume or a snapshot of one, read in whole blocks as such are
struct Device {
    path: String,
    file: std::fs::File,
    size: u64,
}

impl Device {
    fn open(path: &str) -> Result<Self> {
        let file = std::fs::File::open(path).map_err(|e| Error::Refused(format!("{path}: {e}")))?;
        let got = control(&file, IOCTL_DISK_GET_LENGTH_INFO, &[], 8)?.0;
        let size = got.get(..8).map(|b| u64::from_le_bytes(b.try_into().expect("eight"))).ok_or_else(|| Error::Refused(format!("{path}: its size is not known")))?;
        Ok(Device { path: path.into(), file, size })
    }

    // A volume or its snapshot, to be read to its very end: the filesystem on it
    // else gives nothing behind what it calls its own, and NTFS has its second
    // boot sector there, the volume's last
    fn volume(path: &str) -> Result<Self> {
        let d = Self::open(path)?;
        control(&d.file, FSCTL_ALLOW_EXTENDED_DASD_IO, &[], 0).map_err(|e| Error::Refused(format!("{path}: Windows does not let it be read to its end: {e}")))?;
        Ok(d)
    }

    // which device, and where
    fn at(&self, off: u64, e: std::io::Error) -> std::io::Error {
        std::io::Error::new(e.kind(), format!("{} at {off} of {}: {e}", self.path, self.size))
    }
}

impl ReadAt for Device {
    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
        const BLOCK: u64 = 4096;
        const MOST: u64 = 4 << 20;
        let end = off.checked_add(buf.len() as u64).filter(|e| *e <= self.size).ok_or(std::io::ErrorKind::UnexpectedEof)?;
        let (mut at, mut memory) = (off, Vec::new());
        while at < end {
            let from = at / BLOCK * BLOCK;
            let to = (from + MOST).min(end).next_multiple_of(BLOCK).min(self.size);
            memory.resize((to - from) as usize, 0u8);
            let mut got = 0;
            while got < memory.len() {
                let here = from + got as u64;
                match self.file.seek_read(&mut memory[got..], here).map_err(|e| self.at(here, e))? {
                    0 => return Err(self.at(here, std::io::ErrorKind::UnexpectedEof.into())),
                    n => got += n,
                }
            }
            let stop = to.min(end);
            buf[(at - off) as usize..(stop - off) as usize].copy_from_slice(&memory[(at - from) as usize..(stop - from) as usize]);
            at = stop;
        }
        Ok(())
    }
    fn size(&self) -> u64 {
        self.size
    }
}

// Asks a device, and whether there is more than fitted
fn control(f: &std::fs::File, what: u32, input: &[u8], room: usize) -> std::io::Result<(Vec<u8>, bool)> {
    // whole words, as what comes back is numbers
    let mut out = vec![0u64; room.div_ceil(8)];
    let mut n = 0;
    // SAFETY: an open handle, and buffers of the lengths told; not asynchronous
    let ok = unsafe { DeviceIoControl(f.as_raw_handle(), what, input.as_ptr().cast(), input.len() as u32, out.as_mut_ptr().cast(), (out.len() * 8) as u32, &mut n, std::ptr::null_mut()) };
    let e = std::io::Error::last_os_error();
    let more = ok == 0 && e.raw_os_error() == Some(ERROR_MORE_DATA as i32);
    if ok == 0 && !more {
        return Err(e);
    }
    let bytes: Vec<u8> = out.iter().flat_map(|w| w.to_le_bytes()).take(n as usize).collect();
    Ok((bytes, more))
}

fn num(b: &[u8], at: usize) -> Result<u64> {
    b.get(at..at + 8).map(|b| u64::from_le_bytes(b.try_into().expect("eight"))).ok_or_else(|| Error::Refused("Windows answered less than it should".into()))
}

/// A volume, and where it lies: disk, first byte and length of each part
struct Volume {
    // "\\?\Volume{...}\"
    name: String,
    parts: Vec<(u32, u64, u64)>,
    fs: String,
}

fn extents(name: &str) -> Result<Vec<(u32, u64, u64)>> {
    // the volume itself, without what is on it: no slash at the end
    let f = std::fs::File::options().access_mode(0).open(name.trim_end_matches('\\'))?;
    let (b, more) = control(&f, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], 8 + 24 * 64)?;
    if more {
        return refused("a volume lies in more than 64 parts");
    }
    // a count, and of each a number and two lengths, each at a place that is a
    // multiple of eight
    let count = num(&b, 0)? as u32;
    (0..count as usize).map(|i| Ok((num(&b, 8 + 24 * i)? as u32, num(&b, 16 + 24 * i)?, num(&b, 24 + 24 * i)?))).collect()
}

fn volumes() -> Result<Vec<Volume>> {
    let mut out = Vec::new();
    let mut buf = [0u16; 260];
    // SAFETY: a buffer of the length told, and a handle closed below
    let find = unsafe { FindFirstVolumeW(buf.as_mut_ptr(), buf.len() as u32) };
    if find == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error().into());
    }
    loop {
        let name = narrow(&buf);
        // a drive with no disk in it lies nowhere
        if let Ok(parts) = extents(&name) {
            let mut fs = [0u16; 32];
            // SAFETY: a name that ends, and a buffer of the length told
            let known = unsafe { GetVolumeInformationW(wide(&name).as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), fs.as_mut_ptr(), fs.len() as u32) } != 0;
            out.push(Volume { name, parts, fs: if known { narrow(&fs) } else { String::new() } });
        }
        // SAFETY: as above
        if unsafe { FindNextVolumeW(find, buf.as_mut_ptr(), buf.len() as u32) } == 0 {
            break;
        }
    }
    // SAFETY: opened above
    unsafe { FindVolumeClose(find) };
    Ok(out)
}

/// The number of the disk that the volume mounted at a folder lies on
pub fn disk_of(folder: &std::path::Path) -> Result<u32> {
    let mut buf = [0u16; 64];
    let mut at = folder.as_os_str().to_os_string();
    at.push("\\");
    // SAFETY: a name that ends, and a buffer of the length told
    if unsafe { GetVolumeNameForVolumeMountPointW(wide(&at).as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    match extents(&narrow(&buf))?[..] {
        [(disk, ..)] => Ok(disk),
        _ => refused("this volume lies on more than one disk"),
    }
}

// Clusters of a volume that its filesystem says are free, and how long one is
fn free(volume: &std::fs::File, cluster: u64) -> Result<RangeSet> {
    let (mut out, mut from) = (RangeSet::new(), 0u64);
    loop {
        let (b, more) = control(volume, FSCTL_GET_VOLUME_BITMAP, &from.to_le_bytes(), 1 << 20)?;
        let (start, left) = (num(&b, 0)?, num(&b, 8)?);
        let bits = b.get(16..).unwrap_or_default();
        let n = left.min(bits.len() as u64 * 8);
        let mut open: Option<u64> = None;
        for i in 0..n {
            let used = bits[(i / 8) as usize] >> (i % 8) & 1 == 1;
            match (used, open) {
                (false, None) => open = Some(i),
                (true, Some(a)) => {
                    out.insert((start + a) * cluster, (start + i) * cluster);
                    open = None;
                }
                _ => {}
            }
        }
        if let Some(a) = open {
            out.insert((start + a) * cluster, (start + n) * cluster);
        }
        if !more {
            return Ok(out);
        }
        if n == 0 {
            return refused("Windows does not say what of a volume is in use");
        }
        from = start + n;
    }
}

// where on its volume a file lies; none if there is no such file
fn lies(path: &str, cluster: u64) -> Result<Option<RangeSet>> {
    let f = match std::fs::File::options().access_mode(FILE_READ_ATTRIBUTES).open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let (mut out, mut from) = (RangeSet::new(), 0u64);
    loop {
        let (b, more) = match control(&f, FSCTL_GET_RETRIEVAL_POINTERS, &from.to_le_bytes(), 64 << 10) {
            Ok(x) => x,
            // it lies in its record, or is empty
            Err(e) if e.raw_os_error() == Some(ERROR_HANDLE_EOF as i32) => return Ok(Some(out)),
            Err(e) => return Err(e.into()),
        };
        let count = num(&b, 0)? as u32;
        let mut at = num(&b, 8)?;
        for i in 0..count as usize {
            let (next, lcn) = (num(&b, 16 + 16 * i)?, num(&b, 24 + 16 * i)?);
            // a hole lies nowhere
            if lcn != u64::MAX {
                out.insert(lcn * cluster, (lcn + next - at) * cluster);
            }
            at = next;
        }
        if !more {
            return Ok(Some(out));
        }
        from = at;
    }
}

// the length of a cluster of a mounted filesystem: sectors in one, bytes in each
fn cluster(root: &str) -> Result<u64> {
    let (mut sectors, mut bytes, mut a, mut b) = (0, 0, 0, 0);
    // SAFETY: a name that ends, and four numbers to fill
    if unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceW(wide(root).as_ptr(), &mut sectors, &mut bytes, &mut a, &mut b) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(sectors as u64 * bytes as u64)
}

#[repr(C)]
struct Unknown {
    query: usize,
    add: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct AsyncTable {
    unknown: Unknown,
    cancel: usize,
    wait: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    status: unsafe extern "system" fn(*mut c_void, *mut HRESULT, *mut i32) -> HRESULT,
}

type Begins = unsafe extern "system" fn(*mut c_void, *mut *mut *const AsyncTable) -> HRESULT;
type Plain = unsafe extern "system" fn(*mut c_void) -> HRESULT;

// IVssBackupComponents. What is not used here is only a place in the table
#[repr(C)]
struct Table {
    unknown: Unknown,
    writer_components: [usize; 2],
    initialize_for_backup: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
    set_backup_state: unsafe extern "system" fn(*mut c_void, bool, bool, i32, bool) -> HRESULT,
    for_restore: [usize; 2],
    gather_writer_metadata: Begins,
    writer_metadata: [usize; 2],
    free_writer_metadata: Plain,
    add_component: usize,
    prepare_for_backup: Begins,
    abort_backup: Plain,
    to_backup_complete: [usize; 11],
    backup_complete: Begins,
    to_set_context: [usize; 7],
    set_context: usize,
    start_snapshot_set: unsafe extern "system" fn(*mut c_void, *mut GUID) -> HRESULT,
    add_to_snapshot_set: unsafe extern "system" fn(*mut c_void, *const u16, GUID, *mut GUID) -> HRESULT,
    do_snapshot_set: Begins,
    delete_import_break: [usize; 3],
    get_snapshot_properties: unsafe extern "system" fn(*mut c_void, GUID, *mut Properties) -> HRESULT,
    query: usize,
    is_volume_supported: unsafe extern "system" fn(*mut c_void, GUID, *const u16, *mut i32) -> HRESULT,
}

#[repr(C)]
struct Properties {
    id: GUID,
    set: GUID,
    count: i32,
    device: *mut u16,
    names: [*mut u16; 5],
    provider: GUID,
    attributes: i32,
    time: i64,
    status: i32,
}

#[link(name = "vssapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateVssBackupComponentsInternal(out: *mut *mut *const Table) -> HRESULT;
    fn VssFreeSnapshotPropertiesInternal(p: *mut Properties);
}

const NO_GUID: GUID = GUID { data1: 0, data2: 0, data3: 0, data4: [0; 8] };
// a backup that no other backup program's history knows of
const COPY: i32 = 5;
const ASYNC_FINISHED: HRESULT = 0x0004_230a;

fn check(what: &str, hr: HRESULT) -> Result<()> {
    if hr >= 0 {
        return Ok(());
    }
    refused(format!("Windows made no snapshot of its volumes ({what}: {})", match hr as u32 {
        0x8007_0005 => "it takes an administrator".to_string(),
        0x8004_2316 => "another backup is just making one; try again in a minute".into(),
        0x8004_231f => "there is not enough free space on a volume for it".into(),
        0x8004_2313 | 0x8004_2314 => "a volume was too busy".into(),
        0x8004_2317 => "a volume has as many as it can have".into(),
        code => format!("{code:#010x}"),
    }))
}

// COM on this thread
struct Com;
impl Com {
    fn begin() -> Result<Self> {
        // SAFETY: undone when this is dropped, on the same thread, as this is not
        // sent to another (`Shadow` has a raw pointer)
        let hr = unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32) };
        if hr == RPC_E_CHANGED_MODE {
            return refused("a snapshot of the volumes is not made on a window's thread");
        }
        check("COM", hr)?;
        // so that the writers may answer. It is said once in a program, and
        // whoever said it before did (an error then)
        // SAFETY: nothing but numbers
        unsafe { CoInitializeSecurity(std::ptr::null_mut(), -1, std::ptr::null(), std::ptr::null(), 6, 3, std::ptr::null(), 0, std::ptr::null()) };
        Ok(Com)
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: begun by `begin`, on this thread
        unsafe { CoUninitialize() };
    }
}

// A set of snapshots; they go with it
struct Set {
    at: *mut *const Table,
    made: bool,
    _com: Com,
}

impl Set {
    fn table(&self) -> &Table {
        // SAFETY: a live object, whose first word points to its table
        unsafe { &**self.at }
    }

    fn this(&self) -> *mut c_void {
        self.at.cast()
    }

    // starts something, and waits for its end
    fn wait(&self, what: &str, begins: Begins) -> Result<()> {
        let mut a: *mut *const AsyncTable = std::ptr::null_mut();
        // SAFETY: a method of this object, that hands out another one, which is
        // let go once it has said how it ended
        unsafe {
            check(what, begins(self.this(), &mut a))?;
            let mut ended = 0;
            let waited = ((**a).wait)(a.cast(), u32::MAX);
            let asked = ((**a).status)(a.cast(), &mut ended, std::ptr::null_mut());
            ((**a).unknown.release)(a.cast());
            check(what, waited)?;
            check(what, asked)?;
            check(what, ended)?;
            if ended != ASYNC_FINISHED {
                return refused(format!("Windows made no snapshot of its volumes ({what} was broken off)"));
            }
        }
        Ok(())
    }

    // one snapshot of each of these volumes, all of the same moment: the devices
    // they are read from
    fn make(names: &[&str]) -> Result<(Self, Vec<String>)> {
        let com = Com::begin()?;
        let mut at = std::ptr::null_mut();
        // SAFETY: hands out an object, let go when `Set` is dropped
        check("begin", unsafe { CreateVssBackupComponentsInternal(&mut at) })?;
        let mut s = Set { at, made: false, _com: com };
        let t = s.this();
        // SAFETY: methods of this object as its table has them, with strings that
        // end and places to write to that live as long as the call
        let ids = unsafe {
            check("initialize", (s.table().initialize_for_backup)(t, std::ptr::null()))?;
            check("state", (s.table().set_backup_state)(t, false, true, COPY, false))?;
            s.wait("writers", s.table().gather_writer_metadata)?;
            check("writers", (s.table().free_writer_metadata)(t))?;
            let mut set = NO_GUID;
            check("set", (s.table().start_snapshot_set)(t, &mut set))?;
            let mut ids = Vec::new();
            for n in names {
                let mut id = NO_GUID;
                check(n, (s.table().add_to_snapshot_set)(t, wide(n).as_ptr(), NO_GUID, &mut id))?;
                ids.push(id);
            }
            ids
        };
        s.wait("prepare", s.table().prepare_for_backup)?;
        s.wait("snapshot", s.table().do_snapshot_set)?;
        s.made = true;
        let mut devices = Vec::new();
        for id in ids {
            // SAFETY: filled by the call, and what it points to let go by the other
            unsafe {
                let mut p: Properties = std::mem::zeroed();
                check("properties", (s.table().get_snapshot_properties)(t, id, &mut p))?;
                let n = (0..).take_while(|i| *p.device.add(*i) != 0).count();
                devices.push(String::from_utf16_lossy(std::slice::from_raw_parts(p.device, n)));
                VssFreeSnapshotPropertiesInternal(&mut p);
            }
        }
        Ok((s, devices))
    }

    fn supported(name: &str) -> Result<bool> {
        let com = Com::begin()?;
        let mut at = std::ptr::null_mut();
        // SAFETY: as in `make`
        unsafe {
            check("begin", CreateVssBackupComponentsInternal(&mut at))?;
            let s = Set { at, made: false, _com: com };
            check("initialize", (s.table().initialize_for_backup)(s.this(), std::ptr::null()))?;
            let mut yes = 0;
            check(name, (s.table().is_volume_supported)(s.this(), NO_GUID, wide(name).as_ptr(), &mut yes))?;
            Ok(yes != 0)
        }
    }
}

impl Drop for Set {
    fn drop(&mut self) {
        // the writers are told that it is over
        if self.made {
            let _ = self.wait("end", self.table().backup_complete);
        } else {
            // SAFETY: a method of this object
            unsafe { (self.table().abort_backup)(self.this()) };
        }
        // SAFETY: the last use of it; its snapshots go with it
        unsafe { (self.table().unknown.release)(self.this()) };
    }
}

/// A disk of this computer to save
pub struct Wanted<'a> {
    /// as in `\\.\PhysicalDrive0`
    pub number: u32,
    pub serial: &'a str,
    pub model: &'a str,
}

/// The disks at one moment, for as long as this lives
pub struct Shadow {
    /// one for each that was asked for, in their order
    pub disks: Vec<Pieced>,
    /// what of them is not in there, and why (`computer::Computer::not_saved`)
    pub left_out: Vec<(String, String)>,
    // dropped after the disks, which are read from its snapshots
    _set: Option<Set>,
}

// files whose content is another computer's or another start's: they come back
// as long as they were, and empty
const EMPTY: [(&str, &str); 3] = [
    ("pagefile.sys", "what Windows had moved out of memory is not kept"),
    ("swapfile.sys", "what Windows had moved out of memory is not kept"),
    ("hiberfil.sys", "a sleeping computer's memory is not kept: it starts anew"),
];

impl Shadow {
    pub fn new(wanted: &[Wanted]) -> Result<Self> {
        let mut on: Vec<(usize, Volume)> = Vec::new();
        for v in volumes()? {
            let Some(at) = wanted.iter().position(|w| v.parts.iter().any(|p| p.0 == w.number)) else { continue };
            // a dynamic disk or a storage pool: its parts mean nothing apart
            if v.parts.len() != 1 {
                return refused(format!("a volume of {} {} lies in several parts, which cannot be saved whole yet; its folders can", wanted[at].model, wanted[at].serial));
            }
            if ["NTFS", "ReFS"].contains(&v.fs.as_str()) {
                if !Set::supported(&v.name)? {
                    return refused(format!("Windows makes no snapshot of a volume on {} {}", wanted[at].model, wanted[at].serial));
                }
                on.push((at, v));
            }
        }
        let (set, devices) = match &on[..] {
            // nothing on them but what is read twice
            [] => (None, vec![]),
            _ => Set::make(&on.iter().map(|(_, v)| v.name.as_str()).collect::<Vec<_>>()).map(|(s, d)| (Some(s), d))?,
        };
        let mut pieces: Vec<Vec<Piece>> = wanted.iter().map(|_| vec![]).collect();
        let mut left_out = Vec::new();
        for ((at, v), device) in on.iter().zip(&devices) {
            let dev = Device::volume(device)?;
            let root = format!("{device}\\");
            let cluster = cluster(&root)?;
            // free then, and free now: what was only on its way to being used is
            // free in neither
            let now = std::fs::File::open(v.name.trim_end_matches('\\'))?;
            let mut free = free(&dev.file, cluster)?.intersection(&self::free(&now, cluster)?);
            for (name, why) in EMPTY {
                if let Some(r) = lies(&format!("{root}{name}"), cluster)? {
                    free.union(&r);
                    left_out.push((name.to_string(), why.to_string()));
                }
            }
            // no longer than what it is a snapshot of
            if dev.size > v.parts[0].2 {
                return refused("a volume's snapshot is longer than the volume");
            }
            pieces[*at].push(Piece { start: v.parts[0].1, dev: Box::new(dev), free });
        }
        let disks = wanted.iter().zip(pieces).map(|(w, p)| Pieced::new(Box::new(Device::open(&format!("\\\\.\\PhysicalDrive{}", w.number))?), p)).collect::<Result<Vec<_>>>()?;
        Ok(Shadow { disks, left_out, _set: set })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // the places of the methods, by vsbackup.h
    #[test]
    fn the_table_is_laid_out_as_windows_has_it() {
        let word = size_of::<usize>();
        for (at, place) in [
            (std::mem::offset_of!(Table, initialize_for_backup), 5),
            (std::mem::offset_of!(Table, set_backup_state), 6),
            (std::mem::offset_of!(Table, gather_writer_metadata), 9),
            (std::mem::offset_of!(Table, free_writer_metadata), 12),
            (std::mem::offset_of!(Table, prepare_for_backup), 14),
            (std::mem::offset_of!(Table, abort_backup), 15),
            (std::mem::offset_of!(Table, backup_complete), 27),
            (std::mem::offset_of!(Table, set_context), 35),
            (std::mem::offset_of!(Table, start_snapshot_set), 36),
            (std::mem::offset_of!(Table, add_to_snapshot_set), 37),
            (std::mem::offset_of!(Table, do_snapshot_set), 38),
            (std::mem::offset_of!(Table, get_snapshot_properties), 42),
            (std::mem::offset_of!(Table, is_volume_supported), 44),
        ] {
            assert_eq!(at / word, place);
        }
        assert_eq!(std::mem::offset_of!(AsyncTable, wait) / word, 4);
        assert_eq!((std::mem::offset_of!(Properties, device), size_of::<Properties>()), (40, 128));
    }
}
