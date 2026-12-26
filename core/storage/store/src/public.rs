//! Public fleet files (docs/design/storage.md, Public fleet files): the one
//! exception to "nothing stored unencrypted", for public data the service
//! ships (the map). The file is cut into CHUNK-byte chunks, each split 2+1
//! into pieces named by their own BLAKE3 hash; an admin-signed record names
//! every chunk's hash and its pieces'. A box takes a piece into `public/`
//! only when a signed record names it; a reader checks each piece and each
//! chunk before it uses a byte.
use crate::boxes::PieceStore;
use crate::erasure;
use serde::{Deserialize, Serialize};
use ssh_key::{PublicKey, SshSig};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const CHUNK: u64 = 4 << 20;
pub const K: usize = 2;
pub const M: usize = 1;
/// The namespace admin keys sign public records under (`ssh-keygen -Y sign -n`).
pub const NAMESPACE: &str = "commonty-public-file";

/// One chunk: its hash, and its pieces' (K data then M parity), with the
/// box each was put on (hex of its key).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chunk {
    pub hash: String,
    pub pieces: Vec<String>,
    pub at: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub name: String,
    pub version: u64,
    pub size: u64,
    pub blake3: String,
    pub chunk: u64,
    pub chunks: Vec<Chunk>,
}

/// What a box stores and a reader fetches: the record's exact bytes and an
/// admin's signature over them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Signed {
    pub record: String,
    pub signature: String,
}

/// How long a replaced version's pieces stay after the new record is out.
pub const KEEP_OLD: u64 = 7 * 86400;

pub fn record_name(name: &str) -> String { format!("public/records/{name}") }
/// Where a new version's record waits while its pieces go up: it lets the
/// boxes take them, and readers never use it.
pub fn staged_name(name: &str) -> String { format!("public/staged/{name}") }
/// Where a device or box with the file and no admin key leaves the record
/// it made, unsigned, beside the pieces it staged (`by`: its key, hex). Only
/// for the file a device without a key may stage: the admin's device then
/// reads every chunk back and checks it before it signs anything.
pub fn staging_name(name: &str, by: &str) -> String { format!("public/staging/{name}/{by}") }
/// The one file staged without a key: the map's planet, versioned by its date.
pub const STAGEABLE: &str = "planet.pmtiles";
/// A staging record's most bytes; the most one stager may stage on a box,
/// and all stagers together.
pub const MOST_STAGING_RECORD: usize = 32 << 20;
pub const MOST_STAGED: u64 = 256 << 30;
pub const MOST_STAGED_A_BOX: u64 = 512 << 30;
/// How long staged pieces and their record wait for an admin's signature.
pub const STAGING_KEPT: u64 = 7 * 86400;
/// Who may stage: the keys an admin listed (its account's devices and the
/// boxes it owns), signed with an admin key under its own namespace.
pub const STAGERS: &str = "public/stagers";
pub const STAGERS_NAMESPACE: &str = "commonty-public-stagers";
const STAGING_CONTEXT: &[u8] = b"commonty public staging\0";
pub fn piece_name(hash: &str) -> String { format!("public/pieces/{hash}") }

fn hex32(s: &str) -> bool { s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) }

/// A name a public file may have: letters, digits, '.', '-', '_'.
pub fn name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= 128 && !name.starts_with('.') && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

impl Signed {
    /// The record, when one of `admins` (fleet.json's adminKeys) signed
    /// exactly these bytes and the record is well formed.
    pub fn open(&self, admins: &[String]) -> Result<Record, String> {
        let sig = SshSig::from_pem(self.signature.trim()).map_err(|_| "not a signature")?;
        let signed = admins.iter().any(|line| PublicKey::from_openssh(line.trim()).is_ok_and(|k| k.verify(NAMESPACE, self.record.as_bytes(), &sig).is_ok()));
        if !signed { return Err("no admin of this fleet signed this record".into()); }
        let r: Record = serde_json::from_str(&self.record).map_err(|e| e.to_string())?;
        r.check()?;
        Ok(r)
    }
}

impl Record {
    /// Well formed: a plain name, this chunk size, and every hash and box key 64 hex digits.
    pub fn check(&self) -> Result<(), String> {
        let r = self;
        if !name_ok(&r.name) || r.chunk != CHUNK || !hex32(&r.blake3) || r.chunks.len() as u64 != r.size.div_ceil(CHUNK) {
            return Err("a malformed public record".into());
        }
        if r.chunks.iter().any(|c| !hex32(&c.hash) || c.pieces.len() != K + M || !c.pieces.iter().all(|p| hex32(p)) || c.at.len() != K + M || !c.at.iter().all(|a| hex32(a))) {
            return Err("a malformed public record".into());
        }
        Ok(())
    }
}

/// A chunk's pieces, each named by its own hash.
pub fn split(chunk: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let (_, pieces) = erasure::split(chunk, K, M).map_err(|e| format!("{e:?}"))?;
    Ok(pieces.into_iter().map(|p| (hex::encode(blake3::hash(&p).as_bytes()), p)).collect())
}

/// The chunk back from any K of its pieces (None where missing), checked:
/// every piece against its name, the chunk against the record's hash.
pub fn join(c: &Chunk, len: usize, got: &[Option<Vec<u8>>]) -> Result<Vec<u8>, String> {
    if got.len() != K + M { return Err("a chunk has three pieces".into()); }
    let mut pieces: Vec<Option<Vec<u8>>> = Vec::with_capacity(K + M);
    for (p, name) in got.iter().zip(&c.pieces) {
        pieces.push(p.clone().filter(|b| hex::encode(blake3::hash(b).as_bytes()) == *name));
    }
    if pieces.iter().flatten().count() < K { return Err("too few whole pieces of a public chunk".into()); }
    let piece_len = pieces.iter().flatten().map(Vec::len).next().unwrap_or(0);
    if pieces.iter().flatten().any(|p| p.len() != piece_len) { return Err("a chunk's pieces differ in length".into()); }
    let all = erasure::restore(&pieces, K, M, piece_len).map_err(|e| format!("{e:?}"))?;
    let chunk = erasure::join(&all[..K], K, len);
    if hex::encode(blake3::hash(&chunk).as_bytes()) != c.hash { return Err("a public chunk does not match its record".into()); }
    Ok(chunk)
}


/// The boxes a public file is put on: each box's key (hex) and a way to it.
pub type Boxes = [(String, Arc<dyn PieceStore>)];

fn hash_hex(b: &[u8]) -> String { hex::encode(blake3::hash(b).as_bytes()) }

/// Fills `buf` from `r` as far as it goes; the count read.
fn fill(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// Every chunk of a file in turn, with its index.
fn each_chunk(path: &Path, f: impl FnMut(usize, &[u8]) -> Result<(), String>) -> Result<(), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    each_chunk_of(std::io::BufReader::with_capacity(1 << 20, file), f)
}

fn each_chunk_of(mut from: impl Read, mut f: impl FnMut(usize, &[u8]) -> Result<(), String>) -> Result<(), String> {
    let mut buf = vec![0u8; CHUNK as usize];
    for i in 0.. {
        let n = fill(&mut from, &mut buf).map_err(|e| e.to_string())?;
        if n == 0 { break; }
        f(i, &buf[..n])?;
        if n < buf.len() { break; }
    }
    Ok(())
}

/// The box piece `j` of chunk `i` goes to: three different boxes a chunk,
/// and the chunks spread over all of them.
pub fn place(i: usize, j: usize, boxes: usize) -> usize { (i + j) % boxes }

/// The record of a file as it would be put on `boxes` (their keys): the same
/// from any device that has the file and knows the same boxes.
pub fn plan(path: &Path, name: &str, version: u64, boxes: &[String]) -> Result<Record, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    plan_of(std::io::BufReader::with_capacity(1 << 20, file), name, version, boxes, &|_| {})
}

/// The record of the bytes `from` gives, read once as they come (the
/// release reads the planet so, straight from Protomaps, keeping none of
/// it); `progress` is told the bytes read.
pub fn plan_of(from: impl Read, name: &str, version: u64, boxes: &[String], progress: &dyn Fn(u64)) -> Result<Record, String> {
    let mut boxes = boxes.to_vec();
    boxes.sort();
    boxes.dedup();
    if !name_ok(name) { return Err(format!("{name}: not a public file's name")); }
    if boxes.len() < K + M { return Err(format!("a public file needs {} boxes, this fleet has {}", K + M, boxes.len())); }
    let mut whole = blake3::Hasher::new();
    let (mut size, mut chunks) = (0u64, Vec::new());
    each_chunk_of(from, |i, c| {
        whole.update(c);
        size += c.len() as u64;
        progress(size);
        let pieces = split(c)?;
        chunks.push(Chunk { hash: hash_hex(c), pieces: pieces.into_iter().map(|p| p.0).collect(), at: (0..K + M).map(|j| boxes[place(i, j, boxes.len())].clone()).collect() });
        Ok(())
    })?;
    Ok(Record { name: name.into(), version, size, blake3: whole.finalize().to_hex().to_string(), chunk: CHUNK, chunks })
}

fn store_of<'a>(boxes: &'a Boxes, key: &str) -> Option<&'a Arc<dyn PieceStore>> { boxes.iter().find(|b| b.0 == key).map(|b| &b.1) }

