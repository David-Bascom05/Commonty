//! The authority's pin ledger, one per recovery commitment, in format 2: a
//! small manifest at `.retained-v1/pins/<key>` naming a paged, sorted
//! dependency list under `.retained-v1/pin-pages/<key>/<generation>/`. The
//! manifest's atomic write is the commit point; pages are flushed before it.
//! Format 1 (one JSON file with every dependency) is still read, streaming, so
//! snapshots taken before the migration stay readable.
use crate::paged::{self, Cursor, PageDir, Tree};
use serde::{de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor}, Deserialize, Deserializer, Serialize, Serializer};
use std::{cmp::Ordering, fmt, io::{self, Read}, path::{Path, PathBuf}};

pub const FORMAT: u32 = 2;
pub const PINS: &str = ".retained-v1/pins";
pub const PAGES: &str = ".retained-v1/pin-pages";
const MANIFEST_LIMIT: u64 = 1 << 20;
const LEGACY_LIMIT: u64 = 80 * 1024 * 1024;

fn bad(s: impl ToString) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, s.to_string()) }

/// One pinned dependency: a name and the digest of the bytes it must keep.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dep(pub String, pub [u8; 32]);
impl Serialize for Dep {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> { (&self.0, hex::encode(self.1)).serialize(s) }
}
impl<'de> Deserialize<'de> for Dep {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (name, digest): (String, String) = Deserialize::deserialize(d)?;
        let digest = hex::decode(&digest).ok().and_then(|v| <[u8; 32]>::try_from(v).ok()).ok_or_else(|| de::Error::custom("invalid dependency digest"))?;
        Ok(Dep(name, digest))
    }
}
impl From<(String, [u8; 32])> for Dep { fn from((n, d): (String, [u8; 32])) -> Self { Dep(n, d) } }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ledger {
    pub format: u32,
    pub name: String,
    pub digest: String,
    pub generation: String,
    pub dependencies: Tree<Dep>,
    /// The digest of the format 1 file this was migrated from. Records made
    /// before the migration name that digest; it stays valid until the
    /// ledger next changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy: Option<String>,
}

pub fn key(name: &str) -> String { blake3::hash(name.as_bytes()).to_hex().to_string() }
pub fn manifest_path(name: &str) -> String { format!("{PINS}/{}", key(name)) }
pub fn pages_dir(root: &Path, key: &str) -> PathBuf { root.join(PAGES).join(key) }

/// A stored ledger of either format, opened from its manifest path.
pub enum Stored {
    Paged { ledger: Ledger, pages: PathBuf, manifest_digest: String },
    Legacy { path: PathBuf, name: String, digest: String, file_digest: String, size: u64 },
}

/// The ledger at `path` (a file under `<root>/.retained-v1/pins/`), if any.
pub fn open(root: &Path, path: &Path) -> io::Result<Option<Stored>> {
    let file = match crate::nofollow::open(path) { Ok(f) => f, Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None), Err(e) => return Err(e) };
    let size = file.metadata()?.len();
    let mut head = [0u8; 10];
    let mut reader = file.take(LEGACY_LIMIT + 1);
    let n = read_full(&mut reader, &mut head)?;
    if &head[..n] == b"{\"format\":" {
        if size > MANIFEST_LIMIT { return Err(bad("pin ledger manifest exceeds its read budget")); }
        let mut bytes = head[..n].to_vec();
        reader.read_to_end(&mut bytes)?;
        let ledger: Ledger = serde_json::from_slice(&bytes).map_err(bad)?;
        if ledger.format != FORMAT || ledger.generation.is_empty() || !ledger.generation.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(bad("unsupported pin ledger manifest")); }
        let key = path.file_name().ok_or_else(|| bad("pin ledger path"))?.to_string_lossy().into_owned();
        let pages = pages_dir(root, &key).join(&ledger.generation);
        return Ok(Some(Stored::Paged { manifest_digest: blake3::hash(&bytes).to_hex().to_string(), ledger, pages }));
    }
    drop(reader);
    let (name, digest, file_digest) = legacy_each(path, &mut |_| Ok(()))?;
    Ok(Some(Stored::Legacy { path: path.into(), name, digest, file_digest, size }))
}

fn read_full(r: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() { match r.read(&mut buf[n..]) { Ok(0) => break, Ok(k) => n += k, Err(e) if e.kind() == io::ErrorKind::Interrupted => {}, Err(e) => return Err(e) } }
    Ok(n)
}

