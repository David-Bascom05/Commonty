// Trees, as restic's: a directory is a record listing its entries in name
// order, itself cut into chunks like a file, so a subtree that did not change
// is the same chunks again. The image's file index is the same kind of tree,
// its files naming where their bytes lie in the image's streams.

use crate::enc::{Reader, Writer};
use crate::store::{get_verified, put_bytes, put_stream, read_refs, write_refs, BackupStore, ChunkId, ChunkRef};
use crate::{corrupt, Error, Result};
use std::collections::BTreeSet;
use std::io::{Read, Write};

const MAGIC: &[u8] = b"commonty-tree";
const VERSION: u16 = 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    File,
    Dir,
    Symlink,
    CharDevice,
    BlockDevice,
    Fifo,
}

impl Kind {
    fn code(self) -> u8 {
        match self {
            Kind::File => 1,
            Kind::Dir => 2,
            Kind::Symlink => 3,
            Kind::CharDevice => 4,
            Kind::BlockDevice => 5,
            Kind::Fifo => 6,
        }
    }
    fn from_code(c: u8) -> Result<Self> {
        Ok(match c {
            1 => Kind::File,
            2 => Kind::Dir,
            3 => Kind::Symlink,
            4 => Kind::CharDevice,
            5 => Kind::BlockDevice,
            6 => Kind::Fifo,
            _ => return corrupt("unknown entry kind"),
        })
    }
}

