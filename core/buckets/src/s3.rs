//! S3's operations (path style). What is not here is answered with S3's own
//! `NotImplemented`.

use crate::md5::md5;
use crate::service;
use crate::asking::{Asks, Held};
use crate::sigv4::{self, decode, encode, Bad, Raw};
use crate::store::{Bucket as Thing, Expect, Failed, Object, Store};
use crate::xml::{blocks, element, text};
use commonty_accounts_limited::check::{check, Answer, Ask, Checker, No, Permit};
use commonty_accounts_limited::list::{Head, KeyList, Seen};
use commonty_accounts_limited::rules::{Maker, Now, Refused};
use commonty_accounts_limited::services::{Actions, Bucket, Place};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

pub const MAX_NAME: usize = 1024;
/// One request's body, and so one part or one whole upload, at most.
pub const MAX_BODY: usize = 128 << 20;
const MIN_PART: usize = 5 << 20;
const MAX_UPLOADS: usize = 1000;
const MAX_PART_BYTES: usize = 1 << 30;
const REMEMBERED: usize = 1000;
/// Sorts after every name under a prefix (no name holds it).
const PAST: char = '\u{10FFFF}';
/// Headers kept with an object and given back.
const KEPT: [&str; 5] = ["content-type", "content-disposition", "content-encoding", "content-language", "cache-control"];

pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    fn empty(status: u16) -> Reply {
        Reply { status, headers: Vec::new(), body: Vec::new() }
    }
    fn xml(status: u16, root: &str, inner: &str) -> Reply {
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<{root} xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\">{inner}</{root}>"
        );
        Reply { status, headers: vec![("content-type".into(), "application/xml".into())], body: body.into_bytes() }
    }
    fn header(mut self, name: &str, value: impl Into<String>) -> Reply {
        self.headers.push((name.into(), value.into()));
        self
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Error(pub u16, pub &'static str, pub &'static str);

pub const DENIED: Error = Error(403, "AccessDenied", "Access denied");
const NO_KEY: Error = Error(404, "NoSuchKey", "The key does not exist");
const NO_UPLOAD: Error = Error(404, "NoSuchUpload", "The upload does not exist");
const PRECONDITION: Error = Error(412, "PreconditionFailed", "A condition did not hold");
const ARGUMENT: Error = Error(400, "InvalidArgument", "Invalid argument");
const UNSUPPORTED: Error = Error(501, "NotImplemented", "Buckets do not support this");
const MALFORMED_XML: Error = Error(400, "MalformedXML", "The XML could not be read");

impl Error {
    pub fn reply(self) -> Reply {
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Error>{}{}</Error>",
            element("Code", self.1),
            element("Message", self.2)
        );
        Reply { status: self.0, headers: vec![("content-type".into(), "application/xml".into())], body: body.into_bytes() }
    }
}

fn refused(no: No) -> Error {
    match no {
        No::Refused(Refused::Full) => Error(403, "QuotaExceeded", "This key may not store more"),
        No::Refused(Refused::Level) => Error(403, "AccessDenied", "This key only reads, or asks before this step and nobody can answer"),
        No::Stale(_) => Error(503, "ServiceUnavailable", "The keys could not be checked: try again"),
        _ => DENIED,
    }
}

impl From<Failed> for Error {
    fn from(f: Failed) -> Error {
        match f {
            Failed::Unavailable => Error(503, "ServiceUnavailable", "The files could not be reached: try again"),
            Failed::Name => Error(400, "InvalidArgument", "A file cannot have this name"),
        }
    }
}

impl From<Bad> for Error {
    fn from(b: Bad) -> Error {
        match b {
            Bad::Unsigned => DENIED,
            Bad::Malformed => Error(400, "AuthorizationHeaderMalformed", "The signature could not be read"),
            Bad::UnknownKey => Error(403, "InvalidAccessKeyId", "No such key"),
            Bad::Signature => Error(403, "SignatureDoesNotMatch", "The signature does not match"),
            Bad::Time => Error(403, "RequestTimeTooSkewed", "The request's time is too far from ours"),
            Bad::Expired => Error(403, "AccessDenied", "Request has expired"),
            Bad::Body => Error(400, "XAmzContentSHA256Mismatch", "The body is not what was signed"),
            Bad::Checksum => Error(400, "BadDigest", "The checksum does not match"),
        }
    }
}

/// One request, its signature already checked and its body decoded.
pub struct Request<'a> {
    pub method: &'a str,
    /// Decoded.
    pub bucket: &'a str,
    pub name: &'a str,
    pub query: &'a [(String, String)],
    pub headers: &'a [(String, String)],
    pub body: Vec<u8>,
}

