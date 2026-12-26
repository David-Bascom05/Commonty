//! Public buckets, as a box serves them (docs/design/buckets.md). A member's
//! device signs the list of what is public; the users Worker orders which list
//! is the current one, and whether there is one. The box holds no key of the
//! bucket's: the list carries each file's chunk keys and hashes and nothing
//! else, and every chunk is checked against its hash before a byte of it is
//! sent.

use crate::sigv4::decode;
use crate::xml::escape;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

/// An order older than this serves nothing.
pub const FRESH: u64 = 10;
/// Requests and bytes one address may have in a window.
pub const WINDOW: u64 = 10;
pub const WINDOW_REQUESTS: u32 = 2_000;
pub const WINDOW_BYTES: u64 = 4 << 30;
/// Addresses counted at once; past it the counts start again.
const ADDRESSES: usize = 16_384;
/// The traffic cap's month.
const MONTH: u64 = 30 * 24 * 3600;
const PAGE: usize = 1_000;

const LIST: &[u8] = b"commonty-public-list-v1\0";
const TAKEDOWN: &[u8] = b"commonty-takedown-v1\0";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chunk {
    /// SHA-256 of the chunk's plain bytes, hex.
    pub hash: String,
    pub len: u64,
    /// What opens it where it is stored.
    pub key: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub size: u64,
    pub etag: String,
    pub modified: u64,
    #[serde(rename = "type")]
    pub kind: String,
    pub chunks: Vec<Chunk>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// The bucket's thing id, hex.
    pub bucket: String,
    pub number: u64,
    /// Whether names may be listed.
    pub listing: bool,
    /// The files never change: caches may keep them for good.
    pub immutable: bool,
    pub files: BTreeMap<String, File>,
}

/// A list as a box gets it: its bytes, and the member's signature over them.
#[derive(Clone, Debug)]
pub struct Signed {
    pub bytes: Vec<u8>,
    pub signature: [u8; 64],
}

fn tagged(domain: &[u8], bytes: &[u8]) -> Vec<u8> {
    [domain, bytes].concat()
}

fn verified(domain: &[u8], bytes: &[u8], signature: &[u8; 64], by: &[u8; 32]) -> bool {
    VerifyingKey::from_bytes(by)
        .is_ok_and(|k| k.verify_strict(&tagged(domain, bytes), &Signature::from_bytes(signature)).is_ok())
}

impl List {
    pub fn sign(&self, key: &SigningKey) -> Signed {
        // a struct of strings, numbers and string maps always serialises
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        let signature = key.sign(&tagged(LIST, &bytes)).to_bytes();
        Signed { bytes, signature }
    }
}

impl Signed {
    pub fn digest(&self) -> [u8; 32] {
        Sha256::digest(&self.bytes).into()
    }

    /// The list, if `by` signed it. A reader who holds the member's key can
    /// check what a box served against it.
    pub fn open(&self, by: &[u8; 32]) -> Option<List> {
        if !verified(LIST, &self.bytes, &self.signature, by) {
            return None;
        }
        serde_json::from_slice(&self.bytes).ok()
    }
}

/// The users Worker's word on one bucket, `at` the time it gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order {
    pub public: bool,
    pub number: u64,
    pub digest: [u8; 32],
    pub at: u64,
}

/// Where a box gets a chunk's plain bytes.
pub trait Chunks: Send + Sync {
    fn chunk(&self, chunk: &Chunk) -> Option<Vec<u8>>;
}

/// A bucket or one file's bytes that an admin has said not to serve.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Takedown {
    Bucket(String),
    /// A chunk's hash: the file holding it is not served, whoever's it is.
    Chunk(String),
}

impl Takedown {
    pub fn sign(&self, admin: &SigningKey) -> (Vec<u8>, [u8; 64]) {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        let signature = admin.sign(&tagged(TAKEDOWN, &bytes)).to_bytes();
        (bytes, signature)
    }
}

#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Body,
}

#[derive(Debug)]
pub enum Body {
    Bytes(Vec<u8>),
    /// Each chunk, and the part of it to send.
    Chunks(Vec<(Chunk, u64, u64)>),
}

