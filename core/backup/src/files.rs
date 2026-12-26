//! Files and folders of a backup put back on a disk: the one way in for the
//! app, the Commonty USB and the restore test.
//!
//! - `restore_backup`: every folder of one backup, each into a new folder
//!   under one that is there. Nothing that is there is touched.
//! - `restore_entry`: one file or folder of a backup, by the entry
//!   `tree::read_tree` gave: `Put::Beside` what is there, or `Put::Back` where
//!   it was. A file that stands there now is never replaced: it stays beside
//!   what came back, as "letter (before restore).txt", told in `kept`. One that
//!   is the same as in the backup is left as it is.
//!
//! Both answer with a `Restored`. **Only `Restored::whole` says that everything
//! came back**: one file that cannot be read or written does not end the
//! others, it is named in `left_out`. What the backup itself never had is in
//! its record, `Snapshot::left_out`: say that too.
//!
//! What they keep (docs/design/files-safety.md, g and j): every byte is checked
//! against its chunk's keyed name before it is written; a file is there whole
//! or not at all; nothing is written outside the folder given, by a name or
//! through a link; and two files are never written to one name, whatever names
//! the disk takes for the same. A name the disk cannot hold is changed, and
//! told in `renamed`.
//!
//! Not put back: owners, extended attributes and ACLs, devices and pipes.
use crate::paths::{check_name, too_long};
use crate::snapshot::load;
use crate::store::{BackupStore, ChunkRef};
use crate::tree::{read_file, read_tree, Content, Entry, Kind};
use crate::{Error, Result};
use std::collections::{BTreeSet, HashMap};
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

/// What a restore did
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Restored {
    pub files: u64,
    pub folders: u64,
    pub links: u64,
    pub bytes: u64,
    /// put back under another name: the one it had, and where it is
    pub renamed: Vec<(String, PathBuf)>,
    /// files that stood where one came back: where each was, and where it is
    pub kept: Vec<(PathBuf, PathBuf)>,
    /// not put back, and why
    pub left_out: Vec<(PathBuf, String)>,
}

impl Restored {
    /// Whether everything asked for is back
    pub fn whole(&self) -> bool {
        self.left_out.is_empty()
    }

    /// What another call did, told with this
    pub fn add(&mut self, one: Restored) {
        self.files += one.files;
        self.folders += one.folders;
        self.links += one.links;
        self.bytes += one.bytes;
        self.renamed.extend(one.renamed);
        self.kept.extend(one.kept);
        self.left_out.extend(one.left_out);
    }
}

/// What becomes of something that is there under the same name
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Put {
    /// it stays: what is restored gets a name of its own
    Beside,
    /// it gives a file its name and stays under another, a folder is filled up;
    /// a link, or a folder where a file goes, stays as it is, and what was to
    /// go there is left out
    Back,
}

/// A whole backup's folders, each into a new folder of its name under `into`,
/// which must be there. For a backup of folders: an image has none.
pub fn restore_backup(store: &dyn BackupStore, device: &str, time: &str, into: &Path) -> Result<Restored> {
    let snap = load(store, device, time)?;
    if snap.roots.is_empty() {
        return Err(Error::Refused("this backup holds no folders".into()));
    }
    let mut out = Restored::default();
    for r in &snap.roots {
        let mut e = Entry::new(&last_name(&r.path), Kind::Dir);
        e.content = Content::Tree(r.tree.clone());
        out.add(restore_entry(store, &e, into, Put::Beside)?);
    }
    Ok(out)
}

/// One file, or a folder with everything in it, put into `dir`, which must be
/// there
pub fn restore_entry(store: &dyn BackupStore, e: &Entry, dir: &Path, put: Put) -> Result<Restored> {
    // in the folder that is there, a new name stands beside; in a folder the
    // restore made itself there is nothing to stand beside
    let mut w = Work { store, out: Restored::default(), linked: HashMap::new() };
    let there = names_in(dir)?;
    let taken = |n: &[u8]| exists(&dir.join(os_name(n)));
    let was = |n: &[u8]| put == Put::Back && there.contains(&os_name(n));
    if !w.may_be_named(e, dir) {
        return Ok(w.out);
    }
    let names = BTreeSet::from([&e.name[..]]);
    let name = place_for(&e.name, &names, &taken, &was);
    w.one(e, dir, &name, &names);
    Ok(w.out)
}