impl Request<'_> {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
    fn param(&self, name: &str) -> Option<&str> {
        self.query.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

/// Who is asking and what the checker holds.
pub struct Ctx<'a> {
    pub checker: Checker<'a>,
    pub maker: Maker<'a>,
    pub time: u64,
    pub key: &'a str,
}

struct Upload {
    bucket: Thing,
    name: String,
    key: String,
    headers: BTreeMap<String, String>,
    parts: BTreeMap<u32, (String, Vec<u8>)>,
}

impl Upload {
    fn bytes(&self) -> usize {
        self.parts.values().map(|(_, d)| d.len()).sum()
    }
}

#[derive(Default)]
struct Uploads {
    open: HashMap<String, Upload>,
    /// Finished ones, so a completion sent again gets its answer again.
    done: VecDeque<(String, String, String)>,
}

/// The keys a server honours, as its owner keeps them.
#[derive(Default)]
pub struct Keys {
    pub list: KeyList,
    pub seen: Seen,
    /// Key id to the secret this checker was given.
    pub secrets: HashMap<String, String>,
}

pub struct Server {
    pub store: Arc<dyn Store>,
    /// Bucket names to things.
    pub buckets: RwLock<BTreeMap<String, Thing>>,
    /// When each key was last let do something: the time and nothing else.
    pub used: Mutex<BTreeMap<String, u64>>,
    pub keys: RwLock<Keys>,
    pub place: Place,
    /// The questions of keys that ask before a step.
    pub asks: Mutex<Asks>,
    /// Asks what the key list's head is now (the users Worker's signed word);
    /// None when it cannot be had, and then every key is refused.
    head: Box<dyn Fn() -> Option<Head> + Send + Sync>,
    uploads: Mutex<Uploads>,
    /// One change at a time, so a key's limit is checked against what is there.
    writing: Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// `Sun, 06 Nov 1994 08:49:37 GMT` and `1994-11-06T08:49:37.000Z`.
pub(crate) fn dates(t: u64) -> (String, String) {
    let (days, secs) = (t / 86400, t % 86400);
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + u64::from(m <= 2);
    let (hh, mm, ss) = (secs / 3600, secs % 3600 / 60, secs % 60);
    const DAY: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTH: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    (
        format!("{}, {d:02} {} {y} {hh:02}:{mm:02}:{ss:02} GMT", DAY[(days % 7) as usize], MONTH[m as usize - 1]),
        format!("{y}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}.000Z"),
    )
}

fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.contains(['\0', PAST])
        && !name.starts_with('/')
        && !name.split('/').any(|s| s == "." || s == "..")
}

fn etags(list: &str, etag: &str) -> bool {
    list.split(',').any(|t| {
        let t = t.trim();
        t == "*" || t.trim_start_matches("W/").trim_matches('"') == etag
    })
}

