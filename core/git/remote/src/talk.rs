// Issues, pull requests and comments as stored (git.md, Collaboration): each
// batch of records sealed with the device's signature, compressed with the
// dictionary every batch shares when that is smaller, and kept like any
// other file of the repository: in the owner's storage for a private one
// (git/<repo>/talk/<id>), on every box for a public one, in the owner's
// space (git/pub/<repo>/talk/<id>) or, written by someone else, in theirs
// (git/talk/<owner>/<repo>/talk/<id>), where it counts against them.
//
// A batch's id is the BLAKE3 of its bytes and its name says it, so a box
// that changes one is found out. Opening checks the device's signature
// against the author's account, the counter's ticket of each issue or pull
// request it opens, and the Worker's stamp; what does not check out is
// passed over, never believed.

use crate::area::Area;
use crate::record::{hex, id_of, unhex32, Key, Meta};
use commonty_git_core::collab::{
    self, decode_records, encode_records, number_message, signed_message, split_batch, stamp_message, stamp_subject, ticket_subject, write_header, Body,
    Header, Open, Rec, Ref, MOST_PAYLOAD,
};
use commonty_git_core::wire::Out;
use commonty_storage::keys::{KeySigner, Signers};
use ed25519_dalek::{Signature, VerifyingKey};

// raw content zstd starts from: what issues and reviews say most
pub const DICT: &[u8] = include_bytes!("talk.dict");
const LEVEL: i32 = 19;
pub const DIR: &str = "talk";

fn verify(key: &Key, msg: &[u8], sig: &[u8; 64]) -> bool {
    VerifyingKey::from_bytes(key)
        .and_then(|k| k.verify_strict(msg, &Signature::from_bytes(sig)))
        .is_ok()
}

// a new repository id: random, so it says nothing of the repository
pub fn new_rid() -> Result<[u8; 16], String> {
    commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())
}

pub fn rid_of(m: &Meta) -> Option<[u8; 16]> {
    m.rid
}

fn compress(plain: &[u8]) -> Option<Vec<u8>> {
    let mut c = zstd::bulk::Compressor::with_dictionary(LEVEL, DICT).ok()?;
    c.include_checksum(false).ok()?;
    c.include_dictid(false).ok()?;
    c.include_contentsize(true).ok()?;
    c.compress(plain).ok()
}

// Never more than a batch may hold: the frame must say its size, that size
// must be within MOST_PAYLOAD, and the output buffer is that big and no
// bigger, so a small batch never becomes gigabytes on a reader or a box.
pub fn decompress(packed: &[u8]) -> Option<Vec<u8>> {
    let declared = zstd::zstd_safe::get_frame_content_size(packed).ok()??;
    if declared > MOST_PAYLOAD as u64 {
        return None;
    }
    let mut d = zstd::bulk::Decompressor::with_dictionary(DICT).ok()?;
    let out = d.decompress(packed, declared as usize).ok()?;
    (out.len() as u64 == declared).then_some(out)
}

// A batch: the records, compressed when smaller, signed by `key`, a device
// of `author`'s account. `in_own_space`: stored where the author's space
// says who wrote it, so the author's key is left out.
pub fn seal(
    rid: &[u8; 16],
    author: &Key,
    in_own_space: bool,
    key: &dyn KeySigner,
    time: u64,
    stamp: Option<(u64, [u8; 64])>,
    records: &[Body],
) -> Result<Vec<u8>, String> {
    if records.is_empty() || records.len() > collab::MOST_RECORDS {
        return Err("a batch holds 1 to 1000 records".into());
    }
    if records.iter().any(|r| !r.shape_ok()) {
        return Err("a record is not well formed".into());
    }
    let plain = encode_records(records);
    if plain.len() > MOST_PAYLOAD {
        return Err("too much in one batch".into());
    }
    let packed = compress(&plain).filter(|p| p.len() < plain.len());
    let public = key.public();
    let mut o = Out::default();
    write_header(
        &Header {
            compressed: packed.is_some(),
            author: if in_own_space { None } else { Some(*author) },
            device: [public[0], public[1], public[2], public[3]],
            time,
            stamp,
        },
        &mut o,
    );
    o.raw(packed.as_deref().unwrap_or(&plain));
    let sig = key.sign(&signed_message(rid, author, &o.buf));
    o.raw(&sig);
    Ok(o.buf)
}