// one call's work: what it did, and the files that have several names
struct Work<'a> {
    store: &'a dyn BackupStore,
    out: Restored,
    // by the group and the bytes: the first one put back
    linked: HashMap<u64, (Content, PathBuf)>,
}

impl Work<'_> {
    // a name no disk may be given at all: told, and left out
    fn may_be_named(&mut self, e: &Entry, dir: &Path) -> bool {
        match check_name(&usable(&e.name)) {
            Ok(()) => true,
            Err(err) => {
                self.out.left_out.push((dir.join(String::from_utf8_lossy(&e.name).replace('/', "_")), err.to_string()));
                false
            }
        }
    }

    fn one(&mut self, e: &Entry, dir: &Path, name: &[u8], names: &BTreeSet<&[u8]>) {
        let dest = dir.join(os_name(name));
        let done = match (e.kind, &e.content) {
            (Kind::File, Content::Chunks(_)) => self.file(e, dir, name, names),
            (Kind::File, Content::None) if e.size == 0 => self.file(e, dir, name, names),
            (Kind::Dir, Content::Tree(refs)) => self.folder(e, refs, &dest),
            (Kind::Symlink, Content::Link(to)) => link(to, &dest).map(|()| self.out.links += 1),
            (Kind::File | Kind::Dir | Kind::Symlink, _) => Err(Error::Refused("its contents are not in this backup by itself".into())),
            _ => Err(Error::Refused("a device or a pipe".into())),
        };
        match done {
            Ok(()) if name != e.name => self.out.renamed.push((String::from_utf8_lossy(&e.name).into_owned(), dest)),
            Ok(()) => {}
            Err(err) => self.out.left_out.push((dest, err.to_string())),
        }
    }

    fn folder(&mut self, e: &Entry, refs: &[ChunkRef], dest: &Path) -> Result<()> {
        // read before it is made: a folder that cannot be read is no empty folder
        let entries = read_tree(self.store, refs)?;
        let made = match fs::symlink_metadata(dest) {
            Ok(m) if m.is_dir() => false,
            Ok(_) => return Err(Error::Refused("something else is there".into())),
            Err(err) if err.kind() == ErrorKind::NotFound => {
                fs::create_dir(dest)?;
                true
            }
            Err(err) => return Err(err.into()),
        };
        // what was here before: only that makes way, each for its own name
        let there = if made { BTreeSet::new() } else { names_in(dest)? };
        let names: BTreeSet<&[u8]> = entries.iter().map(|c| &c.name[..]).collect();
        for c in &entries {
            if !self.may_be_named(c, dest) {
                continue;
            }
            let name = place_for(&c.name, &names, &|n| exists(&dest.join(os_name(n))), &|n| there.contains(&os_name(n)));
            self.one(c, dest, &name, &names);
        }
        if made {
            dress(dest, e)?;
        }
        sync_dir(dest)?;
        self.out.folders += 1;
        Ok(())
    }

    // written under a name of its own, on the disk, then given its place: a
    // crash or a bad chunk leaves what was there
    fn file(&mut self, e: &Entry, dir: &Path, name: &[u8], names: &BTreeSet<&[u8]>) -> Result<()> {
        let dest = &dir.join(os_name(name));
        // a link is not followed, and a folder does not go for a file
        let stands = match fs::symlink_metadata(dest) {
            Ok(m) if !m.is_file() => return Err(Error::Refused("something else is there".into())),
            Ok(m) => Some(m),
            Err(err) if err.kind() == ErrorKind::NotFound => None,
            Err(err) => return Err(err.into()),
        };
        // the same bytes are there: nothing to put back, and nothing to keep twice
        if stands.is_some_and(|m| m.len() == e.size) && same(self.store, e, dest)? {
            self.out.files += 1;
            self.out.bytes += e.size;
            return Ok(());
        }
        // one file with several names comes back as one; where the disk has no
        // such thing, as a file for each name
        let first = e.hardlink.and_then(|g| self.linked.get(&g)).filter(|(c, _)| *c == e.content);
        let again = first.is_some_and(|(_, p)| !exists(dest) && fs::hard_link(p, dest).is_ok());
        if again {
            sync_dir(dir)?;
        } else {
            let aside = |n: u64| {
                let kept = marked(name, &if n == 1 { " (before restore)".into() } else { format!(" (before restore {n})") });
                (!names.contains(&kept[..])).then(|| dir.join(os_name(&kept)))
            };
            write_whole(self.store, e, dir, dest, &aside, &mut self.out.kept)?;
            if let Some(g) = e.hardlink {
                self.linked.insert(g, (e.content.clone(), dest.to_path_buf()));
            }
        }
        self.out.files += 1;
        self.out.bytes += e.size;
        Ok(())
    }
}

