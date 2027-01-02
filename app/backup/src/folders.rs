// Folder backups on Windows, macOS and Linux (device-backups.md, What a
// backup is, Folders; Taking an image, Macs): the chosen folders read live,
// file by file. A file whose size or times changed while it was read is read
// again, up to three times, and named in the backup's report if it never
// held still. A file unchanged since the parent backup (size and times) is not
// read: its chunks are pinned to this upload again. What was chosen and could
// not be backed up is named in the backup's record. Never backed up:
// the app's own storage folder and the Commonty drive's folder; on a Mac
// also what Time Machine leaves out (its standard list, caches, items marked
// with `com_apple_backup_excludeItem`).

use crate::progress::Progress;
use crate::store::Sink;
use commonty_backup::check::Expect;
use commonty_backup::snapshot::{commit, BackupKind, FolderRoot, Snapshot};
use commonty_backup::store::{BackupStore, ChunkRef};
use commonty_backup::tree::{read_tree, Content, Entry, Kind, TreeWriter};
use commonty_backup::{Error, Result};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

pub const REREADS: u32 = 3;
// A file written to while the parent backup ran, or this shortly before, may
// have changed again without its times showing it (FAT counts in 2 s): it is
// read again
const TICK_NS: i64 = 3_000_000_000;

// folder names a Mac's Time Machine leaves out wherever they are
const MAC_ANYWHERE: &[&str] = &[".Spotlight-V100", ".fseventsd", ".Trashes", ".TemporaryItems", ".DocumentRevisions-V100", ".MobileBackups"];
// and below a home folder
const MAC_HOME: &[&str] = &["Library/Caches", "Library/Logs", ".Trash", "Library/Application Support/MobileSync/Backup"];
const MAC_EXCLUDE_ATTR: &str = "com.apple.metadata:com_apple_backup_excludeItem";

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub folders: Vec<PathBuf>,
    // the app's storage folder, the drive's folder
    pub exclude: Vec<PathBuf>,
    pub mac: bool,
    pub home: Option<PathBuf>,
}

impl Plan {
    fn excluded(&self, p: &Path) -> bool {
        if self.exclude.iter().any(|x| p.starts_with(x)) {
            return true;
        }
        if !self.mac {
            return false;
        }
        if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| MAC_ANYWHERE.contains(&n)) {
            return true;
        }
        if let Some(h) = &self.home {
            if MAC_HOME.iter().any(|x| p.starts_with(h.join(x))) {
                return true;
            }
        }
        marked_excluded(p)
    }
}

#[cfg(target_os = "macos")]
fn marked_excluded(p: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let (Ok(path), Ok(name)) = (std::ffi::CString::new(p.as_os_str().as_bytes()), std::ffi::CString::new(MAC_EXCLUDE_ATTR)) else {
        return false;
    };
    // SAFETY: both are NUL-terminated; a null buffer asks only the size
    let n = unsafe { libc::getxattr(path.as_ptr(), name.as_ptr(), std::ptr::null_mut(), 0, 0, libc::XATTR_NOFOLLOW) };
    n >= 0
}

#[cfg(not(target_os = "macos"))]
fn marked_excluded(_: &Path) -> bool {
    let _ = MAC_EXCLUDE_ATTR;
    false
}

// one file or folder as the scan found it
#[derive(Clone, Debug)]
pub struct Node {
    pub path: PathBuf,
    pub entry: Entry,
    pub children: Vec<Node>,
    // inode and device, to know a file unchanged since the parent
    pub ino: u64,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub roots: Vec<Node>,
    // when it began, by this device's clock
    pub began: u64,
    pub files: u64,
    pub bytes: u64,
    // what could not be read: path and why
    pub unreadable: Vec<(PathBuf, String)>,
}

fn name_bytes(p: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        p.file_name().map_or_else(|| p.as_os_str().as_bytes().to_vec(), |n| n.as_bytes().to_vec())
    }
    #[cfg(not(unix))]
    {
        p.file_name().map_or_else(|| p.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned()).into_bytes()
    }
}

pub fn path_bytes(p: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        p.as_os_str().as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        p.to_string_lossy().into_owned().into_bytes()
    }
}

// a time before 1970, or none, is 0: such a file is never taken as unchanged
fn ns(t: std::io::Result<std::time::SystemTime>) -> i64 {
    t.ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos().min(i64::MAX as u128) as i64)
}

// an entry from what the system says of the file, without reading it
pub fn entry_of(p: &Path, m: &std::fs::Metadata) -> (Entry, u64) {
    let ft = m.file_type();
    let kind = if ft.is_dir() {
        Kind::Dir
    } else if ft.is_symlink() {
        Kind::Symlink
    } else {
        Kind::File
    };
    let mut e = Entry::new(&name_bytes(p), kind);
    e.size = if kind == Kind::File { m.len() } else { 0 };
    e.mtime_ns = ns(m.modified());
    e.atime_ns = ns(m.accessed());
    e.btime_ns = m.created().ok().map(|t| ns(Ok(t)));
    #[cfg(not(unix))]
    let ino = 0;
    #[cfg(unix)]
    let ino = {
        use std::os::unix::fs::MetadataExt;
        e.mode = m.mode();
        e.uid = m.uid();
        e.gid = m.gid();
        e.ctime_ns = m.ctime().saturating_mul(1_000_000_000).saturating_add(m.ctime_nsec());
        let id = m.ino() ^ m.dev().rotate_left(32);
        if kind == Kind::File && m.nlink() > 1 {
            e.hardlink = Some(id);
        }
        e.xattrs = xattrs(p);
        id
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        e.win_attributes = m.file_attributes();
        // only a file is gone by it, and it takes opening
        e.ctime_ns = if kind == Kind::File { told_of(p).map_or(0, |f| changed_at(&f)) } else { e.mtime_ns };
    }
    if kind == Kind::Symlink {
        if let Ok(t) = std::fs::read_link(p) {
            e.content = Content::Link(path_bytes(&t));
        }
    }
    (e, ino)
}