// the hash a stamp covers: the whole batch but its stamp and signature,
// with the repository and the author (collab::stamp_subject)
pub fn stamp_hash(rid: &[u8; 16], author: &Key, h: &Header, stored: &[u8]) -> [u8; 32] {
    *blake3::hash(&stamp_subject(rid, author, h, stored)).as_bytes()
}

#[derive(Clone, Debug)]
pub struct Opened {
    pub id: [u8; 32],
    pub header: Header,
    pub author: Key,
    pub records: Vec<Body>,
}

// A batch's bytes, checked: signed by a device `signers` (the author's
// account) lists, for this repository. `space` is the owner of the space it
// was found in, the author when the batch leaves its author out.
pub fn open(bytes: &[u8], rid: &[u8; 16], space: &Key, author_signers: &dyn Fn(&Key) -> Signers) -> Result<Opened, String> {
    let (header, stored, sig) = split_batch(bytes).ok_or("not a batch")?;
    let author = header.author.unwrap_or(*space);
    let signers = author_signers(&author);
    if signers.owner != author {
        return Err("no account for its author".into());
    }
    let signed = &bytes[..bytes.len() - collab::SIG];
    let msg = signed_message(rid, &author, signed);
    let mut candidates: Vec<Key> = signers.devices.iter().copied().filter(|d| d[..4] == header.device).collect();
    if let Some(r) = signers.root {
        if r[..4] == header.device {
            candidates.push(r);
        }
    }
    candidates
        .into_iter()
        .find(|d| signers.accepts(d) && verify(d, &msg, &sig))
        .ok_or("not signed by a device of its author")?;
    let plain = if header.compressed { decompress(stored).ok_or("its records do not decompress")? } else { stored.to_vec() };
    // compressed only when that is smaller, so one batch has one form
    if header.compressed && plain.len() <= stored.len() {
        return Err("compressed when it need not be".into());
    }
    let records = decode_records(&plain).ok_or("its records are not well formed")?;
    Ok(Opened { id: id_of(bytes), header, author, records })
}

// whether an opening record's ticket is the counter's for it
pub fn ticket_ok(names_key: &Key, rid: &[u8; 16], author: &Key, o: &Open) -> bool {
    let subject = *blake3::hash(&ticket_subject(author, o)).as_bytes();
    verify(names_key, &number_message(rid, o.number, &subject), &o.ticket)
}

// The records of an opened batch for the fold: an opening record without
// the counter's ticket is left out; the stamp is taken only as the Worker's
// over `record` (an access record), else the batch is judged as unstamped.
pub fn recs(o: &Opened, rid: &[u8; 16], bytes: &[u8], names_key: Option<&Key>, record: Option<&Key>) -> Vec<Rec> {
    let stamp = match (o.header.stamp, names_key, record) {
        (Some((index, sig)), Some(nk), Some(rec)) => {
            let hash = split_batch(bytes).map(|(h, s, _)| stamp_hash(rid, &o.author, &h, s));
            hash.filter(|h| verify(nk, &stamp_message(rec, index, h), &sig)).map(|_| index)
        }
        _ => None,
    };
    let mut batch = [0u8; 16];
    batch.copy_from_slice(&o.id[..16]);
    let mut out = Vec::new();
    for (i, b) in o.records.iter().enumerate() {
        if let Body::Open(op) = b {
            if !names_key.is_some_and(|nk| ticket_ok(nk, rid, &o.author, op)) {
                continue;
            }
        }
        out.push(Rec { at: Ref { batch, index: i as u16 }, author: o.author, time: o.header.time, stamp, body: b.clone() });
    }
    out
}