// where a range of a file's bytes lies in an image's streams
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ImageLoc {
    pub stream: u32,
    pub offset: u64,
    pub len: u64,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum Content {
    #[default]
    None,
    // a file's data, holes left out
    Chunks(Vec<ChunkRef>),
    // a directory's tree record
    Tree(Vec<ChunkRef>),
    Link(Vec<u8>),
    // device nodes are recorded, never read
    Device { major: u32, minor: u32 },
    // a file in an image's file index, its data ranges in file order
    Image(Vec<ImageLoc>),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    pub name: Vec<u8>,
    pub kind: Kind,
    pub size: u64,
    pub mtime_ns: i64,
    pub atime_ns: i64,
    pub ctime_ns: i64,
    pub btime_ns: Option<i64>,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    // name order; Linux capabilities and SELinux labels (security.*), macOS
    // resource forks and Finder info (com.apple.*) are kept here
    pub xattrs: Vec<(Vec<u8>, Vec<u8>)>,
    // POSIX ACLs in their xattr form
    pub acl_access: Vec<u8>,
    pub acl_default: Vec<u8>,
    // Windows: file attributes and the security descriptor
    pub win_attributes: u32,
    pub security: Vec<u8>,
    // chattr flags on Linux, st_flags on macOS
    pub flags: u64,
    // entries with the same group are one file with several names
    pub hardlink: Option<u64>,
    // APFS clones: entries with the same group come back as clones
    pub clone_of: Option<u64>,
    // holes as (offset, length), in order; the data chunks leave them out
    pub sparse: Vec<(u64, u64)>,
    pub content: Content,
}

impl Entry {
    pub fn new(name: &[u8], kind: Kind) -> Self {
        Entry {
            name: name.to_vec(),
            kind,
            size: 0,
            mtime_ns: 0,
            atime_ns: 0,
            ctime_ns: 0,
            btime_ns: None,
            mode: if kind == Kind::Dir { 0o755 } else { 0o644 },
            uid: 0,
            gid: 0,
            xattrs: vec![],
            acl_access: vec![],
            acl_default: vec![],
            win_attributes: 0,
            security: vec![],
            flags: 0,
            hardlink: None,
            clone_of: None,
            sparse: vec![],
            content: Content::None,
        }
    }

    pub fn data_len(&self) -> u64 {
        self.size - self.sparse.iter().map(|h| h.1).sum::<u64>()
    }

    fn write(&self, w: &mut Writer) {
        w.bytes(&self.name).u8(self.kind.code()).u64(self.size);
        w.i64(self.mtime_ns).i64(self.atime_ns).i64(self.ctime_ns);
        w.opt(&self.btime_ns, |w, t| {
            w.i64(*t);
        });
        w.u32(self.mode).u32(self.uid).u32(self.gid);
        w.list(&self.xattrs, |w, (k, v)| {
            w.bytes(k).bytes(v);
        });
        w.bytes(&self.acl_access).bytes(&self.acl_default);
        w.u32(self.win_attributes).bytes(&self.security).u64(self.flags);
        w.opt(&self.hardlink, |w, g| {
            w.u64(*g);
        });
        w.opt(&self.clone_of, |w, g| {
            w.u64(*g);
        });
        w.list(&self.sparse, |w, (o, l)| {
            w.u64(*o).u64(*l);
        });
        match &self.content {
            Content::None => {
                w.u8(0);
            }
            Content::Chunks(c) => {
                w.u8(1);
                write_refs(w, c);
            }
            Content::Tree(c) => {
                w.u8(2);
                write_refs(w, c);
            }
            Content::Link(t) => {
                w.u8(3).bytes(t);
            }
            Content::Device { major, minor } => {
                w.u8(4).u32(*major).u32(*minor);
            }
            Content::Image(locs) => {
                w.u8(5).list(locs, |w, l| {
                    w.u32(l.stream).u64(l.offset).u64(l.len);
                });
            }
        }
    }

    fn read(r: &mut Reader) -> Result<Self> {
        let name = r.bytes()?;
        let kind = Kind::from_code(r.u8()?)?;
        let size = r.u64()?;
        let (mtime_ns, atime_ns, ctime_ns) = (r.i64()?, r.i64()?, r.i64()?);
        let btime_ns = r.opt(|r| r.i64())?;
        let (mode, uid, gid) = (r.u32()?, r.u32()?, r.u32()?);
        let xattrs = r.list(|r| Ok((r.bytes()?, r.bytes()?)))?;
        let (acl_access, acl_default) = (r.bytes()?, r.bytes()?);
        let win_attributes = r.u32()?;
        let security = r.bytes()?;
        let flags = r.u64()?;
        let hardlink = r.opt(|r| r.u64())?;
        let clone_of = r.opt(|r| r.u64())?;
        let sparse = r.list(|r| Ok((r.u64()?, r.u64()?)))?;
        let content = match r.u8()? {
            0 => Content::None,
            1 => Content::Chunks(read_refs(r)?),
            2 => Content::Tree(read_refs(r)?),
            3 => Content::Link(r.bytes()?),
            4 => Content::Device { major: r.u32()?, minor: r.u32()? },
            5 => Content::Image(r.list(|r| Ok(ImageLoc { stream: r.u32()?, offset: r.u64()?, len: r.u64()? }))?),
            _ => return corrupt("unknown content"),
        };
        Ok(Entry {
            name,
            kind,
            size,
            mtime_ns,
            atime_ns,
            ctime_ns,
            btime_ns,
            mode,
            uid,
            gid,
            xattrs,
            acl_access,
            acl_default,
            win_attributes,
            security,
            flags,
            hardlink,
            clone_of,
            sparse,
            content,
        })
    }
}

fn sorted_unique(entries: &mut [Entry]) -> Result<()> {
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    for w in entries.windows(2) {
        if w[0].name == w[1].name {
            return corrupt("two entries with one name");
        }
    }
    for e in entries.iter_mut() {
        e.xattrs.sort();
        if e.xattrs.windows(2).any(|w| w[0].0 == w[1].0) {
            return corrupt("two extended attributes with one name");
        }
    }
    Ok(())
}

pub fn encode_tree(entries: &mut [Entry]) -> Result<Vec<u8>> {
    sorted_unique(entries)?;
    let mut w = Writer::new();
    w.raw(MAGIC).u16(VERSION);
    w.list(entries, |w, e| e.write(w));
    Ok(w.buf)
}

pub fn decode_tree(b: &[u8]) -> Result<Vec<Entry>> {
    let mut r = Reader::new(b);
    r.magic(MAGIC)?;
    if r.u16()? != VERSION {
        return corrupt("tree record of an unknown version");
    }
    let entries = r.list(Entry::read)?;
    r.done()?;
    if entries.windows(2).any(|w| w[0].name >= w[1].name) {
        return corrupt("tree entries out of order");
    }
    Ok(entries)
}

// builds trees bottom-up: files and subdirectories first, then their parent
pub struct TreeWriter<'a> {
    pub store: &'a mut dyn BackupStore,
    pub session: String,
}

