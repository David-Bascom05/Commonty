use commonty_storage::codec::{Reader, Writer};
use commonty_storage::keys::KeySigner;
use commonty_storage::Error;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

// One request to a box and its answer, the same bytes whether they go straight
// over the house network or through the relay. Both ends sign: the caller its
// request (the box it is for included, so it cannot be sent to another box),
// the box its answer (bound to the request), so whatever carries them can
// read only names and sizes, and change nothing unseen.
pub const REQUEST_MAGIC: &[u8; 4] = b"CSQ1";
// The same with the disk it is for (a box with several data disks is several
// places, core/storage/core/src/disks.rs). Disk 0 still goes as CSQ1, which a
// box from before disks were places reads; only another disk needs CSQ2.
pub const REQUEST_MAGIC_DISK: &[u8; 4] = b"CSQ2";
pub const ANSWER_MAGIC: &[u8; 4] = b"CSA1";
const REQUEST_CONTEXT: &[u8] = b"commonty storage request v1\0";
const ANSWER_CONTEXT: &[u8] = b"commonty storage answer v1\0";
// the relay carries a frame as one WebSocket message; Cloudflare takes up to
// 32 MiB in one, and a piece of a 16 MiB bundle fits
pub const MOST_FRAME: usize = 30 << 20;
/// What a box at its frame limit answers in place of a signed answer, after a
/// bounded wait for a slot. Unsigned: it can only ever make a caller try
/// again later, never stand for an answer or for a missing piece.
pub const BUSY: &[u8] = b"commonty storage box busy v1";
pub const MOST_NAME: usize = 512;