fn put_all(boxes: &Boxes, name: &str, bytes: &[u8]) -> Result<(), String> {
    for (key, store) in boxes {
        store.put(name, bytes).map_err(|e| format!("box {}: {name}: {e}", &key[..8.min(key.len())]))?;
    }
    Ok(())
}

/// Puts a file up as a public fleet file (storage.md, Public fleet files)
/// on a device that holds an admin key: its record signed and staged, then
/// `upload`. `sign` is the admin's signature over the record's bytes
/// (`ssh-keygen -Y sign`).
pub fn publish(path: &Path, name: &str, version: u64, boxes: &Boxes, sign: &dyn Fn(&[u8]) -> Result<String, String>, progress: &(dyn Fn(&str, u64, u64) + Sync)) -> Result<Signed, String> {
    let keys: Vec<String> = boxes.iter().map(|b| b.0.clone()).collect();
    progress("reading", 0, 1);
    let record = plan(path, name, version, &keys)?;
    let text = serde_json::to_string(&record).map_err(|e| e.to_string())?;
    let signed = Signed { signature: sign(text.as_bytes())?, record: text };
    put_all(boxes, &staged_name(name), &serde_json::to_vec(&signed).map_err(|e| e.to_string())?)?;
    upload(path, &signed, boxes, progress)?;
    Ok(signed)
}

/// The keys that may stage, and the list's version (a newer list replaces an older).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stagers {
    pub version: u64,
    /// when the list stops counting (seconds since 1970): a list nobody renews dies
    pub expires: u64,
    pub keys: Vec<String>,
}

/// How far ahead a stager list may run; `public stagers` gives 90 days.
pub const MOST_STAGERS_LIFE: u64 = 400 * 86400;
pub const STAGERS_LIFE: u64 = 90 * 86400;

/// The stager list, when one of `admins` signed exactly these bytes and it
/// has not expired at `now` (nor runs implausibly far ahead).
pub fn open_stagers(s: &Signed, admins: &[String], now: u64) -> Result<Stagers, String> {
    let sig = SshSig::from_pem(s.signature.trim()).map_err(|_| "not a signature")?;
    if !admins.iter().any(|line| PublicKey::from_openssh(line.trim()).is_ok_and(|k| k.verify(STAGERS_NAMESPACE, s.record.as_bytes(), &sig).is_ok())) {
        return Err("no admin of this fleet signed this list".into());
    }
    let l: Stagers = serde_json::from_str(&s.record).map_err(|e| e.to_string())?;
    if !l.keys.iter().all(|k| hex32(k)) { return Err("a malformed stager list".into()); }
    if l.expires <= now || l.expires > now.saturating_add(MOST_STAGERS_LIFE) { return Err("a stager list out of its time".into()); }
    Ok(l)
}

/// What an admin puts on every box to name who may stage.
pub fn put_stagers(keys: &[[u8; 32]], version: u64, expires: u64, boxes: &Boxes, sign: &dyn Fn(&[u8]) -> Result<String, String>) -> Result<Signed, String> {
    let text = serde_json::to_string(&Stagers { version, expires, keys: keys.iter().map(hex::encode).collect() }).map_err(|e| e.to_string())?;
    let signed = Signed { signature: sign(text.as_bytes())?, record: text };
    put_all(boxes, STAGERS, &serde_json::to_vec(&signed).map_err(|e| e.to_string())?)?;
    Ok(signed)
}

/// The newest stager list an admin signed that any box holds.
pub fn stagers(admins: &[String], boxes: &Boxes, now: u64) -> Option<Stagers> {
    boxes.iter().filter_map(|(_, s)| s.get(STAGERS).ok())
        .filter_map(|b| serde_json::from_slice::<Signed>(&b).ok())
        .filter_map(|s| open_stagers(&s, admins, now).ok())
        .max_by_key(|l| l.version)
}

/// What admins took off members' sites (sites.md, Suspended): the whole list,
/// signed under its own namespace and replaced whole by a newer one.
pub const SUSPENDED: &str = "public/suspended";
pub const SUSPENDED_NAMESPACE: &str = "commonty-suspended";
pub const MOST_SUSPENDED: usize = 1 << 20;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suspended {
    pub version: u64,
    /// Sites by label (`name--member`), their previews too.
    pub sites: BTreeSet<String>,
    /// Files by the SHA-256 of a chunk of theirs, whoever's they are.
    pub files: BTreeSet<String>,
}

/// Whether this can name something to suspend: a site's label or a chunk's
/// SHA-256. An address or a preview's label would match nothing.
pub fn suspendable(what: &str) -> bool {
    let part = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    hex32(what) || what.split_once("--").is_some_and(|(name, member)| part(name) && part(member) && !member.contains("--"))
}

impl Suspended {
    /// Adds or takes off a site or a file; whether that changed the list.
    pub fn set(&mut self, what: &str, on: bool) -> bool {
        let list = if hex32(what) { &mut self.files } else { &mut self.sites };
        if on { list.insert(what.into()) } else { list.remove(what) }
    }
}

/// The list, when one of `admins` signed exactly these bytes.
pub fn open_suspended(s: &Signed, admins: &[String]) -> Result<Suspended, String> {
    let sig = SshSig::from_pem(s.signature.trim()).map_err(|_| "not a signature")?;
    if !admins.iter().any(|line| PublicKey::from_openssh(line.trim()).is_ok_and(|k| k.verify(SUSPENDED_NAMESPACE, s.record.as_bytes(), &sig).is_ok())) {
        return Err("no admin of this fleet signed this list".into());
    }
    let l: Suspended = serde_json::from_str(&s.record).map_err(|e| e.to_string())?;
    if !l.files.iter().all(|f| hex32(f)) { return Err("a malformed list of what is suspended".into()); }
    Ok(l)
}

/// The list a box holds; none when it has none. One that cannot be read is
/// an error, never an empty list.
pub fn suspended_at(store: &dyn PieceStore, admins: &[String]) -> Result<Option<(Signed, Suspended)>, String> {
    let bytes = match store.get(SUSPENDED) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let signed: Signed = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let list = open_suspended(&signed, admins)?;
    Ok(Some((signed, list)))
}

/// The newest list any of these boxes holds, and the boxes that did not say.
pub fn suspended(admins: &[String], boxes: &Boxes) -> (Option<(Signed, Suspended)>, Vec<String>) {
    let (mut newest, mut silent) = (None::<(Signed, Suspended)>, Vec::new());
    for ((key, _), said) in boxes.iter().zip(of_each(boxes, |store| suspended_at(store, admins))) {
        match said {
            Ok(Some(l)) if newest.as_ref().is_none_or(|n| l.1.version > n.1.version) => newest = Some(l),
            Ok(_) => {}
            Err(e) => silent.push(format!("box {}: {e}", &key[..8.min(key.len())])),
        }
    }
    (newest, silent)
}