impl<'a> TreeWriter<'a> {
    pub fn new(store: &'a mut dyn BackupStore, session: &str) -> Self {
        TreeWriter { store, session: session.to_string() }
    }

    // `data` gives the file's bytes with its holes (entry.sparse) left out
    pub fn file(&mut self, mut e: Entry, data: &mut dyn Read) -> Result<Entry> {
        let (refs, len) = put_stream(self.store, &self.session, data)?;
        if len != e.data_len() {
            return Err(Error::Refused(format!(
                "{} changed while it was read",
                String::from_utf8_lossy(&e.name)
            )));
        }
        e.content = Content::Chunks(refs);
        Ok(e)
    }

    pub fn dir(&mut self, mut e: Entry, children: Vec<Entry>) -> Result<Entry> {
        e.content = Content::Tree(self.root(children)?);
        Ok(e)
    }

    pub fn root(&mut self, mut children: Vec<Entry>) -> Result<Vec<ChunkRef>> {
        let bytes = encode_tree(&mut children)?;
        put_bytes(self.store, &self.session, &bytes)
    }
}

pub fn read_tree(store: &dyn BackupStore, refs: &[ChunkRef]) -> Result<Vec<Entry>> {
    decode_tree(&crate::store::get_all(store, refs)?)
}

// a file's logical bytes, holes as zeros
pub fn read_file(store: &dyn BackupStore, e: &Entry, out: &mut dyn Write) -> Result<()> {
    let Content::Chunks(refs) = &e.content else {
        return Err(Error::Refused("not a file with data".into()));
    };
    let mut holes = e.sparse.iter().peekable();
    let mut pos = 0u64;
    let zeros = |out: &mut dyn Write, mut n: u64| -> Result<()> {
        let z = [0u8; 65536];
        while n > 0 {
            let k = n.min(z.len() as u64) as usize;
            out.write_all(&z[..k])?;
            n -= k as u64;
        }
        Ok(())
    };
    for c in refs {
        let mut d = &get_verified(store, c)?[..];
        while !d.is_empty() {
            if let Some(&&(ho, hl)) = holes.peek() {
                if ho == pos {
                    zeros(out, hl)?;
                    pos += hl;
                    holes.next();
                    continue;
                }
                let k = ((ho - pos) as usize).min(d.len());
                out.write_all(&d[..k])?;
                pos += k as u64;
                d = &d[k..];
            } else {
                out.write_all(d)?;
                pos += d.len() as u64;
                d = &[];
            }
        }
    }
    for &(ho, hl) in holes {
        if ho != pos {
            return corrupt("hole past the data");
        }
        zeros(out, hl)?;
        pos += hl;
    }
    if pos != e.size {
        return corrupt("file data does not match its size");
    }
    Ok(())
}

// every chunk a tree names: its own records, files' data, subtrees
pub fn tree_chunks(store: &dyn BackupStore, refs: &[ChunkRef], out: &mut BTreeSet<ChunkId>) -> Result<()> {
    out.extend(refs.iter().map(|c| c.id));
    for e in read_tree(store, refs)? {
        match &e.content {
            Content::Chunks(c) => out.extend(c.iter().map(|c| c.id)),
            Content::Tree(c) => tree_chunks(store, c, out)?,
            _ => {}
        }
    }
    Ok(())
}

pub type Visit<'a> = dyn FnMut(&[Vec<u8>], &Entry) -> Result<()> + 'a;

// every entry with its path, depth first, for search, versions and checks
pub fn walk(store: &dyn BackupStore, refs: &[ChunkRef], f: &mut Visit) -> Result<()> {
    fn go(store: &dyn BackupStore, refs: &[ChunkRef], path: &mut Vec<Vec<u8>>, f: &mut Visit) -> Result<()> {
        for e in read_tree(store, refs)? {
            path.push(e.name.clone());
            f(path, &e)?;
            if let Content::Tree(c) = &e.content {
                go(store, c, path, f)?;
            }
            path.pop();
        }
        Ok(())
    }
    go(store, refs, &mut Vec::new(), f)
}

