// A repository's page before its copy is whole (docs/design/git.md, Pages):
// while the first mirror of it on this device fetches, what its front page
// draws (the files' list, the newest commits, the README) is read from the
// starts of its packs. git writes a pack newest first, a commit's root tree
// before its files, and nothing before what it is a change of: so a pack cut
// after any object, its count and checksum set again, is a pack of its own.
// The cuts are kept apart from the copy (`kept/<repo>/first.git`), only ever
// read, and gone once the copy is whole: no write sees them
use std::collections::BTreeMap;
use std::io::{BufRead, Read};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};

/// A pack at most this big is fetched whole at once: its start is most of it
pub const SMALL: u64 = 4 << 20;
/// The first cut, all packs together; each next is twice as far
pub const CUT: usize = 1 << 20;
/// No cut goes further: what is past it waits for the copy. These bytes are
/// fetched again with the rest
pub const MOST: usize = 16 << 20;

// the copies being made now, by folder: how many make it, and how many
// times there was more to read
static GOING: Mutex<BTreeMap<PathBuf, (usize, u32)>> = Mutex::new(BTreeMap::new());
static MORE: Condvar = Condvar::new();

fn all() -> MutexGuard<'static, BTreeMap<PathBuf, (usize, u32)>> {
    GOING.lock().unwrap_or_else(|e| e.into_inner())
}

/// A first copy being made, until dropped
pub struct Going(PathBuf);

pub fn begin(bare: PathBuf) -> Going {
    all().entry(bare.clone()).or_default().0 += 1;
    Going(bare)
}

impl Drop for Going {
    fn drop(&mut self) {
        let mut g = all();
        if let Some(e) = g.get_mut(&self.0) {
            e.0 -= 1;
            if e.0 == 0 {
                g.remove(&self.0);
            }
        }
        MORE.notify_all();
    }
}

pub fn more(bare: &Path) {
    if let Some(e) = all().get_mut(bare) {
        e.1 += 1;
    }
    MORE.notify_all();
}

/// How many times there was more to read; None when nobody makes the copy
pub fn stage(bare: &Path) -> Option<u32> {
    all().get(bare).map(|e| e.1)
}

/// Waits until there is more than at `seen`, the copy is made, or a second
/// went by (the caller looks whether it may still answer)
pub fn wait(bare: &Path, seen: u32) {
    let g = all();
    let _ = MORE.wait_timeout_while(g, std::time::Duration::from_secs(1), |g| g.get(bare).is_some_and(|e| e.1 == seen));
}

/// A pack read from its start, as far as asked
pub struct Start<'a> {
    from: Box<dyn Read + 'a>,
    got: Vec<u8>,
    at: usize,
    // nothing past this is asked for yet
    limit: usize,
    // the end of the last whole object, and how many there are up to it
    end: usize,
    objects: u32,
    total: u32,
}

impl Read for Start<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let n = self.fill_buf()?.read(out)?;
        self.consume(n);
        Ok(n)
    }
}

impl BufRead for Start<'_> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.at == self.got.len() && self.at < self.limit {
            let more = (self.limit - self.at).min(64 << 10) as u64;
            (&mut self.from).take(more).read_to_end(&mut self.got)?;
        }
        Ok(&self.got[self.at..])
    }
    fn consume(&mut self, n: usize) {
        self.at += n;
    }
}

impl<'a> Start<'a> {
    pub fn new(from: Box<dyn Read + 'a>) -> Result<Start<'a>, String> {
        Start { from, got: vec![], at: 0, limit: 12, end: 12, objects: 0, total: 0 }.begun()
    }

    /// One whose bytes are given as they come (`feed`), `first` the first
    pub fn of(first: Vec<u8>) -> Result<Start<'static>, String> {
        let limit = first.len();
        Start { from: Box::new(std::io::empty()), got: first, at: 0, limit, end: 12, objects: 0, total: 0 }.begun()
    }

    pub fn feed(&mut self, more: &[u8]) {
        self.got.extend_from_slice(more);
        self.limit = self.got.len();
    }