// asked all at once: one that is away and slow to say so holds up no other
fn of_each<T: Send>(boxes: &Boxes, ask: impl Fn(&dyn PieceStore) -> T + Sync) -> Vec<T> {
    let ask = &ask;
    std::thread::scope(|s| {
        let asked: Vec<_> = boxes.iter().map(|(_, store)| s.spawn(move || ask(store.as_ref()))).collect();
        asked.into_iter().map(|a| a.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}

/// Gives every box the list; what went wrong, by box. One box that is away
/// does not keep it from the others.
pub fn put_suspended(signed: &Signed, boxes: &Boxes) -> Result<Vec<String>, String> {
    let bytes = serde_json::to_vec(signed).map_err(|e| e.to_string())?;
    let took = of_each(boxes, |store| store.put(SUSPENDED, &bytes));
    Ok(boxes.iter().zip(took).filter_map(|((key, _), took)| took.err().map(|e| format!("box {}: {e}", &key[..8.min(key.len())]))).collect())
}

/// Suspends `what` or lifts it, by an admin's signature (`sign`, under
/// SUSPENDED_NAMESPACE) over the whole new list, given to every box; the
/// boxes it did not reach, which take it from the others. A box that does not
/// say what is suspended now may hold a newer list, and signing over that one
/// would lift what is on it: only with `anyway`.
pub fn change_suspended(what: &str, on: bool, admins: &[String], boxes: &Boxes, now: u64, anyway: &dyn Fn(&[String]) -> bool, sign: &dyn Fn(&[u8]) -> Result<String, String>) -> Result<Vec<String>, String> {
    if on && !suspendable(what) {
        return Err(format!("{what} is neither a site's name--member nor a file's chunk hash (64 small hex digits)"));
    }
    let (held, silent) = suspended(admins, boxes);
    if !silent.is_empty() && !anyway(&silent) {
        return Err(format!("not every box said what is suspended now\n{}", silent.join("\n")));
    }
    let mut list = held.map(|h| h.1).unwrap_or_default();
    if !list.set(what, on) {
        return Err(format!("{what} is {} suspended", if on { "already" } else { "not" }));
    }
    // past any a box that did not say may hold
    list.version = (list.version + 1).max(now);
    let record = serde_json::to_string(&list).map_err(|e| e.to_string())?;
    let signature = sign(record.as_bytes())?;
    let away = put_suspended(&Signed { record, signature }, boxes)?;
    if away.len() == boxes.len() { return Err(format!("no box took it\n{}", away.join("\n"))); }
    Ok(away)
}

/// A staging record as its stager sends it: the record, the stager's key and
/// its signature over the record (hex), so no box can make one up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Staged {
    pub record: Record,
    pub by: String,
    pub signature: String,
}

fn staging_message(r: &Record) -> Result<Vec<u8>, String> {
    let mut m = STAGING_CONTEXT.to_vec();
    m.extend(serde_json::to_vec(r).map_err(|e| e.to_string())?);
    Ok(m)
}

impl Staged {
    pub fn new(record: Record, signer: &dyn crate::keys::KeySigner) -> Result<Staged, String> {
        let sig = signer.sign(&staging_message(&record)?);
        Ok(Staged { record, by: hex::encode(signer.public()), signature: hex::encode(sig) })
    }

    /// The record, when `by` is one of `stagers`, signed it, and it is well formed.
    pub fn open(&self, stagers: &Stagers) -> Result<&Record, String> {
        if !stagers.keys.contains(&self.by) { return Err("this key may not stage: an admin has not named it".into()); }
        let key: [u8; 32] = hex::decode(&self.by).ok().and_then(|b| b.try_into().ok()).ok_or("not a stager's key")?;
        let sig: [u8; 64] = hex::decode(&self.signature).ok().and_then(|b| b.try_into().ok()).ok_or("not a signature")?;
        let key = ed25519_dalek::VerifyingKey::from_bytes(&key).map_err(|_| "not a stager's key")?;
        key.verify_strict(&staging_message(&self.record)?, &ed25519_dalek::Signature::from_bytes(&sig)).map_err(|_| "the stager did not sign this record")?;
        self.record.check()?;
        Ok(&self.record)
    }
}

/// A staging record as a box keeps it: as sent, and when it first came.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Staging {
    pub at: u64,
    pub staged: Staged,
}

/// The length every piece of chunk `i` of `r` has.
pub fn piece_len(r: &Record, i: usize) -> Option<u64> {
    let len = r.size.checked_sub(i as u64 * CHUNK)?.min(CHUNK);
    commonty_storage_core::ratio::piece_len(len, K as u64)
}

/// A version a device without a key may stage and an admin's device signs,
/// failing closed: only the planet, versioned by an eight-digit date that is
/// a real day, not after the day after tomorrow, and newer than the version
/// signed now.
pub fn plausible(name: &str, version: u64, signed: Option<u64>, now: u64) -> bool {
    if name != STAGEABLE || !(10_000_000..100_000_000).contains(&version) || signed.is_some_and(|v| version <= v) { return false; }
    let (y, m, d) = (version / 10_000, version / 100 % 100, version % 100);
    let long = match m { 1 | 3 | 5 | 7 | 8 | 10 | 12 => 31, 4 | 6 | 9 | 11 => 30, 2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29, 2 => 28, _ => return false };
    if d == 0 || d > long { return false; }
    // days since 1970 of that date
    let (y, m) = if m <= 2 { (y as i64 - 1, m as i64 + 9) } else { (y as i64, m as i64 - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + d as i64 - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    days <= (now / 86_400) as i64 + 2
}

/// A file's record and every piece left on the boxes by a device without
/// an admin key (`by`, its key in hex), for an admin's device to check and
/// sign. Nothing is published; pieces already there are not sent again.
pub fn stage(path: &Path, name: &str, version: u64, signer: &dyn crate::keys::KeySigner, boxes: &Boxes, progress: &(dyn Fn(&str, u64, u64) + Sync)) -> Result<Record, String> {
    let keys: Vec<String> = boxes.iter().map(|b| b.0.clone()).collect();
    progress("reading", 0, 1);
    let record = plan(path, name, version, &keys)?;
    let staged = Staged::new(record.clone(), signer)?;
    put_all(boxes, &staging_name(name, &staged.by), &serde_json::to_vec(&staged).map_err(|e| e.to_string())?)?;
    put_pieces(path, &record, boxes, progress)?;
    Ok(record)
}

/// The staged versions of `name` the boxes hold that are worth checking:
/// signed by a stager an admin named, and `plausible`; each once, newest
/// first, with who staged it. Never what a box merely lists.
pub fn staging(name: &str, admins: &[String], boxes: &Boxes, now: u64) -> Vec<Staged> {
    let Some(stagers) = stagers(admins, boxes, now) else { return Vec::new() };
    let signed = newest(name, admins, boxes).ok().map(|(_, r)| r.version);
    let mut out: Vec<Staged> = Vec::new();
    for (_, s) in boxes {
        for n in s.list(&format!("public/staging/{name}/")).unwrap_or_default() {
            let Some(st) = s.get(&n).ok().and_then(|b| serde_json::from_slice::<Staging>(&b).ok()) else { continue };
            let Ok(r) = st.staged.open(&stagers) else { continue };
            if r.name != name || !plausible(name, r.version, signed, now) { continue; }
            if !out.iter().any(|o| o.record == st.staged.record) { out.push(st.staged); }
        }
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.record.version));
    out
}

/// What the admin's device does before it signs: reads every chunk of the
/// staged file back from the boxes, each piece and chunk checked against
/// the record, the whole against its BLAKE3, and a planet's header as a
/// PMTiles v3 file. `progress` is told the bytes read of the whole.
pub fn verify(record: &Record, boxes: &Boxes, progress: &(dyn Fn(u64, u64) + Sync)) -> Result<(), String> {
    record.check()?;
    let reader = Reader::new(record.clone(), boxes, None);
    let mut whole = blake3::Hasher::new();
    for i in 0..record.chunks.len() as u64 {
        let c = reader.read(i * CHUNK, CHUNK).map_err(|e| format!("chunk {i}: {e}"))?;
        if i == 0 && record.name.ends_with(".pmtiles") && (c.len() < 8 || &c[..7] != b"PMTiles" || c[7] != 3) {
            return Err("the staged file is not a PMTiles v3 file".into());
        }
        whole.update(&c);
        progress(((i + 1) * CHUNK).min(record.size), record.size);
    }
    if whole.finalize().to_hex().as_str() != record.blake3 { return Err("the staged file is not the one its record names".into()); }
    Ok(())
}

/// Where Protomaps lists its dated planet builds, each with its size and
/// BLAKE3 (`b3sum`): what a staged planet must be before an admin signs it.
pub const UPSTREAM: &str = "https://build-metadata.protomaps.dev/builds.json";
/// The most the build list may be (it is tens of kilobytes).
pub const MOST_UPSTREAM: u64 = 4 << 20;

/// The staged planet is exactly Protomaps' build of its date: the build list
/// (`builds`, fetched by the admin's own device from UPSTREAM) names
/// `<version>.pmtiles` with the record's size and whole-file BLAKE3. A build
/// the list does not name, or names without a BLAKE3, is never signed.
pub fn upstream_matches(record: &Record, builds: &[u8]) -> Result<(), String> {
    #[derive(Deserialize)]
    struct Build { key: String, size: u64, b3sum: Option<String> }
    if record.name != STAGEABLE { return Err("only the planet has an upstream build".into()); }
    let list: Vec<Build> = serde_json::from_slice(builds).map_err(|e| format!("Protomaps' build list does not read: {e}"))?;
    let key = format!("{}.pmtiles", record.version);
    let b = list.iter().find(|b| b.key == key).ok_or_else(|| format!("Protomaps lists no build {key}"))?;
    let b3 = b.b3sum.as_deref().ok_or_else(|| format!("Protomaps gives no BLAKE3 for {key}"))?;
    if b.size != record.size || !b3.eq_ignore_ascii_case(&record.blake3) {
        return Err(format!("the staged planet is not Protomaps' build {key}"));
    }
    Ok(())
}

/// What an admin's device does with a staged planet: it must be Protomaps'
/// build of its date (upstream_matches, `builds` fetched by this device),
/// then every chunk is read back from the boxes and checked (verify), and
/// only then is it signed and published.
pub fn check_and_sign(record: &Record, boxes: &Boxes, builds: &[u8], progress: &(dyn Fn(u64, u64) + Sync), sign: &dyn Fn(&[u8]) -> Result<String, String>) -> Result<Signed, String> {
    upstream_matches(record, builds)?;
    verify(record, boxes, progress)?;
    sign_verified(record, boxes, sign)
}

/// The admin's signature over a record its device has verified, and the
/// record published: every piece is already in place.
fn sign_verified(record: &Record, boxes: &Boxes, sign: &dyn Fn(&[u8]) -> Result<String, String>) -> Result<Signed, String> {
    let text = serde_json::to_string(record).map_err(|e| e.to_string())?;
    let signed = Signed { signature: sign(text.as_bytes())?, record: text };
    put_all(boxes, &record_name(&record.name), &serde_json::to_vec(&signed).map_err(|e| e.to_string())?)?;
    Ok(signed)
}

/// Every piece of `path` put where `record` says, each checked against it
/// (a file that is not the one recorded is refused); pieces already there
/// are not sent again, so a stopped upload picks up where it was.
fn put_pieces(path: &Path, record: &Record, boxes: &Boxes, progress: &(dyn Fn(&str, u64, u64) + Sync)) -> Result<(), String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size != record.size { return Err("this file is not the one the record names".into()); }
    each_chunk(path, |i, c| {
        put_chunk(record, i, c, boxes)?;
        progress("sending", ((i as u64 + 1) * CHUNK).min(record.size), record.size);
        Ok(())
    })
}

// chunk `i`'s pieces where the record says, the chunk checked against it
// first; pieces already there are not sent again
fn put_chunk(record: &Record, i: usize, c: &[u8], boxes: &Boxes) -> Result<(), String> {
    let want = record.chunks.get(i).ok_or("this file is not the one the record names")?;
    if hash_hex(c) != want.hash { return Err("this file is not the one the record names".into()); }
    let pieces = split(c)?;
    std::thread::scope(|s| {
        let jobs: Vec<_> = pieces.iter().zip(&want.at).map(|((h, p), at)| s.spawn(move || -> Result<(), String> {
            let store = store_of(boxes, at).ok_or("a box the record names is gone")?;
            if store.exists(&piece_name(h)).unwrap_or(false) { return Ok(()); }
            store.put(&piece_name(h), p).map_err(|e| format!("box {}: {e}", &at[..8.min(at.len())]))
        })).collect();
        jobs.into_iter().try_for_each(|j| j.join().unwrap_or(Err("a put stopped".into())))
    })
}

/// The chunks of a signed record that are not whole on the boxes it names:
/// each box's pieces listed once.
pub fn missing(record: &Record, boxes: &Boxes) -> Vec<usize> {
    let listed: HashMap<&str, std::collections::HashSet<String>> =
        boxes.iter().filter_map(|(k, s)| s.list("public/pieces/").ok().map(|l| (k.as_str(), l.into_iter().collect()))).collect();
    record.chunks.iter().enumerate().filter(|(_, c)| {
        c.pieces.iter().zip(&c.at).any(|(h, at)| !listed.get(at.as_str()).is_some_and(|l| l.contains(&piece_name(h))))
    }).map(|(i, _)| i).collect()
}

/// A signed record's file put up from wherever its bytes are (`chunk(i)`
/// gives chunk i, from Protomaps or a release): the record staged on every
/// box so they take its pieces, each chunk not yet whole fetched, checked
/// against the record and its pieces put where it says, then the record
/// published once every chunk is whole. A stopped fill picks up where it
/// was; the version the boxes hold stays published until this one is whole.
pub fn fill_from(signed: &Signed, boxes: &Boxes, chunk: &dyn Fn(usize) -> Result<Vec<u8>, String>, progress: &(dyn Fn(&str, u64, u64) + Sync)) -> Result<(), String> {
    let record: Record = serde_json::from_str(&signed.record).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec(signed).map_err(|e| e.to_string())?;
    put_all(boxes, &staged_name(&record.name), &bytes)?;
    let todo = missing(&record, boxes);
    let n = todo.len() as u64;
    for (k, i) in todo.into_iter().enumerate() {
        let c = chunk(i)?;
        if c.len() as u64 != (record.size - i as u64 * CHUNK).min(CHUNK) { return Err(format!("chunk {i} came back at another length")); }
        put_chunk(&record, i, &c, boxes)?;
        progress("filling", k as u64 + 1, n);
    }
    let (_, bad) = recheck(signed, false, boxes, &|_| {});
    if bad > 0 { return Err(format!("{bad} chunks of {} are not whole", record.name)); }
    put_all(boxes, &record_name(&record.name), &bytes)
}

/// The fleet's public files as a release names them (`map.signed`, signed
/// by an admin under INDEX_NAMESPACE): each file's name and version, its
/// signed record's file beside the index, and where its bytes are (a full
/// address, or a file beside the index). Nothing in it is trusted for the
/// bytes: every chunk is checked against the record, which an admin signed.
pub const INDEX: &str = "map.signed";
pub const INDEX_NAMESPACE: &str = "commonty-public-index";
/// An index and a record are fetched with these bounds.
pub const MOST_INDEX: u64 = 1 << 20;
pub const MOST_RECORD: u64 = 30 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    pub files: Vec<Listed>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listed {
    pub name: String,
    pub version: u64,
    pub record: String,
    pub source: String,
}

/// The index, when one of `admins` signed exactly these bytes under its namespace.
pub fn open_index(s: &Signed, admins: &[String]) -> Result<Index, String> {
    let sig = SshSig::from_pem(s.signature.trim()).map_err(|_| "not a signature")?;
    if !admins.iter().any(|line| PublicKey::from_openssh(line.trim()).is_ok_and(|k| k.verify(INDEX_NAMESPACE, s.record.as_bytes(), &sig).is_ok())) {
        return Err("no admin of this fleet signed this index".into());
    }
    let i: Index = serde_json::from_str(&s.record).map_err(|e| e.to_string())?;
    let plain = |f: &str| name_ok(f) || f.starts_with("https://");
    if i.files.iter().any(|f| !name_ok(&f.name) || !name_ok(&f.record) || !plain(&f.source)) { return Err("a malformed public index".into()); }
    Ok(i)
}

/// Where a listed file's record or bytes are, from the index's own address.
pub fn beside(index_url: &str, file: &str) -> String {
    if file.starts_with("https://") { return file.to_string(); }
    format!("{}/{file}", index_url.rsplit_once('/').map_or(index_url, |(dir, _)| dir))
}

/// The pieces put up under a signed, staged record, read back whole, then
/// the record published.
pub fn upload(path: &Path, signed: &Signed, boxes: &Boxes, progress: &(dyn Fn(&str, u64, u64) + Sync)) -> Result<(), String> {
    let record: Record = serde_json::from_str(&signed.record).map_err(|e| e.to_string())?;
    put_pieces(path, &record, boxes, progress)?;
    let (_, bad) = recheck(signed, true, boxes, &|i| progress("reading back", ((i as u64 + 1) * CHUNK).min(record.size), record.size));
    if bad > 0 { return Err(format!("{bad} chunks could not be read back whole")); }
    put_all(boxes, &record_name(&record.name), &serde_json::to_vec(signed).map_err(|e| e.to_string())?)
}

/// Checks each chunk's pieces on the boxes the record names (whole and by
/// hash when `full`, else that they are there) and puts any missing or
/// altered piece back from the other two. Returns the pieces put back and
/// the chunks that could not be made whole.
pub fn recheck(signed: &Signed, full: bool, boxes: &Boxes, progress: &(dyn Fn(usize) + Sync)) -> (usize, usize) {
    let Ok(record) = serde_json::from_str::<Record>(&signed.record) else { return (0, 1) };
    let (mut fixed, mut bad) = (0, 0);
    // for presence alone, each box's list once, not a request a piece
    let listed: HashMap<&str, std::collections::HashSet<String>> = if full { HashMap::new() } else {
        boxes.iter().filter_map(|(k, s)| s.list("public/pieces/").ok().map(|l| (k.as_str(), l.into_iter().collect()))).collect()
    };
    let listed = &listed;
    for (i, c) in record.chunks.iter().enumerate() {
        let len = (record.size - i as u64 * CHUNK).min(CHUNK) as usize;
        let have: Vec<bool> = std::thread::scope(|s| {
            let jobs: Vec<_> = c.pieces.iter().zip(&c.at).map(|(h, at)| s.spawn(move || {
                let Some(store) = store_of(boxes, at) else { return false };
                if full { return store.get(&piece_name(h)).is_ok_and(|b| hash_hex(&b) == *h); }
                match listed.get(at.as_str()) {
                    Some(l) => l.contains(&piece_name(h)),
                    None => store.exists(&piece_name(h)).unwrap_or(false),
                }
            })).collect();
            jobs.into_iter().map(|j| j.join().unwrap_or(false)).collect()
        });
        if have.iter().all(|h| *h) { progress(i); continue; }
        let got: Vec<Option<Vec<u8>>> = c.pieces.iter().zip(&c.at).zip(&have).map(|((h, at), ok)| if *ok { store_of(boxes, at).and_then(|s| s.get(&piece_name(h)).ok()) } else { None }).collect();
        let rebuilt = join(c, len, &got).and_then(|chunk| split(&chunk));
        match rebuilt {
            Ok(pieces) => {
                for (((h, p), at), ok) in pieces.iter().zip(&c.at).zip(&have) {
                    if *ok { continue; }
                    match store_of(boxes, at).map(|s| s.put(&piece_name(h), p)) {
                        Some(Ok(())) => fixed += 1,
                        _ => { bad += 1; break; }
                    }
                }
            }
            Err(_) => bad += 1,
        }
        progress(i);
    }
    (fixed, bad)
}

/// The newest record of `name` any of the boxes holds that an admin signed.
pub fn newest(name: &str, admins: &[String], boxes: &Boxes) -> Result<(Signed, Record), String> {
    // every box at once: together they take as long as the slowest
    let answers: Vec<Option<Vec<u8>>> = std::thread::scope(|t| {
        let asks: Vec<_> = boxes.iter().map(|(_, store)| t.spawn(move || store.get(&record_name(name)).ok())).collect();
        asks.into_iter().map(|a| a.join().ok().flatten()).collect()
    });
    let mut best: Option<(Signed, Record)> = None;
    for bytes in answers.into_iter().flatten() {
        let Ok(s) = serde_json::from_slice::<Signed>(&bytes) else { continue };
        let Ok(r) = s.open(admins) else { continue };
        if best.as_ref().is_none_or(|b| r.version > b.1.version) { best = Some((s, r)); }
    }
    best.ok_or_else(|| format!("no box holds a signed {name}"))
}

/// Where a Reader keeps chunks on this device: the chunks last used within
/// `cap` bytes, sealed with `key` and named by a keyed hash, so the cache
/// does not show which parts of the file (which places, for the map) were read.
pub struct Disk {
    pub dir: PathBuf,
    pub cap: u64,
    pub key: [u8; 32],
}

impl Disk {
    fn path(&self, hash: &str) -> PathBuf { self.dir.join(blake3::keyed_hash(&self.key, hash.as_bytes()).to_hex().as_str()) }
}

// how long a box has to send anything before the third piece is asked for too
const HEDGE: std::time::Duration = std::time::Duration::from_millis(150);
// a piece's first bytes, asked for on their own beside the rest: once they
// are here its box is sending
const FIRST: u64 = 16 << 10;

/// Reads a public file by ranges: each chunk fetched from the two nearest
/// of its pieces (the third when one fails), checked against the signed
/// record, and kept in memory and, when given, in a sealed disk cache.
pub struct Reader {
    record: Record,
    boxes: Vec<(String, Arc<dyn PieceStore>)>,
    disk: Option<Disk>,
    mem: Mutex<VecDeque<(usize, Arc<Vec<u8>>)>>,
    fetching: Mutex<HashMap<usize, Arc<Mutex<()>>>>,
}

const IN_MEMORY: usize = 8;

impl Reader {
    pub fn new(record: Record, boxes: &Boxes, disk: Option<Disk>) -> Reader {
        if let Some(d) = &disk { let _ = std::fs::create_dir_all(&d.dir); }
        Reader { record, boxes: boxes.to_vec(), disk, mem: Mutex::new(VecDeque::new()), fetching: Mutex::new(HashMap::new()) }
    }

    pub fn record(&self) -> &Record { &self.record }

    /// `len` bytes from `offset`, fewer at the end of the file.
    pub fn read(&self, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        let end = offset.saturating_add(len).min(self.record.size);
        let mut out = Vec::with_capacity(end.saturating_sub(offset) as usize);
        let mut at = offset;
        while at < end {
            let i = (at / CHUNK) as usize;
            let chunk = self.chunk(i)?;
            let from = (at - i as u64 * CHUNK) as usize;
            let to = ((end - i as u64 * CHUNK) as usize).min(chunk.len());
            out.extend_from_slice(&chunk[from..to]);
            at = i as u64 * CHUNK + to as u64;
        }
        Ok(out)
    }

    fn remembered(&self, i: usize) -> Option<Arc<Vec<u8>>> {
        let mut mem = self.mem.lock().unwrap_or_else(|e| e.into_inner());
        let at = mem.iter().position(|(j, _)| *j == i)?;
        let hit = mem.remove(at)?;
        mem.push_front(hit.clone());
        Some(hit.1)
    }

    fn remember(&self, i: usize, c: Arc<Vec<u8>>) {
        let mut mem = self.mem.lock().unwrap_or_else(|e| e.into_inner());
        mem.retain(|(j, _)| *j != i);
        mem.push_front((i, c));
        mem.truncate(IN_MEMORY);
    }

    fn chunk(&self, i: usize) -> Result<Arc<Vec<u8>>, String> {
        if let Some(c) = self.remembered(i) { return Ok(c); }
        // one fetch a chunk: a second asker waits for the first
        let gate = self.fetching.lock().unwrap_or_else(|e| e.into_inner()).entry(i).or_default().clone();
        let _held = gate.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = self.remembered(i) { return Ok(c); }
        let c = self.record.chunks.get(i).ok_or("past the end of the file")?;
        let len = (self.record.size - i as u64 * CHUNK).min(CHUNK) as usize;
        let cached = self.disk.as_ref().map(|d| d.path(&c.hash));
        let from_disk = self.disk.as_ref().zip(cached.as_ref())
            .and_then(|(d, p)| crate::crypto::open(&d.key, c.hash.as_bytes(), &std::fs::read(p).ok()?).ok())
            .filter(|b| b.len() == len && hash_hex(b) == c.hash);
        let chunk = match from_disk {
            Some(b) => {
                if let Some(p) = &cached { let _ = std::fs::File::options().append(true).open(p).and_then(|f| f.set_modified(std::time::SystemTime::now())); }
                b
            }
            None => {
                let b = self.fetch(c, len)?;
                if let (Some(d), Some(p)) = (&self.disk, &cached) {
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                    let sealed = crate::crypto::seal(&d.key, c.hash.as_bytes(), &b).map_err(|e| e.to_string())?;
                    if crate::boxes::atomic_write(&d.dir, name, &sealed, None).is_ok() { trim(&d.dir, d.cap); }
                }
                b
            }
        };
        let chunk = Arc::new(chunk);
        self.remember(i, chunk.clone());
        self.fetching.lock().unwrap_or_else(|e| e.into_inner()).remove(&i);
        Ok(chunk)
    }

    // The data pieces first, both at once. The parity piece too as soon as
    // one fails, or when a box has sent nothing in a moment: any two make the
    // chunk, so a silent box holds nothing up, and one that is sending is
    // waited for, as a piece asked for twice costs half a chunk more
    fn fetch(&self, c: &Chunk, len: usize) -> Result<Vec<u8>, String> {
        let whole = commonty_storage_core::ratio::piece_len(len as u64, K as u64).ok_or("no such piece")?;
        let (tell, told) = std::sync::mpsc::channel();
        // on its own thread: a box that never answers is not waited for
        let ask = |j: usize| {
            for (part, at, n) in [(0, 0, FIRST.min(whole)), (1, FIRST.min(whole), whole.saturating_sub(FIRST))] {
                let (name, tell) = (piece_name(&c.pieces[j]), tell.clone());
                match store_of(&self.boxes, &c.at[j]).cloned() {
                    Some(_) if n == 0 => { let _ = tell.send((j, part, Some(vec![]))); }
                    Some(store) => { std::thread::spawn(move || { let _ = tell.send((j, part, store.get_range(&name, at, n).ok())); }); }
                    None => { let _ = tell.send((j, part, None)); }
                }
            }
        };
        let mut parts: Vec<[Option<Vec<u8>>; 2]> = (0..K + M).map(|_| [None, None]).collect();
        let mut got: Vec<Option<Vec<u8>>> = (0..K + M).map(|_| None).collect();
        (0..K).for_each(&ask);
        let until = std::time::Instant::now() + HEDGE;
        let (mut out, mut spare, mut looked) = (2 * K, false, false);
        while out > 0 && got.iter().flatten().count() < K {
            let left = until.saturating_duration_since(std::time::Instant::now());
            let answer = if spare || looked { told.recv().ok() } else { told.recv_timeout(left).ok() };
            let lost = match answer {
                Some((j, part, bytes)) => {
                    out -= 1;
                    let failed = bytes.is_none();
                    parts[j][part] = bytes;
                    match &parts[j] {
                        [Some(a), Some(b)] => {
                            got[j] = Some([a.as_slice(), b].concat()).filter(|p| hash_hex(p) == c.pieces[j]);
                            got[j].is_none()
                        }
                        _ => failed,
                    }
                }
                None => { looked = true; parts[..K].iter().any(|p| p.iter().flatten().all(Vec::is_empty)) }
            };
            if lost && !spare {
                spare = true;
                (K..K + M).for_each(&ask);
                out += 2 * M;
            }
        }
        join(c, len, &got)
    }
}

/// A Disk cache's folder back within `cap` bytes, the chunks used longest
/// ago going first (also when the person lowers the cap).
pub fn trim(dir: &Path, cap: u64) {
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .filter_map(|e| { let m = e.metadata().ok()?; m.is_file().then(|| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len(), e.path())) })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, size, path) in files {
        if total <= cap { break; }
        if std::fs::remove_file(&path).is_ok() { total -= size; }
    }
}