#[derive(Default, Debug)]
pub struct RestoreReport {
    pub files: u64,
    pub bytes: u64,
    // entries not restored, with why (an unsafe name, a device node without root)
    pub skipped: Vec<(String, String)>,
}

// restores a tree below `target`, never outside it: names are checked one at
// a time, nothing is written through an existing link, links are made last
#[cfg(unix)]
pub fn restore_to(store: &dyn BackupStore, refs: &[ChunkRef], target: &std::path::Path) -> Result<RestoreReport> {
    use std::collections::HashMap;
    use std::os::unix::fs::{symlink, OpenOptionsExt, PermissionsExt};
    use std::path::PathBuf;

    let mut report = RestoreReport::default();
    let mut links: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut dir_times: Vec<(PathBuf, i64, i64)> = Vec::new();
    let mut first_of_group: HashMap<u64, PathBuf> = HashMap::new();
    std::fs::create_dir_all(target)?;

    fn ensure_dir(p: &std::path::Path) -> Result<()> {
        match std::fs::symlink_metadata(p) {
            Ok(m) if m.file_type().is_dir() => Ok(()),
            Ok(_) => Err(Error::Refused(format!("{} exists and is not a folder", p.display()))),
            Err(_) => Ok(std::fs::create_dir(p)?),
        }
    }

    let mut todo: Vec<(Vec<Vec<u8>>, Vec<ChunkRef>)> = vec![(vec![], refs.to_vec())];
    while let Some((prefix, refs)) = todo.pop() {
        for e in read_tree(store, &refs)? {
            let mut names = prefix.clone();
            names.push(e.name.clone());
            let shown = names.iter().map(|n| String::from_utf8_lossy(n).into_owned()).collect::<Vec<_>>().join("/");
            let p = match crate::paths::safe_join(target, &names) {
                Ok(p) => p,
                Err(err) => {
                    report.skipped.push((shown, err.to_string()));
                    continue;
                }
            };
            match (&e.kind, &e.content) {
                (Kind::Dir, Content::Tree(c)) => {
                    ensure_dir(&p)?;
                    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(e.mode & 0o7777 | 0o700))?;
                    dir_times.push((p.clone(), e.atime_ns, e.mtime_ns));
                    todo.push((names, c.clone()));
                }
                (Kind::File, _) => {
                    if let Some(g) = e.hardlink {
                        if let Some(first) = first_of_group.get(&g) {
                            std::fs::hard_link(first, &p)?;
                            continue;
                        }
                        first_of_group.insert(g, p.clone());
                    }
                    // O_EXCL|O_NOFOLLOW: never through a link, never over a file
                    let mut f = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .custom_flags(libc::O_NOFOLLOW)
                        .mode(0o600)
                        .open(&p)?;
                    if matches!(e.content, Content::Chunks(_)) {
                        read_file(store, &e, &mut f)?;
                    }
                    f.set_len(e.size)?;
                    f.set_permissions(std::fs::Permissions::from_mode(e.mode & 0o7777))?;
                    set_times(&p, e.atime_ns, e.mtime_ns)?;
                    report.files += 1;
                    report.bytes += e.size;
                }
                (Kind::Symlink, Content::Link(t)) => links.push((p, t.clone())),
                (Kind::Fifo, _) => {
                    let c = std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(p.as_os_str()))
                        .map_err(|_| Error::Refused("NUL in path".into()))?;
                    if unsafe { libc::mkfifo(c.as_ptr(), (e.mode & 0o777) as libc::mode_t) } != 0 {
                        return Err(std::io::Error::last_os_error().into());
                    }
                }
                _ => report.skipped.push((shown, "device nodes are recorded, not restored here".into())),
            }
        }
    }
    for (p, t) in links {
        use std::os::unix::ffi::OsStrExt;
        symlink(std::ffi::OsStr::from_bytes(&t), &p)?;
    }
    for (p, a, m) in dir_times.into_iter().rev() {
        set_times(&p, a, m)?;
    }
    Ok(report)
}