pub struct Request<'a> {
    pub method: &'a str,
    pub host: &'a str,
    /// As on the wire, still percent encoded.
    pub path: &'a str,
    pub query: &'a str,
    pub headers: &'a [(String, String)],
    /// Counted in memory only, never kept.
    pub address: IpAddr,
}

impl Request<'_> {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

struct Site {
    member: [u8; 32],
    /// Bytes a month, 0 for no cap.
    cap: u64,
    list: Option<(Arc<List>, [u8; 32])>,
    seen: u64,
}

#[derive(Default)]
struct Counts {
    window: u64,
    by: HashMap<IpAddr, (u32, u64)>,
    month: u64,
    sent: HashMap<String, u64>,
}

type OrderOf = dyn Fn(&str) -> Option<Order> + Send + Sync;

pub struct Public {
    sites: RwLock<HashMap<String, Site>>,
    order: Box<OrderOf>,
    admins: Vec<[u8; 32]>,
    down: RwLock<HashSet<String>>,
    counts: Mutex<Counts>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// A bucket's address on the sites domain: names hold no `--`.
pub fn host(bucket: &str, member: &str, domain: &str) -> String {
    format!("{bucket}--{member}.{domain}")
}

fn http_date(t: u64) -> String {
    crate::s3::dates(t).0
}

/// What every answer says: a page someone uploaded gets an origin of its own
/// and no cookie, service worker or window of anyone else's.
fn plain(status: u16) -> Answer {
    let headers = [
        ("content-security-policy", "sandbox allow-scripts allow-forms"),
        ("x-content-type-options", "nosniff"),
        ("cross-origin-opener-policy", "same-origin"),
        ("referrer-policy", "no-referrer"),
    ];
    Answer {
        status,
        headers: headers.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
        body: Body::Bytes(Vec::new()),
    }
}

fn says(status: u16, what: &str) -> Answer {
    let mut a = plain(status);
    a.headers.push(("content-type".into(), "text/plain; charset=utf-8".into()));
    a.headers.push(("cache-control".into(), "no-store".into()));
    a.body = Body::Bytes(format!("{what}\n").into_bytes());
    a
}

impl Public {
    pub fn new(admins: Vec<[u8; 32]>, order: impl Fn(&str) -> Option<Order> + Send + Sync + 'static) -> Public {
        Public {
            sites: RwLock::default(),
            order: Box::new(order),
            admins,
            down: RwLock::default(),
            counts: Mutex::default(),
        }
    }

    /// The address `host` is `member`'s: their signature is the one its lists
    /// must carry.
    pub fn add(&self, host: &str, member: [u8; 32], cap: u64) {
        let mut sites = self.sites.write().unwrap_or_else(|p| p.into_inner());
        sites.insert(host.to_ascii_lowercase(), Site { member, cap, list: None, seen: 0 });
    }

    /// Holds `signed` as what `host` serves, unless it is not the member's or
    /// is older than one already held.
    pub fn take(&self, host: &str, signed: &Signed) -> bool {
        let mut sites = self.sites.write().unwrap_or_else(|p| p.into_inner());
        let Some(site) = sites.get_mut(host) else { return false };
        let Some(list) = signed.open(&site.member) else { return false };
        if list.number < site.seen {
            return false;
        }
        site.seen = list.number;
        site.list = Some((Arc::new(list), signed.digest()));
        true
    }

    /// Obeys an admin's signed takedown.
    pub fn take_down(&self, bytes: &[u8], signature: &[u8; 64]) -> bool {
        if !self.admins.iter().any(|a| verified(TAKEDOWN, bytes, signature, a)) {
            return false;
        }
        let Ok(what) = serde_json::from_slice::<Takedown>(bytes) else { return false };
        let (Takedown::Bucket(id) | Takedown::Chunk(id)) = what;
        self.down.write().unwrap_or_else(|p| p.into_inner()).insert(id);
        true
    }