impl Stored {
    pub fn name(&self) -> &str { match self { Stored::Paged { ledger, .. } => &ledger.name, Stored::Legacy { name, .. } => name } }
    pub fn digest(&self) -> &str { match self { Stored::Paged { ledger, .. } => &ledger.digest, Stored::Legacy { digest, .. } => digest } }
    /// About how many bytes reading the whole ledger costs.
    pub fn weight(&self) -> u64 { match self { Stored::Paged { ledger, .. } => ledger.dependencies.count.saturating_mul(64), Stored::Legacy { size, .. } => *size } }
    pub fn count(&self) -> Option<u64> { match self { Stored::Paged { ledger, .. } => Some(ledger.dependencies.count), Stored::Legacy { .. } => None } }
    /// Whether `pins_digest`, recorded by a retirement, still names this ledger.
    pub fn named_by(&self, pins_digest: &str) -> bool {
        match self {
            Stored::Paged { ledger, manifest_digest, .. } => manifest_digest == pins_digest || ledger.legacy.as_deref() == Some(pins_digest),
            Stored::Legacy { file_digest, .. } => file_digest == pins_digest,
        }
    }
    /// The digest that names this ledger's present content.
    pub fn identity(&self) -> &str { match self { Stored::Paged { manifest_digest, .. } => manifest_digest, Stored::Legacy { file_digest, .. } => file_digest } }
    /// Every dependency in order, one page (or for format 1 one item) resident.
    pub fn each(&self, f: &mut dyn FnMut(Dep) -> io::Result<()>) -> io::Result<()> { self.each_paced(f, &mut |_| {}) }
    pub fn each_paced(&self, f: &mut dyn FnMut(Dep) -> io::Result<()>, pace: &mut dyn FnMut(usize)) -> io::Result<()> {
        match self {
            Stored::Paged { ledger, pages, .. } => {
                let dir = PageDir::new(pages, None);
                let src = paged::Paced { inner: &dir, pace: std::cell::RefCell::new(pace) };
                for dep in Cursor::start(&src, &ledger.dependencies)? { f(dep?)?; }
                Ok(())
            }
            Stored::Legacy { path, .. } => {
                let size = crate::nofollow::open(path)?.metadata()?.len();
                pace(size as usize);
                legacy_each(path, f).map(|_| ())
            }
        }
    }
    /// The digests pinned for `name`: the commitment itself, or its dependency.
    pub fn lookup(&self, name: &str) -> io::Result<Vec<[u8; 32]>> { self.lookup_paced(name, &mut |_| {}) }
    pub fn lookup_paced(&self, name: &str, pace: &mut dyn FnMut(usize)) -> io::Result<Vec<[u8; 32]>> {
        let mut out = Vec::new();
        if self.name() == name { out.push(hex::decode(self.digest()).ok().and_then(|v| <[u8; 32]>::try_from(v).ok()).ok_or_else(|| bad("invalid pin digest"))?); }
        match self {
            Stored::Paged { ledger, pages, .. } => {
                let dir = PageDir::new(pages, None);
                let src = paged::Paced { inner: &dir, pace: std::cell::RefCell::new(pace) };
                out.extend(paged::equal_range(&src, &ledger.dependencies, &by_name(name))?.into_iter().map(|d| d.1));
            }
            Stored::Legacy { .. } => { self.each_paced(&mut |d| { if d.0 == name { out.push(d.1); } Ok(()) }, pace)?; }
        }
        Ok(out)
    }
}

/// Streams a format 1 file: `f` sees each dependency in file order. Returns
/// the commitment's name and digest and the file's own digest.
pub fn legacy_each(path: &Path, f: &mut dyn FnMut(Dep) -> io::Result<()>) -> io::Result<(String, String, String)> {
    struct Hashing<R> { inner: R, hash: blake3::Hasher }
    impl<R: Read> Read for Hashing<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> { let n = self.inner.read(buf)?; self.hash.update(&buf[..n]); Ok(n) }
    }
    let file = crate::nofollow::open(path)?;
    if file.metadata()?.len() > LEGACY_LIMIT { return Err(bad("format 1 pin ledger exceeds its read budget")); }
    let mut reader = Hashing { inner: io::BufReader::new(file.take(LEGACY_LIMIT)), hash: blake3::Hasher::new() };
    let mut failure = None;
    let (name, digest) = {
        let mut de = serde_json::Deserializer::from_reader(&mut reader);
        let out = LegacySeed { f, failure: &mut failure }.deserialize(&mut de);
        let out = match out { Ok(v) => v, Err(e) => return Err(failure.take().unwrap_or_else(|| bad(e))) };
        de.end().map_err(bad)?;
        out
    };
    io::copy(&mut reader, &mut io::sink())?;
    Ok((name, digest, reader.hash.finalize().to_hex().to_string()))
}