// A file opened only to ask of it: nothing of it is read or fetched, and a
// program that has it to itself is no hindrance
#[cfg(windows)]
fn told_of(p: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES};
    std::fs::File::options().access_mode(FILE_READ_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(p)
}

// When Windows last saw anything of the file change. Programs that set the time
// of a file's last writing back leave this one as it is. 0: not known, as on a
// FAT disk
#[cfg(windows)]
fn changed_at(f: &std::fs::File) -> i64 {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{FileBasicInfo, GetFileInformationByHandleEx, FILE_BASIC_INFO};
    // 1601 to 1970, in the system's steps of 100 ns
    const EPOCH: i64 = 116_444_736_000_000_000;
    let mut info = FILE_BASIC_INFO::default();
    // SAFETY: an open file's handle, and a structure of the size told
    let told = unsafe { GetFileInformationByHandleEx(f.as_raw_handle(), FileBasicInfo, (&raw mut info).cast(), size_of::<FILE_BASIC_INFO>() as u32) };
    if told == 0 { 0 } else { info.ChangeTime.saturating_sub(EPOCH).max(0).saturating_mul(100) }
}

#[cfg(unix)]
fn xattrs(p: &Path) -> Vec<(Vec<u8>, Vec<u8>)> {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(p.as_os_str().as_bytes()) else { return vec![] };
    #[cfg(target_vendor = "apple")]
    let list = |buf: *mut libc::c_char, n: usize| unsafe { libc::listxattr(path.as_ptr(), buf, n, libc::XATTR_NOFOLLOW) };
    #[cfg(not(target_vendor = "apple"))]
    let list = |buf: *mut libc::c_char, n: usize| unsafe { libc::llistxattr(path.as_ptr(), buf, n) };
    #[cfg(target_vendor = "apple")]
    let get = |name: *const libc::c_char, buf: *mut libc::c_void, n: usize| unsafe { libc::getxattr(path.as_ptr(), name, buf, n, 0, libc::XATTR_NOFOLLOW) };
    #[cfg(not(target_vendor = "apple"))]
    let get = |name: *const libc::c_char, buf: *mut libc::c_void, n: usize| unsafe { libc::lgetxattr(path.as_ptr(), name, buf, n) };
    let n = list(std::ptr::null_mut(), 0);
    if n <= 0 {
        return vec![];
    }
    let mut names = vec![0u8; n as usize];
    let n = list(names.as_mut_ptr().cast(), names.len());
    if n <= 0 {
        return vec![];
    }
    names.truncate(n as usize);
    let mut out = Vec::new();
    for name in names.split(|b| *b == 0).filter(|n| !n.is_empty()) {
        let Ok(c) = std::ffi::CString::new(name) else { continue };
        let size = get(c.as_ptr(), std::ptr::null_mut(), 0);
        if size < 0 {
            continue;
        }
        let mut v = vec![0u8; size as usize];
        let got = get(c.as_ptr(), v.as_mut_ptr().cast(), v.len());
        if got < 0 {
            continue;
        }
        v.truncate(got as usize);
        out.push((name.to_vec(), v));
    }
    out.sort();
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

pub fn scan(plan: &Plan, progress: &Progress) -> Scan {
    let mut s = Scan { began: crate::now(), ..Scan::default() };
    for f in &plan.folders {
        match std::fs::symlink_metadata(f) {
            Ok(m) if m.is_dir() => {
                if plan.exclude.iter().any(|x| f.starts_with(x)) {
                    s.unreadable.push((f.clone(), "Commonty's own folder".into()));
                    continue;
                }
                let (entry, ino) = entry_of(f, &m);
                let mut root = Node { path: f.clone(), entry, children: vec![], ino };
                walk(plan, &mut root, &mut s, progress);
                s.roots.push(root);
            }
            Ok(_) => s.unreadable.push((f.clone(), "not a folder".into())),
            Err(e) => s.unreadable.push((f.clone(), e.to_string())),
        }
    }
    s
}

fn walk(plan: &Plan, node: &mut Node, s: &mut Scan, progress: &Progress) {
    let rd = match std::fs::read_dir(&node.path) {
        Ok(r) => r,
        Err(e) => {
            s.unreadable.push((node.path.clone(), e.to_string()));
            return;
        }
    };
    let mut kids: Vec<PathBuf> = Vec::new();
    for d in rd {
        match d {
            Ok(d) => kids.push(d.path()),
            // the rest of the folder is not known
            Err(e) => {
                s.unreadable.push((node.path.clone(), format!("not all of it could be listed: {e}")));
                break;
            }
        }
    }
    kids.sort();
    let mut names = std::collections::HashSet::new();
    for p in kids {
        if progress.stop.load(Relaxed) {
            return;
        }
        if plan.excluded(&p) {
            continue;
        }
        let m = match std::fs::symlink_metadata(&p) {
            Ok(m) => m,
            Err(e) => {
                s.unreadable.push((p, e.to_string()));
                continue;
            }
        };
        let ft = m.file_type();
        if !(ft.is_dir() || ft.is_file() || ft.is_symlink()) {
            // sockets, pipes, devices: not data
            continue;
        }
        let (entry, ino) = entry_of(&p, &m);
        if ft.is_symlink() && !matches!(entry.content, Content::Link(_)) {
            s.unreadable.push((p, "the link could not be read".into()));
            continue;
        }
        // on Windows a name that is not text can come out as another's
        if !names.insert(entry.name.clone()) {
            s.unreadable.push((p, "its name cannot be told from another's".into()));
            continue;
        }
        let mut n = Node { path: p, entry, children: vec![], ino };
        if ft.is_dir() {
            walk(plan, &mut n, s, progress);
        } else if ft.is_file() {
            s.files += 1;
            s.bytes += m.len();
            progress.files_total.fetch_add(1, Relaxed);
            progress.read_total.fetch_add(m.len(), Relaxed);
        }
        node.children.push(n);
    }
}

// The parent backup's files by path, to skip what did not change
#[derive(Default)]
pub struct ParentIndex {
    files: HashMap<Vec<u8>, Entry>,
    // files last changed after this may have changed again while it was read
    sure_before: i64,
}

impl ParentIndex {
    pub fn read(store: &dyn BackupStore, parent: &Snapshot) -> Result<ParentIndex> {
        let mut map = HashMap::new();
        for r in &parent.roots {
            commonty_backup::tree::walk(store, &r.tree, &mut |names, e| {
                if e.kind == Kind::File {
                    let mut p = r.path.clone();
                    for n in names {
                        p.push(b'/');
                        p.extend_from_slice(n);
                    }
                    map.insert(p, e.clone());
                }
                Ok(())
            })?;
        }
        let began = i64::try_from(parent.started).unwrap_or(0).saturating_mul(1_000_000_000);
        Ok(ParentIndex { files: map, sure_before: began.saturating_sub(TICK_NS) })
    }
    fn same(&self, key: &[u8], now: &Entry) -> Option<&Entry> {
        let old = self.files.get(key)?;
        let same = old.size == now.size && old.mtime_ns == now.mtime_ns && old.ctime_ns == now.ctime_ns;
        // where the system tells no time of change, it is read every time
        let sure = old.mtime_ns > 0 && old.ctime_ns > 0 && old.mtime_ns.max(old.ctime_ns) < self.sure_before;
        (same && sure && matches!(old.content, Content::Chunks(_))).then_some(old)
    }
}

pub struct Outcome {
    // what was left out is in `left_out`: changed every time it was read, or
    // unreadable
    pub snapshot: Snapshot,
    pub new_bytes: u64,
}

struct Counting<'a, R> {
    inner: R,
    progress: &'a Progress,
}