#[cfg(unix)]
fn set_times(p: &std::path::Path, atime_ns: i64, mtime_ns: i64) -> Result<()> {
    let c = std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(p.as_os_str()))
        .map_err(|_| Error::Refused("NUL in path".into()))?;
    let ts = |ns: i64| libc::timespec { tv_sec: ns.div_euclid(1_000_000_000) as _, tv_nsec: ns.rem_euclid(1_000_000_000) as _ };
    let times = [ts(atime_ns), ts(mtime_ns)];
    if unsafe { libc::utimensat(libc::AT_FDCWD, c.as_ptr(), times.as_ptr(), libc::AT_SYMLINK_NOFOLLOW) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MemStore;
    use proptest::prelude::*;

    fn arb_meta() -> impl Strategy<Value = Entry> {
        (
            any::<[i64; 3]>(),
            proptest::option::of(any::<i64>()),
            (any::<u32>(), any::<u32>(), any::<u32>()),
            proptest::collection::btree_map(proptest::collection::vec(any::<u8>(), 1..8), proptest::collection::vec(any::<u8>(), 0..16), 0..3),
            (proptest::collection::vec(any::<u8>(), 0..8), any::<u32>(), proptest::collection::vec(any::<u8>(), 0..8), any::<u64>()),
            (proptest::option::of(0u64..3), proptest::option::of(0u64..3)),
        )
            .prop_map(|(t, b, (mode, uid, gid), x, (acl, wa, sd, flags), (hl, cl))| {
                let mut e = Entry::new(b"", Kind::File);
                e.mtime_ns = t[0];
                e.atime_ns = t[1];
                e.ctime_ns = t[2];
                e.btime_ns = b;
                e.mode = mode;
                e.uid = uid;
                e.gid = gid;
                e.xattrs = x.into_iter().collect();
                e.acl_access = acl.clone();
                e.acl_default = acl;
                e.win_attributes = wa;
                e.security = sd;
                e.flags = flags;
                e.hardlink = hl;
                e.clone_of = cl;
                e
            })
    }

    // a file's logical bytes and its holes
    fn arb_file() -> impl Strategy<Value = (Vec<u8>, Vec<(u64, u64)>)> {
        (proptest::collection::vec(any::<u8>(), 0..3000), proptest::collection::vec((0u64..500, 1u64..400), 0..3)).prop_map(|(mut d, hs)| {
            let mut holes = Vec::new();
            let mut pos = 0u64;
            let mut out = Vec::new();
            for (gap, len) in hs {
                let take = (gap as usize).min(d.len());
                out.extend(d.drain(..take));
                pos += take as u64;
                holes.push((pos, len));
                out.extend(std::iter::repeat_n(0u8, len as usize));
                pos += len;
            }
            out.extend(d);
            (out, holes)
        })
    }

    type Files = std::collections::BTreeMap<String, (Entry, (Vec<u8>, Vec<(u64, u64)>))>;

    fn data_only(d: &[u8], holes: &[(u64, u64)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut pos = 0usize;
        for &(o, l) in holes {
            out.extend_from_slice(&d[pos..o as usize]);
            pos = (o + l) as usize;
        }
        out.extend_from_slice(&d[pos..]);
        out
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]
        #[test]
        fn tree_round_trip_keeps_every_byte_and_attribute(
            files in proptest::collection::btree_map("[a-z]{1,8}", (arb_meta(), arb_file()), 0..6),
            sub in proptest::collection::btree_map("[a-z]{1,8}", (arb_meta(), arb_file()), 0..4),
            link in "[a-z/.]{1,20}",
        ) {
            let mut store = MemStore::new([1; 32]);
            let mut want = Vec::new();
            let root = {
                let mut tw = TreeWriter::new(&mut store, "s");
                let make = |tw: &mut TreeWriter, set: &Files| {
                    let mut out = Vec::new();
                    for (name, (meta, (data, holes))) in set {
                        let mut e = meta.clone();
                        e.name = name.as_bytes().to_vec();
                        e.size = data.len() as u64;
                        e.sparse = holes.clone();
                        let e = tw.file(e, &mut &data_only(data, holes)[..]).unwrap();
                        out.push((e, data.clone()));
                    }
                    out
                };
                let top = make(&mut tw, &files);
                let inner = make(&mut tw, &sub);
                let mut sub_entries: Vec<Entry> = inner.iter().map(|(e, _)| e.clone()).collect();
                sub_entries.sort_by(|a, b| a.name.cmp(&b.name));
                let d = tw.dir(Entry::new(b"~sub", Kind::Dir), sub_entries).unwrap();
                let mut l = Entry::new(b"~link", Kind::Symlink);
                l.content = Content::Link(link.as_bytes().to_vec());
                let mut dev = Entry::new(b"~dev", Kind::CharDevice);
                dev.content = Content::Device { major: 1, minor: 3 };
                let mut entries: Vec<Entry> = top.iter().map(|(e, _)| e.clone()).collect();
                entries.extend([d, l, dev]);
                want.extend(top);
                want.extend(inner);
                tw.root(entries).unwrap()
            };
            let mut seen = Vec::new();
            walk(&store, &root, &mut |path, e| {
                seen.push((path.to_vec(), e.clone()));
                Ok(())
            }).unwrap();
            for (e, data) in &want {
                let (_, got) = seen.iter().find(|(p, g)| p.last() == Some(&e.name) && g.kind == Kind::File && g.content == e.content).unwrap();
                let mut x = e.clone();
                x.xattrs.sort();
                prop_assert_eq!(got, &x);
                let mut out = Vec::new();
                read_file(&store, got, &mut out).unwrap();
                prop_assert_eq!(&out, data);
            }
            prop_assert!(seen.iter().any(|(_, e)| e.content == Content::Link(link.as_bytes().to_vec())));
            let dev = Content::Device { major: 1, minor: 3 };
            prop_assert!(seen.iter().any(|(_, e)| e.content == dev));
        }
    }

    #[test]
    fn unchanged_subtree_is_the_same_chunks() {
        let mut store = MemStore::new([2; 32]);
        let build = |store: &mut MemStore, extra: &[u8]| {
            let mut tw = TreeWriter::new(store, "s");
            let mut f = Entry::new(b"a", Kind::File);
            f.size = 5;
            let f = tw.file(f, &mut &b"hello"[..]).unwrap();
            let d = tw.dir(Entry::new(b"docs", Kind::Dir), vec![f]).unwrap();
            let mut g = Entry::new(b"b", Kind::File);
            g.size = extra.len() as u64;
            let g = tw.file(g, &mut &extra[..]).unwrap();
            let root = tw.root(vec![d.clone(), g]).unwrap();
            (d, root)
        };
        let (d1, r1) = build(&mut store, b"one");
        let (d2, r2) = build(&mut store, b"two");
        assert_eq!(d1.content, d2.content);
        assert_ne!(r1, r2);
    }

    #[test]
    fn tree_bytes_are_deterministic() {
        let mut a = vec![Entry::new(b"z", Kind::File), Entry::new(b"a", Kind::Dir)];
        let mut b = vec![Entry::new(b"a", Kind::Dir), Entry::new(b"z", Kind::File)];
        a[0].xattrs = vec![(b"y".to_vec(), vec![1]), (b"x".to_vec(), vec![2])];
        b[1].xattrs = vec![(b"x".to_vec(), vec![2]), (b"y".to_vec(), vec![1])];
        assert_eq!(encode_tree(&mut a).unwrap(), encode_tree(&mut b).unwrap());
        let mut dup = vec![Entry::new(b"a", Kind::File), Entry::new(b"a", Kind::Dir)];
        assert!(encode_tree(&mut dup).is_err());
    }

    #[cfg(unix)]
    fn hostile_name() -> impl Strategy<Value = Vec<u8>> {
        prop_oneof![
            Just(b"..".to_vec()),
            Just(b".".to_vec()),
            Just(b"../../escaped".to_vec()),
            Just(b"/tmp/escaped".to_vec()),
            Just(b"..\\escaped".to_vec()),
            Just(b"".to_vec()),
            "[a-c]{1,3}".prop_map(|s| s.into_bytes()),
            proptest::collection::vec(1u8..255, 1..6),
        ]
    }

    // Threats: a hostile name in a backed-up tree on restore
    #[cfg(unix)]
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]
        #[test]
        fn restore_never_escapes_target(
            names in proptest::collection::vec((hostile_name(), 0u8..4), 1..8),
            inner in proptest::collection::vec(hostile_name(), 0..4),
        ) {
            let mut store = MemStore::new([3; 32]);
            let root = {
                let mut tw = TreeWriter::new(&mut store, "s");
                let mut sub = Vec::new();
                for (i, n) in inner.iter().enumerate() {
                    let mut e = Entry::new(n, Kind::File);
                    e.size = 1;
                    if sub.iter().any(|x: &Entry| x.name == *n) { continue; }
                    sub.push(tw.file(e, &mut &[i as u8][..]).unwrap());
                }
                let mut entries: Vec<Entry> = Vec::new();
                for (n, k) in &names {
                    if entries.iter().any(|x| x.name == *n) { continue; }
                    let e = match k {
                        0 => { let mut e = Entry::new(n, Kind::File); e.size = 2; tw.file(e, &mut &b"xy"[..]).unwrap() }
                        1 => tw.dir(Entry::new(n, Kind::Dir), sub.clone()).unwrap(),
                        2 => { let mut e = Entry::new(n, Kind::Symlink); e.content = Content::Link(b"/".to_vec()); e }
                        _ => { let mut e = Entry::new(n, Kind::File); e.size = 1; e.hardlink = Some(1); tw.file(e, &mut &b"h"[..]).unwrap() }
                    };
                    entries.push(e);
                }
                tw.root(entries).unwrap()
            };
            let tmp = tempfile::tempdir().unwrap();
            let target = tmp.path().join("target");
            let _ = restore_to(&store, &root, &target);
            // nothing beside the target, and everything inside resolves inside
            let top: Vec<_> = std::fs::read_dir(tmp.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
            prop_assert_eq!(top, vec![std::ffi::OsString::from("target")]);
            let canon = target.canonicalize().unwrap();
            let mut stack = vec![target.clone()];
            while let Some(d) = stack.pop() {
                for e in std::fs::read_dir(&d).unwrap() {
                    let p = e.unwrap().path();
                    let m = std::fs::symlink_metadata(&p).unwrap();
                    prop_assert!(p.parent().unwrap().canonicalize().unwrap().starts_with(&canon));
                    if m.is_dir() { stack.push(p); }
                }
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn restore_to_writes_files_links_and_times() {
        use std::os::unix::fs::MetadataExt;
        let mut store = MemStore::new([4; 32]);
        let root = {
            let mut tw = TreeWriter::new(&mut store, "s");
            let mut f = Entry::new(b"f", Kind::File);
            f.size = 10;
            f.mode = 0o640;
            f.mtime_ns = 1_600_000_000_123_456_789;
            f.sparse = vec![(2, 5)];
            f.hardlink = Some(7);
            let f = tw.file(f, &mut &b"abxyz"[..]).unwrap();
            let mut g = f.clone();
            g.name = b"g".to_vec();
            let mut l = Entry::new(b"l", Kind::Symlink);
            l.content = Content::Link(b"f".to_vec());
            let d = tw.dir(Entry::new(b"d", Kind::Dir), vec![]).unwrap();
            tw.root(vec![f, g, l, d]).unwrap()
        };
        let tmp = tempfile::tempdir().unwrap();
        let r = restore_to(&store, &root, tmp.path()).unwrap();
        assert!(r.skipped.is_empty());
        let f = tmp.path().join("f");
        assert_eq!(std::fs::read(&f).unwrap(), b"ab\0\0\0\0\0xyz");
        let m = std::fs::metadata(&f).unwrap();
        assert_eq!(m.mode() & 0o7777, 0o640);
        assert_eq!(m.mtime(), 1_600_000_000);
        assert_eq!(m.mtime_nsec(), 123_456_789);
        assert_eq!(m.ino(), std::fs::metadata(tmp.path().join("g")).unwrap().ino());
        assert_eq!(std::fs::read_link(tmp.path().join("l")).unwrap(), std::path::Path::new("f"));
    }
}
