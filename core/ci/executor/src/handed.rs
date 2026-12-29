//! What a run's earlier jobs uploaded, handed to a later one (docs/design/
//! ci.md, Artifacts between a run's jobs): a second commit in the git bundle
//! of the source, a folder an artifact, as a device makes it with git. Here
//! the bundle is only passed through: the files join its pack as whole
//! objects at the end, so nothing of either is on a disk in the clear.
use commonty_ci_workflow::report::FOLDER;
use sha1::{Digest, Sha1};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead, BufReader, Read, Write},
};

type Id = [u8; 20];

/// The most files and folders a job is handed, together, and how deep they lie
const MOST_FILES: usize = 100_000;
const MOST_DEEP: usize = 64;
/// The longest path of one, and of the names kept in memory together
const MOST_PATH: u64 = 4096;
const MOST_NAMES: usize = 32 << 20;
/// A line of a bundle's own list of refs
const MOST_LINE: u64 = 64 << 10;
/// What one block of a stored (not packed) stream holds
const BLOCK: u64 = 65_535;

/// Gives the archive with a number to what reads it, whole and checked
pub type Open<'a> = &'a dyn Fn(usize, &mut dyn FnMut(&mut dyn Read) -> Result<(), String>) -> Result<(), String>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct File {
    /// which archive, and which file of it
    at: (usize, usize),
    id: Id,
    size: u64,
}
enum Node {
    File(File),
    Folder(BTreeMap<Vec<u8>, Node>),
}

/// The commit of what the earlier jobs uploaded
pub struct Handed {
    archives: usize,
    commit: Id,
    /// trees and the commit, each with its kind in a pack
    made: Vec<(u8, Vec<u8>)>,
    /// each content once
    files: BTreeMap<(usize, usize), File>,
}

fn io(e: std::io::Error) -> String {
    e.to_string()
}

fn begin(kind: &str, size: u64) -> Sha1 {
    Sha1::new_with_prefix(format!("{kind} {size}\0"))
}

/// Takes a file: its place in the archive, its path, its size and its bytes
type Take<'a> = &'a mut dyn FnMut(usize, Vec<Vec<u8>>, u64, &mut dyn Read) -> Result<(), String>;

/// Each regular file under an artifact's folder, in the archive's order. Its
/// names are read here, a bounded length of each
fn each(archive: &mut dyn Read, file: Take) -> Result<(), String> {
    let mut archive = tar::Archive::new(archive);
    let mut long: Option<Vec<u8>> = None;
    for (n, entry) in archive.entries().map_err(io)?.raw(true).enumerate() {
        let mut entry = entry.map_err(io)?;
        if entry.header().entry_type().is_gnu_longname() {
            let mut name = Vec::new();
            entry.by_ref().take(MOST_PATH + 1).read_to_end(&mut name).map_err(io)?;
            if name.len() as u64 > MOST_PATH {
                return Err("a file's path is too long".into());
            }
            while name.last() == Some(&0) {
                name.pop();
            }
            long = Some(name);
            continue;
        }
        let name = long.take().unwrap_or_else(|| entry.path_bytes().into_owned());
        let parts: Vec<Vec<u8>> = name.split(|b| *b == b'/').filter(|p| !p.is_empty() && *p != b".").map(<[u8]>::to_vec).collect();
        let plain = !name.starts_with(b"/")
            && parts.len() > 1
            && parts[0] != FOLDER.as_bytes()
            && parts.iter().all(|p| p != b".." && !p.eq_ignore_ascii_case(b".git") && !p.contains(&0));
        if plain && entry.header().entry_type().is_file() {
            if parts.len() > MOST_DEEP {
                return Err(format!("a file lies more than {MOST_DEEP} folders deep"));
            }
            let size = entry.size();
            file(n, parts, size, &mut entry)?;
        }
    }
    Ok(())
}