/// The digest the admin was shown of a record: what sign() must be given back.
pub fn digest(r: &Record) -> String {
    blake3::hash(&serde_json::to_vec(r).unwrap_or_default()).to_hex().to_string()
}

/// Many small files as one public file (the map's glyphs): "CMTYPAK1", the
/// index's length (u64 LE), the index (JSON: name -> [offset, length] after
/// it), then the files.
pub const PACK_MAGIC: &[u8; 8] = b"CMTYPAK1";
const MOST_PACK_INDEX: u64 = 16 << 20;

pub fn pack(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut index = std::collections::BTreeMap::new();
    let mut data = Vec::new();
    for (name, b) in files {
        if index.insert(name.clone(), (data.len() as u64, b.len() as u64)).is_some() { return Err(format!("{name} twice in a pack")); }
        data.extend_from_slice(b);
    }
    let index = serde_json::to_vec(&index).map_err(|e| e.to_string())?;
    let mut out = PACK_MAGIC.to_vec();
    out.extend_from_slice(&(index.len() as u64).to_le_bytes());
    out.extend(index);
    out.extend(data);
    Ok(out)
}

/// A pack's index, read once; its files read by range.
pub struct Pack {
    index: std::collections::BTreeMap<String, (u64, u64)>,
    base: u64,
}

