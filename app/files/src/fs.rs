//! The folder on `/dev/fuse`, for reading. Listings come from memory; a file's
//! bytes chunk by chunk from this device or the boxes, each held to its name
//! by storage before a byte is handed out. Everything held is the sitting's:
//! while locked nothing lists or opens, and what is asked meanwhile is refused
use crate::tree::{Node, Tree, FILES, ROOT};
use crate::APP;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_storage::client::{Client, FilePlan};
use fuser::{Errno, FileAttr, FileHandle, FileType, Filesystem, FopenFlags, Generation, INodeNo, LockOwner, OpenFlags, ReplyAttr, ReplyData, ReplyDirectory, ReplyEmpty, ReplyEntry, ReplyOpen, Request};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsStr;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};
use zeroize::Zeroizing;

// the kernel asks for names and attributes again after this
const TTL: Duration = Duration::from_secs(1);
// the most reads wait for a chunk, from the first of them on: the kernel asks
// again for what failed, and for each program after the other
const WAIT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 20 });
// and while none answers
const WAIT_OFFLINE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 3 });
// opened chunks kept for the reads that follow
const MOST_KEPT: u64 = 64 << 20;

pub(crate) type Res<T> = Result<T, Errno>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

type Bytes = Arc<Zeroizing<Vec<u8>>>;

// one fetch of a chunk, for all who ask for it
#[derive(Default)]
struct Chunk {
    got: Mutex<Option<Res<Bytes>>>,
    asked: OnceLock<Instant>,
    here: Condvar,
}

impl Chunk {
    fn put(&self, r: Res<Bytes>) {
        lock(&self.got).get_or_insert(r);
        self.here.notify_all();
    }
}

// a fetch that ends without an answer failed
struct Fetching(Arc<Chunk>);
impl Drop for Fetching {
    fn drop(&mut self) {
        self.0.put(Err(Errno::EIO));
    }
}

struct Open {
    plan: Arc<FilePlan>,
    attr: FileAttr,
    times: u64,
}

#[derive(Default)]
struct Held {
    view: Option<(Arc<Client>, Arc<Tree>)>,
    // the storage is not looked at again before
    until: Option<Instant>,
    open: HashMap<u64, Open>,
    // by file and first byte, the one read last at the back
    chunks: VecDeque<((u64, u64), u64, Arc<Chunk>)>,
}

impl OfSitting for Held {
    const APP: &'static str = APP;
}

impl Held {
    // the chunk, and whether it is to be fetched
    fn chunk(&mut self, at: (u64, u64), len: u64) -> (Arc<Chunk>, bool) {
        let had = self.chunks.iter().position(|c| c.0 == at).and_then(|i| self.chunks.remove(i));
        let new = had.is_none();
        let c = had.unwrap_or_else(|| (at, len, Arc::default()));
        let chunk = c.2.clone();
        self.chunks.push_back(c);
        while self.chunks.len() > 1 && self.chunks.iter().map(|c| c.1).sum::<u64>() > MOST_KEPT {
            self.chunks.pop_front();
        }
        (chunk, new)
    }

    // whether the chunk just before `start` was read
    fn in_order(&self, ino: u64, start: u64) -> bool {
        self.chunks.iter().any(|((i, s), len, _)| *i == ino && s + len == start)
    }
}

pub(crate) struct Fs {
    device: Device,
    /// the files whose bytes the kernel may have
    pub(crate) read: Mutex<HashSet<u64>>,
    owner: (u32, u32),
}

impl Fs {
    pub fn new(device: &Device) -> Fs {
        use std::os::unix::fs::MetadataExt;
        let owner = std::fs::metadata("/proc/self").map_or((0, 0), |m| (m.uid(), m.gid()));
        Fs { device: device.clone(), read: Mutex::default(), owner }
    }

    fn sitting(&self) -> Res<Sitting> {
        self.device.this_sitting().ok_or(Errno::EACCES)
    }

    // the folder as storage has it now; never an empty one while it is not known
    fn tree(&self) -> Res<(Sitting, Arc<Client>, Arc<Tree>)> {
        let s = self.sitting()?;
        let held = s.memory(|h: &mut Held| (h.view.clone(), h.until)).ok_or(Errno::EACCES)?;
        if let (Some((c, t)), Some(until)) = &held {
            if Instant::now() < *until {
                return Ok((s, c.clone(), t.clone()));
            }
        }
        let c = self.device.read_copy().map_err(|_| Errno::EACCES)?;
        let began = Instant::now();
        let t = match held.0 {
            Some((had, t)) if Arc::ptr_eq(&had, &c) => t,
            _ => Arc::new(Tree::of(&c)),
        };
        // a large library changing all the time does not keep the device busy
        let until = Instant::now() + (began.elapsed() * 10).max(TTL);
        s.memory(|h: &mut Held| (h.view, h.until) = (Some((c.clone(), t.clone())), Some(until))).ok_or(Errno::EACCES)?;
        Ok((s, c, t))
    }

