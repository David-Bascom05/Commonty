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
    self, decode_records, encode_records, signed_message, split_batch, stamp_message, stamp_subject, ticket_subject, write_header, Body,
    Header, Open, Rec, Ref, MOST_PAYLOAD,
};
use commonty_git_core::wire::Out;
// what the number counter signs, for a counter of the app's own tests
pub use commonty_git_core::collab::number_message;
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

// The repositories of `owner`'s the member keeps batches for, by the name each
// had when they were written: a rename leaves them where they are
pub fn theirs_named(stores: &[std::sync::Arc<dyn commonty_storage::boxes::PieceStore>], owner: &Key) -> Vec<String> {
    let base = format!("git/talk/{}/", hex(owner));
    let mut out = std::collections::BTreeSet::new();
    for s in stores {
        for n in s.list(&base).unwrap_or_default() {
            if let Some((r, _)) = n.strip_prefix(&base).and_then(|r| r.split_once('/')) {
                out.insert(r.to_string());
            }
        }
    }
    out.into_iter().filter(|r| commonty_git_core::name::repo_ok(r.as_bytes())).collect()
}

// What a batch in the member's own space says, its signature not checked
pub fn says(bytes: &[u8]) -> Option<Vec<Body>> {
    let (header, stored, _) = split_batch(bytes)?;
    decode_records(&if header.compressed { decompress(stored)? } else { stored.to_vec() })
}

// a batch stored in an area, under its id
pub fn put(area: &mut dyn Area, bytes: &[u8]) -> Result<[u8; 32], String> {
    let id = id_of(bytes);
    area.put_all(None, &[(format!("{DIR}/{}", hex(&id)), bytes.to_vec())])?;
    area.done()?;
    Ok(id)
}

/// Where a batch of a private repository is in storage
pub fn private_name(repo: &str, bytes: &[u8]) -> String {
    format!("git/{}/{DIR}/{}", commonty_git_core::name::repo_key(repo), hex(&id_of(bytes)))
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
    if !m.clone().sign(signer.as_ref()).valid(&owner, repo, &signers) {
        return Err("the repository's record did not check out".into());
    }
    let m = fresh.record(c, m)?;
    let b = m.encode();
    let mut a = crate::repo::area(c, repo, public);
    a.put_all(None, &[(format!("meta/{}", hex(&id_of(&b))), b)])?;
    a.done()?;
    Ok(rid)
}

/// What a move that stopped for want of comments says at its end: the app
/// offers to go on without them where it reads this
pub const WITHOUT: &str = "or go on without what is missing";

// Every batch of an area as it is, for moving the repository (going private,
// a new name): they are signed for its id, which it keeps, and one without an
// id has none. What they were read from is cleared after it, so a box that
// does not say what it holds, or a batch no box gives back, stops the move,
// unless `lose_missing`: the owner said to go on without them. `had` are
// those read before
pub fn for_move(area: &mut dyn Area, rid: Option<[u8; 16]>, lose_missing: bool, had: Vec<(String, Vec<u8>)>) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = had;
    if rid.is_none() {
        return Ok(out);
    }
    let (names, silent) = area.names_and_silent(DIR);
    let mut missing = 0;
    for n in names {
        let Some(id) = unhex32(&n) else { continue };
        let name = format!("{DIR}/{n}");
        if out.iter().any(|(o, _)| *o == name) {
            continue;
        }
        match area.get(&name) {
            Ok(b) if id_of(&b) == id => out.push((name, b)),
            _ => missing += 1,
        }
    }
    if lose_missing || (missing == 0 && silent == 0) {
        if missing + silent > 0 {
            eprintln!("commonty: moved without {missing} batches of comments no box gives back, {silent} boxes not answering");
        }
        return Ok(out);
    }
    let mut why = Vec::new();
    if silent > 0 {
        why.push(format!("{silent} of your boxes {} not answer and may hold comments no other box has", if silent == 1 { "does" } else { "do" }));
    }
    if missing > 0 {
        why.push(format!("{missing} of the comments your boxes list cannot be read from any of them"));
    }
    Err(format!("stopped before anything was cleared: {}. Try again when every box answers, {WITHOUT}", why.join(", and ")))
}

// Where a batch goes: the owner's own repository (private: their storage;
// public: every box, in their space), or someone else's public one (every
// box, in the writer's own space, where it counts against the writer)
pub enum Place {
    Own { public: bool },
    Theirs { owner: Key },
}

// where a member keeps their batches for `owner`'s repository, in their space
pub fn theirs(owner: &Key, repo: &str) -> String {
    format!("git/talk/{}/{}/", hex(owner), commonty_git_core::name::repo_key(repo))
}

pub fn store(c: &mut dyn crate::storage::Storage, repo: &str, place: &Place, bytes: &[u8]) -> Result<[u8; 32], String> {
    let id = store_in(c, repo, place, bytes)?;
    crate::changes::tell();
    Ok(id)
}

fn store_in(c: &mut dyn crate::storage::Storage, repo: &str, place: &Place, bytes: &[u8]) -> Result<[u8; 32], String> {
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
            let mut a = crate::area::Public::at(stores, &theirs(owner, repo));
            let id = put(&mut a, bytes)?;
            if a.missed == a.stores.len() {
                return Err("no box took it".into());
            }
            Ok(id)
        }
    }
}