// The name an entry gets in its folder. Its own, unless the disk cannot hold
// it, or something stands there already that is not the very file it makes way for:
// on a disk that takes `A.txt` for `a.txt` that is the other of the two, put
// back a moment ago. `names`: every entry's own, `taken`: what the disk finds
// under a name, `was`: the exact names that were there before.
fn place_for(own: &[u8], names: &BTreeSet<&[u8]>, taken: &dyn Fn(&[u8]) -> bool, was: &dyn Fn(&[u8]) -> bool) -> Vec<u8> {
    let first = usable(own);
    let mine = |n: &[u8]| n == own || !names.contains(n);
    if mine(&first) && (!taken(&first) || (first == own && was(&first))) {
        return first;
    }
    let mut n = 2u64;
    loop {
        let next = numbered(&first, n);
        if mine(&next) && !taken(&next) {
            return next;
        }
        n += 1;
    }
}

// "a.txt" as "a (2).txt", within 255 bytes and never inside a character
fn numbered(name: &[u8], n: u64) -> Vec<u8> {
    marked(name, &format!(" ({n})"))
}

fn marked(name: &[u8], mark: &str) -> Vec<u8> {
    let dot = name.iter().rposition(|b| *b == b'.').filter(|i| *i > 0 && name.len() - i <= 16).unwrap_or(name.len());
    let (stem, ext) = name.split_at(dot);
    let mut keep = stem.len().min(255 - mark.len() - ext.len());
    while keep > 0 && keep < stem.len() && stem[keep] & 0xC0 == 0x80 {
        keep -= 1;
    }
    [&stem[..keep], mark.as_bytes(), ext].concat()
}

// The name as this system can hold it: Windows takes no `:` and the like, no
// dot or space at the end, and no `CON`; and each system's longest is another,
// so a name of 100 Japanese letters from Windows is too long for Linux. Every
// other name stays as it is
fn usable(name: &[u8]) -> Vec<u8> {
    let n = if cfg!(windows) { for_windows(name) } else { name.to_vec() };
    if too_long(&n) {
        marked(&n, "")
    } else {
        n
    }
}