impl<R: Read> Read for Counting<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if !self.progress.wait_go() {
            // not Interrupted, which readers take as "try again"
            return Err(std::io::Error::other("stopped"));
        }
        let n = self.inner.read(buf)?;
        self.progress.read.fetch_add(n as u64, Relaxed);
        self.progress.uploaded.fetch_add(n as u64, Relaxed);
        Ok(n)
    }
}

fn unchanged(a: &std::fs::Metadata, b: &std::fs::Metadata) -> bool {
    a.len() == b.len() && ns(a.modified()) == ns(b.modified()) && {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            (a.ctime(), a.ctime_nsec()) == (b.ctime(), b.ctime_nsec())
        }
        #[cfg(not(unix))]
        {
            true
        }
    }
}

// the same, by what the file's own times do not tell on this system
fn still(_f: &std::fs::File, _ctime: i64) -> bool {
    #[cfg(windows)]
    {
        changed_at(_f) == _ctime
    }
    #[cfg(not(windows))]
    {
        true
    }
}

// Opened as itself: not what a link that took its place points to, and
// without waiting on a pipe that did
fn open(p: &Path) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::File::options();
    o.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let f = o.open(p)?;
    if !f.metadata()?.is_file() {
        return Err(std::io::Error::other("no longer a file"));
    }
    Ok(f)
}

struct Backup<'a, S: Sink> {
    store: &'a mut S,
    session: String,
    progress: &'a Progress,
    parent: &'a ParentIndex,
    left_out: Vec<(Vec<u8>, String)>,
    new_bytes: u64,
    files: u64,
    bytes: u64,
}