struct LegacySeed<'a, 'f> { f: &'a mut dyn FnMut(Dep) -> io::Result<()>, failure: &'f mut Option<io::Error> }
impl<'de> DeserializeSeed<'de> for LegacySeed<'_, '_> {
    type Value = (String, String);
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> { d.deserialize_map(self) }
}
impl<'de> Visitor<'de> for LegacySeed<'_, '_> {
    type Value = (String, String);
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("a format 1 pin ledger") }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let (mut name, mut digest, mut deps) = (None, None, false);
        while let Some(field) = map.next_key::<String>()? {
            match field.as_str() {
                "name" if name.is_none() => name = Some(map.next_value::<String>()?),
                "digest" if digest.is_none() => digest = Some(map.next_value::<String>()?),
                "dependencies" if !deps => { map.next_value_seed(DepsSeed { f: &mut *self.f, failure: &mut *self.failure })?; deps = true; }
                _ => return Err(de::Error::custom("unexpected format 1 pin ledger field")),
            }
        }
        match (name, digest, deps) { (Some(n), Some(d), true) => Ok((n, d)), _ => Err(de::Error::custom("incomplete format 1 pin ledger")) }
    }
}
struct DepsSeed<'a, 'f> { f: &'a mut dyn FnMut(Dep) -> io::Result<()>, failure: &'f mut Option<io::Error> }
impl<'de> DeserializeSeed<'de> for DepsSeed<'_, '_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> { d.deserialize_seq(self) }
}
impl<'de> Visitor<'de> for DepsSeed<'_, '_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("pinned dependencies") }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while let Some((name, digest)) = seq.next_element::<(String, [u8; 32])>()? {
            if let Err(e) = (self.f)(Dep(name, digest)) { *self.failure = Some(e); return Err(de::Error::custom("pin ledger reader stopped")); }
        }
        Ok(())
    }
}

/// Writes the pages of a new generation for `name` and returns its manifest,
/// not yet published. Items must be strictly increasing.
pub fn stage(root: &Path, name: &str, digest: &str, deps: impl IntoIterator<Item = io::Result<Dep>>, legacy: Option<String>, faults: Option<&crate::boxes::Faults>) -> io::Result<Ledger> {
    let generation = hex::encode(crate::crypto::random_bytes::<16>().map_err(|_| io::Error::other("no generation randomness"))?);
    let dir = pages_dir(root, &key(name)).join(&generation);
    let mut pages = PageDir::new(&dir, faults);
    let dependencies = paged::build(&mut pages, deps)?;
    pages.seal()?;
    Ok(Ledger { format: FORMAT, name: name.into(), digest: digest.into(), generation, dependencies, legacy })
}

pub fn encode(ledger: &Ledger) -> io::Result<Vec<u8>> {
    let bytes = serde_json::to_vec(ledger).map_err(bad)?;
    if !bytes.starts_with(b"{\"format\":") || bytes.len() as u64 > MANIFEST_LIMIT { return Err(bad("pin ledger manifest encoding")); }
    Ok(bytes)
}

/// After the manifest for `name` is durable (or removed): every other
/// generation's pages go, a bounded number of files a call. Returns whether
/// nothing is left to collect.
pub fn collect(root: &Path, name: &str, keep: Option<&str>, budget: usize) -> io::Result<bool> {
    let dir = pages_dir(root, &key(name));
    let done = paged::remove_other_generations(&dir, keep, budget)?;
    if done && keep.is_none() {
        match crate::nofollow::remove_dir(&dir) { Ok(()) => {}, Err(e) if e.kind() == io::ErrorKind::NotFound => {}, Err(e) => return Err(e) }
    }
    Ok(done)
}

/// Removes every page generation of `name` that its manifest, as it is on
/// disk now, does not name: what a failed write staged. Never the live one.
pub fn collect_unnamed(root: &Path, name: &str) -> io::Result<()> {
    let keep = match open(root, &root.join(manifest_path(name)))? { Some(Stored::Paged { ledger, .. }) => Some(ledger.generation), _ => None };
    collect(root, name, keep.as_deref(), usize::MAX).map(|_| ())
}