// The records of the owner's own repository as this device reads them: the
// batches in its area (the owner's own), and for a public one also other
// members' as the site serves them, every one checked here again. With the
// names key, openings need the counter's ticket; without, they are left out.
pub fn load(
    area: &mut dyn Area,
    owner: &Key,
    rid: &[u8; 16],
    owner_signers: &Signers,
    served: &[(Vec<u8>, Signers)],
    names_key: Option<&Key>,
) -> Vec<Rec> {
    let mut recs = Vec::new();
    let own = |k: &Key| if k == owner { owner_signers.clone() } else { Signers { owner: [0; 32], root: None, devices: vec![] } };
    for (_, b) in batches(area) {
        if let Ok(o) = open(&b, rid, owner, &own) {
            if o.author == *owner {
                recs.extend(recs_of(&o, rid, &b, names_key));
            }
        }
    }
    for (b, signers) in served {
        let theirs = |k: &Key| if *k == signers.owner { signers.clone() } else { own(k) };
        if let Ok(o) = open(b, rid, owner, &theirs) {
            recs.extend(recs_of(&o, rid, b, names_key));
        }
    }
    recs
}

// The records of the repository in `c`, as every place that judges by them
// reads them, and who may do what there. In a shared space each batch is its
// writer's: checked against their devices, and judged by what they held when
// they wrote it.
pub fn held(
    c: &mut dyn crate::storage::Storage,
    repo: &str,
    public: bool,
    rid: &[u8; 16],
    served: &[(Vec<u8>, Signers)],
    names_key: Option<&Key>,
) -> (Vec<Rec>, commonty_git_core::collab::Access) {
    let (owner, signers, people) = (c.owner(), c.signers(), c.people());
    let mut area = crate::repo::area(c, repo, public);
    let Some(people) = people else {
        return (load(area.as_mut(), &owner, rid, &signers, served, names_key), access(&owner, public));
    };
    let mut out = Vec::new();
    for (_, b) in batches(area.as_mut()) {
        // the space is nobody's own: a batch with no writer named is no one's
        match open(&b, rid, &[0; 32], &|k| people.signers(k)) {
            Ok(o) => out.extend(recs_of(&o, rid, &b, names_key).into_iter().map(|mut r| {
                r.stamp = Some(r.time);
                r
            })),
            Err(e) => eprintln!("git: {repo}: a record passed over: {e}"),
        }
    }
    (out, people.access.clone())
}

// whether a batch is the owner's own, for this repository
pub fn written_by(b: &[u8], rid: &[u8; 16], owner: &Key, signers: &Signers) -> bool {
    let own = |k: &Key| if k == owner { signers.clone() } else { Signers { owner: [0; 32], root: None, devices: vec![] } };
    open(b, rid, owner, &own).is_ok_and(|o| o.author == *owner)
}

fn recs_of(o: &Opened, rid: &[u8; 16], b: &[u8], names_key: Option<&Key>) -> Vec<Rec> {
    recs(o, rid, b, names_key, None)
}

// what a personal repository's owner may do: everything; everyone else posts
// on a public one
pub fn access(owner: &Key, public: bool) -> commonty_git_core::collab::Access {
    commonty_git_core::collab::Access { public, rungs: vec![(*owner, commonty_git_core::collab::Rung::Owner)], ..Default::default() }
}

// Other members' batches of a public repository, from the site: each with
// its writer's account chain as the site serves it (checked against the
// batch's signature by `open`; the chain itself by Account::signers)
pub fn fetch(site: &str, username: &str, repo: &str) -> Result<Vec<(Vec<u8>, Signers)>, String> {
    fetch_inner(site, username, repo, None)
}

// The same with the owner's own batches too (they leave their writer out):
// for a reader of someone else's repository
pub fn fetch_with_owner(site: &str, username: &str, repo: &str, owner: &Key) -> Result<Vec<(Vec<u8>, Signers)>, String> {
    fetch_inner(site, username, repo, Some(owner))
}

fn fetch_inner(site: &str, username: &str, repo: &str, owner: Option<&Key>) -> Result<Vec<(Vec<u8>, Signers)>, String> {
    let get = |path: &str| -> Result<Vec<u8>, String> {
        let url = format!("{site}/api/v1/repos/{username}/{repo}/{path}");
        crate::may_reach(&url)?;
        let mut r = ureq::get(&url).call().map_err(|e| e.to_string())?;
        r.body_mut().with_config().limit((collab::MOST_PAYLOAD + 4096) as u64).read_to_vec().map_err(|e| e.to_string())
    };
    let list: serde_json::Value = serde_json::from_slice(&get("talk")?).map_err(|e| e.to_string())?;
    let mut accounts: std::collections::BTreeMap<String, Signers> = std::collections::BTreeMap::new();
    let mut out = Vec::new();
    for id in list["batches"].as_array().into_iter().flatten().filter_map(|v| v.as_str()) {
        if unhex32(id).is_none() {
            continue;
        }
        let Ok(b) = get(&format!("talk/{id}")) else { continue };
        if hex(&id_of(&b)) != id {
            continue;
        }
        let Some((h, _, _)) = split_batch(&b) else { continue };
        let Some(writer) = h.author.or(owner.copied()) else { continue };
        let w = hex(&writer);
        if !accounts.contains_key(&w) {
            let Ok(raw) = get(&format!("account/{w}")) else { continue };
            let Some(a) = commonty_storage::account::Account::decode(&raw).ok().filter(|a| a.owner == writer && a.valid()) else { continue };
            accounts.insert(w.clone(), a.signers());
        }
        if let Some(s) = accounts.get(&w) {
            out.push((b, s.clone()));
        }
    }
    Ok(out)
}