// the batches an area holds, each read and checked against its name
pub fn batches(area: &mut dyn Area) -> Vec<([u8; 32], Vec<u8>)> {
    let mut out = Vec::new();
    for n in area.names(DIR) {
        let Some(id) = unhex32(&n) else { continue };
        if let Ok(b) = area.get(&format!("{DIR}/{n}")) {
            if id_of(&b) == id {
                out.push((id, b));
            }
        }
    }
    out
}

// a batch stored in an area, under its id
pub fn put(area: &mut dyn Area, bytes: &[u8]) -> Result<[u8; 32], String> {
    let id = id_of(bytes);
    area.put_all(None, &[(format!("{DIR}/{}", hex(&id)), bytes.to_vec())])?;
    area.done()?;
    Ok(id)
}

// What asks the counter for a number (the users Worker's /v1/git/number),
// with the hash of the record it is for: (number, ticket)
pub trait Counter {
    fn number(&self, rid: &[u8; 16], subject: &[u8; 32]) -> Result<(u64, [u8; 64]), String>;
}

// An opening record numbered by the counter: the salt is random, and the
// counter gives its number to the hash of the record without it
pub fn numbered(counter: &dyn Counter, rid: &[u8; 16], author: &Key, kind: collab::Kind, title: &str, body: &str, head: Option<collab::Head>) -> Result<Open, String> {
    let salt = commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?;
    let mut op = Open { number: 1, kind, salt, ticket: [0; 64], title: title.as_bytes().to_vec(), body: body.as_bytes().to_vec(), head };
    if !Body::Open(op.clone()).shape_ok() {
        return Err("a title is one line of at most 256 bytes, and the text is text".into());
    }
    let subject = *blake3::hash(&ticket_subject(author, &op)).as_bytes();
    let (n, ticket) = counter.number(rid, &subject)?;
    op.number = n;
    op.ticket = ticket;
    Ok(op)
}

// The repository's id: its record's, or a new one written into a new
// record (as a description is) the first time it is needed
pub fn ensure_rid(c: &mut dyn crate::storage::Storage, repo: &str, fresh: &crate::repo::Fresh) -> Result<[u8; 16], String> {
    let (meta, public) = crate::repo::locate(c, repo);
    let (_, mut m) = meta.ok_or("no such repository: push to it first")?;
    if let Some(r) = m.rid {
        return Ok(r);
    }
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    let owner = c.owner();
    let signers = c.signers();
    let signer = c.device_key();
    let rid = new_rid()?;
    m.rid = Some(rid);
    m.seq += 1;
    m.time = crate::repo::now();
    let m = m.sign(signer.as_ref());
    if !m.valid(&owner, repo, &signers) {
        return Err("the repository's record did not check out".into());
    }
    let b = m.encode();
    let mut a = crate::repo::area(c, repo, public);
    a.put_all(None, &[(format!("meta/{}", hex(&id_of(&b))), b)])?;
    a.done()?;
    Ok(rid)
}

// Where a batch goes: the owner's own repository (private: their storage;
// public: every box, in their space), or someone else's public one (every
// box, in the writer's own space, where it counts against the writer)
pub enum Place {
    Own { public: bool },
    Theirs { owner: Key },
}

pub fn store(c: &mut dyn crate::storage::Storage, repo: &str, place: &Place, bytes: &[u8]) -> Result<[u8; 32], String> {
    match place {
        Place::Own { public: false } => put(&mut crate::area::Private::new(c, repo), bytes),
        Place::Own { public: true } => {
            let mut a = crate::area::Public::of(c, repo);
            let id = put(&mut a, bytes)?;
            if a.missed == a.stores.len() {
                return Err("no box took it".into());
            }
            Ok(id)
        }
        Place::Theirs { owner } => {
            let stores = crate::area::Public::of(c, repo).stores;
            let mut a = crate::area::Public::at(stores, &format!("git/talk/{}/{repo}/", hex(owner)));
            let id = put(&mut a, bytes)?;
            if a.missed == a.stores.len() {
                return Err("no box took it".into());
            }
            Ok(id)
        }
    }
}