impl<S: Sink> Backup<'_, S> {
    // a file read live: read again while it changes under the reader
    fn file(&mut self, key: &[u8], n: &Node) -> Result<Option<Entry>> {
        if let Some(old) = self.parent.same(key, &n.entry) {
            let Content::Chunks(refs) = &old.content else { unreachable!() };
            if self.store.pin(&self.session, refs)?.iter().all(|k| *k) {
                self.progress.read.fetch_add(n.entry.size, Relaxed);
                self.progress.files.fetch_add(1, Relaxed);
                let mut e = n.entry.clone();
                e.content = old.content.clone();
                return Ok(Some(e));
            }
        }
        let mut why = String::new();
        for _ in 0..REREADS {
            // the file opened is the file told of, whatever takes its name
            let (f, before) = match open(&n.path).and_then(|f| f.metadata().map(|m| (f, m))) {
                Ok(o) => o,
                Err(e) => {
                    why = e.to_string();
                    break;
                }
            };
            #[allow(unused_mut)]
            let (mut entry, _) = entry_of(&n.path, &before);
            #[cfg(windows)]
            {
                entry.ctime_ns = changed_at(&f);
            }
            let ctime = entry.ctime_ns;
            let read_before = self.progress.read.load(Relaxed);
            let up_before = self.progress.uploaded.load(Relaxed);
            let got = TreeWriter::new(self.store, &self.session).file(entry, &mut Counting { inner: &f, progress: self.progress });
            if !self.progress.wait_go() {
                return Err(Error::Refused("stopped".into()));
            }
            let after = f.metadata().ok();
            match got {
                Ok(e) if after.as_ref().is_some_and(|a| unchanged(&before, a)) && still(&f, ctime) => {
                    self.new_bytes += e.size;
                    self.progress.files.fetch_add(1, Relaxed);
                    return Ok(Some(e));
                }
                Ok(_) => why = "changed while it was read".into(),
                Err(Error::Refused(w)) => why = w,
                Err(Error::Io(e)) => {
                    why = e.to_string();
                    break;
                }
                Err(e) => return Err(e),
            }
            // read again: the bars go back to where this read started
            self.progress.read.store(read_before, Relaxed);
            self.progress.uploaded.store(up_before, Relaxed);
        }
        self.left_out.push((path_bytes(&n.path), why));
        self.progress.read.fetch_add(n.entry.size, Relaxed);
        self.progress.files.fetch_add(1, Relaxed);
        Ok(None)
    }

    fn dir(&mut self, key: &[u8], n: &Node) -> Result<Vec<Entry>> {
        let mut out = Vec::with_capacity(n.children.len());
        for c in &n.children {
            let mut k = key.to_vec();
            k.push(b'/');
            k.extend_from_slice(&c.entry.name);
            match c.entry.kind {
                Kind::File => {
                    if let Some(e) = self.file(&k, c)? {
                        self.files += 1;
                        self.bytes += e.size;
                        out.push(e);
                    }
                }
                Kind::Dir => {
                    let kids = self.dir(&k, c)?;
                    out.push(TreeWriter::new(self.store, &self.session).dir(c.entry.clone(), kids)?);
                }
                _ => out.push(c.entry.clone()),
            }
        }
        Ok(out)
    }
}

// Backs the scanned folders up and commits the backup. Returns the
// committed snapshot and what was left out.
pub fn back_up<S: Sink>(store: &mut S, device: &str, time: u64, scanned: &Scan, parent: Option<&Snapshot>, on_demand: bool, progress: &Progress) -> Result<Outcome> {
    // a scan that was stopped lacks what it did not come to, and does not say so
    if progress.stop.load(Relaxed) {
        return Err(Error::Refused("stopped".into()));
    }
    // before anything is read: the next backup goes by it
    let started = scanned.began;
    let index = match parent {
        // one that cannot be read, damaged or its box away, keeps no later
        // backup from being made: every file is read then
        Some(p) => ParentIndex::read(store, p).unwrap_or_else(|e| {
            eprintln!("backups: every file is read, as the backup before cannot be: {e}");
            ParentIndex::default()
        }),
        None => ParentIndex::default(),
    };
    progress.set_phase(1);
    // what is new to upload: the files not as they were in the parent
    let mut fresh = 0;
    fn count(n: &Node, key: &[u8], index: &ParentIndex, fresh: &mut u64) {
        for c in &n.children {
            let mut k = key.to_vec();
            k.push(b'/');
            k.extend_from_slice(&c.entry.name);
            match c.entry.kind {
                Kind::File if index.same(&k, &c.entry).is_none() => *fresh += c.entry.size,
                Kind::Dir => count(c, &k, index, fresh),
                _ => {}
            }
        }
    }
    for r in &scanned.roots {
        count(r, &path_bytes(&r.path), &index, &mut fresh);
    }
    progress.upload_total.store(fresh, Relaxed);
    let session = store.begin()?;
    let mut b = Backup { store, session: session.clone(), progress, parent: &index, left_out: scanned.unreadable.iter().map(|(p, why)| (path_bytes(p), why.clone())).collect(), new_bytes: 0, files: 0, bytes: 0 };
    let mut snap = Snapshot::new(device, &time.to_string(), BackupKind::Folders);
    snap.started = started;
    snap.on_demand = on_demand;
    snap.parent = parent.map(|p| p.time.clone());
    let result = (|| -> Result<()> {
        for r in &scanned.roots {
            let key = path_bytes(&r.path);
            let (f0, b0) = (b.files, b.bytes);
            let kids = b.dir(&key, r)?;
            let tree = TreeWriter::new(b.store, &b.session).root(kids)?;
            snap.roots.push(FolderRoot { path: key, tree, files: b.files - f0, bytes: b.bytes - b0 });
        }
        Ok(())
    })();
    // a stop keeps the session for a resume: dedup skips what went up
    result?;
    snap.scanned_files = b.files;
    snap.scanned_bytes = b.bytes;
    snap.took_secs = crate::now().saturating_sub(started);
    snap.left_out = b.left_out;
    let new_bytes = b.new_bytes;
    progress.set_phase(2);
    let expect = Expect { files: Some(snap.scanned_files), bytes: Some(snap.scanned_bytes), volumes: vec![] };
    commit(store, &session, &mut snap, &expect, crate::now())?;
    Ok(Outcome { snapshot: snap, new_bytes })
}