    /// The list `host` may serve at `time`: none unless the Worker said, no
    /// more than [`FRESH`] ago, that exactly this one is public.
    fn current(&self, host: &str, time: u64) -> Option<(Arc<List>, u64)> {
        let (list, digest, cap) = {
            let sites = self.sites.read().unwrap_or_else(|p| p.into_inner());
            let site = sites.get(host)?;
            let (list, digest) = site.list.clone()?;
            (list, digest, site.cap)
        };
        let order = (self.order)(host)?;
        let fresh = time.saturating_sub(order.at) <= FRESH;
        if !order.public {
            // private again: the list is dropped, not only unserved
            let mut sites = self.sites.write().unwrap_or_else(|p| p.into_inner());
            if let Some(site) = sites.get_mut(host) {
                site.seen = site.seen.max(order.number);
                site.list = None;
            }
            return None;
        }
        (fresh && order.number == list.number && order.digest == digest).then_some((list, cap))
    }

    /// Counts a request of `bytes`; false past the address's window or the
    /// bucket's month.
    fn count(&self, host: &str, address: IpAddr, bytes: u64, cap: u64, time: u64) -> bool {
        let mut counts = lock(&self.counts);
        if counts.window != time / WINDOW || counts.by.len() >= ADDRESSES {
            counts.window = time / WINDOW;
            counts.by.clear();
        }
        if counts.month != time / MONTH {
            counts.month = time / MONTH;
            counts.sent.clear();
        }
        let month = counts.sent.get(host).copied().unwrap_or(0);
        if cap != 0 && month.saturating_add(bytes) > cap {
            return false;
        }
        let used = counts.by.entry(address).or_default();
        // the first request of a window is served whatever its size
        if used.0 >= WINDOW_REQUESTS || used.1 >= WINDOW_BYTES {
            return false;
        }
        used.0 += 1;
        used.1 = used.1.saturating_add(bytes);
        *counts.sent.entry(host.to_string()).or_default() += bytes;
        true
    }