pub type Key = [u8; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Op {
    Get = 1,
    Range = 2,
    Exists = 3,
    Put = 4,
    Delete = 5,
    List = 6,
    Free = 7,
    // a spot check: name is the stripe record, a the piece, b the block
    Spot = 8,
    // who this box is: its name and its TPM key's signature over its key
    Binding = 9,
    // its data disks: for each, its number, free and total bytes and whether
    // it is up. A box from before disks were places does not know it
    Disks = 10,
    // the reach book (reach.rs): body the asker's one-time X25519 key, the
    // answer sealed to it, so a relay carrying it reads nothing
    Reach = 11,
    RetentionCapability = 12,
    RecoveryCommit = 13,
    ProtectionState = 14,
    ProtectionLatch = 15,
    RetentionAuthority = 16,
    RecoveryReceipt = 17,
    RecoveryCertificate = 18,
    ReserveCapacity = 19,
    CapacityGrant = 20,
    ChargedUsage = 21,
    RetirementProof = 22,
    SharedChallenge = 23,
    SharedAuthorization = 24,
    ProtectionReceipt = 25,
    ListPage = 26,
    // RecoveryCommit with its pins as chunks already stored on the box
    RecoveryCommitListed = 27,
    // an owner's own name for a box's home (locate::Named), from one of its
    // devices: body its JSON; kept in the reach book (docs/design/addresses.md)
    Home = 28,
    // a member's device places a service (copies.rs): body the signed
    // placement and, for a box that is not the member's, allowance tokens.
    // Never taken through the Cloudflare relay: which boxes hold copies of
    // one thing is not Cloudflare's to see
    Place = 29,
}

impl Op {
    fn from(v: u8) -> Option<Op> {
        Some(match v {
            1 => Op::Get,
            2 => Op::Range,
            3 => Op::Exists,
            4 => Op::Put,
            5 => Op::Delete,
            6 => Op::List,
            7 => Op::Free,
            8 => Op::Spot,
            9 => Op::Binding,
            10 => Op::Disks,
            11 => Op::Reach,
            12 => Op::RetentionCapability,
            13 => Op::RecoveryCommit,
            14 => Op::ProtectionState,
            15 => Op::ProtectionLatch,
            16 => Op::RetentionAuthority,
            17 => Op::RecoveryReceipt,
            18 => Op::RecoveryCertificate,
            19 => Op::ReserveCapacity,
            20 => Op::CapacityGrant,
            21 => Op::ChargedUsage,
            22 => Op::RetirementProof,
            23 => Op::SharedChallenge,
            24 => Op::SharedAuthorization,
            25 => Op::ProtectionReceipt,
            26 => Op::ListPage,
            27 => Op::RecoveryCommitListed,
            28 => Op::Home,
            29 => Op::Place,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    Ok = 0,
    NotFound = 1,
    Refused = 2,
    Bad = 3,
    Failed = 4,
    Stale = 5,
}

impl Status {
    fn from(v: u8) -> Option<Status> {
        Some(match v {
            0 => Status::Ok,
            1 => Status::NotFound,
            2 => Status::Refused,
            3 => Status::Bad,
            4 => Status::Failed,
            5 => Status::Stale,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub op: Op,
    // which of the box's data disks: 0 for one from before disks were places
    pub disk: u64,
    pub name: String,
    pub a: u64,
    pub b: u64,
    pub to: Key,
    pub from: Key,
    pub time: u64,
    pub nonce: [u8; 16],
    pub body: Vec<u8>,
}

// the signed head of a request: everything but the body, which it names by hash
fn request_head(r: &Request, body_hash: &[u8; 32]) -> Vec<u8> {
    let mut w = Writer::default();
    if r.disk == 0 {
        w.raw(REQUEST_MAGIC);
        w.u8(r.op as u8);
    } else {
        w.raw(REQUEST_MAGIC_DISK);
        w.u8(r.op as u8);
        w.u64(r.disk);
    }
    w.str(&r.name);
    w.u64(r.a);
    w.u64(r.b);
    w.raw(&r.to);
    w.raw(&r.from);
    w.u64(r.time);
    w.raw(&r.nonce);
    w.raw(body_hash);
    w.buf
}

fn signed(context: &[u8], head: &[u8]) -> Vec<u8> {
    let mut m = context.to_vec();
    m.extend_from_slice(head);
    m
}

pub fn hash(bytes: &[u8]) -> [u8; 32] {
    *blake3::hash(bytes).as_bytes()
}

impl Request {
    pub fn new(op: Op, name: &str, a: u64, b: u64, to: Key, body: Vec<u8>) -> Request {
        Request {
            op,
            disk: 0,
            name: name.to_string(),
            a,
            b,
            to,
            from: [0; 32],
            time: 0,
            nonce: [0; 16],
            body,
        }
    }

    pub fn seal(&mut self, key: &dyn KeySigner, time: u64) -> Result<Vec<u8>, Error> {
        self.from = key.public();
        self.time = time;
        getrandom::getrandom(&mut self.nonce).map_err(|_| Error::Crypto)?;
        let head = request_head(self, &hash(&self.body));
        let sig = key.sign(&signed(REQUEST_CONTEXT, &head));
        let mut w = Writer::default();
        w.bytes(&head);
        w.raw(&sig);
        w.raw(&self.body);
        Ok(w.buf)
    }

    // the request and the hash of its signed head, if the signature holds
    pub fn open(frame: &[u8]) -> Result<(Request, [u8; 32]), Error> {
        let mut r = Reader::new(frame);
        let head = r.bytes()?;
        let sig: [u8; 64] = r.raw(64)?.try_into().map_err(|_| Error::Corrupt("sig"))?;
        let body = &frame[8 + head.len() + 64..];
        let mut h = Reader::new(head);
        let magic = h.raw(4)?;
        let with_disk = if magic == REQUEST_MAGIC {
            false
        } else if magic == REQUEST_MAGIC_DISK {
            true
        } else {
            return Err(Error::Corrupt("not a request"));
        };
        let op = Op::from(h.u8()?).ok_or(Error::Corrupt("op"))?;
        let disk = if with_disk { h.u64()? } else { 0 };
        // one way to write each request: disk 0 only as the old kind
        if with_disk && disk == 0 {
            return Err(Error::Corrupt("disk 0 as a disk request"));
        }
        let name = h.string()?;
        if name.len() > MOST_NAME {
            return Err(Error::Corrupt("name too long"));
        }
        let a = h.u64()?;
        let b = h.u64()?;
        let to = h.hash()?;
        let from = h.hash()?;
        let time = h.u64()?;
        let nonce: [u8; 16] = h.raw(16)?.try_into().map_err(|_| Error::Corrupt("nonce"))?;
        let body_hash = h.hash()?;
        if !h.done() || hash(body) != body_hash {
            return Err(Error::Tampered("request body"));
        }
        if !commonty_storage::keys::canonical_sig(&from, &sig) {
            return Err(Error::Tampered("key"));
        }
        let key = VerifyingKey::from_bytes(&from).map_err(|_| Error::Tampered("key"))?;
        key.verify_strict(&signed(REQUEST_CONTEXT, head), &Signature::from_bytes(&sig))
            .map_err(|_| Error::Tampered("request signature"))?;
        Ok((
            Request {
                op,
                disk,
                name,
                a,
                b,
                to,
                from,
                time,
                nonce,
                body: body.to_vec(),
            },
            hash(head),
        ))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub status: Status,
    pub body: Vec<u8>,
}

fn answer_head(status: Status, request: &[u8; 32], body_hash: &[u8; 32], from: &Key) -> Vec<u8> {
    let mut w = Writer::default();
    w.raw(ANSWER_MAGIC);
    w.u8(status as u8);
    w.raw(request);
    w.raw(body_hash);
    w.raw(from);
    w.buf
}

impl Answer {
    pub fn ok(body: Vec<u8>) -> Answer {
        Answer {
            status: Status::Ok,
            body,
        }
    }

    pub fn status(status: Status, why: &str) -> Answer {
        Answer {
            status,
            body: why.as_bytes().to_vec(),
        }
    }

    // `request` is the hash of the request's signed head, or zeros for a
    // frame that could not be read
    pub fn seal(&self, key: &SigningKey, request: &[u8; 32]) -> Vec<u8> {
        let from = key.verifying_key().to_bytes();
        let head = answer_head(self.status, request, &hash(&self.body), &from);
        let sig = Signer::sign(key, &signed(ANSWER_CONTEXT, &head));
        let mut w = Writer::default();
        w.raw(&head);
        w.raw(&sig.to_bytes());
        w.raw(&self.body);
        w.buf
    }

    // an answer from `box_key` to the request whose head hashed to `request`
    pub fn open(frame: &[u8], box_key: &Key, request: &[u8; 32]) -> Result<Answer, Error> {
        let mut r = Reader::new(frame);
        let head_len = 4 + 1 + 32 + 32 + 32;
        let head = r.raw(head_len)?;
        let sig: [u8; 64] = r.raw(64)?.try_into().map_err(|_| Error::Corrupt("sig"))?;
        let body = &frame[head_len + 64..];
        let mut h = Reader::new(head);
        if h.raw(4)? != ANSWER_MAGIC {
            return Err(Error::Corrupt("not an answer"));
        }
        let status = Status::from(h.u8()?).ok_or(Error::Corrupt("status"))?;
        let req = h.hash()?;
        let body_hash = h.hash()?;
        let from = h.hash()?;
        if &from != box_key {
            return Err(Error::Tampered("answer from another box"));
        }
        if &req != request {
            return Err(Error::Tampered("answer to another request"));
        }
        if hash(body) != body_hash {
            return Err(Error::Tampered("answer body"));
        }
        if !commonty_storage::keys::canonical_sig(box_key, &sig) {
            return Err(Error::Tampered("key"));
        }
        let key = VerifyingKey::from_bytes(box_key).map_err(|_| Error::Tampered("key"))?;
        key.verify_strict(&signed(ANSWER_CONTEXT, head), &Signature::from_bytes(&sig))
            .map_err(|_| Error::Tampered("answer signature"))?;
        Ok(Answer {
            status,
            body: body.to_vec(),
        })
    }
}

// the hash of a sealed request's signed head, kept by the caller to check the answer
pub fn request_id(frame: &[u8]) -> Result<[u8; 32], Error> {
    let mut r = Reader::new(frame);
    Ok(hash(r.bytes()?))
}

pub fn hex(b: &[u8]) -> String {
    commonty_storage::stripe::hex(b)
}

pub fn unhex32(s: &str) -> Option<Key> {
    commonty_storage::stripe::unhex(s.trim())
}

pub fn unhex_vec(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

pub fn now() -> u64 {
    clock() + AHEAD.load(std::sync::atomic::Ordering::Relaxed)
}

fn clock() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

static AHEAD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SKIPS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Days of repair in a moment, a test's: this process's clock goes `secs`
/// ahead, and from then on `pause` moves it on in place of waiting
#[doc(hidden)]
pub fn skip(secs: u64) {
    SKIPS.store(true, std::sync::atomic::Ordering::Relaxed);
    AHEAD.fetch_add(secs, std::sync::atomic::Ordering::Relaxed);
}

// threads whose pauses overlap as they would in life (a test's): how many run
// now, and until when each other one waits
struct Together {
    awake: usize,
    ends: Vec<u64>,
}
static TOGETHER: std::sync::Mutex<Option<Together>> = std::sync::Mutex::new(None);
static MOVED: std::sync::Condvar = std::sync::Condvar::new();

/// From here on `n` threads share the skipped clock: it moves on only once
/// each of them pauses or has left, and then to the first that is to go on
#[doc(hidden)]
pub fn together(n: usize) {
    *TOGETHER.lock().unwrap() = (n > 0).then(|| Together { awake: n, ends: vec![] });
}

#[doc(hidden)]
pub fn leave() {
    if let Some(all) = TOGETHER.lock().unwrap().as_mut() {
        all.awake -= 1;
        move_on(all);
    }
}

fn move_on(all: &mut Together) {
    let Some(first) = all.ends.iter().min().copied().filter(|_| all.awake == 0) else { return };
    skip(first.saturating_sub(now()));
    let t = now();
    all.awake = all.ends.iter().filter(|e| **e <= t).count();
    all.ends.retain(|e| *e > t);
    MOVED.notify_all();
}

fn pause_together(secs: u64) -> bool {
    let mut held = TOGETHER.lock().unwrap();
    let Some(all) = held.as_mut() else { return false };
    let end = now() + secs;
    all.awake -= 1;
    all.ends.push(end);
    move_on(all);
    // who is still on the list waits
    while held.as_ref().is_some_and(|all| all.ends.contains(&end)) {
        held = MOVED.wait(held).unwrap();
    }
    true
}

#[doc(hidden)]
pub fn pause(secs: u64) {
    if SKIPS.load(std::sync::atomic::Ordering::Relaxed) {
        if !pause_together(secs) {
            skip(secs);
        }
    } else {
        std::thread::sleep(std::time::Duration::from_secs(secs));
    }
}

// a list of names, one per line, as LIST answers
pub fn names_body(names: &[String]) -> Vec<u8> {
    names.join("\n").into_bytes()
}

pub fn names_of(body: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(body)
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u8) -> SigningKey {
        SigningKey::from_bytes(&[n; 32])
    }

    #[test]
    fn a_sealed_request_opens_and_a_changed_one_does_not() {
        let to = key(2).verifying_key().to_bytes();
        let mut r = Request::new(Op::Put, "pieces/ab/x", 1, 2, to, vec![7; 1000]);
        let frame = r.seal(&key(1), 100).unwrap();
        let (back, id) = Request::open(&frame).unwrap();
        assert_eq!(back, r);
        assert_eq!(id, request_id(&frame).unwrap());
        for at in [5, 20, frame.len() - 1] {
            let mut bad = frame.clone();
            bad[at] ^= 1;
            assert!(Request::open(&bad).is_err(), "byte {at}");
        }
        assert!(Request::open(&frame[..frame.len() - 1]).is_err());
    }

    // disk 0 goes as the old kind, which a box from before disks were places
    // reads; another disk as the new one, its number signed with the rest
    #[test]
    fn a_disk_request_is_the_new_kind_and_disk_0_the_old() {
        let to = key(2).verifying_key().to_bytes();
        let mut zero = Request::new(Op::Get, "pieces/ab/x", 0, 0, to, vec![]);
        let frame = zero.seal(&key(1), 100).unwrap();
        assert_eq!(&frame[8..12], REQUEST_MAGIC);
        assert_eq!(Request::open(&frame).unwrap().0.disk, 0);
        let mut three = Request::new(Op::Get, "pieces/ab/x", 0, 0, to, vec![]);
        three.disk = 3;
        let frame = three.seal(&key(1), 100).unwrap();
        assert_eq!(&frame[8..12], REQUEST_MAGIC_DISK);
        let (back, _) = Request::open(&frame).unwrap();
        assert_eq!(back, three);
        // the disk is signed: another disk does not open
        let mut bad = frame.clone();
        bad[8 + 4 + 1] ^= 1;
        assert!(Request::open(&bad).is_err());
    }

    #[test]
    fn an_answer_is_bound_to_its_box_and_request() {
        let b = key(3);
        let bk = b.verifying_key().to_bytes();
        let a = Answer::ok(vec![1, 2, 3]);
        let frame = a.seal(&b, &[9; 32]);
        assert_eq!(Answer::open(&frame, &bk, &[9; 32]).unwrap(), a);
        assert!(Answer::open(&frame, &bk, &[8; 32]).is_err());
        assert!(Answer::open(&frame, &key(4).verifying_key().to_bytes(), &[9; 32]).is_err());
        let mut bad = frame.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert!(Answer::open(&bad, &bk, &[9; 32]).is_err());
        // another box's signature over the same words
        let forged = Answer::ok(vec![1, 2, 3]).seal(&key(4), &[9; 32]);
        assert!(Answer::open(&forged, &bk, &[9; 32]).is_err());
    }
}