// what a scan of the folders adds up to, without reading any file
pub fn sizes(folders: &[PathBuf], plan: &Plan) -> Vec<(String, u64)> {
    folders
        .iter()
        .map(|f| {
            let one = Plan { folders: vec![f.clone()], ..plan.clone() };
            let s = scan(&one, &Progress::default());
            (f.display().to_string(), s.bytes)
        })
        .collect()
}

// Up to `want` bytes of the folders' files, a megabyte from here and there,
// for the compression estimate (device-backups.md, The size first)
pub fn sample(scanned: &Scan, want: u64) -> Vec<u8> {
    let mut files: Vec<(&Path, u64)> = Vec::new();
    fn gather<'a>(n: &'a Node, out: &mut Vec<(&'a Path, u64)>) {
        for c in &n.children {
            match c.entry.kind {
                Kind::File if c.entry.size > 0 => out.push((&c.path, c.entry.size)),
                Kind::Dir => gather(c, out),
                _ => {}
            }
        }
    }
    for r in &scanned.roots {
        gather(r, &mut files);
    }
    let total: u64 = files.iter().map(|f| f.1).sum();
    if total == 0 {
        return vec![];
    }
    let piece = commonty_backup::estimate::SAMPLE_PIECE;
    let step = (total / (want / piece).max(1)).max(1);
    let mut out = Vec::new();
    let mut next = 0u64;
    let mut at = 0u64;
    for (p, size) in files {
        while next < at + size && (out.len() as u64) < want {
            let off = next - at;
            if let Ok(mut f) = std::fs::File::open(p) {
                use std::io::{Seek, SeekFrom};
                if f.seek(SeekFrom::Start(off)).is_ok() {
                    let mut buf = Vec::new();
                    let _ = f.take(piece).read_to_end(&mut buf);
                    out.extend_from_slice(&buf);
                }
            }
            next += step;
        }
        at += size;
    }
    out
}

pub fn chunks_of(e: &Entry) -> &[ChunkRef] {
    match &e.content {
        Content::Chunks(c) => c,
        _ => &[],
    }
}

// a folder of a backup, by the names below its root
pub fn list_dir(store: &dyn BackupStore, root: &FolderRoot, names: &[Vec<u8>]) -> Result<Vec<Entry>> {
    let mut refs = root.tree.clone();
    for n in names {
        let e = named(read_tree(store, &refs)?, n).ok_or_else(|| Error::Refused("no such folder in this backup".into()))?;
        let Content::Tree(t) = e.content else { return Err(Error::Refused("not a folder".into())) };
        refs = t;
    }
    read_tree(store, &refs)
}

// one entry of a backup, by its names below the root
pub fn find(store: &dyn BackupStore, root: &FolderRoot, names: &[Vec<u8>]) -> Result<Option<Entry>> {
    let Some((last, dirs)) = names.split_last() else { return Ok(None) };
    let list = list_dir(store, root, dirs)?;
    Ok(named(list, last))
}

// The page has names as text: one that is not text comes back as the page
// showed it, and is found when only one entry shows so
fn named(list: Vec<Entry>, name: &[u8]) -> Option<Entry> {
    if let Some(i) = list.iter().position(|e| e.name == name) {
        return list.into_iter().nth(i);
    }
    let mut shown = list.into_iter().filter(|e| String::from_utf8_lossy(&e.name).as_bytes() == name);
    let one = shown.next();
    if shown.next().is_some() { None } else { one }
}

/// A file of a backup as a stream, a chunk in memory at a time, each checked
/// against its keyed name
pub struct FileReader<'a> {
    store: &'a dyn BackupStore,
    left: std::vec::IntoIter<ChunkRef>,
    chunk: std::io::Cursor<Vec<u8>>,
}

pub fn reader<'a>(store: &'a dyn BackupStore, e: &Entry) -> FileReader<'a> {
    FileReader { store, left: chunks_of(e).to_vec().into_iter(), chunk: std::io::Cursor::default() }
}