    // files 0600 so that a copy made from here can be written; the mount
    // refuses every change
    fn attr(&self, ino: u64, file: Option<(u64, u64)>) -> FileAttr {
        let (size, time) = file.unwrap_or_default();
        let at = UNIX_EPOCH.checked_add(Duration::from_secs(time)).unwrap_or(UNIX_EPOCH);
        FileAttr {
            ino: INodeNo(ino),
            size,
            blocks: size.div_ceil(512),
            atime: at,
            mtime: at,
            ctime: at,
            crtime: at,
            kind: if file.is_some() { FileType::RegularFile } else { FileType::Directory },
            perm: if file.is_some() { 0o600 } else { 0o700 },
            nlink: 1,
            uid: self.owner.0,
            gid: self.owner.1,
            rdev: 0,
            blksize: 4096,
            flags: 0,
        }
    }

    fn attr_of(&self, ino: u64, n: &Node) -> FileAttr {
        match n {
            Node::Folder(_) => self.attr(ino, None),
            Node::File { size, time, .. } => self.attr(ino, Some((*size, *time))),
        }
    }

    pub fn getattr(&self, ino: u64) -> Res<FileAttr> {
        // there while locked too
        if ino == ROOT || ino == FILES {
            return Ok(self.attr(ino, None));
        }
        let (s, _, t) = self.tree()?;
        match t.get(ino) {
            Some(n) => Ok(self.attr_of(ino, n)),
            // replaced or gone since it was opened
            None => s.memory(|h: &mut Held| h.open.get(&ino).map(|o| o.attr)).flatten().ok_or(Errno::ENOENT),
        }
    }

    pub fn lookup(&self, parent: u64, name: &OsStr) -> Res<FileAttr> {
        if parent == ROOT {
            return if name == "Files" { self.getattr(FILES) } else { Err(Errno::ENOENT) };
        }
        let (_, _, t) = self.tree()?;
        let Some(Node::Folder(kids)) = t.get(parent) else { return Err(Errno::ENOENT) };
        let ino = *name.to_str().and_then(|n| kids.get(n)).ok_or(Errno::ENOENT)?;
        t.get(ino).map(|n| self.attr_of(ino, n)).ok_or(Errno::ENOENT)
    }

    pub fn readdir(&self, ino: u64) -> Res<Vec<(u64, FileType, String)>> {
        let mut out = vec![(ino, FileType::Directory, ".".into()), (ROOT, FileType::Directory, "..".into())];
        if ino == ROOT {
            out.push((FILES, FileType::Directory, "Files".into()));
            return Ok(out);
        }
        let (_, _, t) = self.tree()?;
        let Some(Node::Folder(kids)) = t.get(ino) else { return Err(Errno::ENOENT) };
        out.extend(kids.iter().map(|(name, i)| (*i, if matches!(t.get(*i), Some(Node::File { .. })) { FileType::RegularFile } else { FileType::Directory }, name.clone())));
        Ok(out)
    }

    // refused when it is opened: most programs take a listing that fails
    // later for an empty folder
    pub fn opendir(&self, ino: u64) -> Res<()> {
        if ino == ROOT { Ok(()) } else { self.tree().map(drop) }
    }

    pub fn open(&self, ino: u64) -> Res<()> {
        self.plan(ino, 1).map(drop)
    }

    // how the file is read; the plan it was opened with, or after a lock a new
    // one, while the file is still the same
    fn plan(&self, ino: u64, times: u64) -> Res<(Sitting, Arc<FilePlan>)> {
        let s = self.sitting()?;
        let had = s.memory(|h: &mut Held| h.open.get_mut(&ino).map(|o| {
            o.times += times;
            o.plan.clone()
        }));
        if let Some(plan) = had.ok_or(Errno::EACCES)? {
            return Ok((s, plan));
        }
        let (s, c, t) = self.tree()?;
        let Some(n @ Node::File { name, .. }) = t.get(ino) else { return Err(Errno::ESTALE) };
        let plan = c.plan(name).map_err(|_| Errno::EIO)?;
        let attr = self.attr_of(ino, n);
        s.memory(|h: &mut Held| h.open.entry(ino).or_insert(Open { plan: plan.clone(), attr, times: 0 }).times += times.max(1)).ok_or(Errno::EACCES)?;
        Ok((s, plan))
    }

    pub fn release(&self, ino: u64) {
        let Ok(s) = self.sitting() else { return };
        s.memory(|h: &mut Held| {
            if let Some(o) = h.open.get_mut(&ino) {
                o.times = o.times.saturating_sub(1);
                if o.times == 0 {
                    h.open.remove(&ino);
                }
            }
        });
    }