/// Rewrites every format 1 ledger under `root` as format 2, each through its
/// own atomic manifest write, then removes pages no manifest names. Run under
/// the disk's mutation lock. Interrupted anywhere, a rerun converts what is
/// left and collects what the crash stranded; a converted ledger keeps the
/// format 1 file's digest as `legacy`, so records made before still name it.
pub fn migrate(root: &Path, faults: Option<&crate::boxes::Faults>) -> io::Result<usize> {
    let directory = root.join(PINS);
    let entries = match crate::nofollow::read_dir(&directory) { Ok(v) => Some(v), Err(e) if e.kind() == io::ErrorKind::NotFound => None, Err(e) => return Err(e) };
    let mut converted = 0;
    for entry in entries.into_iter().flatten() {
        let entry = entry?;
        if !entry.file_type()?.is_file() { return Err(bad("invalid pin ledger entry")); }
        let path = entry.path();
        let Some(Stored::Legacy { name, digest, file_digest, .. }) = open(root, &path)? else { continue };
        let key = entry.file_name().to_string_lossy().into_owned();
        if key != self::key(&name) { return Err(bad("pin ledger path does not match its commitment")); }
        if converted == 0 { crate::retention::pin_generation(root, false)?; }
        let generation = hex::encode(crate::crypto::random_bytes::<16>().map_err(|_| io::Error::other("no generation randomness"))?);
        let dir = pages_dir(root, &key).join(&generation);
        let streamed = {
            let mut pages = PageDir::new(&dir, faults);
            let mut builder = paged::Builder::new(&mut pages);
            legacy_each(&path, &mut |d| builder.push(d)).and_then(|_| builder.finish())
        };
        let tree = match streamed {
            Ok(tree) => tree,
            Err(e) if e.kind() == io::ErrorKind::InvalidInput => {
                // a file written out of order: sorted in memory, within its read bound
                let mut all = Vec::new();
                legacy_each(&path, &mut |d| { all.push(d); Ok(()) })?;
                all.sort();
                all.dedup();
                crate::paged::remove_other_generations(&pages_dir(root, &key), None, usize::MAX)?;
                paged::build(&mut PageDir::new(&dir, faults), all.into_iter().map(Ok))?
            }
            Err(e) => return Err(e),
        };
        PageDir::new(&dir, faults).seal()?;
        let ledger = Ledger { format: FORMAT, name, digest, generation: generation.clone(), dependencies: tree, legacy: Some(file_digest) };
        crate::boxes::atomic_write(root, &format!("{PINS}/{key}"), &encode(&ledger)?, faults)?;
        crate::retention::sync_parents(root, &directory)?;
        paged::remove_other_generations(&pages_dir(root, &key), Some(&generation), usize::MAX)?;
        converted += 1;
    }
    if converted > 0 { crate::retention::pin_generation(root, true)?; }
    // pages a crash stranded: generations no manifest names, ledgers retired
    let pages = root.join(PAGES);
    let entries = match crate::nofollow::read_dir(&pages) { Ok(v) => Some(v), Err(e) if e.kind() == io::ErrorKind::NotFound => None, Err(e) => return Err(e) };
    for entry in entries.into_iter().flatten() {
        let entry = entry?;
        let key = entry.file_name().to_string_lossy().into_owned();
        match open(root, &directory.join(&key))? {
            Some(Stored::Paged { ledger, .. }) => { paged::remove_other_generations(&entry.path(), Some(&ledger.generation), usize::MAX)?; }
            Some(Stored::Legacy { .. }) => {}
            None => { paged::remove_other_generations(&entry.path(), None, usize::MAX)?; crate::nofollow::remove_dir(entry.path())?; }
        }
    }
    Ok(converted)
}