impl Pack {
    pub fn open(r: &Reader) -> Result<Pack, String> {
        let head = r.read(0, 16)?;
        if head.len() < 16 || &head[..8] != PACK_MAGIC { return Err("not a pack".into()); }
        let len = u64::from_le_bytes(head[8..16].try_into().map_err(|_| "not a pack")?);
        if len > MOST_PACK_INDEX { return Err("a pack's index too large".into()); }
        let index: std::collections::BTreeMap<String, (u64, u64)> = serde_json::from_slice(&r.read(16, len)?).map_err(|e| e.to_string())?;
        let base = 16 + len;
        if index.values().any(|(o, l)| o.checked_add(*l).and_then(|e| e.checked_add(base)).is_none_or(|e| e > r.record().size)) {
            return Err("a pack's index points past its end".into());
        }
        Ok(Pack { index, base })
    }

    /// The file named so, or None.
    pub fn get(&self, r: &Reader, name: &str) -> Result<Option<Vec<u8>>, String> {
        match self.index.get(name) {
            Some((o, l)) => r.read(self.base + o, *l).map(Some),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssh_key::{private::Ed25519Keypair, HashAlg, LineEnding, PrivateKey};

    #[test]
    fn only_a_sites_label_or_a_chunks_hash_can_be_suspended() {
        let hash = "0a".repeat(32);
        for yes in ["blog--ann", "my-shop--ann-lee", &hash] { assert!(suspendable(yes), "{yes}"); }
        for no in ["", "blog", "--ann", "blog--", "https://blog--ann.example.org/", "blog--ann.example.org", "Blog--ann", "pr-5--blog--ann", &hash.to_uppercase()] {
            assert!(!suspendable(no), "{no}");
        }
    }

    fn bytes(n: usize) -> Vec<u8> { (0..n).map(|i| (i * 7 + i / 300) as u8).collect() }

    #[test]
    fn a_chunk_comes_back_from_any_two_pieces_and_nothing_altered_passes() {
        let data = bytes(1_000_003);
        let pieces = split(&data).unwrap();
        let c = Chunk { hash: hex::encode(blake3::hash(&data).as_bytes()), pieces: pieces.iter().map(|p| p.0.clone()).collect(), at: vec!["b".repeat(64); 3] };
        let all: Vec<Option<Vec<u8>>> = pieces.iter().map(|p| Some(p.1.clone())).collect();
        for gone in 0..3 {
            let mut some = all.clone();
            some[gone] = None;
            assert_eq!(join(&c, data.len(), &some).unwrap(), data);
        }
        // a piece altered is left out; with only two whole it still rebuilds
        let mut bad = all.clone();
        bad[0].as_mut().unwrap()[5] ^= 1;
        assert_eq!(join(&c, data.len(), &bad).unwrap(), data);
        bad[1].as_mut().unwrap()[5] ^= 1;
        assert!(join(&c, data.len(), &bad).is_err());
        // a record naming another chunk
        let wrong = Chunk { hash: "0".repeat(64), ..c };
        assert!(join(&wrong, data.len(), &all).is_err());
    }

    // a box that answers right, but late
    struct Late(Arc<crate::boxes::MemStore>, std::time::Duration);
    impl PieceStore for Late {
        fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> { self.0.put(n, b) }
        fn get(&self, n: &str) -> std::io::Result<Vec<u8>> { std::thread::sleep(self.1); self.0.get(n) }
        fn get_range(&self, n: &str, at: u64, len: u64) -> std::io::Result<Vec<u8>> { std::thread::sleep(self.1); self.0.get_range(n, at, len) }
        fn exists(&self, n: &str) -> std::io::Result<bool> { self.0.exists(n) }
        fn delete(&self, n: &str) -> std::io::Result<()> { self.0.delete(n) }
        fn list(&self, p: &str) -> std::io::Result<Vec<String>> { self.0.list(p) }
        fn free(&self) -> std::io::Result<u64> { self.0.free() }
        fn list_page(&self, p: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> { self.0.list_page(p, after, limit) }
        fn space(&self) -> std::io::Result<(u64, u64)> { self.0.space() }
        fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { self.0.disks() }
        fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(true) }
        crate::no_retention!();
    }

    // any two of a chunk's three pieces make it: a box that takes seconds to
    // answer holds up neither a part of the map nor finding its record twice
    #[test]
    fn a_slow_box_holds_nothing_up() {
        use crate::boxes::MemStore;
        const SLOW: std::time::Duration = std::time::Duration::from_secs(3);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map.pmtiles");
        let data = bytes((CHUNK * 2 + 12_345) as usize);
        std::fs::write(&path, &data).unwrap();
        let mems: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 30))).collect();
        let boxes = |late: usize| -> Vec<(String, Arc<dyn PieceStore>)> {
            mems.iter().enumerate().map(|(i, m)| (format!("{i}").repeat(64), if i < late { Arc::new(Late(m.clone(), SLOW)) as Arc<dyn PieceStore> } else { m.clone() as Arc<dyn PieceStore> })).collect()
        };
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[3; 32]));
        let admins = vec![key.public_key().to_openssh().unwrap()];
        let sign = |b: &[u8]| Ok(key.sign(NAMESPACE, HashAlg::Sha512, b).unwrap().to_pem(LineEnding::LF).unwrap());
        publish(&path, "map.pmtiles", 1, &boxes(0), &sign, &|_, _, _| {}).unwrap();
        let (_, r) = newest("map.pmtiles", &admins, &boxes(0)).unwrap();
        // whichever of a chunk's pieces it holds
        let reader = Reader::new(r, &boxes(1), None);
        let t = std::time::Instant::now();
        for i in 0..3 { assert_eq!(reader.read(i * CHUNK, 100).unwrap(), data[(i * CHUNK) as usize..(i * CHUNK + 100) as usize]); }
        assert!(t.elapsed() < SLOW, "a part waited for the slow box: {:?}", t.elapsed());
        // two of them slow: asked at once, not one after the other
        let t = std::time::Instant::now();
        newest("map.pmtiles", &admins, &boxes(2)).unwrap();
        assert!(t.elapsed() < SLOW * 2, "the boxes were asked in turn: {:?}", t.elapsed());
    }

    // a box that answers at once, over a line that takes its time for the bytes
    struct Thin(Arc<crate::boxes::MemStore>);
    impl Thin {
        fn sent(&self, b: Vec<u8>) -> Vec<u8> { std::thread::sleep(std::time::Duration::from_micros(b.len() as u64 / 5)); b }
    }
    impl PieceStore for Thin {
        fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> { self.0.put(n, b) }
        fn get(&self, n: &str) -> std::io::Result<Vec<u8>> { self.0.get(n).map(|b| self.sent(b)) }
        fn get_range(&self, n: &str, at: u64, len: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(n, at, len).map(|b| self.sent(b)) }
        fn exists(&self, n: &str) -> std::io::Result<bool> { self.0.exists(n) }
        fn delete(&self, n: &str) -> std::io::Result<()> { self.0.delete(n) }
        fn list(&self, p: &str) -> std::io::Result<Vec<String>> { self.0.list(p) }
        fn free(&self) -> std::io::Result<u64> { self.0.free() }
        fn list_page(&self, p: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> { self.0.list_page(p, after, limit) }
        fn space(&self) -> std::io::Result<(u64, u64)> { self.0.space() }
        fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { self.0.disks() }
        fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(true) }
        crate::no_retention!();
    }

    // boxes that are sending are waited for: a chunk costs its own bytes,
    // not half as many again
    #[test]
    fn a_chunk_on_its_way_is_not_asked_for_twice() {
        use crate::boxes::MemStore;
        use std::sync::atomic::Ordering::Relaxed;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map.pmtiles");
        let data = bytes(CHUNK as usize * 2);
        std::fs::write(&path, &data).unwrap();
        let mems: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 30))).collect();
        let name = |i: usize| format!("{i}").repeat(64);
        let quick: Vec<(String, Arc<dyn PieceStore>)> = mems.iter().enumerate().map(|(i, m)| (name(i), m.clone() as Arc<dyn PieceStore>)).collect();
        let thin: Vec<(String, Arc<dyn PieceStore>)> = mems.iter().enumerate().map(|(i, m)| (name(i), Arc::new(Thin(m.clone())) as Arc<dyn PieceStore>)).collect();
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[3; 32]));
        let admins = vec![key.public_key().to_openssh().unwrap()];
        let sign = |b: &[u8]| Ok(key.sign(NAMESPACE, HashAlg::Sha512, b).unwrap().to_pem(LineEnding::LF).unwrap());
        publish(&path, "map.pmtiles", 1, &quick, &sign, &|_, _, _| {}).unwrap();
        let (_, r) = newest("map.pmtiles", &admins, &quick).unwrap();
        let read = || mems.iter().map(|m| m.read_bytes.load(Relaxed)).sum::<u64>();
        let before = read();
        let reader = Reader::new(r, &thin, None);
        for i in 0..2 { assert_eq!(reader.read(i * CHUNK, 100).unwrap(), data[(i * CHUNK) as usize..(i * CHUNK + 100) as usize]); }
        assert!(read() - before <= 2 * CHUNK + 1024, "{} bytes for two chunks of {CHUNK}", read() - before);
    }

    #[test]
    fn a_file_put_up_reads_back_by_range_and_heals_a_lost_piece() {
        use crate::boxes::MemStore;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map.pmtiles");
        let data = bytes((CHUNK * 2 + 12_345) as usize);
        std::fs::write(&path, &data).unwrap();
        let mems: Vec<Arc<MemStore>> = (0..4).map(|_| Arc::new(MemStore::new(1 << 30))).collect();
        let boxes: Vec<(String, Arc<dyn PieceStore>)> = mems.iter().enumerate().map(|(i, m)| (format!("{i}").repeat(64), m.clone() as Arc<dyn PieceStore>)).collect();
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[3; 32]));
        let admins = vec![key.public_key().to_openssh().unwrap()];
        let sign = |b: &[u8]| Ok(key.sign(NAMESPACE, HashAlg::Sha512, b).unwrap().to_pem(LineEnding::LF).unwrap());
        // too few boxes: refused before anything is put
        assert!(publish(&path, "map.pmtiles", 1, &boxes[..2], &sign, &|_, _, _| {}).is_err());
        let signed = publish(&path, "map.pmtiles", 1, &boxes, &sign, &|_, _, _| {}).unwrap();
        let (_, r) = newest("map.pmtiles", &admins, &boxes).unwrap();
        assert_eq!((r.size, r.chunks.len()), (data.len() as u64, 3));
        for c in &r.chunks { let mut at = c.at.clone(); at.sort(); at.dedup(); assert_eq!(at.len(), 3, "three boxes a chunk"); }
        // ranges across chunk edges, and past the end
        let cache = dir.path().join("cache");
        let disk = |key: u8| Some(Disk { dir: cache.clone(), cap: CHUNK * 2, key: [key; 32] });
        let reader = Reader::new(r.clone(), &boxes, disk(1));
        for (off, len) in [(0, 10), (CHUNK - 5, 10), (CHUNK * 2 + 12_000, 1000), (5, CHUNK * 3)] {
            let end = (off + len).min(data.len() as u64);
            assert_eq!(reader.read(off, len).unwrap(), data[off as usize..end as usize]);
        }
        // the disk cache stays within its cap and serves a new reader with no box
        let on_disk: u64 = std::fs::read_dir(&cache).unwrap().flatten().filter(|e| e.path().is_file()).map(|e| e.metadata().unwrap().len()).sum();
        assert!(on_disk <= CHUNK * 2);
        let none: Vec<(String, Arc<dyn PieceStore>)> = Vec::new();
        let offline = Reader::new(r.clone(), &none, disk(1));
        assert_eq!(offline.read(CHUNK * 2, 100).unwrap(), data[(CHUNK * 2) as usize..(CHUNK * 2 + 100) as usize]);
        // the cache names no chunk and holds no plain bytes; another key reads none of it
        for e in std::fs::read_dir(&cache).unwrap().flatten().filter(|e| e.path().is_file()) {
            assert!(r.chunks.iter().all(|c| *e.file_name() != *c.hash));
            let b = std::fs::read(e.path()).unwrap();
            assert!(!b.windows(64).any(|w| data[CHUNK as usize * 2..CHUNK as usize * 2 + 64] == *w));
        }
        assert!(Reader::new(r.clone(), &none, disk(2)).read(CHUNK * 2, 100).is_err());
        // a cached chunk altered on disk is not used
        let p = disk(1).unwrap().path(&r.chunks[2].hash);
        let mut bad = std::fs::read(&p).unwrap();
        bad[40] ^= 1;
        std::fs::write(&p, bad).unwrap();
        assert!(Reader::new(r.clone(), &none, disk(1)).read(CHUNK * 2, 100).is_err());
        // a box loses a piece and another's is altered: the data reads, and the re-check puts both back
        let c0 = &r.chunks[0];
        let lost = boxes.iter().position(|b| b.0 == c0.at[0]).unwrap();
        mems[lost].delete(&piece_name(&c0.pieces[0])).unwrap();
        let altered = boxes.iter().position(|b| b.0 == r.chunks[1].at[2]).unwrap();
        assert!(mems[altered].tamper(&piece_name(&r.chunks[1].pieces[2]), 9));
        let fresh = Reader::new(r.clone(), &boxes, None);
        assert_eq!(fresh.read(0, 100).unwrap(), data[..100]);
        assert_eq!(recheck(&signed, false, &boxes, &|_| {}), (1, 0));
        assert_eq!(recheck(&signed, true, &boxes, &|_| {}), (1, 0));
        assert_eq!(recheck(&signed, true, &boxes, &|_| {}), (0, 0));
        // a newer version is what readers take
        publish(&path, "map.pmtiles", 2, &boxes, &sign, &|_, _, _| {}).unwrap();
        assert_eq!(newest("map.pmtiles", &admins, &boxes).unwrap().1.version, 2);
    }

    #[test]
    fn a_device_without_the_key_stages_and_the_admin_signs_only_what_its_device_read_back_whole() {
        use crate::boxes::MemStore;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("planet.pmtiles");
        let mut data = bytes((CHUNK + 777) as usize);
        data[..8].copy_from_slice(b"PMTiles\x03");
        std::fs::write(&path, &data).unwrap();
        let mems: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 30))).collect();
        let boxes: Vec<(String, Arc<dyn PieceStore>)> = mems.iter().enumerate().map(|(i, m)| (format!("{i}").repeat(64), m.clone() as Arc<dyn PieceStore>)).collect();
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[3; 32]));
        let admins = vec![key.public_key().to_openssh().unwrap()];
        let sign = |b: &[u8]| Ok(key.sign(NAMESPACE, HashAlg::Sha512, b).unwrap().to_pem(LineEnding::LF).unwrap());
        let now = 1_796_774_400; // 2026-12-09
        use crate::keys::{FileDeviceKey, KeySigner};
        let (mine, stranger) = (FileDeviceKey::from_secret([1; 32]), FileDeviceKey::from_secret([2; 32]));
        let by = hex::encode(mine.public());
        let list_sign = |b: &[u8]| Ok(key.sign(STAGERS_NAMESPACE, HashAlg::Sha512, b).unwrap().to_pem(LineEnding::LF).unwrap());
        put_stagers(&[mine.public()], 1, now + STAGERS_LIFE, &boxes, &list_sign).unwrap();
        // MemStore keeps what it is given; a box wraps a staging record with when it came
        let wrap = |by: &str| for (_, s) in &boxes {
            let n = staging_name(STAGEABLE, by);
            let st: Staged = serde_json::from_slice(&s.get(&n).unwrap()).unwrap();
            s.put(&n, &serde_json::to_vec(&Staging { at: 0, staged: st }).unwrap()).unwrap();
        };
        let r = stage(&path, STAGEABLE, 20261201, &mine, &boxes, &|_, _, _| {}).unwrap();
        wrap(&by);
        assert!(newest(STAGEABLE, &admins, &boxes).is_err(), "staging publishes nothing");
        // a key the admin did not name, or a staging a box made up, is never offered
        stage(&path, STAGEABLE, 20261202, &stranger, &boxes, &|_, _, _| {}).unwrap();
        wrap(&hex::encode(stranger.public()));
        let mut made_up = Staged::new(r.clone(), &stranger).unwrap();
        made_up.by = by.clone();
        made_up.record.version = 20261205;
        for (_, s) in &boxes { s.put(&staging_name(STAGEABLE, "c"), &serde_json::to_vec(&Staging { at: 0, staged: made_up.clone() }).unwrap()).unwrap(); }
        let found = staging(STAGEABLE, &admins, &boxes, now);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].record, r);
        assert_eq!(found[0].by, by);
        // without a list an admin signed, nothing at all
        assert!(staging(STAGEABLE, &[], &boxes, now).is_empty());
        verify(&r, &boxes, &|_, _| {}).unwrap();
        // a piece altered on one box still reads from the other two; on two, the check fails
        let c = &r.chunks[1];
        let at = |j: usize| boxes.iter().position(|b| b.0 == c.at[j]).unwrap();
        assert!(mems[at(0)].tamper(&piece_name(&c.pieces[0]), 3));
        verify(&r, &boxes, &|_, _| {}).unwrap();
        assert!(mems[at(1)].tamper(&piece_name(&c.pieces[1]), 3));
        assert!(verify(&r, &boxes, &|_, _| {}).is_err());
        // a record whose whole hash is not its chunks', or a file that is no PMTiles: refused
        let mut lying = r.clone();
        lying.blake3 = "0".repeat(64);
        assert!(verify(&lying, &boxes, &|_, _| {}).is_err());
        let other = dir.path().join("other.pmtiles");
        std::fs::write(&other, bytes(5000)).unwrap();
        let not_tiles = stage(&other, STAGEABLE, 20261202, &mine, &boxes, &|_, _, _| {}).unwrap();
        assert!(verify(&not_tiles, &boxes, &|_, _| {}).unwrap_err().contains("PMTiles"));
        // signed after the check, it is published, and readers take it
        let fine = stage(&path, STAGEABLE, 20261203, &mine, &boxes, &|_, _, _| {}).unwrap();
        mems[at(1)].put(&piece_name(&c.pieces[1]), &split(&data[CHUNK as usize..]).unwrap()[1].1).unwrap();
        verify(&fine, &boxes, &|_, _| {}).unwrap();
        // a staging that is not Protomaps' build of its date is never signed:
        // another hash, another size, a date not listed, a build without a BLAKE3
        let build = |key: &str, size: u64, b3: Option<&str>| serde_json::to_vec(&serde_json::json!([
            { "key": "20261202.pmtiles", "size": 1, "md5sum": "x" },
            { "key": key, "size": size, "b3sum": b3, "md5sum": "x", "uploaded": "2026-12-03T09:00:00Z", "version": "4.15.2" },
        ])).unwrap();
        let other_hash = "ab".repeat(32);
        for builds in [
            build("20261203.pmtiles", fine.size, Some(&other_hash)),
            build("20261203.pmtiles", fine.size + 1, Some(&fine.blake3)),
            build("20261204.pmtiles", fine.size, Some(&fine.blake3)),
            build("20261203.pmtiles", fine.size, None),
            b"not json".to_vec(),
        ] {
            assert!(check_and_sign(&fine, &boxes, &builds, &|_, _| {}, &sign).is_err());
            assert!(newest(STAGEABLE, &admins, &boxes).is_err(), "nothing signed");
        }
        check_and_sign(&fine, &boxes, &build("20261203.pmtiles", fine.size, Some(&fine.blake3.to_uppercase())), &|_, _| {}, &sign).unwrap();
        let (_, got) = newest(STAGEABLE, &admins, &boxes).unwrap();
        assert_eq!(Reader::new(got, &boxes, None).read(0, CHUNK + 777).unwrap(), data);
        // what is staged no newer than the signed version is no longer offered
        wrap(&by);
        assert!(staging(STAGEABLE, &admins, &boxes, now).is_empty());
    }

    #[test]
    fn a_pack_s_files_read_back_by_name() {
        use crate::boxes::MemStore;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("glyphs.pack");
        let files: Vec<(String, Vec<u8>)> = (0..40).map(|i| (format!("Noto Sans Regular/{}-{}.pbf", i * 256, i * 256 + 255), bytes(150_000 + i * 997))).collect();
        std::fs::write(&path, pack(&files).unwrap()).unwrap();
        assert!(pack(&[files[0].clone(), files[0].clone()]).is_err());
        let mems: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 30))).collect();
        let boxes: Vec<(String, Arc<dyn PieceStore>)> = mems.iter().enumerate().map(|(i, m)| (format!("{i}").repeat(64), m.clone() as Arc<dyn PieceStore>)).collect();
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[3; 32]));
        let sign = |b: &[u8]| Ok(key.sign(NAMESPACE, HashAlg::Sha512, b).unwrap().to_pem(LineEnding::LF).unwrap());
        let s = publish(&path, "glyphs.pack", 1, &boxes, &sign, &|_, _, _| {}).unwrap();
        let r = Reader::new(s.open(&[key.public_key().to_openssh().unwrap()]).unwrap(), &boxes, None);
        let p = Pack::open(&r).unwrap();
        for (name, b) in &files { assert_eq!(p.get(&r, name).unwrap().as_ref(), Some(b)); }
        assert_eq!(p.get(&r, "Noto Sans Regular/99999-100254.pbf").unwrap(), None);
    }

    #[test]
    fn only_the_planet_by_a_real_date_newer_and_not_ahead_is_plausible() {
        let now = 1_796_774_400; // 2026-12-09
        assert!(plausible(STAGEABLE, 20261201, Some(20260901), now));
        assert!(!plausible(STAGEABLE, 20260901, Some(20260901), now));
        assert!(!plausible(STAGEABLE, 20260801, Some(20260901), now));
        assert!(plausible(STAGEABLE, 20261211, None, now));
        assert!(!plausible(STAGEABLE, 20261212, None, now));
        assert!(!plausible(STAGEABLE, 20991231, None, now));
        // not a real day, not eight digits, or not the planet: refused
        for v in [20261341, 20260230, 20250229, 20261200, 2026120, 202612010, 0, u64::MAX] { assert!(!plausible(STAGEABLE, v, None, now), "{v}"); }
        assert!(plausible(STAGEABLE, 20240229, None, now));
        assert!(!plausible("glyphs.pack", 20261201, None, now));
    }

    #[test]
    fn the_digest_names_one_record_exactly() {
        let r = Record { name: "planet.pmtiles".into(), version: 1, size: 1, blake3: "a".repeat(64), chunk: CHUNK,
            chunks: vec![Chunk { hash: "b".repeat(64), pieces: vec!["c".repeat(64); 3], at: vec!["d".repeat(64); 3] }] };
        let mut other = r.clone();
        other.chunks[0].at[2] = "e".repeat(64);
        assert_eq!(digest(&r), digest(&r.clone()));
        assert_ne!(digest(&r), digest(&other));
    }

    #[test]
    fn names_are_plain() {
        assert!(name_ok("planet-20261201.pmtiles"));
        for bad in ["", "../x", "a/b", ".hidden", "x y"] { assert!(!name_ok(bad), "{bad}"); }
    }

    #[test]
    fn a_release_fills_from_its_source_resumes_and_replaces_only_once_whole() {
        use crate::boxes::MemStore;
        let mems: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 30))).collect();
        let boxes: Vec<(String, Arc<dyn PieceStore>)> = mems.iter().enumerate().map(|(i, m)| (format!("{i}").repeat(64), m.clone() as Arc<dyn PieceStore>)).collect();
        let keys: Vec<String> = boxes.iter().map(|b| b.0.clone()).collect();
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[4; 32]));
        let admins = vec![key.public_key().to_openssh().unwrap()];
        let sign = |r: &Record| { let text = serde_json::to_string(r).unwrap(); Signed { signature: key.sign(NAMESPACE, HashAlg::Sha512, text.as_bytes()).unwrap().to_pem(LineEnding::LF).unwrap(), record: text } };
        let v1 = bytes((CHUNK * 3 + 99) as usize);
        let r1 = plan_of(&v1[..], "planet.pmtiles", 1, &keys, &|_| {}).unwrap();
        assert_eq!(r1, { let d = tempfile::tempdir().unwrap(); let f = d.path().join("p"); std::fs::write(&f, &v1).unwrap(); plan(&f, "planet.pmtiles", 1, &keys).unwrap() });
        let source = |data: &[u8], i: usize| -> Result<Vec<u8>, String> { Ok(data[i * CHUNK as usize..((i + 1) * CHUNK as usize).min(data.len())].to_vec()) };
        fill_from(&sign(&r1), &boxes, &|i| source(&v1, i), &|_, _, _| {}).unwrap();
        assert_eq!(newest("planet.pmtiles", &admins, &boxes).unwrap().1.version, 1);
        assert!(missing(&r1, &boxes).is_empty());
        // a second version, its source failing halfway: the first stays published
        let mut v2 = v1.clone();
        v2[5] ^= 1;
        v2.extend_from_slice(&[7; 1000]);
        let r2 = plan_of(&v2[..], "planet.pmtiles", 2, &keys, &|_| {}).unwrap();
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let flaky = |i: usize| if calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 { Err("dropped".to_string()) } else { source(&v2, i) };
        assert!(fill_from(&sign(&r2), &boxes, &flaky, &|_, _, _| {}).is_err());
        assert_eq!(newest("planet.pmtiles", &admins, &boxes).unwrap().1.version, 1);
        // bytes that are not the record's are refused
        assert!(fill_from(&sign(&r2), &boxes, &|i| source(&v1, i), &|_, _, _| {}).is_err());
        // taken up again: only what is not whole is fetched
        let fetched = std::sync::atomic::AtomicUsize::new(0);
        fill_from(&sign(&r2), &boxes, &|i| { fetched.fetch_add(1, std::sync::atomic::Ordering::SeqCst); source(&v2, i) }, &|_, _, _| {}).unwrap();
        assert!(fetched.load(std::sync::atomic::Ordering::SeqCst) < r2.chunks.len());
        let (_, r) = newest("planet.pmtiles", &admins, &boxes).unwrap();
        assert_eq!(r.version, 2);
        assert_eq!(Reader::new(r, &boxes, None).read(0, v2.len() as u64).unwrap(), v2);
    }

    #[test]
    fn an_index_opens_only_signed_by_an_admin_and_with_plain_names() {
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[5; 32]));
        let admins = vec![key.public_key().to_openssh().unwrap()];
        let signed = |i: &Index, ns: &str| { let text = serde_json::to_string(i).unwrap(); Signed { signature: key.sign(ns, HashAlg::Sha512, text.as_bytes()).unwrap().to_pem(LineEnding::LF).unwrap(), record: text } };
        let good = Index { files: vec![Listed { name: "planet.pmtiles".into(), version: 20261215, record: "planet.pmtiles.record".into(), source: "https://build.protomaps.com/20261215.pmtiles".into() }] };
        assert_eq!(open_index(&signed(&good, INDEX_NAMESPACE), &admins).unwrap(), good);
        // a record's signature is not an index's
        assert!(open_index(&signed(&good, NAMESPACE), &admins).is_err());
        let mut bad = good.clone();
        bad.files[0].record = "../x".into();
        assert!(open_index(&signed(&bad, INDEX_NAMESPACE), &admins).is_err());
        bad.files[0].record = "r".into();
        bad.files[0].source = "http://plain.example/x".into();
        assert!(open_index(&signed(&bad, INDEX_NAMESPACE), &admins).is_err());
        assert_eq!(beside("https://github.com/o/r/releases/download/map/map.signed", "glyphs.pack"), "https://github.com/o/r/releases/download/map/glyphs.pack");
        assert_eq!(beside("https://x/map.signed", "https://build.protomaps.com/1.pmtiles"), "https://build.protomaps.com/1.pmtiles");
    }
}