fn kept(headers: &[(String, String)]) -> BTreeMap<String, String> {
    headers
        .iter()
        .filter(|(n, _)| KEPT.contains(&n.as_str()) || n.starts_with("x-amz-meta-"))
        .map(|(n, v)| (n.clone(), v.clone()))
        // the chunked transfer's own coding is not the object's
        .map(|(n, v)| {
            if n == "content-encoding" {
                let v = v.split(',').map(str::trim).filter(|c| *c != "aws-chunked").collect::<Vec<_>>().join(", ");
                (n, v)
            } else {
                (n, v)
            }
        })
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

/// The bytes a `Range` names: None for the whole object.
pub(crate) fn range(header: Option<&str>, size: usize) -> Result<Option<(usize, usize)>, Error> {
    let Some(spec) = header.and_then(|h| h.strip_prefix("bytes=")) else { return Ok(None) };
    let bad = Error(416, "InvalidRange", "The range is not in the object");
    let Some((a, b)) = spec.split_once('-') else { return Ok(None) };
    let (start, end) = match (a.parse::<usize>(), b.parse::<usize>()) {
        (Ok(a), Ok(b)) if a <= b => (a, b.saturating_add(1).min(size)),
        (Ok(a), Err(_)) if b.is_empty() => (a, size),
        (Err(_), Ok(n)) if a.is_empty() && n > 0 => (size.saturating_sub(n), size),
        // several ranges, or nonsense: the whole object, as S3 does
        _ => return Ok(None),
    };
    if start >= size {
        return Err(bad);
    }
    Ok(Some((start, end)))
}

fn object_headers(mut r: Reply, o: &Object) -> Reply {
    r = r
        .header("etag", format!("\"{}\"", o.etag))
        .header("last-modified", dates(o.modified).0)
        .header("accept-ranges", "bytes")
        .header("x-content-type-options", "nosniff")
        .header("content-security-policy", "sandbox");
    if !o.headers.contains_key("content-type") {
        r = r.header("content-type", "application/octet-stream");
    }
    for (n, v) in &o.headers {
        r = r.header(n, v.clone());
    }
    r
}

impl Server {
    pub fn new(store: Arc<dyn Store>, buckets: BTreeMap<String, Thing>, place: Place,
        head: impl Fn() -> Option<Head> + Send + Sync + 'static) -> Server {
        Server {
            store,
            buckets: RwLock::new(buckets),
            used: Mutex::default(),
            asks: Mutex::default(),
            keys: RwLock::default(),
            place,
            head: Box::new(head),
            uploads: Mutex::default(),
            writing: Mutex::new(()),
        }
    }

    /// Asks for the head again once the last answer is too old.
    fn keep_fresh(&self, time: u64) {
        let stale = {
            let keys = self.keys.read().unwrap_or_else(|p| p.into_inner());
            keys.seen.current(&keys.list, time).is_err()
        };
        if stale {
            if let Some(head) = (self.head)() {
                let mut keys = self.keys.write().unwrap_or_else(|p| p.into_inner());
                // a head that goes back is not taken: the keys stay refused
                let _ = keys.seen.answer(head, time);
            }
        }
    }

    /// Whether the signature stands, from the headers alone: asked before a
    /// body is read, so a caller with no key cannot make us hold one.
    pub fn admits(&self, raw: &Raw, time: u64) -> Result<(), Reply> {
        self.keep_fresh(time);
        let keys = self.keys.read().unwrap_or_else(|p| p.into_inner());
        sigv4::verify(raw, time, |id| keys.secrets.get(id).cloned()).map(drop).map_err(|bad| Error::from(bad).reply())
    }

    /// A request as it came in: its signature, its body, then the operation.
    pub fn respond(&self, raw: &Raw, body: Vec<u8>, time: u64) -> Reply {
        self.try_respond(raw, body, time).unwrap_or_else(Error::reply)
    }

    fn try_respond(&self, raw: &Raw, body: Vec<u8>, time: u64) -> Result<Reply, Error> {
        self.keep_fresh(time);
        let keys = self.keys.read().unwrap_or_else(|p| p.into_inner());
        let signed = sigv4::verify(raw, time, |id| keys.secrets.get(id).cloned())?;
        let body = signed.body(raw, body)?;
        let query = sigv4::query(raw.query).ok_or(ARGUMENT)?;
        let path = raw.path.strip_prefix('/').ok_or(ARGUMENT)?;
        let (bucket, name) = path.split_once('/').unwrap_or((path, ""));
        let (bucket, name) = (decode(bucket).ok_or(ARGUMENT)?, decode(name).ok_or(ARGUMENT)?);
        let ctx = Ctx {
            checker: Checker { place: self.place, list: &keys.list, seen: &keys.seen, space: None },
            maker: Maker::Own,
            time,
            key: &signed.key,
        };
        let req = Request { method: raw.method, bucket: &bucket, name: &name, query: &query, headers: raw.headers, body };
        self.handle(&ctx, req)
    }

    /// One operation by an authenticated key.
    pub fn handle(&self, ctx: &Ctx, req: Request) -> Result<Reply, Error> {
        // Nothing has tags, and programs ask before they copy.
        let tags = req.method == "GET" && !req.name.is_empty() && req.param("tagging").is_some();
        for sub in ["acl", "policy", "lifecycle", "tagging", "cors", "website", "encryption", "object-lock",
            "versions", "versionId", "replication", "logging", "notification", "retention", "legal-hold",
            "torrent", "select", "restore", "attributes"]
        {
            if req.param(sub).is_some() && !(tags && sub == "tagging") {
                return Err(UNSUPPORTED);
            }
        }
        if req.headers.iter().any(|(n, _)| n.starts_with("x-amz-server-side-encryption") || n == "x-amz-tagging") {
            return Err(UNSUPPORTED);
        }
        if req.bucket.is_empty() {
            return match req.method {
                "GET" => Ok(self.buckets_listed(ctx)),
                _ => Err(UNSUPPORTED),
            };
        }
        let thing = self.thing(req.bucket)?;
        if req.name.is_empty() {
            return self.on_bucket(ctx, &thing, req);
        }
        if !name_ok(req.name) {
            return Err(ARGUMENT);
        }
        if tags {
            let permit = self.permit(ctx, Bucket::Read, &thing, req.name, 0, 0)?;
            service::get(&*self.store, &permit)?.ok_or(NO_KEY)?;
            return Ok(Reply::xml(200, "Tagging", "<TagSet></TagSet>"));
        }
        let upload = req.param("uploadId").map(str::to_string);
        match (req.method, upload) {
            ("GET", Some(id)) => self.parts(ctx, &thing, &req, &id),
            ("GET" | "HEAD", None) => self.read(ctx, &thing, &req),
            ("PUT", Some(id)) => self.upload_part(ctx, &thing, req, &id),
            ("PUT", None) if req.header("x-amz-copy-source").is_some() => self.copy(ctx, &thing, &req),
            ("PUT", None) => {
                let headers = kept(req.headers);
                let etag = hex::encode(md5(&req.body));
                self.write(ctx, &thing, &req, Arc::new(req.body.clone()), &etag, headers)?;
                Ok(Reply::empty(200).header("etag", format!("\"{etag}\"")))
            }
            ("POST", None) if req.param("uploads").is_some() => self.create_upload(ctx, &thing, &req),
            ("POST", Some(id)) => self.complete(ctx, &thing, &req, &id),
            ("DELETE", Some(id)) => self.abort(ctx, &thing, &req, &id),
            ("DELETE", None) => {
                self.remove(ctx, &thing, req.name)?;
                Ok(Reply::empty(204))
            }
            _ => Err(UNSUPPORTED),
        }
    }

    /// An unknown bucket is answered as a forbidden one.
    fn thing(&self, bucket: &str) -> Result<Thing, Error> {
        self.buckets.read().unwrap_or_else(|p| p.into_inner()).get(bucket).copied().ok_or(DENIED)
    }

    fn permit(&self, ctx: &Ctx, action: Bucket, thing: &Thing, part: &str, adds: u64, frees: u64) -> Result<Permit<Bucket>, Error> {
        let pending: usize = {
            let uploads = lock(&self.uploads);
            uploads.open.values().filter(|u| u.key == ctx.key).map(Upload::bytes).sum()
        };
        let now = Now {
            time: ctx.time,
            addr: None,
            maker: ctx.maker,
            // counted only when something is to be stored: a store may have to
            // look everywhere for it
            stored: if adds == 0 { 0 } else { self.store.stored_by(ctx.key)?.saturating_add(pending as u64) },
        };
        let ask = Ask { key: ctx.key, action, thing: *thing, part, adds, frees };
        let permit = match check(&ctx.checker, &ask, &now).map_err(refused)? {
            Answer::Go(permit) => permit,
            // nobody is at an S3 program: the question waits for the person,
            // and the program is told to come back
            Answer::Ask(pending) => {
                let what = || self.question(action, thing, part);
                match lock(&self.asks).step(ctx.key, action.def().id, *thing, what, ctx.time) {
                    Ok(()) => pending.approved(),
                    Err(Held::Waits(why)) => return Err(Error(503, "SlowDown", why)),
                    Err(Held::Refused) => return Err(Error(403, "AccessDenied", "You did not allow it")),
                }
            }
        };
        lock(&self.used).insert(ctx.key.into(), ctx.time);
        Ok(permit)
    }

    /// What the person is asked, naming the first file it is about.
    fn question(&self, action: Bucket, thing: &Thing, part: &str) -> String {
        let step = match action {
            Bucket::Overwrite => "Replace files",
            Bucket::Delete => "Delete files",
            _ => action.def().label,
        };
        let buckets = self.buckets.read().unwrap_or_else(|p| p.into_inner());
        let bucket = buckets.iter().find(|(_, t)| *t == thing).map_or("", |(n, _)| n.as_str());
        let first: String = part.chars().take(120).collect();
        // a yes covers every such step in the bucket while it lasts: said so
        format!("{step} in {bucket} for {} minutes, the first being {first}", crate::asking::YES_LASTS / 60)
    }

    /// Permission to write `name`, as what writing it now would be.
    fn may_write(&self, ctx: &Ctx, thing: &Thing, name: &str, adds: u64) -> Result<(Permit<Bucket>, Option<Object>), Error> {
        let old = self.store.get(thing, name)?;
        let action = if old.is_some() { Bucket::Overwrite } else { Bucket::Add };
        let frees = old.as_ref().filter(|o| o.writer == ctx.key).map_or(0, |o| o.data.len() as u64);
        Ok((self.permit(ctx, action, thing, name, adds, frees)?, old))
    }

    /// The one write: whole, and only if its conditions hold as it lands.
    fn write(&self, ctx: &Ctx, thing: &Thing, req: &Request, data: Arc<Vec<u8>>, etag: &str,
        headers: BTreeMap<String, String>) -> Result<(), Error> {
        let _one = lock(&self.writing);
        // another writer of the store (a Files sync) may get between: again
        for _ in 0..16 {
            let (permit, old) = self.may_write(ctx, thing, req.name, data.len() as u64)?;
            if let Some(tags) = req.header("if-none-match") {
                if old.as_ref().is_some_and(|o| etags(tags, &o.etag)) {
                    return Err(PRECONDITION);
                }
            }
            if let Some(tags) = req.header("if-match") {
                match &old {
                    None => return Err(NO_KEY),
                    Some(o) if !etags(tags, &o.etag) => return Err(PRECONDITION),
                    Some(_) => {}
                }
            }
            let expect = old.map_or(Expect::Absent, |o| Expect::Etag(o.etag));
            let object = Object {
                data: data.clone(),
                etag: etag.into(),
                modified: ctx.time,
                headers: headers.clone(),
                writer: ctx.key.into(),
            };
            if service::put(&*self.store, &permit, object, &expect)? {
                return Ok(());
            }
        }
        Err(Error(409, "OperationAborted", "The object kept changing: try again"))
    }

    fn remove(&self, ctx: &Ctx, thing: &Thing, name: &str) -> Result<(), Error> {
        let _one = lock(&self.writing);
        let permit = self.permit(ctx, Bucket::Delete, thing, name, 0, 0)?;
        Ok(service::delete(&*self.store, &permit)?)
    }

    fn read(&self, ctx: &Ctx, thing: &Thing, req: &Request) -> Result<Reply, Error> {
        let permit = self.permit(ctx, Bucket::Read, thing, req.name, 0, 0)?;
        let o = service::get(&*self.store, &permit)?.ok_or(NO_KEY)?;
        if req.header("if-match").is_some_and(|t| !etags(t, &o.etag)) {
            return Err(PRECONDITION);
        }
        let unchanged = match req.header("if-none-match") {
            Some(tags) => etags(tags, &o.etag),
            None => req.header("if-modified-since").is_some_and(|d| d == dates(o.modified).0),
        };
        if unchanged {
            return Ok(Reply::empty(304).header("etag", format!("\"{}\"", o.etag)));
        }
        let size = o.data.len();
        let (start, end) = match range(req.header("range"), size)? {
            Some(r) => r,
            None => (0, size),
        };
        let partial = (start, end) != (0, size);
        let mut r = object_headers(Reply::empty(if partial { 206 } else { 200 }), &o);
        if partial {
            r = r.header("content-range", format!("bytes {start}-{}/{size}", end - 1));
        }
        // the server sends no body for HEAD, and keeps the length
        r.body = o.data[start..end].to_vec();
        Ok(r)
    }

    fn copy_source(&self, ctx: &Ctx, req: &Request) -> Result<Object, Error> {
        let source = decode(req.header("x-amz-copy-source").ok_or(ARGUMENT)?).ok_or(ARGUMENT)?;
        if source.contains('?') {
            return Err(UNSUPPORTED);
        }
        let (bucket, name) = source.trim_start_matches('/').split_once('/').ok_or(ARGUMENT)?;
        let thing = self.thing(bucket)?;
        let permit = self.permit(ctx, Bucket::Read, &thing, name, 0, 0)?;
        let o = service::get(&*self.store, &permit)?.ok_or(NO_KEY)?;
        if req.header("x-amz-copy-source-if-match").is_some_and(|t| !etags(t, &o.etag))
            || req.header("x-amz-copy-source-if-none-match").is_some_and(|t| etags(t, &o.etag))
        {
            return Err(PRECONDITION);
        }
        Ok(o)
    }

    fn copy(&self, ctx: &Ctx, thing: &Thing, req: &Request) -> Result<Reply, Error> {
        let source = self.copy_source(ctx, req)?;
        let headers = match req.header("x-amz-metadata-directive") {
            Some("REPLACE") => kept(req.headers),
            _ => source.headers.clone(),
        };
        let etag = hex::encode(md5(&source.data));
        self.write(ctx, thing, req, source.data.clone(), &etag, headers)?;
        let inner = format!("{}{}", element("ETag", &format!("\"{etag}\"")), element("LastModified", &dates(ctx.time).1));
        Ok(Reply::xml(200, "CopyObjectResult", &inner))
    }

    fn create_upload(&self, ctx: &Ctx, thing: &Thing, req: &Request) -> Result<Reply, Error> {
        self.may_write(ctx, thing, req.name, 0)?;
        let mut random = [0; 16];
        getrandom::getrandom(&mut random).map_err(|_| Error(500, "InternalError", "No randomness"))?;
        let id = hex::encode(random);
        let mut uploads = lock(&self.uploads);
        if uploads.open.len() >= MAX_UPLOADS {
            return Err(Error(503, "SlowDown", "Too many uploads are open"));
        }
        uploads.open.insert(
            id.clone(),
            Upload { bucket: *thing, name: req.name.into(), key: ctx.key.into(), headers: kept(req.headers), parts: BTreeMap::new() },
        );
        let inner = format!("{}{}{}", element("Bucket", req.bucket), element("Key", req.name), element("UploadId", &id));
        Ok(Reply::xml(200, "InitiateMultipartUploadResult", &inner))
    }

    /// An upload is its maker's: another key sees none.
    fn upload_of<'a>(uploads: &'a mut Uploads, ctx: &Ctx, thing: &Thing, name: &str, id: &str) -> Result<&'a mut Upload, Error> {
        uploads
            .open
            .get_mut(id)
            .filter(|u| u.key == ctx.key && u.bucket == *thing && u.name == name)
            .ok_or(NO_UPLOAD)
    }

    fn upload_part(&self, ctx: &Ctx, thing: &Thing, req: Request, id: &str) -> Result<Reply, Error> {
        let number: u32 = req.param("partNumber").and_then(|n| n.parse().ok()).filter(|n| (1..=10_000).contains(n)).ok_or(ARGUMENT)?;
        let copied = req.header("x-amz-copy-source").is_some();
        let data = if copied {
            let source = self.copy_source(ctx, &req)?;
            match range(req.header("x-amz-copy-source-range"), source.data.len())? {
                Some((a, b)) => source.data[a..b].to_vec(),
                None => source.data.to_vec(),
            }
        } else {
            req.body.clone()
        };
        let _one = lock(&self.writing);
        self.may_write(ctx, thing, req.name, data.len() as u64)?;
        let etag = hex::encode(md5(&data));
        let mut uploads = lock(&self.uploads);
        let held: usize = uploads.open.values().map(Upload::bytes).sum();
        if held.saturating_add(data.len()) > MAX_PART_BYTES {
            return Err(Error(503, "SlowDown", "Too much is waiting to be completed"));
        }
        Self::upload_of(&mut uploads, ctx, thing, req.name, id)?.parts.insert(number, (etag.clone(), data));
        let quoted = format!("\"{etag}\"");
        Ok(if copied {
            let inner = format!("{}{}", element("ETag", &quoted), element("LastModified", &dates(ctx.time).1));
            Reply::xml(200, "CopyPartResult", &inner)
        } else {
            Reply::empty(200).header("etag", quoted)
        })
    }

    fn complete(&self, ctx: &Ctx, thing: &Thing, req: &Request, id: &str) -> Result<Reply, Error> {
        let answer = |etag: &str| {
            let inner = format!(
                "{}{}{}",
                element("Bucket", req.bucket),
                element("Key", req.name),
                element("ETag", &format!("\"{etag}\""))
            );
            Reply::xml(200, "CompleteMultipartUploadResult", &inner)
        };
        let body = std::str::from_utf8(&req.body).map_err(|_| MALFORMED_XML)?;
        let wanted: Vec<(u32, String)> = blocks(body, "Part")
            .iter()
            .map(|p| {
                let n = text(p, "PartNumber")?.trim().parse().ok()?;
                Some((n, text(p, "ETag")?.trim().trim_matches('"').to_string()))
            })
            .collect::<Option<_>>()
            .filter(|w: &Vec<_>| !w.is_empty())
            .ok_or(MALFORMED_XML)?;
        if wanted.windows(2).any(|w| w[0].0 >= w[1].0) {
            return Err(Error(400, "InvalidPartOrder", "Parts are listed in order"));
        }
        let (data, etag, headers) = {
            let mut uploads = lock(&self.uploads);
            if let Some((_, _, etag)) = uploads.done.iter().find(|(i, k, _)| i == id && k == ctx.key) {
                return Ok(answer(etag));
            }
            let upload = Self::upload_of(&mut uploads, ctx, thing, req.name, id)?;
            let (mut data, mut sums) = (Vec::new(), Vec::new());
            for (i, (number, etag)) in wanted.iter().enumerate() {
                let (_, part) = upload
                    .parts
                    .get(number)
                    .filter(|(e, _)| e == etag)
                    .ok_or(Error(400, "InvalidPart", "A part is missing or has another ETag"))?;
                if part.len() < MIN_PART && i + 1 < wanted.len() {
                    return Err(Error(400, "EntityTooSmall", "Every part but the last is at least 5 MiB"));
                }
                sums.extend(md5(part));
                data.extend_from_slice(part);
            }
            (data, format!("{}-{}", hex::encode(md5(&sums)), wanted.len()), upload.headers.clone())
        };
        // the parts stop counting against the limit as the object starts to
        let parts = lock(&self.uploads).open.remove(id).ok_or(NO_UPLOAD)?;
        if let Err(e) = self.write(ctx, thing, req, Arc::new(data), &etag, headers) {
            lock(&self.uploads).open.insert(id.into(), parts);
            return Err(e);
        }
        let mut uploads = lock(&self.uploads);
        uploads.done.push_back((id.into(), ctx.key.into(), etag.clone()));
        if uploads.done.len() > REMEMBERED {
            uploads.done.pop_front();
        }
        Ok(answer(&etag))
    }

    fn abort(&self, ctx: &Ctx, thing: &Thing, req: &Request, id: &str) -> Result<Reply, Error> {
        self.may_write(ctx, thing, req.name, 0)?;
        let mut uploads = lock(&self.uploads);
        Self::upload_of(&mut uploads, ctx, thing, req.name, id)?;
        uploads.open.remove(id);
        Ok(Reply::empty(204))
    }

    fn parts(&self, ctx: &Ctx, thing: &Thing, req: &Request, id: &str) -> Result<Reply, Error> {
        self.may_write(ctx, thing, req.name, 0)?;
        let mut uploads = lock(&self.uploads);
        let upload = Self::upload_of(&mut uploads, ctx, thing, req.name, id)?;
        let mut inner = format!(
            "{}{}{}<IsTruncated>false</IsTruncated>",
            element("Bucket", req.bucket),
            element("Key", req.name),
            element("UploadId", id)
        );
        for (n, (etag, data)) in &upload.parts {
            inner.push_str(&format!(
                "<Part><PartNumber>{n}</PartNumber>{}<Size>{}</Size>{}</Part>",
                element("ETag", &format!("\"{etag}\"")),
                data.len(),
                element("LastModified", &dates(ctx.time).1)
            ));
        }
        Ok(Reply::xml(200, "ListPartsResult", &inner))
    }

    fn buckets_listed(&self, ctx: &Ctx) -> Reply {
        let found: String = self
            .buckets
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|(_, thing)| self.permit(ctx, Bucket::Find, thing, "", 0, 0).is_ok())
            .map(|(name, _)| format!("<Bucket>{}{}</Bucket>", element("Name", name), element("CreationDate", &dates(0).1)))
            .collect();
        Reply::xml(200, "ListAllMyBucketsResult", &format!("<Owner><ID>commonty</ID></Owner><Buckets>{found}</Buckets>"))
    }

    fn on_bucket(&self, ctx: &Ctx, thing: &Thing, req: Request) -> Result<Reply, Error> {
        match req.method {
            "GET" if req.param("location").is_some() => {
                self.permit(ctx, Bucket::Find, thing, "", 0, 0)?;
                Ok(Reply::xml(200, "LocationConstraint", ""))
            }
            "GET" if req.param("versioning").is_some() => {
                self.permit(ctx, Bucket::Find, thing, "", 0, 0)?;
                Ok(Reply::xml(200, "VersioningConfiguration", ""))
            }
            "GET" if req.param("uploads").is_some() => self.uploads_listed(ctx, thing, &req),
            "GET" => self.list(ctx, thing, &req),
            // clients make a bucket they are about to write to: it is there
            "HEAD" | "PUT" if req.query.iter().all(|(n, _)| n == "x-id") => {
                self.permit(ctx, Bucket::Find, thing, "", 0, 0)?;
                Ok(Reply::empty(200))
            }
            "POST" if req.param("delete").is_some() => self.delete_many(ctx, thing, &req),
            "DELETE" => Err(DENIED),
            _ => Err(UNSUPPORTED),
        }
    }

    fn uploads_listed(&self, ctx: &Ctx, thing: &Thing, req: &Request) -> Result<Reply, Error> {
        let prefix = req.param("prefix").unwrap_or("");
        self.permit(ctx, Bucket::List, thing, prefix, 0, 0)?;
        let uploads = lock(&self.uploads);
        let mut mine: Vec<(&str, &str)> = uploads
            .open
            .iter()
            .filter(|(_, u)| u.bucket == *thing && u.key == ctx.key && u.name.starts_with(prefix))
            .map(|(id, u)| (u.name.as_str(), id.as_str()))
            .collect();
        mine.sort();
        let listed: String = mine
            .iter()
            .map(|(name, id)| format!("<Upload>{}{}</Upload>", element("Key", name), element("UploadId", id)))
            .collect();
        let inner = format!("{}<IsTruncated>false</IsTruncated>{listed}", element("Bucket", req.bucket));
        Ok(Reply::xml(200, "ListMultipartUploadsResult", &inner))
    }

    /// ListObjectsV2, and the first form some clients still send.
    fn list(&self, ctx: &Ctx, thing: &Thing, req: &Request) -> Result<Reply, Error> {
        let v2 = req.param("list-type") == Some("2");
        let prefix = req.param("prefix").unwrap_or("");
        let delimiter = req.param("delimiter").unwrap_or("");
        let most: usize = match req.param("max-keys") {
            Some(n) => n.parse::<usize>().map_err(|_| ARGUMENT)?.min(1000),
            None => 1000,
        };
        let token = match req.param("continuation-token") {
            Some(t) => Some(hex::decode(t).ok().and_then(|b| String::from_utf8(b).ok()).ok_or(ARGUMENT)?),
            None => None,
        };
        let start = if v2 { req.param("start-after") } else { req.param("marker") };
        let mut after = token.or_else(|| start.map(str::to_string)).unwrap_or_default();
        // a marker that is a common prefix stands for all under it
        if !delimiter.is_empty() && after.ends_with(delimiter) && after.starts_with(prefix) && after.len() > prefix.len() {
            after.push(PAST);
        }
        let permit = self.permit(ctx, Bucket::List, thing, prefix, 0, 0)?;
        let url = req.param("encoding-type") == Some("url");
        let shown = |s: &str| if url { encode(s, true) } else { s.to_string() };

        let (mut keys, mut commons, mut count, mut more) = (String::new(), String::new(), 0, false);
        let mut last = String::new();
        'batches: loop {
            let batch = service::list(&*self.store, &permit, &after, 1000)?;
            if batch.is_empty() {
                break;
            }
            for (name, o) in &batch {
                if count == most {
                    more = true;
                    break 'batches;
                }
                let rolled = (!delimiter.is_empty())
                    .then(|| name[prefix.len()..].find(delimiter))
                    .flatten()
                    .map(|i| &name[..prefix.len() + i + delimiter.len()]);
                if let Some(common) = rolled {
                    commons.push_str(&format!("<CommonPrefixes>{}</CommonPrefixes>", element("Prefix", &shown(common))));
                    count += 1;
                    after = format!("{common}{PAST}");
                    last = common.to_string();
                    // everything under it is behind us: look again from there
                    continue 'batches;
                }
                keys.push_str(&format!(
                    "<Contents>{}{}{}<Size>{}</Size><StorageClass>STANDARD</StorageClass></Contents>",
                    element("Key", &shown(name)),
                    element("LastModified", &dates(o.modified).1),
                    element("ETag", &format!("\"{}\"", o.etag)),
                    o.size
                ));
                count += 1;
                after = name.clone();
                last = name.clone();
            }
        }

        let mut inner = format!(
            "{}{}<MaxKeys>{most}</MaxKeys><IsTruncated>{more}</IsTruncated>",
            element("Name", req.bucket),
            element("Prefix", &shown(prefix))
        );
        if !delimiter.is_empty() {
            inner.push_str(&element("Delimiter", &shown(delimiter)));
        }
        if url {
            inner.push_str("<EncodingType>url</EncodingType>");
        }
        if v2 {
            inner.push_str(&format!("<KeyCount>{count}</KeyCount>"));
            if more {
                inner.push_str(&element("NextContinuationToken", &hex::encode(&after)));
            }
        } else if more {
            inner.push_str(&element("NextMarker", &shown(&last)));
        }
        inner.push_str(&keys);
        inner.push_str(&commons);
        Ok(Reply::xml(200, "ListBucketResult", &inner))
    }

    fn delete_many(&self, ctx: &Ctx, thing: &Thing, req: &Request) -> Result<Reply, Error> {
        let body = std::str::from_utf8(&req.body).map_err(|_| MALFORMED_XML)?;
        let objects = blocks(body, "Object");
        if objects.is_empty() || objects.len() > 1000 {
            return Err(MALFORMED_XML);
        }
        let quiet = text(body, "Quiet").as_deref() == Some("true");
        let mut inner = String::new();
        for o in objects {
            let name = text(o, "Key").ok_or(MALFORMED_XML)?;
            let gone = if name_ok(&name) { self.remove(ctx, thing, &name) } else { Err(ARGUMENT) };
            match gone {
                Ok(()) if quiet => {}
                Ok(()) => inner.push_str(&format!("<Deleted>{}</Deleted>", element("Key", &name))),
                Err(e) => inner.push_str(&format!(
                    "<Error>{}{}{}</Error>",
                    element("Key", &name),
                    element("Code", e.1),
                    element("Message", e.2)
                )),
            }
        }
        Ok(Reply::xml(200, "DeleteResult", &inner))
    }
}