    fn fetch(&self, s: &Sitting, ino: u64, plan: &Arc<FilePlan>, (start, len): (u64, u64)) -> Res<Arc<Chunk>> {
        let (chunk, new) = s.memory(|h: &mut Held| h.chunk((ino, start), len)).ok_or(Errno::EACCES)?;
        if new {
            let (to, plan) = (Fetching(chunk.clone()), plan.clone());
            let begun = self.device.behind(APP, move |s| match plan.range(start, len) {
                Ok(b) => to.0.put(Ok(Arc::new(Zeroizing::new(b)))),
                Err(e) => {
                    eprintln!("files: a chunk not read: {e}");
                    // asked again by the next read
                    s.memory(|h: &mut Held| h.chunks.retain(|c| !Arc::ptr_eq(&c.2, &to.0)));
                }
            });
            if !begun {
                return Err(Errno::EACCES);
            }
        }
        Ok(chunk)
    }

    fn wait_for(&self, s: &Sitting, chunk: &Chunk) -> Res<Bytes> {
        let until = *chunk.asked.get_or_init(Instant::now) + if self.device.online.offline() { WAIT_OFFLINE } else { WAIT };
        let mut got = lock(&chunk.got);
        loop {
            if !s.now() {
                return Err(Errno::EACCES);
            }
            if let Some(r) = &*got {
                return r.clone();
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Errno::EIO);
            }
            got = chunk.here.wait_timeout(got, left.min(Duration::from_millis(50))).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// [offset, offset+size) of a file
    pub fn read(&self, ino: u64, offset: u64, size: u32) -> Res<Vec<u8>> {
        let (s, plan) = self.plan(ino, 0)?;
        let mut out = Vec::with_capacity(size as usize);
        while out.len() < size as usize {
            let at = offset + out.len() as u64;
            let Some((start, len)) = plan.chunk_at(at) else { break };
            let chunk = self.fetch(&s, ino, &plan, (start, len))?;
            // read in order: the next one is on its way meanwhile
            if s.memory(|h: &mut Held| h.in_order(ino, start)) == Some(true) {
                if let Some(next) = plan.chunk_at(start + len) {
                    let _ = self.fetch(&s, ino, &plan, next);
                }
            }
            let bytes = self.wait_for(&s, &chunk)?;
            let from = (at - start) as usize;
            let to = bytes.len().min(from + size as usize - out.len());
            out.extend_from_slice(bytes.get(from..to).filter(|b| !b.is_empty()).ok_or(Errno::EIO)?);
        }
        // known to `forget` before the sitting is asked for the last time: what
        // the kernel gets of this one is taken back at the lock
        lock(&self.read).insert(ino);
        if s.now() { Ok(out) } else { Err(Errno::EACCES) }
    }
}

pub(crate) struct Fuse(pub Arc<Fs>);

impl Filesystem for Fuse {
    fn lookup(&self, _: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
        match self.0.lookup(parent.0, name) {
            Ok(a) => reply.entry(&TTL, &a, Generation(0)),
            Err(e) => reply.error(e),
        }
    }

    fn getattr(&self, _: &Request, ino: INodeNo, _: Option<FileHandle>, reply: ReplyAttr) {
        match self.0.getattr(ino.0) {
            Ok(a) => reply.attr(&TTL, &a),
            Err(e) => reply.error(e),
        }
    }

    fn open(&self, _: &Request, ino: INodeNo, _: OpenFlags, _: bool, reply: ReplyOpen) {
        match self.0.open(ino.0) {
            // a number is one version's: what the kernel has of it is right
            Ok(()) => reply.opened(FileHandle(0), FopenFlags::FOPEN_KEEP_CACHE),
            Err(e) => reply.error(e),
        }
    }

    // behind: a slow box never holds up a listing
    fn read(&self, _: &Request, ino: INodeNo, _: FileHandle, offset: u64, size: u32, _: OpenFlags, _: Option<LockOwner>, reply: ReplyData) {
        let fs = self.0.clone();
        if fs.device.this_sitting().is_none() {
            return reply.error(Errno::EACCES);
        }
        self.0.device.behind(APP, move |_| match fs.read(ino.0, offset, size) {
            Ok(b) => reply.data(&b),
            Err(e) => reply.error(e),
        });
    }

    fn release(&self, _: &Request, ino: INodeNo, _: FileHandle, _: OpenFlags, _: Option<LockOwner>, _: bool, reply: ReplyEmpty) {
        self.0.release(ino.0);
        reply.ok();
    }

    fn opendir(&self, _: &Request, ino: INodeNo, _: OpenFlags, reply: ReplyOpen) {
        match self.0.opendir(ino.0) {
            Ok(()) => reply.opened(FileHandle(0), FopenFlags::empty()),
            Err(e) => reply.error(e),
        }
    }

    fn readdir(&self, _: &Request, ino: INodeNo, _: FileHandle, offset: u64, mut reply: ReplyDirectory) {
        match self.0.readdir(ino.0) {
            Ok(all) => {
                for (i, (ino, kind, name)) in all.into_iter().enumerate().skip(offset as usize) {
                    if reply.add(INodeNo(ino), i as u64 + 1, kind, name) {
                        break;
                    }
                }
                reply.ok();
            }
            Err(e) => reply.error(e),
        }
    }
}