fn for_windows(name: &[u8]) -> Vec<u8> {
    let mut s: String = String::from_utf8_lossy(name)
        .chars()
        // `/` stays and is refused: no system makes such a name
        .map(|c| if c < ' ' && c != '\0' || "<>:\"|?*\\".contains(c) { '_' } else { c })
        .collect();
    if s != "." && s != ".." && s.ends_with(['.', ' ']) {
        s.push('_');
    }
    let stem = s.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let port = |p: &str| stem.strip_prefix(p).is_some_and(|d| matches!(d, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
    if matches!(&stem[..], "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || port("COM") || port("LPT") {
        s.insert(0, '_');
    }
    s.into_bytes()
}

// Whether the file at `p` has the entry's bytes. What cannot be read there is
// another file
fn same(store: &dyn BackupStore, e: &Entry, p: &Path) -> Result<bool> {
    struct Beside {
        f: fs::File,
        differs: bool,
        buf: Vec<u8>,
    }
    impl std::io::Write for Beside {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            use std::io::Read;
            self.buf.resize(b.len(), 0);
            if self.f.read_exact(&mut self.buf).is_err() || self.buf != b {
                self.differs = true;
                return Err(std::io::Error::other("another file"));
            }
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let Content::Chunks(_) = e.content else { return Ok(true) };
    let Ok(f) = fs::File::open(p) else { return Ok(false) };
    let mut out = Beside { f, differs: false, buf: Vec::new() };
    match read_file(store, e, &mut out) {
        Ok(()) => Ok(true),
        Err(_) if out.differs => Ok(false),
        Err(err) => Err(err),
    }
}

// The file at `tmp` under the name `dest`, which nothing may have: a program
// that made a file there meanwhile keeps it
fn give_name(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    match fs::hard_link(tmp, dest) {
        Ok(()) => fs::remove_file(tmp),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(e),
        // a disk without such links: the name is taken first, by an empty file
        // of our own, and the file moved over that
        Err(_) => {
            fs::OpenOptions::new().write(true).create_new(true).open(dest)?;
            fs::rename(tmp, dest).inspect_err(|_| {
                let _ = fs::remove_file(dest);
            })
        }
    }
}

// What stands at `dest` moved to the first free name of `aside`. Moved, and
// nothing deleted: a program that saves there at this very moment has its file
// moved, or finds its own place again. The name is taken first by an empty file
// of ours, since a move goes over what is there
fn step_aside(dest: &Path, aside: &dyn Fn(u64) -> Option<PathBuf>) -> std::io::Result<PathBuf> {
    for n in 1.. {
        let Some(to) = aside(n) else { continue };
        match fs::OpenOptions::new().write(true).create_new(true).open(&to) {
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
        return match fs::rename(dest, &to) {
            Ok(()) => Ok(to),
            Err(e) => {
                let _ = fs::remove_file(&to);
                Err(e)
            }
        };
    }
    unreachable!()
}

fn write_whole(store: &dyn BackupStore, e: &Entry, dir: &Path, dest: &Path, aside: &dyn Fn(u64) -> Option<PathBuf>, kept: &mut Vec<(PathBuf, PathBuf)>) -> Result<()> {
    let (tmp, mut f) = new_file(dir)?;
    let done = (|| -> Result<()> {
        if let Content::Chunks(_) = e.content {
            read_file(store, e, &mut f)?;
        }
        f.set_modified(time(e.mtime_ns))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(e.mode & 0o7777))?;
        }
        f.sync_all()?;
        drop(f);
        // whole on the disk: only now does what stands there make way
        let was = if exists(dest) { Some(step_aside(dest, aside)?) } else { None };
        if let Err(err) = give_name(&tmp, dest) {
            if let Some(w) = was {
                // back under its own name, or told where it is
                if give_name(&w, dest).is_err() {
                    kept.push((dest.to_path_buf(), w));
                }
            }
            return Err(err.into());
        }
        kept.extend(was.map(|w| (dest.to_path_buf(), w)));
        sync_dir(dir)
    })();
    if done.is_err() {
        // gone already when only the last step failed
        let _ = fs::remove_file(&tmp);
    }
    done
}

// a file nobody has: `create_new` follows no link and opens nothing there is
fn new_file(dir: &Path) -> Result<(PathBuf, fs::File)> {
    loop {
        let mut r = [0u8; 8];
        getrandom::getrandom(&mut r).map_err(|e| Error::Store(e.to_string()))?;
        let p = dir.join(format!(".commonty-restoring-{}", crate::hex(&r)));
        match fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(f) => return Ok((p, f)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
}

#[cfg(unix)]
fn link(to: &[u8], dest: &Path) -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let to = std::ffi::OsStr::from_bytes(to);
    if fs::read_link(dest).is_ok_and(|now| now.as_os_str() == to) {
        return Ok(());
    }
    // refused by the system when anything else is there
    Ok(std::os::unix::fs::symlink(to, dest)?)
}

#[cfg(not(unix))]
fn link(_: &[u8], _: &Path) -> Result<()> {
    Err(Error::Refused("a link, which is not made on this system".into()))
}

fn time(ns: i64) -> std::time::SystemTime {
    let d = Duration::from_nanos(ns.unsigned_abs());
    if ns < 0 { UNIX_EPOCH.checked_sub(d) } else { UNIX_EPOCH.checked_add(d) }.unwrap_or(UNIX_EPOCH)
}

// a folder made here gets its mode and time once it is filled
#[cfg(unix)]
fn dress(p: &Path, e: &Entry) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let f = fs::File::open(p)?;
    f.set_permissions(fs::Permissions::from_mode(e.mode & 0o7777))?;
    f.set_modified(time(e.mtime_ns))?;
    Ok(())
}

#[cfg(not(unix))]
fn dress(_: &Path, _: &Entry) -> Result<()> {
    Ok(())
}

// a new name is on the disk once its folder is; Windows writes it with the file
#[cfg(unix)]
fn sync_dir(p: &Path) -> Result<()> {
    match fs::File::open(p) {
        Ok(f) => Ok(f.sync_all()?),
        // a folder restored without leave to read it
        Err(e) if e.kind() == ErrorKind::PermissionDenied => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(not(unix))]
fn sync_dir(_: &Path) -> Result<()> {
    Ok(())
}

fn names_in(dir: &Path) -> Result<BTreeSet<OsString>> {
    Ok(fs::read_dir(dir)?.map(|e| e.map(|e| e.file_name())).collect::<std::io::Result<_>>()?)
}

// whether the disk finds anything under a name, a link that leads nowhere
// too; what cannot be asked counts as there
fn exists(p: &Path) -> bool {
    !matches!(fs::symlink_metadata(p), Err(e) if e.kind() == ErrorKind::NotFound)
}

#[cfg(unix)]
fn os_name(n: &[u8]) -> OsString {
    use std::os::unix::ffi::OsStringExt;
    OsString::from_vec(n.to_vec())
}

#[cfg(not(unix))]
fn os_name(n: &[u8]) -> OsString {
    String::from_utf8_lossy(n).into_owned().into()
}

// a backed up folder's own name: its path's last part, on whichever system it
// was; a whole drive ("C:\", "/") is its letter, or "disk"
fn last_name(path: &[u8]) -> Vec<u8> {
    let windows = path.len() > 1 && path[1] == b':' || path.starts_with(b"\\\\");
    let part = path.split(|b| *b == b'/' || windows && *b == b'\\').rfind(|p| !p.is_empty()).unwrap_or(b"disk");
    if windows { part.strip_suffix(b":").unwrap_or(part) } else { part }.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::Expect;
    use crate::snapshot::{commit, BackupKind, FolderRoot, Snapshot};
    use crate::store::MemStore;
    use crate::tree::TreeWriter;

    fn store() -> MemStore {
        MemStore::new([7; 32])
    }

    fn a_file(s: &mut MemStore, name: &[u8], bytes: &[u8]) -> Entry {
        let mut e = Entry::new(name, Kind::File);
        e.size = bytes.len() as u64;
        TreeWriter::new(s, "s").file(e, &mut &bytes[..]).unwrap()
    }

    fn a_folder(s: &mut MemStore, name: &[u8], children: Vec<Entry>) -> Entry {
        TreeWriter::new(s, "s").dir(Entry::new(name, Kind::Dir), children).unwrap()
    }

    // a disk that takes names differing only in case for one, as Windows does
    fn placed(names: &[&str], was: &[&str]) -> Vec<String> {
        let all: BTreeSet<&[u8]> = names.iter().map(|n| n.as_bytes()).collect();
        let mut disk: BTreeSet<String> = was.iter().map(|n| n.to_lowercase()).collect();
        let mut out = Vec::new();
        for n in &all {
            let at = place_for(n, &all, &|x| disk.contains(&String::from_utf8_lossy(x).to_lowercase()), &|x| was.iter().any(|w| w.as_bytes() == x));
            let at = String::from_utf8(at).unwrap();
            disk.insert(at.to_lowercase());
            out.push(at);
        }
        out
    }

    #[test]
    fn two_names_the_disk_takes_for_one_stay_two_files() {
        assert_eq!(placed(&["A.txt", "a.txt"], &[]), ["A.txt", "a (2).txt"]);
        // never onto a third one's name, whichever comes first
        assert_eq!(placed(&["A.txt", "a (2).txt", "a.txt"], &[]), ["A.txt", "a (2).txt", "a (3).txt"]);
        // put back where one of them was: that one makes way, the other does not
        assert_eq!(placed(&["A.txt", "a.txt"], &["a.txt"]), ["A (2).txt", "a.txt"]);
        assert_eq!(placed(&["A.txt", "a.txt"], &["A.txt", "b"]), ["A.txt", "a (2).txt"]);
    }

    // On Windows; or on any case-blind disk, with TMPDIR on it: an NTFS image
    // mounted with `lowntfs-3g -o ignore_case`
    #[test]
    #[cfg_attr(not(windows), ignore = "needs a disk that takes A for a")]
    fn two_names_a_real_disk_takes_for_one_come_back_as_two_files() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("PROBE"), b"").unwrap();
        assert!(exists(&d.path().join("probe")), "not a case-blind disk");
        let mut s = store();
        let kids = vec![a_file(&mut s, b"A.txt", b"large"), a_file(&mut s, b"a.txt", b"small")];
        let f = a_folder(&mut s, b"f", kids);
        let r = restore_entry(&s, &f, d.path(), Put::Beside).unwrap();
        assert!(r.whole() && r.renamed.len() == 1, "{r:?}");
        let read = |n: &str| fs::read(d.path().join("f").join(n)).unwrap();
        assert_eq!((read("A.txt"), read("a (2).txt")), (b"large".to_vec(), b"small".to_vec()));
    }

    #[test]
    #[cfg(windows)]
    fn names_windows_refuses_come_back_under_others() {
        let d = tempfile::tempdir().unwrap();
        let mut s = store();
        let kids = vec![a_file(&mut s, b"con", b"c"), a_file(&mut s, b"x:y", b"stream"), a_file(&mut s, b"x_y", b"plain")];
        let f = a_folder(&mut s, b"f", kids);
        let r = restore_entry(&s, &f, d.path(), Put::Beside).unwrap();
        assert!(r.whole() && r.renamed.len() == 2, "{r:?}");
        let read = |n: &str| fs::read(d.path().join("f").join(n)).unwrap();
        assert_eq!((read("_con"), read("x_y"), read("x_y (2)")), (b"c".to_vec(), b"plain".to_vec(), b"stream".to_vec()));
    }

    #[test]
    fn names_windows_does_not_hold() {
        let w = |n: &str| String::from_utf8(for_windows(n.as_bytes())).unwrap();
        assert_eq!((w("a:b?.txt"), w("end."), w("end "), w("a\\b")), ("a_b_.txt".into(), "end._".into(), "end _".into(), "a_b".into()));
        assert_eq!((w("nul"), w("Com1.log"), w("LPT².x"), w("console")), ("_nul".into(), "_Com1.log".into(), "_LPT².x".into(), "console".into()));
        assert_eq!((w(".."), w("ok.txt")), ("..".into(), "ok.txt".into()));
    }

    #[test]
    fn a_numbered_name_fits_and_is_text() {
        let long = "é".repeat(126) + ".pdf";
        let n = numbered(long.as_bytes(), 12);
        assert!(n.len() <= 255);
        assert!(std::str::from_utf8(&n).unwrap().ends_with("é (12).pdf"));
        assert_eq!(numbered(b".profile", 2), b".profile (2)");
        // from Windows, where 255 letters may be 765 bytes
        let japanese = "写".repeat(100) + ".jpg";
        if cfg!(windows) {
            assert_eq!(usable(japanese.as_bytes()), japanese.as_bytes());
        } else {
            let n = String::from_utf8(usable(japanese.as_bytes())).unwrap();
            assert!(n.len() <= 255 && n.starts_with("写") && n.ends_with(".jpg"));
        }
    }

    #[test]
    #[cfg(unix)]
    fn a_link_that_stands_there_is_never_written_through() {
        let d = tempfile::tempdir().unwrap();
        let to = d.path().join("to");
        fs::create_dir_all(d.path().join("elsewhere")).unwrap();
        fs::create_dir(&to).unwrap();
        fs::write(d.path().join("elsewhere/precious"), b"precious").unwrap();
        let mut s = store();
        let ln = |at: &str, n: &str| std::os::unix::fs::symlink(d.path().join(at), to.join(n)).unwrap();
        for n in ["empty", "none", "full"] {
            ln("elsewhere/precious", n);
        }
        ln("elsewhere", "folder");
        let inner = a_file(&mut s, b"precious", b"other");
        let all = [
            a_file(&mut s, b"empty", b""),
            Entry::new(b"none", Kind::File),
            a_file(&mut s, b"full", b"other"),
            a_folder(&mut s, b"folder", vec![inner]),
        ];
        for e in &all {
            let r = restore_entry(&s, e, &to, Put::Back).unwrap();
            assert!(!r.whole(), "{e:?}");
        }
        assert_eq!(fs::read(d.path().join("elsewhere/precious")).unwrap(), b"precious");
        assert_eq!(fs::read_dir(&to).unwrap().count(), 4, "nothing left behind");
    }

    #[test]
    fn beside_touches_nothing_and_back_keeps_what_stood_there() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), b"now").unwrap();
        fs::write(d.path().join("b.txt"), b"stays").unwrap();
        let mut s = store();
        let e = a_file(&mut s, b"a.txt", b"then");
        let r = restore_entry(&s, &e, d.path(), Put::Beside).unwrap();
        assert!(r.whole() && r.renamed.len() == 1);
        assert_eq!(fs::read(d.path().join("a.txt")).unwrap(), b"now");
        assert_eq!(fs::read(d.path().join("a (2).txt")).unwrap(), b"then");
        let r = restore_entry(&s, &e, d.path(), Put::Back).unwrap();
        let kept = d.path().join("a (before restore).txt");
        assert!(r.whole() && r.kept == [(d.path().join("a.txt"), kept.clone())], "{r:?}");
        assert_eq!(fs::read(d.path().join("a.txt")).unwrap(), b"then");
        assert_eq!(fs::read(&kept).unwrap(), b"now");
        assert_eq!(fs::read(d.path().join("b.txt")).unwrap(), b"stays");
        // again: it is the same now, so there is nothing to do or keep
        assert!(restore_entry(&s, &e, d.path(), Put::Back).unwrap().kept.is_empty());
        // changed, and once more: the one kept before stays too
        fs::write(d.path().join("a.txt"), b"late").unwrap();
        assert_eq!(restore_entry(&s, &e, d.path(), Put::Back).unwrap().kept[0].1, d.path().join("a (before restore 2).txt"));
        assert_eq!(fs::read(d.path().join("a (before restore 2).txt")).unwrap(), b"late");
        assert_eq!(fs::read(&kept).unwrap(), b"now");
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 5);
    }

    // A folder put back over itself: every file changed since is kept beside
    // the old one, and one of the backup's own never loses its name to that
    #[test]
    fn a_folder_put_back_keeps_every_file_that_changed() {
        let d = tempfile::tempdir().unwrap();
        let at = d.path().join("f");
        fs::create_dir(&at).unwrap();
        let mut s = store();
        #[allow(unused_mut)]
        let mut kids = vec![a_file(&mut s, b"a.txt", b"one"), a_file(&mut s, b"a (before restore).txt", b"two"), a_file(&mut s, b"same", b"same")];
        #[cfg(unix)]
        {
            let mut l = Entry::new(b"link", Kind::Symlink);
            l.content = Content::Link(b"same".to_vec());
            kids.push(l);
            std::os::unix::fs::symlink("same", at.join("link")).unwrap();
        }
        let f = a_folder(&mut s, b"f", kids);
        for (n, b) in [("a.txt", "new"), ("same", "same"), ("later", "later")] {
            fs::write(at.join(n), b).unwrap();
        }
        let r = restore_entry(&s, &f, d.path(), Put::Back).unwrap();
        assert!(r.whole() && r.renamed.is_empty() && r.kept.len() == 1, "{r:?}");
        let read = |n: &str| fs::read_to_string(at.join(n)).unwrap();
        assert_eq!((read("a.txt"), read("a (before restore).txt"), read("a (before restore 2).txt")), ("one".into(), "two".into(), "new".into()));
        assert_eq!((read("same"), read("later")), ("same".into(), "later".into()));
    }

    // A name taken by a program in the last moment is not written over
    #[test]
    fn a_name_is_given_only_when_nothing_has_it() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        assert!(give_name(&a, &b).is_err());
        assert_eq!((fs::read(&a).unwrap(), fs::read(&b).unwrap()), (b"a".to_vec(), b"b".to_vec()));
        fs::remove_file(&b).unwrap();
        give_name(&a, &b).unwrap();
        assert!(!exists(&a) && fs::read(&b).unwrap() == b"a");
    }

    #[test]
    fn a_damaged_file_is_told_and_leaves_what_was_there() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("bad"), b"now").unwrap();
        let mut s = store();
        let (bad, good) = (a_file(&mut s, b"bad", b"then"), a_file(&mut s, b"good", b"fine"));
        let Content::Chunks(refs) = &bad.content else { panic!() };
        for copy in 0..s.copies {
            s.alter(&refs[0].id, copy);
        }
        let f = a_folder(&mut s, b"f", vec![bad.clone(), good]);
        let r = restore_entry(&s, &f, d.path(), Put::Beside).unwrap();
        assert_eq!((r.files, r.left_out.len(), r.whole()), (1, 1, false));
        assert!(!restore_entry(&s, &bad, d.path(), Put::Back).unwrap().whole());
        assert_eq!(fs::read(d.path().join("bad")).unwrap(), b"now");
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_whole_backup_comes_back_beside_what_is_there() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("Docs")).unwrap();
        let mut s = store();
        let mut kids = vec![a_file(&mut s, b"a", b"one"), a_file(&mut s, b"empty", b"")];
        // the name an earlier restore wrote under is a file like any other
        kids.push(a_file(&mut s, b"a.commonty-restoring", b"two"));
        #[cfg(unix)]
        {
            kids.push(a_file(&mut s, b"back\\slash", b"three"));
            let mut l = Entry::new(b"link", Kind::Symlink);
            l.content = Content::Link(b"../nowhere".to_vec());
            kids.push(l);
        }
        let sub = a_folder(&mut s, b"sub", vec![]);
        kids.push(sub);
        let files = kids.iter().filter(|k| k.kind == Kind::File).count() as u64;
        let bytes = kids.iter().map(|k| k.size).sum();
        let tree = TreeWriter::new(&mut s, "s").root(kids).unwrap();
        let mut snap = Snapshot::new("a1", "100", BackupKind::Folders);
        snap.roots.push(FolderRoot { path: b"C:\\Users\\x\\Docs".to_vec(), tree, files, bytes });
        commit(&mut s, "s", &mut snap, &Expect::default(), 1).unwrap();
        let r = restore_backup(&s, "a1", "100", d.path()).unwrap();
        assert!(r.whole(), "{r:?}");
        assert_eq!((r.files, r.bytes, r.folders), (files, bytes, 2));
        assert_eq!(fs::read_dir(d.path().join("Docs")).unwrap().count(), 0);
        let at = d.path().join("Docs (2)");
        assert_eq!(fs::read(at.join("a")).unwrap(), b"one");
        assert_eq!(fs::read(at.join("a.commonty-restoring")).unwrap(), b"two");
        #[cfg(unix)]
        {
            assert_eq!(fs::read(at.join("back\\slash")).unwrap(), b"three");
            assert_eq!(fs::read_link(at.join("link")).unwrap(), Path::new("../nowhere"));
        }
        assert!(restore_backup(&s, "a1", "101", d.path()).is_err());
    }

    #[test]
    fn a_name_that_climbs_out_is_left_out() {
        let d = tempfile::tempdir().unwrap();
        let to = d.path().join("to");
        fs::create_dir(&to).unwrap();
        for bad in [&b".."[..], b"../x", b"/etc/passwd", b"a/b", b"", b"."] {
            let r = restore_entry(&store(), &Entry::new(bad, Kind::File), &to, Put::Back).unwrap();
            assert!(!r.whole(), "{bad:?}");
        }
        assert_eq!((fs::read_dir(&to).unwrap().count(), fs::read_dir(d.path()).unwrap().count()), (0, 1));
    }

    #[test]
    fn a_folders_own_name() {
        let n = |p: &[u8]| String::from_utf8(last_name(p)).unwrap();
        assert_eq!((n(b"/home/x/My Docs"), n(b"/")), ("My Docs".into(), "disk".into()));
        assert_eq!((n(b"C:\\Users\\x"), n(b"C:\\"), n(b"\\\\nas\\share\\")), ("x".into(), "C".into(), "share".into()));
        assert_eq!(n(b"/home/a\\b"), "a\\b");
    }
}