    fn begun(mut self) -> Result<Start<'a>, String> {
        let s = &mut self;
        let mut head = [0; 12];
        s.read_exact(&mut head).map_err(|e| e.to_string())?;
        if head[..8] != *b"PACK\0\0\0\x02" {
            return Err("not a pack".into());
        }
        s.total = u32::from_be_bytes([head[8], head[9], head[10], head[11]]);
        Ok(self)
    }

    /// Reads on to `to` bytes or its last object; one that goes past `to` is
    /// begun again the next time
    pub fn read_to(&mut self, to: usize) -> Result<(), String> {
        self.limit = self.limit.max(to);
        while self.objects < self.total {
            if let Err(e) = self.object() {
                self.at = self.end;
                return if self.got.len() >= self.limit { Ok(()) } else { Err(format!("a pack: {e}")) };
            }
            self.end = self.at;
            self.objects += 1;
        }
        Ok(())
    }

    /// All that came
    pub fn bytes(self) -> Vec<u8> {
        self.got
    }

    /// How many bytes came
    pub fn came(&self) -> usize {
        self.got.len()
    }

    pub fn whole(&self) -> bool {
        self.objects == self.total
    }

    // past one object: its kind and size, what it is a change of, its bytes
    fn object(&mut self) -> std::io::Result<()> {
        let odd = |w: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, w.to_string());
        let mut b = self.byte()?;
        let kind = (b >> 4) & 7;
        let mut size = u64::from(b & 15);
        let mut shift = 4;
        while b & 0x80 != 0 {
            b = self.byte()?;
            size |= u64::from(b & 0x7f).checked_shl(shift).ok_or_else(|| odd("an object's size"))?;
            shift += 7;
        }
        match kind {
            1..=4 => {}
            6 => while self.byte()? & 0x80 != 0 {},
            // named, so it may stand anywhere: a cut could lack it
            _ => return Err(odd("a kind of object not cut at")),
        }
        let n = std::io::copy(&mut flate2::bufread::ZlibDecoder::new(&mut *self).take(size.saturating_add(1)), &mut std::io::sink())?;
        if n != size { Err(odd("an object of another size")) } else { Ok(()) }
    }

    fn byte(&mut self) -> std::io::Result<u8> {
        let mut b = [0];
        self.read_exact(&mut b)?;
        Ok(b[0])
    }

    /// The pack up to here, as one of its own, lent to `use_it`: written over
    /// what came and put back, so a large one is never held twice
    pub fn cut<T>(&mut self, use_it: impl FnOnce(&[u8]) -> T) -> Option<T> {
        use sha1::{Digest, Sha1};
        if self.objects == 0 {
            return None;
        }
        let (end, came) = (self.end, self.got.len());
        self.got.resize(came.max(end + 20), 0);
        let (count, past) = (self.total.to_be_bytes(), self.got[end..end + 20].to_vec());
        self.got[8..12].copy_from_slice(&self.objects.to_be_bytes());
        let sum = Sha1::digest(&self.got[..end]);
        self.got[end..end + 20].copy_from_slice(&sum);
        let out = use_it(&self.got[..end + 20]);
        self.got[8..12].copy_from_slice(&count);
        self.got[end..end + 20].copy_from_slice(&past);
        self.got.truncate(came);
        Some(out)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::gitcli::Git;

    fn git(dir: &Path, args: &[&str]) -> String {
        let o = std::process::Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=ann", "-c", "user.email=ann@example.org", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap().trim().to_string()
    }

    // a push whose folders stand behind large files: its first part has every
    // folder's list, the README and the small files; nothing is left out
    #[test]
    fn what_is_looked_at_first_is_pushed_first() {
        let tmp = tempfile::tempdir().unwrap();
        let work = tmp.path().join("work");
        std::fs::create_dir_all(work.join("assets")).unwrap();
        std::fs::create_dir_all(work.join("src/deep er")).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        let noise = |n: u64| (0..1u64 << 14).flat_map(|i| *blake3::hash(&(n << 32 | i).to_le_bytes()).as_bytes()).collect::<Vec<u8>>();
        for n in 0..3 {
            std::fs::write(work.join(format!("assets/{n}.bin")), noise(n)).unwrap();
            std::fs::write(work.join("src/deep er/größe.rs"), format!("fn n{n}() {{}}\n")).unwrap();
            std::fs::write(work.join("zoom.md"), format!("Zoom {n}\n")).unwrap();
            std::fs::write(work.join("readme.md"), format!("# Shed {n}\n").repeat(500)).unwrap();
            git(&work, &["add", "-A"]);
            git(&work, &["commit", "-qm", &format!("Change {n}")]);
        }
        git(&work, &["tag", "-am", "First", "v1", "main~1"]);
        let id = |r: &str| git(&work, &["rev-parse", r]);
        let (tip, tag) = (id("main"), id("v1"));
        let (pack, objects) = Git::at(&work.join(".git")).pack(&[tip.clone(), tag.clone()], &[]).unwrap();
        assert_eq!(objects as usize, git(&work, &["rev-list", "--objects", "--all"]).lines().count());
        let mut s = Start::new(Box::new(&pack[..])).unwrap();
        s.read_to(64 << 10).unwrap();
        let bare = tmp.path().join("first.git");
        crate::gixops::init_bare(&bare).unwrap();
        s.cut(|cut| Git::at(&bare).index_pack(cut)).unwrap().unwrap();
        for here in ["main", "main~2", "v1", "main^{tree}", "main:src/deep er", "main:readme.md", "main:src/deep er/größe.rs", "main:zoom.md", "main~2:src"] {
            assert!(crate::gixops::has(&bare, &id(here)), "{here} is not in the first part");
        }
        assert!(!crate::gixops::has(&bare, &id("main:assets/0.bin")));
        // the next push has only what is new
        let (_, more) = Git::at(&work.join(".git")).pack(std::slice::from_ref(&tip), &[id("main~1")]).unwrap();
        assert_eq!(more as usize, git(&work, &["rev-list", "--objects", "main", "^main~1"]).lines().count());
    }

    // every cut of a pack full of changes opens with git, and with what a
    // phone has in its place; none goes past what was asked
    #[test]
    fn a_pack_cut_after_any_object_is_a_pack() {
        let tmp = tempfile::tempdir().unwrap();
        let work = tmp.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        for n in 0..12 {
            for f in 0..6u32 {
                // its own lines, one of them changed each time
                let line = |i: u32| if i < n * 7 && i % 7 == 0 { format!("changed {i}\n") } else { format!("{}\n", blake3::hash(&(f * 1000 + i).to_le_bytes()).to_hex()) };
                std::fs::write(work.join(format!("f{f}.txt")), (0..200).map(line).collect::<String>()).unwrap();
            }
            git(&work, &["add", "-A"]);
            git(&work, &["commit", "-qm", &format!("Change {n}")]);
        }
        let tip = git(&work, &["rev-parse", "main"]);
        let (pack, objects) = Git::at(&work.join(".git")).pack(std::slice::from_ref(&tip), &[]).unwrap();
        let mut s = Start::new(Box::new(&pack[..])).unwrap();
        assert_eq!(s.total, objects);
        assert!(s.cut(|_| ()).is_none());
        let mut cuts = 0;
        for to in (0..pack.len()).step_by(pack.len() / 60).chain([pack.len()]) {
            let before = s.objects;
            s.read_to(to).unwrap();
            assert!(s.got.len() <= to.max(12), "read {} of {to}", s.got.len());
            let Some(cut) = s.cut(<[u8]>::to_vec).filter(|_| s.objects > before) else { continue };
            cuts += 1;
            for phone in [false, true] {
                let bare = tmp.path().join(format!("{to}-{phone}.git"));
                crate::gixops::init_bare(&bare).unwrap();
                if phone { crate::gixops::index_pack(&bare, &cut).unwrap() } else { Git::at(&bare).index_pack(&cut).unwrap() }
                assert!(crate::gixops::has(&bare, &tip), "no tip in {} objects cut at {to} (phone: {phone}): {}", s.objects, git(&bare, &["cat-file", "--batch-check", "--batch-all-objects"]));
            }
        }
        assert!(cuts >= 5 && s.whole(), "{cuts} cuts, {} of {objects}", s.objects);
        assert_eq!(s.cut(<[u8]>::to_vec).unwrap(), pack);
        // one given as it comes is cut the same, and is whole again after
        let (first, rest) = pack.split_at(pack.len() / 3);
        let mut fed = Start::of(first.to_vec()).unwrap();
        fed.read_to(first.len()).unwrap();
        let cut = fed.cut(<[u8]>::to_vec).unwrap();
        assert!(cut.len() <= first.len() + 20 && !fed.whole());
        fed.feed(rest);
        fed.read_to(pack.len()).unwrap();
        assert!(fed.whole());
        assert_eq!(fed.bytes(), pack);
        // one that ends early says so, and is no pack past its last object
        let mut short = Start::new(Box::new(&pack[..pack.len() / 2])).unwrap();
        assert!(short.read_to(pack.len()).is_err());
    }
}