impl Read for FileReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let n = self.chunk.read(buf)?;
            if n > 0 || buf.is_empty() {
                return Ok(n);
            }
            let Some(next) = self.left.next() else { return Ok(0) };
            self.chunk = std::io::Cursor::new(commonty_backup::store::get_verified(self.store, &next).map_err(std::io::Error::other)?);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MemSink;
    use commonty_backup::snapshot::load;

    fn write(p: &Path, data: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, data).unwrap();
    }

    fn data(seed: u8, n: usize) -> Vec<u8> {
        let mut x = seed as u64 | 1;
        (0..n).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).collect()
    }

    // files last written well before the backup: a day ago, times and all
    fn settled(p: &Path) {
        let ago = std::time::SystemTime::now() - std::time::Duration::from_secs(86_400);
        for d in std::fs::read_dir(p).unwrap() {
            let d = d.unwrap().path();
            if d.is_dir() {
                settled(&d);
            } else {
                std::fs::File::options().write(true).open(&d).unwrap().set_modified(ago).unwrap();
            }
        }
    }

    // a scan as it would be a while later: the change times, which no program
    // can set, are then long past
    fn later(mut s: Scan) -> Scan {
        s.began += 60;
        s
    }

    fn tree() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        write(&d.path().join("docs/a.txt"), b"hello");
        write(&d.path().join("docs/big.bin"), &data(1, 3 << 20));
        write(&d.path().join("pics/x.jpg"), &data(2, 70_000));
        write(&d.path().join("storage/key"), b"never");
        settled(d.path());
        d
    }

    #[test]
    fn folders_back_up_and_skip_the_apps_own_storage() {
        let d = tree();
        let plan = Plan { folders: vec![d.path().to_path_buf()], exclude: vec![d.path().join("storage")], ..Plan::default() };
        let p = Progress::default();
        let s = scan(&plan, &p);
        assert_eq!(s.files, 3);
        let mut store = MemSink::new();
        let out = back_up(&mut store, "a1", 100, &s, None, true, &p).unwrap();
        assert!(out.snapshot.left_out.is_empty(), "{:?}", out.snapshot.left_out);
        let snap = load(&store, "a1", "100").unwrap();
        assert_eq!(snap.roots.len(), 1);
        let root = &snap.roots[0];
        assert_eq!((root.files, root.bytes), (3, 5 + (3 << 20) + 70_000));
        let top: Vec<_> = list_dir(&store, root, &[]).unwrap().into_iter().map(|e| String::from_utf8(e.name).unwrap()).collect();
        assert_eq!(top, ["docs", "pics"]);
        let big = find(&store, root, &[b"docs".to_vec(), b"big.bin".to_vec()]).unwrap().unwrap();
        let mut back = Vec::new();
        commonty_backup::tree::read_file(&store, &big, &mut back).unwrap();
        assert_eq!(back, data(1, 3 << 20));
        back.clear();
        reader(&store, &big).read_to_end(&mut back).unwrap();
        assert_eq!(back, data(1, 3 << 20));
        assert_eq!(p.read.load(Relaxed), p.read_total.load(Relaxed));
    }

    #[test]
    fn a_second_backup_reads_only_what_changed() {
        let d = tree();
        let plan = Plan { folders: vec![d.path().to_path_buf()], ..Plan::default() };
        let mut store = MemSink::new();
        let p = Progress::default();
        back_up(&mut store, "a1", 100, &later(scan(&plan, &p)), None, true, &p).unwrap();
        let first = load(&store, "a1", "100").unwrap();
        let up = store.mem.uploaded;
        write(&d.path().join("docs/a.txt"), b"hello again");
        let p2 = Progress::default();
        let s2 = scan(&plan, &p2);
        let out = back_up(&mut store, "a1", 200, &s2, Some(&first), false, &p2).unwrap();
        // only a.txt was read again
        assert_eq!(out.new_bytes, 11);
        assert_eq!(p2.upload_total.load(Relaxed), 11);
        assert!(store.mem.uploaded - up < 4096, "{}", store.mem.uploaded - up);
        assert_eq!(out.snapshot.parent.as_deref(), Some("100"));
    }

    #[test]
    fn a_file_changed_after_the_scan_is_stored_as_read() {
        let d = tree();
        let plan = Plan { folders: vec![d.path().to_path_buf()], ..Plan::default() };
        let p = Progress::default();
        let s = scan(&plan, &p);
        write(&d.path().join("docs/a.txt"), b"hello, longer now");
        std::fs::remove_file(d.path().join("pics/x.jpg")).unwrap();
        let mut store = MemSink::new();
        let out = back_up(&mut store, "a1", 300, &s, None, true, &p).unwrap();
        // gone since the scan: named, and the backup still commits
        let left = &load(&store, "a1", "300").unwrap().left_out;
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!(left[0].0, path_bytes(&d.path().join("pics").join("x.jpg")));
        let root = &out.snapshot.roots[0];
        let a = find(&store, root, &[b"docs".to_vec(), b"a.txt".to_vec()]).unwrap().unwrap();
        let mut back = Vec::new();
        commonty_backup::tree::read_file(&store, &a, &mut back).unwrap();
        assert_eq!(back, b"hello, longer now");
    }

    #[test]
    fn mac_leaves_out_what_time_machine_does() {
        let d = tempfile::tempdir().unwrap();
        write(&d.path().join("Library/Caches/c"), b"x");
        write(&d.path().join("Documents/.Spotlight-V100/i"), b"x");
        write(&d.path().join("Documents/letter.pdf"), b"keep");
        let plan = Plan { folders: vec![d.path().to_path_buf()], mac: true, home: Some(d.path().to_path_buf()), ..Plan::default() };
        let s = scan(&plan, &Progress::default());
        assert_eq!(s.files, 1);
        let plain = Plan { mac: false, ..plan };
        assert_eq!(scan(&plain, &Progress::default()).files, 3);
    }

    // a store that fails every writing step from the n-th on, the way a crash or a lost
    // connection ends a backup between two steps; what was written stays
    struct Cut {
        inner: MemSink,
        left: Option<usize>,
        steps: usize,
    }
    impl Cut {
        fn step(&mut self) -> commonty_backup::Result<()> {
            self.steps += 1;
            match self.left {
                Some(0) => Err(commonty_backup::Error::Store("cut".into())),
                Some(n) => {
                    self.left = Some(n - 1);
                    Ok(())
                }
                None => Ok(()),
            }
        }
    }
    impl BackupStore for Cut {
        fn name(&self, d: &[u8]) -> commonty_backup::store::ChunkId { self.inner.name(d) }
        fn has(&self, id: &commonty_backup::store::ChunkId) -> bool { self.inner.has(id) }
        fn put_chunk(&mut self, s: &str, d: &[u8]) -> commonty_backup::Result<commonty_backup::store::ChunkRef> { self.step()?; self.inner.put_chunk(s, d) }
        fn fetch(&self, id: &commonty_backup::store::ChunkId, s: usize) -> commonty_backup::Result<Option<Vec<u8>>> { self.inner.fetch(id, s) }
        fn put_record(&mut self, d: &str, t: &str, b: &[u8]) -> commonty_backup::Result<()> { self.step()?; self.inner.put_record(d, t, b) }
        fn get_record(&self, d: &str, t: &str) -> commonty_backup::Result<Vec<u8>> { self.inner.get_record(d, t) }
        fn list_records(&self, d: &str) -> commonty_backup::Result<Vec<String>> { self.inner.list_records(d) }
        fn delete_record(&mut self, d: &str, t: &str) -> commonty_backup::Result<()> { self.step()?; self.inner.delete_record(d, t) }
        fn put_check(&mut self, d: &str, t: &str, c: &commonty_backup::snapshot::CheckRecord) -> commonty_backup::Result<()> { self.step()?; self.inner.put_check(d, t, c) }
        fn checks(&self, d: &str, t: &str) -> commonty_backup::Result<Vec<commonty_backup::snapshot::CheckRecord>> { self.inner.checks(d, t) }
        fn unpin(&mut self, s: &str) -> commonty_backup::Result<()> { self.inner.unpin(s) }
        fn verify_from_boxes(&self, ids: &[commonty_backup::store::ChunkId]) -> commonty_backup::Result<Vec<commonty_backup::store::ChunkCheck>> { self.inner.verify_from_boxes(ids) }
        fn forget(&mut self, id: &commonty_backup::store::ChunkId) -> commonty_backup::Result<()> { self.inner.forget(id) }
    }
    impl Sink for Cut {
        fn pin(&mut self, session: &str, refs: &[commonty_backup::store::ChunkRef]) -> commonty_backup::Result<Vec<bool>> { self.inner.pin(session, refs) }
        fn begin(&mut self) -> commonty_backup::Result<String> { self.inner.begin() }
        fn abort(&mut self, session: &str) -> commonty_backup::Result<()> { self.inner.abort(session) }
    }

    // every file of the tree, read back out of the backup, equals the file on disk
    fn restored_equals(d: &std::path::Path, store: &dyn BackupStore, snap: &Snapshot) {
        let root = &snap.roots[0];
        for rel in ["docs/a.txt", "docs/big.bin", "pics/x.jpg"] {
            let names: Vec<Vec<u8>> = rel.split('/').map(|n| n.as_bytes().to_vec()).collect();
            let e = find(store, root, &names).unwrap().unwrap_or_else(|| panic!("{rel} missing"));
            let mut back = Vec::new();
            commonty_backup::tree::read_file(store, &e, &mut back).unwrap();
            assert_eq!(back, std::fs::read(d.join(rel)).unwrap(), "{rel}");
        }
    }

    // A backup cut at any step is never listed; the next one goes on from what is stored
    // and, finished, restores every file as it was
    #[test]
    fn a_backup_cut_at_any_step_is_never_listed_and_the_next_restores_everything() {
        let d = tree();
        let plan = Plan { folders: vec![d.path().to_path_buf()], exclude: vec![d.path().join("storage")], ..Plan::default() };
        // the steps a whole backup takes
        let all = {
            let mut c = Cut { inner: MemSink::new(), left: None, steps: 0 };
            let p = Progress::default();
            back_up(&mut c, "a1", 100, &scan(&plan, &p), None, true, &p).unwrap();
            c.steps
        };
        assert!(all > 4, "{all}");
        for n in 0..all {
            let mut c = Cut { inner: MemSink::new(), left: Some(n), steps: 0 };
            let p = Progress::default();
            let first = back_up(&mut c, "a1", 100, &scan(&plan, &p), None, true, &p);
            assert!(first.is_err(), "cut at step {n} of {all} still finished");
            assert!(c.inner.mem.records.is_empty(), "cut at step {n}: a half backup is listed");
            // the connection is back: the same backup again, over what is stored
            c.left = None;
            let p2 = Progress::default();
            let out = back_up(&mut c, "a1", 100, &scan(&plan, &p2), None, true, &p2).unwrap_or_else(|e| panic!("cut at step {n}: {e}"));
            assert_eq!(c.inner.mem.records.len(), 1, "cut at step {n}");
            restored_equals(d.path(), &c, &out.snapshot);
        }
    }

    // A file written in the very moment it was backed up can change again with
    // the same times; the next backup must not take it as unchanged
    #[test]
    fn a_file_written_while_the_backup_ran_is_read_again() {
        let d = tree();
        let f = d.path().join("docs/a.txt");
        let plan = Plan { folders: vec![d.path().to_path_buf()], ..Plan::default() };
        let mut store = MemSink::new();
        let p = Progress::default();
        let mut s = scan(&plan, &p);
        write(&f, b"first");
        let out = back_up(&mut store, "a1", 100, &s, None, true, &p).unwrap();
        // the same size and times, other bytes: as within one tick of the clock
        write(&f, b"other");
        s = scan(&plan, &p);
        let mut old = out.snapshot;
        let now = s.roots[0].children.iter().find(|n| n.entry.name == b"docs").unwrap().children[0].entry.clone();
        let mut kids = list_dir(&store, &old.roots[0], &[b"docs".to_vec()]).unwrap();
        let a = kids.iter_mut().find(|e| e.name == b"a.txt").unwrap();
        (a.mtime_ns, a.ctime_ns) = (now.mtime_ns, now.ctime_ns);
        let mut top = list_dir(&store, &old.roots[0], &[]).unwrap();
        let i = top.iter().position(|e| e.name == b"docs").unwrap();
        top[i] = TreeWriter::new(&mut store, "t").dir(top[i].clone(), kids).unwrap();
        old.roots[0].tree = TreeWriter::new(&mut store, "t").root(top).unwrap();
        let next = back_up(&mut store, "a1", 200, &s, Some(&old), true, &p).unwrap();
        restored_equals(d.path(), &store, &next.snapshot);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_or_a_pipe_that_took_a_files_place_is_not_read() {
        let d = tree();
        let plan = Plan { folders: vec![d.path().to_path_buf()], ..Plan::default() };
        let p = Progress::default();
        let s = scan(&plan, &p);
        let (a, x) = (d.path().join("docs/a.txt"), d.path().join("pics/x.jpg"));
        std::fs::remove_file(&a).unwrap();
        std::os::unix::fs::symlink(d.path().join("storage/key"), &a).unwrap();
        std::fs::remove_file(&x).unwrap();
        let c = std::ffi::CString::new(x.to_str().unwrap()).unwrap();
        // SAFETY: a NUL-terminated path
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let mut store = MemSink::new();
        let out = back_up(&mut store, "a1", 100, &s, None, true, &p).unwrap();
        assert_eq!(out.snapshot.left_out.len(), 2, "{:?}", out.snapshot.left_out);
        assert!(find(&store, &out.snapshot.roots[0], &[b"docs".to_vec(), b"a.txt".to_vec()]).unwrap().is_none());
    }

    #[test]
    fn a_chosen_folder_that_is_gone_is_named_in_the_backup() {
        let d = tree();
        let gone = d.path().join("not there");
        let plan = Plan { folders: vec![d.path().join("docs"), gone.clone()], ..Plan::default() };
        let p = Progress::default();
        let mut store = MemSink::new();
        back_up(&mut store, "a1", 100, &scan(&plan, &p), None, true, &p).unwrap();
        let left = load(&store, "a1", "100").unwrap().left_out;
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].0, path_bytes(&gone));
    }

    #[test]
    fn a_stopped_backup_commits_nothing() {
        let d = tree();
        let plan = Plan { folders: vec![d.path().to_path_buf()], ..Plan::default() };
        let p = Progress::default();
        let s = scan(&plan, &p);
        p.stop.store(true, Relaxed);
        let mut store = MemSink::new();
        assert!(back_up(&mut store, "a1", 100, &s, None, true, &p).is_err());
        assert!(store.mem.records.is_empty());
    }

    // Stopped during the scan, which then lacks folders, with every file so far
    // as it was: nothing is read, and so nothing else asked for the stop
    #[test]
    fn a_backup_stopped_during_the_scan_commits_nothing_though_all_is_unchanged() {
        let d = tree();
        let plan = Plan { folders: vec![d.path().to_path_buf()], ..Plan::default() };
        let p = Progress::default();
        let mut store = MemSink::new();
        let mut s = scan(&plan, &p);
        // made long enough ago that times are gone by
        s.began += 60;
        let first = back_up(&mut store, "a1", 100, &s, None, true, &p).unwrap().snapshot;
        let mut part = scan(&plan, &p);
        part.roots[0].children.truncate(1);
        p.stop.store(true, Relaxed);
        assert!(back_up(&mut store, "a1", 200, &part, Some(&first), true, &p).is_err());
        assert_eq!(store.mem.records.len(), 1);
    }

    // Other bytes of the same size, and the time of the last change set back, as
    // some programs do: the system's own change time tells
    #[test]
    fn a_file_changed_and_its_time_set_back_is_read_again() {
        let d = tree();
        let f = d.path().join("docs/a.txt");
        let plan = Plan { folders: vec![d.path().to_path_buf()], ..Plan::default() };
        let p = Progress::default();
        let mut store = MemSink::new();
        write(&f, b"first");
        let time = std::fs::metadata(&f).unwrap().modified().unwrap();
        let mut s = scan(&plan, &p);
        s.began += 60;
        let first = back_up(&mut store, "a1", 100, &s, None, true, &p).unwrap().snapshot;
        std::thread::sleep(std::time::Duration::from_millis(50));
        write(&f, b"other");
        std::fs::File::options().write(true).open(&f).unwrap().set_modified(time).unwrap();
        assert_eq!(std::fs::metadata(&f).unwrap().modified().unwrap(), time);
        let next = back_up(&mut store, "a1", 200, &scan(&plan, &p), Some(&first), true, &p).unwrap();
        restored_equals(d.path(), &store, &next.snapshot);
        // one that nothing happened to is still not read again
        assert_eq!(next.new_bytes, 5);
    }

    #[test]
    fn the_sample_is_spread_over_the_files() {
        let d = tree();
        let plan = Plan { folders: vec![d.path().to_path_buf()], ..Plan::default() };
        let s = scan(&plan, &Progress::default());
        let got = sample(&s, 2 << 20);
        assert!(!got.is_empty() && got.len() as u64 <= (2 << 20) + (1 << 20));
    }
}