    pub fn serve(&self, req: &Request, time: u64) -> Answer {
        if !matches!(req.method, "GET" | "HEAD") {
            let mut a = says(405, "Public files are only read");
            a.headers.push(("allow".into(), "GET, HEAD".into()));
            return a;
        }
        let host = req.host.to_ascii_lowercase();
        // unknown, private and stale all answer alike
        let Some((list, cap)) = self.current(&host, time) else { return says(404, "Nothing here") };
        let taken = says(451, "Taken down");
        let down = self.down.read().unwrap_or_else(|p| p.into_inner());
        if down.contains(&list.bucket) {
            return taken;
        }
        let Some(path) = decode(req.path.strip_prefix('/').unwrap_or(req.path)) else { return says(400, "Bad path") };
        let listing = list.listing && path.is_empty() && req.query.contains("list-type=2");
        let answer = if listing {
            listed(&list, &down, req.query)
        } else {
            let name = if path.is_empty() || path.ends_with('/') { format!("{path}index.html") } else { path };
            match list.files.get(&name) {
                Some(f) if f.chunks.iter().any(|c| down.contains(&c.hash)) => return taken,
                Some(f) => {
                    let cache = if list.immutable { "public, max-age=31536000, immutable" } else { "public, max-age=60" };
                    file(f, req, cache, plain)
                }
                None => says(404, "Nothing here"),
            }
        };
        drop(down);
        let bytes = match &answer.body {
            _ if req.method == "HEAD" => 0,
            Body::Bytes(b) => b.len() as u64,
            Body::Chunks(c) => c.iter().map(|(_, from, to)| to - from).sum(),
        };
        if !self.count(&host, req.address, bytes, cap, time) {
            let mut a = says(429, "Too much at once: try again");
            a.headers.push(("retry-after".into(), WINDOW.to_string()));
            return a;
        }
        answer
    }
}

/// One file's answer: conditions, ranges and which chunks to send. `plain` is
/// the answer every status starts from.
pub fn file(f: &File, req: &Request, cache: &str, plain: impl Fn(u16) -> Answer) -> Answer {
    let etag = format!("\"{}\"", f.etag);
    let with = |status| {
        let mut a = plain(status);
        for (n, v) in [("etag", etag.as_str()), ("cache-control", cache), ("accept-ranges", "bytes")] {
            a.headers.push((n.into(), v.into()));
        }
        a.headers.push(("last-modified".into(), http_date(f.modified)));
        a
    };
    let unchanged = match req.header("if-none-match") {
        Some(tags) => tags.split(',').any(|t| {
            let t = t.trim().trim_start_matches("W/");
            t == "*" || t == etag
        }),
        None => req.header("if-modified-since") == Some(http_date(f.modified).as_str()),
    };
    if unchanged {
        return with(304);
    }
    let Ok(range) = crate::s3::range(req.header("range"), f.size as usize) else {
        let mut a = says(416, "The range is not in the file");
        a.headers.push(("content-range".into(), format!("bytes */{}", f.size)));
        return a;
    };
    let (start, end) = range.map_or((0, f.size), |(a, b)| (a as u64, b as u64));
    let mut a = with(if (start, end) == (0, f.size) { 200 } else { 206 });
    if a.status == 206 {
        a.headers.push(("content-range".into(), format!("bytes {start}-{}/{}", end - 1, f.size)));
    }
    // a type that could end the header and start another is not sent
    let kind = if f.kind.is_empty() || f.kind.chars().any(char::is_control) {
        "application/octet-stream"
    } else {
        &f.kind
    };
    a.headers.push(("content-type".into(), kind.into()));
    a.headers.push(("content-length".into(), (end - start).to_string()));
    let mut at = 0;
    let mut chunks = Vec::new();
    for c in &f.chunks {
        let (from, to) = (start.max(at), end.min(at + c.len));
        if from < to {
            chunks.push((c.clone(), from - at, to - at));
        }
        at += c.len;
    }
    a.body = Body::Chunks(chunks);
    a
}

/// A page of names, as ListObjectsV2 answers.
fn listed(list: &List, down: &HashSet<String>, query: &str) -> Answer {
    let of = |key: &str| {
        query
            .split('&')
            .find_map(|p| p.split_once('=').filter(|(n, _)| *n == key))
            .and_then(|(_, v)| decode(v))
            .unwrap_or_default()
    };
    let prefix = of("prefix");
    let after = of("continuation-token").max(of("start-after"));
    let from = if after < prefix { prefix.clone() } else { after.clone() };
    let mut names = list
        .files
        .range(from..)
        .take_while(|(n, _)| n.starts_with(&prefix))
        .filter(|(n, f)| **n > after && !f.chunks.iter().any(|c| down.contains(&c.hash)));
    let mut found = String::new();
    let mut last = String::new();
    for (name, f) in names.by_ref().take(PAGE) {
        found += &format!(
            "<Contents><Key>{}</Key><Size>{}</Size><ETag>{}</ETag></Contents>",
            escape(name),
            f.size,
            escape(&format!("\"{}\"", f.etag)),
        );
        last = name.clone();
    }
    let more = names.next().is_some();
    let next = if more {
        format!("<NextContinuationToken>{}</NextContinuationToken>", escape(&last))
    } else {
        String::new()
    };
    let mut a = plain(200);
    a.headers.push(("content-type".into(), "application/xml".into()));
    a.headers.push(("cache-control".into(), "no-store".into()));
    a.body = Body::Bytes(
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><IsTruncated>{more}</IsTruncated>{next}{found}</ListBucketResult>"
        )
        .into_bytes(),
    );
    a
}

/// The part of one chunk to send, if the bytes are what the list says.
pub fn checked(chunks: &dyn Chunks, chunk: &Chunk, from: u64, to: u64) -> Option<Vec<u8>> {
    let mut data = chunks.chunk(chunk)?;
    if data.len() as u64 != chunk.len || hex::encode(Sha256::digest(&data)) != chunk.hash {
        return None;
    }
    data.truncate(to as usize);
    data.drain(..from as usize);
    Some(data)
}