/// Reads `size` bytes, no fewer
fn pour(from: &mut dyn Read, size: u64, mut to: impl FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> {
    let (mut left, mut buf) = (size, vec![0; BLOCK as usize]);
    while left > 0 {
        let n = left.min(BLOCK) as usize;
        from.read_exact(&mut buf[..n]).map_err(io)?;
        to(&buf[..n])?;
        left -= n as u64;
    }
    Ok(())
}

/// What is kept in memory of the archives, counted as it is read
#[derive(Default)]
struct Kept {
    files: usize,
    names: usize,
}
impl Kept {
    fn one(&mut self, name: &[u8]) -> Result<(), String> {
        self.files += 1;
        self.names += name.len();
        if self.files > MOST_FILES {
            return Err(format!("the run's jobs uploaded more than {MOST_FILES} files and folders"));
        }
        match self.names > MOST_NAMES {
            true => Err("the names of the files the run's jobs uploaded are too long together".into()),
            false => Ok(()),
        }
    }
}

fn put(folder: &mut BTreeMap<Vec<u8>, Node>, mut parts: Vec<Vec<u8>>, file: File, kept: &mut Kept) -> Result<(), String> {
    let last = parts.pop().unwrap_or_default();
    kept.one(&last)?;
    let mut at = folder;
    for p in parts {
        if !at.contains_key(&p) {
            kept.one(&p)?;
        }
        let next = at.entry(p).or_insert_with(|| Node::Folder(BTreeMap::new()));
        // a file where a later job has a folder makes way, as the other way
        // round
        if matches!(next, Node::File(_)) {
            *next = Node::Folder(BTreeMap::new());
        }
        let Node::Folder(inner) = next else { return Ok(()) };
        at = inner;
    }
    at.insert(last, Node::File(file));
    Ok(())
}

impl Handed {
    /// What `archives` archives hold together; of two files with one path
    /// the later. None when no job uploaded anything
    pub fn look(archives: usize, open: Open) -> Result<Option<Handed>, String> {
        let (mut root, mut kept) = (BTreeMap::new(), Kept::default());
        for a in 0..archives {
            open(a, &mut |r| {
                each(r, &mut |n, parts, size, from| {
                    let mut hash = begin("blob", size);
                    pour(from, size, |b| {
                        hash.update(b);
                        Ok(())
                    })?;
                    put(&mut root, parts, File { at: (a, n), id: hash.finalize().into(), size }, &mut kept)
                })
            })?;
        }
        if root.is_empty() {
            return Ok(None);
        }
        let mut handed = Handed { archives, commit: [0; 20], made: vec![], files: BTreeMap::new() };
        let mut known = BTreeSet::new();
        let tree = handed.tree(&root, &mut known);
        // the same files are the same commit, whenever it is made
        let who = "commonty <ci@commonty.invalid> 0 +0000";
        let text = format!("tree {}\nauthor {who}\ncommitter {who}\n\nthe run's artifacts\n", hex::encode(tree));
        handed.commit = handed.add("commit", 1, text.into_bytes(), &mut known);
        Ok(Some(handed))
    }

    fn add(&mut self, kind: &str, number: u8, bytes: Vec<u8>, known: &mut BTreeSet<Id>) -> Id {
        let id = begin(kind, bytes.len() as u64).chain_update(&bytes).finalize().into();
        if known.insert(id) {
            self.made.push((number, bytes));
        }
        id
    }

    fn tree(&mut self, folder: &BTreeMap<Vec<u8>, Node>, known: &mut BTreeSet<Id>) -> Id {
        let mut rows = Vec::new();
        for (name, node) in folder {
            match node {
                Node::File(f) => {
                    if known.insert(f.id) {
                        self.files.insert(f.at, *f);
                    }
                    rows.push((name.clone(), "100644", name, f.id));
                }
                // git sorts a folder as if its name ended in a slash
                Node::Folder(inner) => rows.push(([name, &b"/"[..]].concat(), "40000", name, self.tree(inner, known))),
            }
        }
        rows.sort();
        let mut bytes = Vec::new();
        for (_, mode, name, id) in rows {
            bytes.extend_from_slice(mode.as_bytes());
            bytes.push(b' ');
            bytes.extend_from_slice(name);
            bytes.push(0);
            bytes.extend_from_slice(&id);
        }
        self.add("tree", 2, bytes, known)
    }

    pub fn commit(&self) -> String {
        hex::encode(self.commit)
    }

    fn line(&self) -> String {
        format!("{} refs/heads/commonty-ci-artifacts\n", self.commit())
    }

    /// How much longer it makes a bundle
    pub fn length(&self) -> u64 {
        let sizes = self.made.iter().map(|(_, b)| b.len() as u64).chain(self.files.values().map(|f| f.size));
        self.line().len() as u64 + sizes.map(|n| header(0, n).len() as u64 + 2 + n + 5 * n.div_ceil(BLOCK).max(1) + 4).sum::<u64>()
    }

    /// `bundle` with this commit in it
    pub fn join(&self, bundle: impl Read, out: impl Write, open: Open) -> Result<(), String> {
        let (mut bundle, mut out) = (BufReader::new(bundle), std::io::BufWriter::new(out));
        let mut first = true;
        loop {
            let mut line = Vec::new();
            bundle.by_ref().take(MOST_LINE).read_until(b'\n', &mut line).map_err(io)?;
            // version 3 may be of another hash, or not whole
            if line.last() != Some(&b'\n') || (first && line != b"# v2 git bundle\n") {
                return Err("the run's source is not a bundle this box reads".into());
            }
            first = false;
            if line == b"\n" {
                break;
            }
            out.write_all(&line).map_err(io)?;
        }
        out.write_all(self.line().as_bytes()).and_then(|()| out.write_all(b"\n")).map_err(io)?;

        let mut head = [0; 12];
        bundle.read_exact(&mut head).map_err(io)?;
        let count = u32::from_be_bytes([head[8], head[9], head[10], head[11]]);
        let more = u32::try_from(self.made.len() + self.files.len()).ok().and_then(|n| count.checked_add(n));
        let (Some(more), b"PACK\0\0\0\x02") = (more, &head[..8]) else {
            return Err("the run's source holds no pack this box reads".into());
        };
        let mut was = Sha1::new_with_prefix(head);
        head[8..].copy_from_slice(&more.to_be_bytes());
        let mut pack = Pack { out: &mut out, hash: Sha1::new() };
        pack.write(&head)?;
        // all but the sum at its end
        let (mut held, mut buf) = (Vec::new(), vec![0; 64 << 10]);
        loop {
            let n = bundle.read(&mut buf).map_err(io)?;
            if n == 0 {
                break;
            }
            held.extend_from_slice(&buf[..n]);
            let whole = held.len().saturating_sub(20);
            was.update(&held[..whole]);
            pack.write(&held[..whole])?;
            held.drain(..whole);
        }
        if held[..] != was.finalize()[..] {
            return Err("the run's source is not whole".into());
        }
        for (kind, bytes) in &self.made {
            pack.object(*kind, bytes.len() as u64, &mut &bytes[..], |_| {})?;
        }
        let mut left = self.files.len();
        for a in 0..self.archives {
            open(a, &mut |r| {
                each(r, &mut |n, _, size, from| {
                    let Some(f) = self.files.get(&(a, n)) else { return Ok(()) };
                    // as it was looked at: what is written is what was named
                    let mut hash = begin("blob", size);
                    pack.object(3, size, from, |b| hash.update(b))?;
                    left -= 1;
                    match f.id[..] == hash.finalize()[..] {
                        true => Ok(()),
                        false => Err("an earlier job's upload changed".into()),
                    }
                })
            })?;
        }
        if left != 0 {
            return Err("an earlier job's upload changed".into());
        }
        let sum = pack.hash.finalize();
        out.write_all(&sum).and_then(|()| out.flush()).map_err(io)
    }
}

/// An object's kind and size, as a pack has them before it
fn header(kind: u8, size: u64) -> Vec<u8> {
    let (mut byte, mut left) = ((kind << 4) | (size & 15) as u8, size >> 4);
    let mut out = Vec::new();
    while left > 0 {
        out.push(byte | 0x80);
        (byte, left) = ((left & 127) as u8, left >> 7);
    }
    out.push(byte);
    out
}

struct Pack<W> {
    out: W,
    hash: Sha1,
}
impl<W: Write> Pack<W> {
    fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.hash.update(bytes);
        self.out.write_all(bytes).map_err(io)
    }
    /// A whole object, its bytes stored as they are in a zlib stream
    fn object(&mut self, kind: u8, size: u64, from: &mut dyn Read, mut seen: impl FnMut(&[u8])) -> Result<(), String> {
        self.write(&header(kind, size))?;
        self.write(&[0x78, 0x01])?;
        let (mut left, mut sum) = (size, (1u32, 0u32));
        if size == 0 {
            self.write(&[1, 0, 0, 0xff, 0xff])?;
        }
        pour(from, size, |b| {
            left -= b.len() as u64;
            let n = b.len() as u16;
            let [l0, l1] = n.to_le_bytes();
            self.write(&[(left == 0) as u8, l0, l1, !l0, !l1])?;
            self.write(b)?;
            seen(b);
            for part in b.chunks(5552) {
                for x in part {
                    sum.0 += *x as u32;
                    sum.1 += sum.0;
                }
                sum = (sum.0 % 65_521, sum.1 % 65_521);
            }
            Ok(())
        })?;
        self.write(&((sum.1 << 16) | sum.0).to_be_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path, process::Command};

    fn git(at: &Path, args: &[&str]) -> String {
        let o = Command::new("git").arg("-C").arg(at)
            .args(["-c", "user.name=t", "-c", "user.email=t@t.invalid", "-c", "init.defaultBranch=main", "-c", "protocol.file.allow=always"])
            .args(args).output().unwrap();
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().into()
    }

    fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut tar = tar::Builder::new(Vec::new());
        for (path, bytes) in files {
            let mut h = tar::Header::new_gnu();
            h.set_size(bytes.len() as u64);
            h.set_mode(0o644);
            // as they are, also what no honest guest writes
            if path.len() < 100 {
                h.as_mut_bytes()[..path.len()].copy_from_slice(path.as_bytes());
                h.set_cksum();
                tar.append(&h, *bytes).unwrap();
            } else {
                tar.append_data(&mut h, path, *bytes).unwrap();
            }
        }
        tar.into_inner().unwrap()
    }

    // git itself takes the bundle, with every kind of object in it, and lays
    // the files out as the guest does
    #[test]
    fn git_reads_the_bundle_with_the_uploads_in_it() {
        let d = tempfile::tempdir().unwrap();
        let (repo, bundle) = (d.path().join("repo"), d.path().join("b"));
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q"]);
        let long: String = (0..4000).map(|i| format!("line {i}\n")).collect();
        for i in 0..3 {
            fs::write(repo.join("long"), format!("{long}{i}")).unwrap();
            fs::write(repo.join("same"), "in both").unwrap();
            git(&repo, &["add", "-A"]);
            git(&repo, &["commit", "-qm", "x"]);
        }
        git(&repo, &["repack", "-adfq"]);
        git(&repo, &["bundle", "create", "-q", bundle.to_str().unwrap(), "main"]);
        let head = git(&repo, &["rev-parse", "main"]);

        let big: Vec<u8> = (0..200_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
        let deep = format!("app/{}/file", "d".repeat(150));
        let archives = [
            archive(&[("app/big", &big), ("app/lib/a", b"first"), ("app/lib.txt", b""), ("other/x", b"in both"), ("app/again", &big), (".commonty-report/report.json", b"{}")]),
            archive(&[("app/lib/a", b"second"), (&deep, b"deep"), ("top", b"no"), ("../out", b"no"), ("/etc/x", b"no"), ("app/.GIT/config", b"no"), ("other/x/y", b"now a folder")]),
        ];
        let open = |i: usize, read: &mut dyn FnMut(&mut dyn Read) -> Result<(), String>| read(&mut &archives[i][..]);
        let handed = Handed::look(2, &open).unwrap().unwrap();
        let (was, mut now) = (fs::read(&bundle).unwrap(), Vec::new());
        handed.join(&was[..], &mut now, &open).unwrap();
        assert_eq!(now.len() as u64, was.len() as u64 + handed.length());

        fs::write(&bundle, &now).unwrap();
        let guest = d.path().join("guest");
        fs::create_dir(&guest).unwrap();
        git(&guest, &["init", "-q"]);
        for commit in [&head, &handed.commit()] {
            git(&guest, &["fetch", "-q", "--no-tags", bundle.to_str().unwrap(), commit]);
            git(&guest, &["checkout", "-q", commit]);
            git(&guest, &["fsck", "--strict", "--full"]);
        }
        let read = |p: &str| fs::read(guest.join(p)).unwrap();
        assert_eq!((read("app/big"), read("app/again")), (big.clone(), big));
        assert_eq!((&read("app/lib/a")[..], &read("app/lib.txt")[..], &read(&deep)[..], &read("other/x/y")[..]), (&b"second"[..], &b""[..], &b"deep"[..], &b"now a folder"[..]));
        assert_eq!(git(&guest, &["ls-tree", "-r", "--name-only", "HEAD"]).lines().count(), 6);

        // the same each time; another content is not passed off as it
        assert_eq!(Handed::look(2, &open).unwrap().unwrap().commit(), handed.commit());
        let changed = [archives[0].clone(), archive(&[("app/lib/a", b"sneaky"), (&deep, b"deep")])];
        let other = |i: usize, read: &mut dyn FnMut(&mut dyn Read) -> Result<(), String>| read(&mut &changed[i][..]);
        assert!(handed.join(&was[..], &mut Vec::new(), &other).is_err());
        // a source that is cut short, or none at all
        assert!(handed.join(&was[..was.len() - 1], &mut Vec::new(), &open).is_err());
        assert!(handed.join(&b"# v3 git bundle\n@object-format=sha256\n\n"[..], &mut Vec::new(), &open).is_err());
        let none = |_: usize, read: &mut dyn FnMut(&mut dyn Read) -> Result<(), String>| read(&mut &archive(&[(".commonty-report/report.json", b"{}")])[..]);
        assert!(Handed::look(1, &none).unwrap().is_none());
    }
    // files without a byte, each with folders of its own: it is refused as it
    // is read, long before its end
    fn refused(path: impl Fn(usize) -> String) -> (String, usize) {
        struct Made<'a>(&'a dyn Fn(usize) -> String, Vec<u8>, usize);
        impl Read for Made<'_> {
            fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
                if self.1.is_empty() {
                    assert!(self.2 < 200_000, "it is read to its end");
                    let path = (self.0)(self.2);
                    self.1 = archive(&[(&path, b"")]);
                    self.1.truncate(self.1.len() - 1024);
                    self.2 += 1;
                }
                let n = to.len().min(self.1.len());
                to[..n].copy_from_slice(&self.1[..n]);
                self.1.drain(..n);
                Ok(n)
            }
        }
        let read = std::cell::Cell::new(0);
        let e = Handed::look(1, &|_, take| {
            let mut made = Made(&path, vec![], 0);
            let r = take(&mut made);
            read.set(made.2);
            r
        });
        (e.err().unwrap(), read.get())
    }

    #[test]
    fn folders_count_as_files_do() {
        let (e, files) = refused(|i| format!("a/{i}/{}x", "d/".repeat(48)));
        assert!(e.contains("files and folders"), "{e}");
        assert!((1_900..2_100).contains(&files), "{files}");
        // files alone, right in one folder
        let (e, files) = refused(|i| format!("a/{i}"));
        assert!(e.contains("files and folders") && files == MOST_FILES, "{e} {files}");
    }

    #[test]
    fn a_file_too_deep_is_refused() {
        let at = |deep: usize| archive(&[(&format!("a/{}x", "d/".repeat(deep - 2)), b"")]);
        let look = |a: Vec<u8>| Handed::look(1, &|_, take| take(&mut &a[..]));
        assert!(look(at(MOST_DEEP)).unwrap().is_some());
        assert!(look(at(MOST_DEEP + 1)).err().unwrap().contains("deep"));
        // as many as one path can have
        assert!(look(at(2_000)).err().unwrap().contains("deep"));
    }

    #[test]
    fn long_names_are_bounded_together() {
        let (e, files) = refused(|i| format!("a/{i}{}", "n".repeat(4_000)));
        assert!(e.contains("names") && files < 10_000, "{e} {files}");
    }
}