/// The commitment a ledger file or one of its pages belongs to, for
/// accounting: `relative` is a path under the store's root.
pub fn commitment_of(root: &Path, relative: &str) -> io::Result<Option<String>> {
    let key = if let Some(rest) = relative.strip_prefix(&format!("{PINS}/")) { rest } else if let Some(rest) = relative.strip_prefix(&format!("{PAGES}/")) { rest.split('/').next().unwrap_or_default() } else { return Ok(None) };
    if key.is_empty() || key.contains('/') { return Ok(None); }
    match open(root, &root.join(PINS).join(key)) {
        Ok(found) => Ok(found.map(|s| s.name().to_string())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Compare a dependency with a name alone, for lookups.
pub fn by_name(name: &str) -> impl Fn(&Dep) -> Ordering + '_ { move |d: &Dep| d.0.as_str().cmp(name) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_one_streams_and_its_digest_matches_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let pins = crate::retention::Pins { name: "o/a/recovery/commits/x".into(), digest: "ab".repeat(32), dependencies: (0..500u32).map(|i| (format!("o/a/p/{i:05}"), [i as u8; 32])).collect() };
        let bytes = serde_json::to_vec(&pins).unwrap();
        let path = dir.path().join(".retained-v1/pins/one");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let stored = open(dir.path(), &path).unwrap().unwrap();
        assert!(matches!(stored, Stored::Legacy { .. }));
        assert!(stored.named_by(&blake3::hash(&bytes).to_hex()));
        assert_eq!(stored.name(), pins.name);
        let mut seen = Vec::new();
        stored.each(&mut |d| { seen.push((d.0, d.1)); Ok(()) }).unwrap();
        assert_eq!(seen, pins.dependencies);
        assert_eq!(stored.lookup("o/a/p/00007").unwrap(), vec![[7u8; 32]]);
        std::fs::write(&path, &bytes[..bytes.len() - 3]).unwrap();
        assert!(open(dir.path(), &path).is_err());
    }

    // a crash at every write step of the migration: the ledger is whole in
    // one format or the other, and a rerun finishes with nothing stranded
    #[test]
    fn migration_survives_a_crash_at_every_step_and_is_idempotent() {
        let pins = crate::retention::Pins { name: "o/a/recovery/commits/m".into(), digest: "ab".repeat(32), dependencies: (0..3000u32).map(|i| (format!("o/a/p/{i:05}"), [(i % 251) as u8; 32])).collect() };
        let bytes = serde_json::to_vec(&pins).unwrap();
        let legacy_digest = blake3::hash(&bytes).to_hex().to_string();
        let faults = crate::boxes::Faults::default();
        let mut steps = 0;
        loop {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(manifest_path(&pins.name));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &bytes).unwrap();
            faults.crash_after(steps);
            let crashed = migrate(dir.path(), Some(&faults)).is_err();
            faults.disarm();
            let check = |dir: &Path| {
                let stored = open(dir, &path).unwrap().unwrap();
                assert!(stored.named_by(&legacy_digest), "records made before the migration still name the ledger");
                let mut seen = Vec::new();
                stored.each(&mut |d| { seen.push((d.0, d.1)); Ok(()) }).unwrap();
                assert_eq!(seen, pins.dependencies);
            };
            check(dir.path());
            let left = usize::from(matches!(open(dir.path(), &path).unwrap(), Some(Stored::Legacy { .. })));
            assert_eq!(migrate(dir.path(), None).unwrap(), left);
            check(dir.path());
            assert!(matches!(open(dir.path(), &path).unwrap(), Some(Stored::Paged { .. })));
            assert_eq!(migrate(dir.path(), None).unwrap(), 0, "a finished migration is a no-op");
            let generations = std::fs::read_dir(pages_dir(dir.path(), &key(&pins.name))).unwrap().count();
            assert_eq!(generations, 1, "stranded pages are collected");
            if !crashed { break; }
            steps += 1;
        }
        assert!(steps > 5);
    }

    #[test]
    fn a_staged_ledger_reads_back_after_publication() {
        let dir = tempfile::tempdir().unwrap();
        let name = "o/a/recovery/commits/y";
        let deps: Vec<Dep> = (0..5000u32).map(|i| Dep(format!("o/a/p/{i:06}"), [(i % 251) as u8; 32])).collect();
        let ledger = stage(dir.path(), name, &"cd".repeat(32), deps.iter().cloned().map(Ok), None, None).unwrap();
        crate::boxes::atomic_write(dir.path(), &manifest_path(name), &encode(&ledger).unwrap(), None).unwrap();
        let stored = open(dir.path(), &dir.path().join(manifest_path(name))).unwrap().unwrap();
        assert_eq!(stored.count(), Some(5000));
        assert_eq!(stored.lookup("o/a/p/004321").unwrap(), vec![[(4321 % 251) as u8; 32]]);
        assert!(stored.lookup("o/a/p/absent").unwrap().is_empty());
        assert_eq!(stored.lookup(name).unwrap(), vec![[0xcd; 32]]);
        let mut n = 0;
        stored.each(&mut |_| { n += 1; Ok(()) }).unwrap();
        assert_eq!(n, 5000);
    }
}
