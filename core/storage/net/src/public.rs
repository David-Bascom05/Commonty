//! The box's `public/` area (docs/design/storage.md, Public fleet files):
//! the one place anything unencrypted is kept. A record is taken only with
//! an admin's signature (fleet.json adminKeys); a piece only when its bytes
//! hash to its name and a record held here names that hash. Any member's
//! device and any peer box reads it; nothing in it is deleted by a request.
use crate::server::Role;
use crate::wire::{Answer, Op, Request, Status};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::public::{self, Signed};
use std::collections::HashMap;
use std::sync::Mutex;
use std::io;

// beside the list, and outside every name a request reaches
const STAGERS_HIGH: &str = "public/stagers-high";
const SUSPENDED_HIGH: &str = "public/suspended-high";
const MAX_METADATA: usize = 32 << 20;
const MAX_REFERENCES: usize = 1 << 18;
fn metadata(store:&DirStore,name:&str,left:&mut usize)->io::Result<Vec<u8>> {
    let bytes=store.get_range(name,0,(*left).min(crate::wire::MOST_FRAME) as u64+1)?;
    if bytes.len()>*left || bytes.len()>crate::wire::MOST_FRAME {return Err(io::Error::other("public metadata inventory exceeds resource budget"));}
    *left-=bytes.len();Ok(bytes)
}
fn names(store:&DirStore,prefix:&str,mut visit:impl FnMut(&str)->io::Result<()>)->io::Result<()> {
    let mut after=String::new();
    loop {
        let page=store.list_page(prefix,&after,1024)?;
        let Some(last)=page.last() else{return Ok(())};
        if last<=&after{return Err(io::Error::other("nonprogressing public inventory"));}
        after=last.clone();for name in page{visit(&name)?;}
    }
}


/// Protomaps' build list (public::UPSTREAM), fetched by this device itself
/// over HTTPS, for an admin's check before signing a staged planet
pub fn upstream_builds() -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .https_only(true)
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .build()
        .into();
    let mut resp = agent.get(public::UPSTREAM).call().map_err(|e| format!("Protomaps' build list: {e}"))?;
    let status = resp.status().as_u16();
    if status != 200 {
        return Err(format!("Protomaps' build list: HTTP {status}"));
    }
    resp.body_mut().with_config().limit(public::MOST_UPSTREAM).read_to_vec().map_err(|e| format!("Protomaps' build list: {e}"))
}

/// This box's `public/` area as a store, every write through the gate's
/// rules as a peer's would be (public_fetch.rs); reads straight from it.
pub struct Gated {
    pub gate: std::sync::Arc<PublicGate>,
    pub store: std::sync::Arc<DirStore>,
}

impl PieceStore for Gated {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        let req = Request { op: Op::Put, disk: 0, name: name.into(), a: 0, b: 0, to: [0; 32], from: [0; 32], time: 0, nonce: [0; 16], body: bytes.to_vec() };
        let a = self.gate.answer(&req, Role::Peer, &self.store);
        if a.status == Status::Ok { return Ok(()); }
        Err(std::io::Error::other(format!("{:?}: {}", a.status, String::from_utf8_lossy(&a.body))))
    }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> { self.store.get(name) }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> { self.store.get_range(name, offset, len) }
    fn exists(&self, name: &str) -> std::io::Result<bool> { self.store.exists(name) }
    fn delete(&self, _: &str) -> std::io::Result<()> { Err(std::io::Error::other("public files are not deleted by a request")) }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> { self.store.list(prefix) }
    fn free(&self) -> std::io::Result<u64> { self.store.free() }
    fn space(&self) -> std::io::Result<(u64, u64)> { self.store.space() }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        Ok(true)
    }
    commonty_storage::no_retention!();
}

/// Takes the newest list of what is suspended from the other boxes, for one
/// that was away when an admin gave it out. `boxes`: this one first.
pub fn take_suspended(admins: &[String], boxes: &public::Boxes) -> Result<(), String> {
    let Some((_, mine)) = boxes.first() else { return Ok(()) };
    let (signed, list) = match public::suspended(admins, &boxes[1..]) {
        (Some(l), _) => l,
        (None, silent) if silent.is_empty() => return Ok(()),
        (None, silent) => return Err(silent.join("; ")),
    };
    if public::suspended_at(mine.as_ref(), admins).ok().flatten().is_some_and(|m| m.1.version >= list.version) { return Ok(()); }
    let bytes = serde_json::to_vec(&signed).map_err(|e| e.to_string())?;
    mine.put(public::SUSPENDED, &bytes).map_err(|e| e.to_string())
}

/// How often a box asks one of the others, in turn, what is suspended. An
/// admin's order reaches at once every box that can be told, and those pass it
/// on; so a box that was away finds it at the first it asks.
pub const ASK_SUSPENDED: std::time::Duration = std::time::Duration::from_secs(30);

/// Does so for good, and passes on a list this box did not have before within a
/// tenth of `every`. `boxes`: this one first, then the others as they are now.
pub fn keep_suspended(admins: &[String], every: std::time::Duration, boxes: impl Fn() -> Vec<(String, std::sync::Arc<dyn PieceStore>)>) -> ! {
    let tick = every / 10;
    // when it last asked one that answered, how long it waits after none did
    let (mut turn, mut asked, mut wait, mut passed) = (0, None::<std::time::Instant>, tick, 0);
    loop {
        std::thread::sleep(tick);
        let mut all = boxes();
        let others = all.split_off(all.len().min(1));
        let Some((_, mine)) = all.first() else { continue };
        if asked.is_none_or(|a| a.elapsed() >= wait) && !others.is_empty() {
            let mut failed = Vec::new();
            for i in 0..others.len() {
                match take_suspended(admins, &vec![all[0].clone(), others[(turn + i) % others.len()].clone()]) {
                    Ok(()) => { failed.clear(); break; }
                    Err(e) => failed.push(e),
                }
            }
            turn += 1;
            wait = if failed.is_empty() { every } else { (wait * 2).min(every) };
            asked = Some(std::time::Instant::now());
            if !failed.is_empty() { eprintln!("what is suspended: {}", failed.join("; ")); }
        }
        if let Ok(Some((signed, list))) = public::suspended_at(mine.as_ref(), admins) {
            if list.version > passed {
                passed = list.version;
                // one that is away asks when it is back, one that has it or a
                // newer one says so
                let _ = public::put_suspended(&signed, &others);
            }
        }
    }
}

pub struct PublicGate {
    admins: Vec<String>,
    // every piece hash the records here name; rebuilt from them when needed
    named: Mutex<Option<Named>>,
}

// a record replaced by a newer one, kept a week so a reader of the old one is not cut off
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Retired {
    at: u64,
    signed: Signed,
}

// the pieces this box takes, with their lengths; the staging-named ones only
// until the stager list that let them in expires, then built again
struct Named {
    pieces: HashMap<[u8;32], u64>,
    until: u64,
}

fn lengths(r: &public::Record, into: &mut HashMap<[u8;32], u64>, replace: bool) -> io::Result<()> {
    for (i, c) in r.chunks.iter().enumerate() {
        let Some(len) = public::piece_len(r, i) else { continue };
        for p in &c.pieces {
            let key=crate::wire::unhex32(p).ok_or_else(||io::Error::other("invalid public piece hash"))?;
            if into.len()>=MAX_REFERENCES && !into.contains_key(&key){return Err(io::Error::other("public reference cache exceeds resource budget"));}
            if replace { into.insert(key, len); } else { into.entry(key).or_insert(len); }
        }
    }
    Ok(())
}

impl PublicGate {
    pub fn new(admins: Vec<String>) -> PublicGate { PublicGate { admins, named: Mutex::new(None) } }

    fn held(&self, store: &DirStore, name: &str) -> Option<(Signed, public::Record)> {
        let s = serde_json::from_slice::<Signed>(&store.get(name).ok()?).ok()?;
        let r = s.open(&self.admins).ok()?;
        Some((s, r))
    }

    fn retired(&self, store: &DirStore) -> io::Result<Vec<(String, Retired)>> {
        let mut out=Vec::new();let mut left=MAX_METADATA;
        names(store,"public/retired/",|name|{
            let record=serde_json::from_slice::<Retired>(&metadata(store,name,&mut left)?).map_err(io::Error::other)?;
            record.signed.open(&self.admins).map_err(io::Error::other)?;
            out.push((name.to_owned(),record));Ok(())
        })?;
        Ok(out)
    }

    // Decode one record at a time; never collect every Signed payload first.
    fn named_signed(&self, store: &DirStore) -> io::Result<HashMap<[u8;32], u64>> { self.named_signed_at(store,None) }
    fn named_signed_at(&self, store: &DirStore, at:Option<u64>) -> io::Result<HashMap<[u8;32], u64>> {
        let mut all=HashMap::new();let mut left=MAX_METADATA;
        for dir in ["public/records/","public/staged/","public/retired/"] {
            names(store,dir,|name|{
                let bytes=metadata(store,name,&mut left)?;
                let (signed,expired)=if dir=="public/retired/" {
                    let retired=serde_json::from_slice::<Retired>(&bytes).map_err(io::Error::other)?;
                    (retired.signed,at.is_some_and(|now|now.saturating_sub(retired.at)>=public::KEEP_OLD))
                } else {(serde_json::from_slice::<Signed>(&bytes).map_err(io::Error::other)?,false)};
                let record=signed.open(&self.admins).map_err(io::Error::other)?;
                if expired {Ok(())} else {lengths(&record,&mut all,true)}
            })?;
        }
        Ok(all)
    }

    fn named(&self, store: &DirStore) -> io::Result<Named> { self.named_at(store,None) }
    fn named_at(&self, store: &DirStore, at:Option<u64>) -> io::Result<Named> {
        let mut pieces=self.named_signed_at(store,at)?;
        let stagings=self.stagings(store)?;
        let until=match(stagings.is_empty(),self.stagers(store)){(false,Some(l))=>l.expires,_=>u64::MAX};
        for (_,st) in stagings {
            if at.is_some_and(|now|now.saturating_sub(st.at)>=public::STAGING_KEPT
                ||self.held(store,&public::record_name(&st.staged.record.name)).is_some_and(|(_,r)|r.version>=st.staged.record.version)){continue;}
            lengths(&st.staged.record,&mut pieces,false)?;
        }
        Ok(Named{pieces,until})
    }

    /// Unreadable inventories never mean an empty keep-set. Validate all
    /// metadata before destructive work; a resource refusal leaves it pending.
    pub fn sweep(&self, store: &DirStore, at: u64) -> usize {
        match self.sweep_checked(store,at) {Ok(n)=>n,Err(e)=>{eprintln!("public sweep pending: {e}");0}}
    }
    pub(crate) fn sweep_checked(&self,store:&DirStore,at:u64)->io::Result<usize> {
        let mut named=self.named.lock().unwrap_or_else(|e|e.into_inner());
        let keep=self.named_at(store,Some(at))?;
        let retired=self.retired(store)?;
        let stagings=self.stagings(store)?;
        for (name,r) in retired {if at.saturating_sub(r.at)>=public::KEEP_OLD{store.delete(&name)?;}}
        let mut live=std::collections::HashSet::new();
        for (name,st) in stagings {
            let newer=self.held(store,&public::record_name(&st.staged.record.name)).is_some_and(|(_,r)|r.version>=st.staged.record.version);
            if at.saturating_sub(st.at)>=public::STAGING_KEPT || newer {store.delete(&name)?;}
            else {live.insert(name);}
        }
        names(store,"public/staging/",|name|{if !live.contains(name){store.delete(name)?;}Ok(())})?;
        let mut gone=0;
        names(store,"public/pieces/",|name|{
            let hash=name.rsplit('/').next().and_then(crate::wire::unhex32);
            if hash.is_none_or(|h|!keep.pieces.contains_key(&h)){store.delete(name)?;gone+=1;}
            Ok(())
        })?;
        *named=Some(keep);Ok(gone)
    }

    // a signed record put at public/records/<name> or public/staged/<name>:
    // only ever newer than what is held there and than the published one
    fn put_record(&self, req: &Request, store: &DirStore, name: &str, staged: bool) -> Answer {
        let Ok(signed) = serde_json::from_slice::<Signed>(&req.body) else { return Answer::status(Status::Bad, "not a signed public record") };
        let r = match signed.open(&self.admins) {
            Ok(r) if r.name == name => r,
            Ok(_) => return Answer::status(Status::Bad, "a record stored under another name"),
            Err(e) => return Answer::status(Status::Refused, &e),
        };
        // only the parsed fields are kept, so nothing unsigned rides along
        let Ok(bytes) = serde_json::to_vec(&signed) else { return Answer::status(Status::Failed, "a record that does not write") };
        // the lock spans the checks and the writes, so two puts cannot both pass
        let mut named = self.named.lock().unwrap_or_else(|e| e.into_inner());
        let held = self.held(store, &req.name);
        if let Some((s, _)) = &held {
            if *s == signed { return Answer::ok(Vec::new()); }
        }
        let published = if staged { self.held(store, &public::record_name(name)) } else { held.clone() };
        let newest = [&held, &published].into_iter().flatten().map(|(_, h)| h.version).max();
        if newest.is_some_and(|v| r.version <= v) {
            return Answer::status(Status::Refused, "a public record is replaced only by a newer version");
        }
        if !staged {
            if let Some((old, h)) = &held {
                let keep = Retired { at: crate::wire::now(), signed: old.clone() };
                let kept = serde_json::to_vec(&keep).map_err(std::io::Error::other).and_then(|b| store.put(&format!("public/retired/{name}.{}", h.version), &b));
                if let Err(e) = kept { return Answer::status(Status::Failed, &e.to_string()); }
            }
        }
        if let Err(e) = store.put(&req.name, &bytes) { return Answer::status(Status::Failed, &e.to_string()); }
        // a staged record the published one has caught up with is done
        if !staged && self.held(store, &public::staged_name(name)).is_some_and(|(_, s)| s.version <= r.version) {
            let _ = store.delete(&public::staged_name(name));
        }
        *named = None;
        Answer::ok(Vec::new())
    }

    // the highest stager list version this box ever took: kept beside the
    // list, never deleted, so a box that lost its list is not given an older one
    fn high_water(store: &DirStore) -> u64 {
        store.get(STAGERS_HIGH).ok().and_then(|b| String::from_utf8(b).ok()).and_then(|s| s.trim().parse().ok()).unwrap_or(0)
    }

    fn stagers(&self, store: &DirStore) -> Option<public::Stagers> {
        let s = serde_json::from_slice::<Signed>(&store.get(public::STAGERS).ok()?).ok()?;
        public::open_stagers(&s, &self.admins, crate::wire::now()).ok().filter(|l| l.version >= Self::high_water(store))
    }

    // who may stage: a list an admin signed, only ever replaced by a newer one
    fn put_stagers(&self, req: &Request, store: &DirStore) -> Answer {
        let Ok(signed) = serde_json::from_slice::<Signed>(&req.body) else { return Answer::status(Status::Bad, "not a signed list") };
        let list = match public::open_stagers(&signed, &self.admins, crate::wire::now()) { Ok(l) => l, Err(e) => return Answer::status(Status::Refused, &e) };
        let mut named = self.named.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(held) = self.stagers(store) {
            if held == list { return Answer::ok(Vec::new()); }
        }
        let high = Self::high_water(store);
        if list.version <= high && !(list.version == high && self.stagers(store).is_none()) {
            return Answer::status(Status::Refused, "a stager list is replaced only by a newer one");
        }
        let a = match store.put(STAGERS_HIGH, list.version.to_string().as_bytes())
            .and_then(|()| serde_json::to_vec(&signed).map_err(std::io::Error::other)).and_then(|b| store.put(public::STAGERS, &b)) {
            Ok(()) => Answer::ok(Vec::new()),
            Err(e) => Answer::status(Status::Failed, &e.to_string()),
        };
        *named = None;
        a
    }

    // what admins suspended: only ever replaced by a newer list, also on a box
    // that lost the one it had
    fn put_suspended(&self, req: &Request, store: &DirStore) -> Answer {
        if req.body.len() > public::MOST_SUSPENDED { return Answer::status(Status::Bad, "a list larger than any box keeps"); }
        let Ok(signed) = serde_json::from_slice::<Signed>(&req.body) else { return Answer::status(Status::Bad, "not a signed list") };
        let list = match public::open_suspended(&signed, &self.admins) { Ok(l) => l, Err(e) => return Answer::status(Status::Refused, &e) };
        let _one = self.named.lock().unwrap_or_else(|e| e.into_inner());
        // one on the disk that does not open is replaced
        let held = public::suspended_at(store, &self.admins).ok().flatten().map(|h| h.1);
        if held.as_ref() == Some(&list) { return Answer::ok(Vec::new()); }
        let high = match store.get(SUSPENDED_HIGH) {
            Ok(b) => match std::str::from_utf8(&b).ok().and_then(|s| s.trim().parse::<u64>().ok()) {
                Some(n) => n,
                None => return Answer::status(Status::Failed, "this box cannot read which list it last took"),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
            Err(e) => return Answer::status(Status::Failed, &e.to_string()),
        };
        if list.version < high || (list.version == high && held.is_some()) {
            return Answer::status(Status::Refused, "the list of what is suspended is replaced only by a newer one");
        }
        let put = serde_json::to_vec(&signed).map_err(io::Error::other)
            .and_then(|b| { store.put(SUSPENDED_HIGH, list.version.to_string().as_bytes())?; store.put(public::SUSPENDED, &b) });
        match put { Ok(()) => Answer::ok(Vec::new()), Err(e) => Answer::status(Status::Failed, &e.to_string()) }
    }

    // the record a stager an admin named (its account's devices, the boxes it
    // owns) signs and leaves beside the pieces it stages: only for the
    // planet at a plausible version, bounded by stager and by box, its first
    // date kept, and gone with its pieces after STAGING_KEPT unless an admin
    // signs it (the admin's device reads every chunk back before it does)
    fn put_staging(&self, req: &Request, role: Role, store: &DirStore, name: &str, by: &str) -> Answer {
        if !matches!(role, Role::Owner | Role::Peer) {
            return Answer::status(Status::Refused, "only the fleet's devices and boxes stage public files");
        }
        if by != crate::wire::hex(&req.from) {
            return Answer::status(Status::Refused, "a staging record is put under its sender's own key");
        }
        if req.body.len() > public::MOST_STAGING_RECORD {
            return Answer::status(Status::Bad, "a staging record larger than any record");
        }
        let Ok(staged) = serde_json::from_slice::<public::Staged>(&req.body) else { return Answer::status(Status::Bad, "not a staging record") };
        let mut named = self.named.lock().unwrap_or_else(|e| e.into_inner());
        let Some(stagers) = self.stagers(store) else { return Answer::status(Status::Refused, "no admin has named who may stage") };
        let record = match staged.open(&stagers) {
            Ok(r) if r.name == name && staged.by == by => r.clone(),
            Ok(_) => return Answer::status(Status::Bad, "a staging record under another name or stager"),
            Err(e) => return Answer::status(Status::Refused, &e),
        };
        if record.size > public::MOST_STAGED {
            return Answer::status(Status::Refused, "more than one stager may stage on a box");
        }
        // a hash a signed record already names keeps the length that record gives it
        let fixed = match self.named_signed(store) {Ok(v)=>v,Err(e)=>return Answer::status(Status::Failed,&e.to_string())};
        for (i, c) in record.chunks.iter().enumerate() {
            let len = public::piece_len(&record, i);
            if c.pieces.iter().any(|p| crate::wire::unhex32(p).and_then(|key|fixed.get(&key)).is_some_and(|l| Some(*l) != len)) {
                return Answer::status(Status::Bad, "a staging record gives a known piece another length");
            }
        }
        let signed = self.held(store, &public::record_name(name)).map(|(_, r)| r.version);
        if !public::plausible(name, record.version, signed, crate::wire::now()) {
            return Answer::status(Status::Refused, "only the planet is staged, at a dated version newer than the signed one");
        }
        let held = match self.stagings(store) {Ok(v)=>v,Err(e)=>return Answer::status(Status::Failed,&e.to_string())};
        let others: u64 = held.iter().filter(|(n, _)| *n != req.name).map(|(_, st)| st.staged.record.size).sum();
        if others + record.size > public::MOST_STAGED_A_BOX {
            return Answer::status(Status::Refused, "this box holds as much staged as it takes");
        }
        // a stager staging again keeps the date it first did: its time is not drawn out
        let at = held.iter().find(|(n, _)| *n == req.name).map_or(crate::wire::now(), |(_, st)| st.at);
        let kept = public::Staging { at, staged };
        let a = match serde_json::to_vec(&kept) {
            Ok(b) => match store.put(&req.name, &b) { Ok(()) => Answer::ok(Vec::new()), Err(e) => Answer::status(Status::Failed, &e.to_string()) },
            Err(e) => Answer::status(Status::Failed, &e.to_string()),
        };
        *named = None;
        a
    }

    fn stagings(&self, store: &DirStore) -> io::Result<Vec<(String, public::Staging)>> {
        let mut paths=Vec::new();
        names(store,"public/staging/",|name|{if paths.len()>=MAX_REFERENCES{return Err(io::Error::other("public staging inventory exceeds budget"));}paths.push(name.to_owned());Ok(())})?;
        if paths.is_empty(){return Ok(vec![]);}
        // Verify an expired list at its last valid second, distinguishing an
        // authenticated expiry from missing/corrupt authorization metadata.
        let signed:Signed=serde_json::from_slice(&crate::resource::get(store,public::STAGERS)?).map_err(io::Error::other)?;
        let parsed:public::Stagers=serde_json::from_str(&signed.record).map_err(io::Error::other)?;
        let stagers=public::open_stagers(&signed,&self.admins,parsed.expires.saturating_sub(1)).map_err(io::Error::other)?;
        if stagers.version<Self::high_water(store){return Err(io::Error::other("public stager list rolled back"));}
        if stagers.expires<=crate::wire::now(){return Ok(vec![]);}
        let mut left=MAX_METADATA;let mut out=Vec::new();
        for name in paths {
            let st:public::Staging=serde_json::from_slice(&metadata(store,&name,&mut left)?).map_err(io::Error::other)?;
            if !stagers.keys.contains(&st.staged.by){continue;}
            st.staged.open(&stagers).map_err(io::Error::other)?;
            out.push((name,st));
        }
        Ok(out)
    }

    pub fn answer(&self, req: &Request, role: Role, store: &DirStore) -> Answer {
        if role == Role::Stranger {
            return Answer::status(Status::Refused, "public files are for this fleet's members and boxes");
        }
        let io = |r: std::io::Result<Vec<u8>>| match r {
            Ok(b) => Answer::ok(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Answer::status(Status::NotFound, "no such public file"),
            Err(e) => Answer::status(Status::Failed, &e.to_string()),
        };
        let record = req.name.strip_prefix("public/records/").filter(|n| public::name_ok(n));
        let staged = req.name.strip_prefix("public/staged/").filter(|n| public::name_ok(n));
        let staging = req.name.strip_prefix("public/staging/").and_then(|r| r.split_once('/'))
            .filter(|(n, by)| public::name_ok(n) && by.len() == 64 && by.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
        let piece = req.name.strip_prefix("public/pieces/").filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
        let listing = matches!(req.op, Op::List | Op::ListPage) && (matches!(req.name.as_str(), "public/records/" | "public/staged/" | "public/pieces/" | "public/staging/")
            || req.name.strip_prefix("public/staging/").and_then(|n| n.strip_suffix('/')).is_some_and(public::name_ok));
        if record.is_none() && staged.is_none() && piece.is_none() && staging.is_none() && !listing && req.name != public::STAGERS && req.name != public::SUSPENDED {
            return Answer::status(Status::Bad, "not a public file's name");
        }
        match req.op {
            Op::Get => io(crate::resource::get(store, &req.name)),
            Op::Range => io(store.get_range(&req.name, req.a, req.b.min(crate::wire::MOST_FRAME as u64 / 2))),
            Op::Exists => io(store.exists(&req.name).map(|b| vec![b as u8])),
            Op::List => io(store.list_page(&req.name, "", 1024).and_then(|page| {
                if page.len() == 1024 { Err(std::io::Error::other("inventory requires ListPage")) }
                else { Ok(crate::wire::names_body(&page)) }
            })),
            Op::ListPage => {
                let Ok(after) = std::str::from_utf8(&req.body) else { return Answer::status(Status::Bad, "invalid inventory cursor"); };
                if req.a == 0 || req.a > 1024 || after.len() > crate::wire::MOST_NAME
                    || (!after.is_empty() && (!after.starts_with(&req.name) || !crate::server::name_ok(after))) {
                    return Answer::status(Status::Bad, "invalid inventory cursor or page size");
                }
                io(store.list_page(&req.name, after, req.a as usize).map(|page| crate::wire::names_body(&page)))
            },
            Op::Put if req.name == public::STAGERS => self.put_stagers(req, store),
            Op::Put if req.name == public::SUSPENDED => self.put_suspended(req, store),
            Op::Put if staging.is_some() => {
                let (name, by) = staging.unwrap_or_default();
                self.put_staging(req, role, store, name, by)
            }
            Op::Put if record.is_some() || staged.is_some() => self.put_record(req, store, record.or(staged).unwrap_or_default(), staged.is_some()),
            Op::Put => {
                let hash = piece.unwrap_or_default();
                let Some(hash_key)=crate::wire::unhex32(hash) else{return Answer::status(Status::Bad,"invalid public piece hash");};
                if hex::encode(blake3::hash(&req.body).as_bytes()) != hash {
                    return Answer::status(Status::Bad, "a public piece is named by its own hash");
                }
                let mut named = self.named.lock().unwrap_or_else(|e| e.into_inner());
                // built again when it does not name the piece, or the stager list behind it has expired
                if named.as_ref().is_none_or(|n| crate::wire::now() >= n.until || !n.pieces.contains_key(&hash_key)) {
                    *named = match self.named(store){Ok(v)=>Some(v),Err(e)=>return Answer::status(Status::Failed,&e.to_string())};
                }
                match named.as_ref().and_then(|n| n.pieces.get(&hash_key)) {
                    None => return Answer::status(Status::Refused, "no signed public record or waiting staging record names this piece: nothing unencrypted is kept otherwise"),
                    // exactly the length its record gives a piece of that chunk
                    Some(len) if *len != req.body.len() as u64 => return Answer::status(Status::Bad, "a public piece of another length than its record gives"),
                    Some(_) => {}
                }
                // still under the lock, so a sweep cannot drop it between the check and the write
                io(store.put(&req.name, &req.body).map(|_| Vec::new()))
            }
            _ => Answer::status(Status::Refused, "public files are not deleted by a request"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage::public::{split, Chunk, Record, CHUNK};
    use ssh_key::{private::Ed25519Keypair, HashAlg, LineEnding, PrivateKey};

    fn admin(seed: u8) -> PrivateKey { PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32])) }
    fn req(op: Op, name: &str, body: Vec<u8>) -> Request {
        Request { op, disk: 0, name: name.into(), a: 0, b: 0, to: [0; 32], from: [1; 32], time: 0, nonce: [0; 16], body }
    }
    fn signed(by: &PrivateKey, r: &Record) -> Vec<u8> {
        let record = serde_json::to_string(r).unwrap();
        let signature = by.sign(public::NAMESPACE, HashAlg::Sha512, record.as_bytes()).unwrap().to_pem(LineEnding::LF).unwrap();
        serde_json::to_vec(&Signed { record, signature }).unwrap()
    }

    #[test]
    fn unreadable_public_inventory_cannot_become_an_empty_keep_set() {
        let dir=tempfile::tempdir().unwrap();
        let store=DirStore::create_local(dir.path()).unwrap();
        let piece=format!("public/pieces/{}", "11".repeat(32));
        store.put(&piece,b"must survive an unreadable inventory").unwrap();
        store.put("public/records/map.pmtiles",b"corrupt metadata").unwrap();
        let gate=PublicGate::new(vec![admin(7).public_key().to_openssh().unwrap()]);
        assert!(gate.sweep_checked(&store,crate::wire::now()).is_err());
        assert!(store.exists(&piece).unwrap());
        let mut left=3;
        assert!(metadata(&store,"public/records/map.pmtiles",&mut left).is_err());
        assert_eq!(left,3);
    }

    #[test]
    fn what_is_suspended_is_an_admins_word_and_never_goes_back_to_an_older_one() {
        let dir = tempfile::tempdir().unwrap();
        let store = std::sync::Arc::new(DirStore::create(dir.path()).unwrap());
        let key = admin(7);
        let admins = vec![key.public_key().to_openssh().unwrap()];
        let gate = std::sync::Arc::new(PublicGate::new(admins.clone()));
        let list = |by: &PrivateKey, version: u64, site: &str| {
            let mut l = public::Suspended { version, ..Default::default() };
            l.set(site, true);
            let record = serde_json::to_string(&l).unwrap();
            let signature = by.sign(public::SUSPENDED_NAMESPACE, HashAlg::Sha512, record.as_bytes()).unwrap().to_pem(LineEnding::LF).unwrap();
            Signed { record, signature }
        };
        let put = |s: &Signed| gate.answer(&req(Op::Put, public::SUSPENDED, serde_json::to_vec(s).unwrap()), Role::Owner, &store).status;
        assert_eq!(put(&list(&admin(8), 1, "a--ann")), Status::Refused, "not an admin");
        assert_eq!(put(&list(&key, 2, "a--ann")), Status::Ok);
        assert_eq!(put(&list(&key, 2, "a--ann")), Status::Ok, "the same again");
        assert_eq!(put(&list(&key, 1, "b--ann")), Status::Refused);
        assert_eq!(put(&list(&key, 2, "b--ann")), Status::Refused);
        // lost, only that one or a newer one is taken
        store.delete(public::SUSPENDED).unwrap();
        assert_eq!(put(&list(&key, 1, "b--ann")), Status::Refused);
        assert_eq!(put(&list(&key, 2, "a--ann")), Status::Ok);
        assert_eq!(gate.answer(&req(Op::Delete, public::SUSPENDED, vec![]), Role::Owner, &store).status, Status::Refused);
        assert_eq!(gate.answer(&req(Op::Put, SUSPENDED_HIGH, b"0".to_vec()), Role::Owner, &store).status, Status::Bad);

        // a box that was away takes it from one that was not
        let there: std::sync::Arc<dyn PieceStore> = std::sync::Arc::new(commonty_storage::boxes::MemStore::new(1 << 20));
        there.put(public::SUSPENDED, &serde_json::to_vec(&list(&key, 3, "c--ann")).unwrap()).unwrap();
        let mine: std::sync::Arc<dyn PieceStore> = std::sync::Arc::new(Gated { gate: gate.clone(), store: store.clone() });
        let boxes = vec![("a".repeat(64), mine.clone()), ("b".repeat(64), there)];
        take_suspended(&admins, &boxes).unwrap();
        assert!(public::suspended_at(mine.as_ref(), &admins).unwrap().unwrap().1.sites.contains("c--ann"));
        store.put(public::SUSPENDED, b"{").unwrap();
        assert!(public::suspended_at(mine.as_ref(), &admins).is_err(), "unreadable is not empty");
        assert_eq!(put(&list(&key, 3, "c--ann")), Status::Ok, "and is put right");
    }

    #[test]
    fn only_what_a_signed_record_names_is_kept_unencrypted() {
        let dir = tempfile::tempdir().unwrap();
        let store = DirStore::create(dir.path()).unwrap();
        let key = admin(7);
        let gate = PublicGate::new(vec![key.public_key().to_openssh().unwrap()]);
        let data = vec![5u8; 100_000];
        let pieces = split(&data).unwrap();
        let rec = Record { name: "map.pmtiles".into(), version: 1, size: data.len() as u64, blake3: hex::encode(blake3::hash(&data).as_bytes()), chunk: CHUNK,
            chunks: vec![Chunk { hash: hex::encode(blake3::hash(&data).as_bytes()), pieces: pieces.iter().map(|p| p.0.clone()).collect(), at: vec!["a".repeat(64); 3] }] };
        let put = |name: &str, body: Vec<u8>, role| gate.answer(&req(Op::Put, name, body), role, &store).status;
        // a piece before any record names it: refused, a member's own bytes never kept here
        assert_eq!(put(&format!("public/pieces/{}", pieces[0].0), pieces[0].1.clone(), Role::Owner), Status::Refused);
        // a record another key signed, or under another name: refused
        assert_eq!(put("public/records/map.pmtiles", signed(&admin(8), &rec), Role::Owner), Status::Refused);
        assert_eq!(put("public/records/other.pmtiles", signed(&key, &rec), Role::Owner), Status::Bad);
        assert_eq!(put("public/records/map.pmtiles", signed(&key, &rec), Role::Owner), Status::Ok);
        // now its pieces, each under its own hash only
        assert_eq!(put(&format!("public/pieces/{}", pieces[0].0), pieces[1].1.clone(), Role::Owner), Status::Bad);
        for (h, b) in &pieces { assert_eq!(put(&format!("public/pieces/{h}"), b.clone(), Role::Peer), Status::Ok); }
        let unnamed = vec![9u8; 64];
        assert_eq!(put(&format!("public/pieces/{}", hex::encode(blake3::hash(&unnamed).as_bytes())), unnamed, Role::Owner), Status::Refused);
        // members and boxes read; a stranger does nothing; nothing is deleted by a request
        let get = gate.answer(&req(Op::Get, &format!("public/pieces/{}", pieces[2].0), vec![]), Role::Owner, &store);
        assert_eq!((get.status, get.body), (Status::Ok, pieces[2].1.clone()));
        assert_eq!(gate.answer(&req(Op::Get, "public/records/map.pmtiles", vec![]), Role::Stranger, &store).status, Status::Refused);
        assert_eq!(gate.answer(&req(Op::Delete, "public/records/map.pmtiles", vec![]), Role::Owner, &store).status, Status::Refused);
        assert_eq!(gate.answer(&req(Op::Get, "public/../o/x", vec![]), Role::Owner, &store).status, Status::Bad);
    }

    #[test]
    fn a_new_version_goes_up_staged_and_the_old_one_is_swept_a_week_later() {
        let dir = tempfile::tempdir().unwrap();
        let store = DirStore::create(dir.path()).unwrap();
        let key = admin(7);
        let gate = PublicGate::new(vec![key.public_key().to_openssh().unwrap()]);
        let make = |fill: u8, version| {
            let data = vec![fill; 5000];
            let pieces = split(&data).unwrap();
            let rec = Record { name: "map.pmtiles".into(), version, size: data.len() as u64, blake3: hex::encode(blake3::hash(&data).as_bytes()), chunk: CHUNK,
                chunks: vec![Chunk { hash: hex::encode(blake3::hash(&data).as_bytes()), pieces: pieces.iter().map(|p| p.0.clone()).collect(), at: vec!["a".repeat(64); 3] }] };
            (rec, pieces)
        };
        let put = |name: &str, body: Vec<u8>| gate.answer(&req(Op::Put, name, body), Role::Owner, &store).status;
        let (old, old_pieces) = make(1, 1);
        let (new, new_pieces) = make(2, 2);
        assert_eq!(put("public/records/map.pmtiles", signed(&key, &old)), Status::Ok);
        for (h, b) in &old_pieces { assert_eq!(put(&format!("public/pieces/{h}"), b.clone()), Status::Ok); }
        // the new version's pieces wait for its staged record; a staged record no newer than the published one is refused
        assert_eq!(put(&format!("public/pieces/{}", new_pieces[0].0), new_pieces[0].1.clone()), Status::Refused);
        assert_eq!(put("public/staged/map.pmtiles", signed(&key, &old)), Status::Refused);
        assert_eq!(put("public/staged/map.pmtiles", signed(&key, &new)), Status::Ok);
        for (h, b) in &new_pieces { assert_eq!(put(&format!("public/pieces/{h}"), b.clone()), Status::Ok); }
        // a sweep while staged keeps both
        assert_eq!(gate.sweep(&store, crate::wire::now()), 0);
        assert_eq!(put("public/records/map.pmtiles", signed(&key, &new)), Status::Ok);
        assert!(!store.exists("public/staged/map.pmtiles").unwrap());
        // the old pieces stay a week, then go; the new ones stay
        assert_eq!(gate.sweep(&store, crate::wire::now() + public::KEEP_OLD - 60), 0);
        assert_eq!(gate.sweep(&store, crate::wire::now() + public::KEEP_OLD + 60), 3);
        for (h, _) in &old_pieces { assert!(!store.exists(&format!("public/pieces/{h}")).unwrap()); }
        for (h, _) in &new_pieces { assert!(store.exists(&format!("public/pieces/{h}")).unwrap()); }
    }

    #[test]
    fn only_a_stager_an_admin_named_stages_bounded_exact_and_gone_unsigned_after_its_time() {
        use commonty_storage::keys::{FileDeviceKey, KeySigner};
        use commonty_storage::public::{Staged, Stagers};
        let dir = tempfile::tempdir().unwrap();
        let store = DirStore::create(dir.path()).unwrap();
        let key = admin(7);
        let gate = PublicGate::new(vec![key.public_key().to_openssh().unwrap()]);
        let data = vec![3u8; 9000];
        let pieces = split(&data).unwrap();
        let rec = |name: &str, version| Record { name: name.into(), version, size: data.len() as u64, blake3: hex::encode(blake3::hash(&data).as_bytes()), chunk: CHUNK,
            chunks: vec![Chunk { hash: hex::encode(blake3::hash(&data).as_bytes()), pieces: pieces.iter().map(|p| p.0.clone()).collect(), at: vec!["a".repeat(64); 3] }] };
        let (mine, stranger) = (FileDeviceKey::from_secret([1; 32]), FileDeviceKey::from_secret([2; 32]));
        let today = 20261209;
        let stage = |d: &FileDeviceKey, st: &Staged, role| {
            let mut q = req(Op::Put, &format!("public/staging/{}/{}", st.record.name, crate::wire::hex(&d.public())), serde_json::to_vec(st).unwrap());
            q.from = d.public();
            gate.answer(&q, role, &store).status
        };
        let list = |version, keys: &[[u8; 32]]| {
            let text = serde_json::to_string(&Stagers { version, expires: crate::wire::now() + public::STAGERS_LIFE, keys: keys.iter().map(hex::encode).collect() }).unwrap();
            let signature = key.sign(public::STAGERS_NAMESPACE, HashAlg::Sha512, text.as_bytes()).unwrap().to_pem(LineEnding::LF).unwrap();
            serde_json::to_vec(&Signed { record: text, signature }).unwrap()
        };
        let ok = Staged::new(rec("planet.pmtiles", today), &mine).unwrap();
        // before an admin names anyone, no one stages
        assert_eq!(stage(&mine, &ok, Role::Owner), Status::Refused);
        // the list: only an admin's, signed under its own namespace, and never rolled back
        let wrong = { let text = serde_json::to_string(&Stagers { version: 9, expires: crate::wire::now() + 60, keys: vec![] }).unwrap();
            let signature = key.sign(public::NAMESPACE, HashAlg::Sha512, text.as_bytes()).unwrap().to_pem(LineEnding::LF).unwrap();
            serde_json::to_vec(&Signed { record: text, signature }).unwrap() };
        assert_eq!(put(&gate, &store, public::STAGERS, wrong), Status::Refused);
        assert_eq!(put(&gate, &store, public::STAGERS, list(2, &[mine.public()])), Status::Ok);
        assert_eq!(put(&gate, &store, public::STAGERS, list(1, &[mine.public(), stranger.public()])), Status::Refused);
        // a staging signed by a key the admin did not name is refused, even sent as itself
        assert_eq!(stage(&stranger, &Staged::new(rec("planet.pmtiles", today), &stranger).unwrap(), Role::Owner), Status::Refused);
        // one claiming a named key but signed by another, or altered after signing
        let mut claimed = Staged::new(rec("planet.pmtiles", today), &stranger).unwrap();
        claimed.by = crate::wire::hex(&mine.public());
        assert_eq!(stage(&mine, &claimed, Role::Owner), Status::Refused);
        let mut altered = ok.clone();
        altered.record.version = today - 1;
        assert_eq!(stage(&mine, &altered, Role::Owner), Status::Refused);
        // a stranger or the Worker does not stage; only the planet, at a real date not ahead
        assert_eq!(stage(&mine, &ok, Role::Stranger), Status::Refused);
        assert_eq!(stage(&mine, &ok, Role::Checker), Status::Refused);
        for (n, v) in [("glyphs.pack", today), ("planet.pmtiles", 20991231), ("planet.pmtiles", 20261341)] {
            assert_eq!(stage(&mine, &Staged::new(rec(n, v), &mine).unwrap(), Role::Owner), Status::Refused, "{n} {v}");
        }
        let mut big = rec("planet.pmtiles", today);
        big.size = public::MOST_STAGED + 1;
        big.chunks = vec![big.chunks[0].clone(); big.size.div_ceil(CHUNK) as usize];
        assert_ne!(stage(&mine, &Staged::new(big, &mine).unwrap(), Role::Owner), Status::Ok);
        // no piece before the staging names it; then only each exactly as long as its record gives
        assert_eq!(put(&gate, &store, &format!("public/pieces/{}", pieces[0].0), pieces[0].1.clone()), Status::Refused);
        assert_eq!(stage(&mine, &ok, Role::Peer), Status::Ok);
        let at = format!("public/staging/planet.pmtiles/{}", crate::wire::hex(&mine.public()));
        let first: public::Staging = serde_json::from_slice(&store.get(&at).unwrap()).unwrap();
        let mut long = pieces[0].1.clone();
        long.extend([0u8; 64]);
        let long_name = hex::encode(blake3::hash(&long).as_bytes());
        assert_eq!(put(&gate, &store, &format!("public/pieces/{long_name}"), long), Status::Refused, "no record names it");
        for (h, b) in &pieces { assert_eq!(put(&gate, &store, &format!("public/pieces/{h}"), b.clone()), Status::Ok); }
        // staging again keeps the first date
        std::thread::sleep(std::time::Duration::from_millis(1100));
        assert_eq!(stage(&mine, &ok, Role::Owner), Status::Ok);
        let again: public::Staging = serde_json::from_slice(&store.get(&at).unwrap()).unwrap();
        assert_eq!(again.at, first.at);
        // unsigned, they go with their record after STAGING_KEPT
        assert_eq!(gate.sweep(&store, first.at + public::STAGING_KEPT - 60), 0);
        assert_eq!(gate.sweep(&store, first.at + public::STAGING_KEPT + 60), 3);
        assert!(!store.exists(&at).unwrap());
        // signed in time, they stay, and the staging record goes
        assert_eq!(stage(&mine, &ok, Role::Owner), Status::Ok);
        for (h, b) in &pieces { assert_eq!(put(&gate, &store, &format!("public/pieces/{h}"), b.clone()), Status::Ok); }
        assert_eq!(put(&gate, &store, "public/records/planet.pmtiles", signed(&key, &rec("planet.pmtiles", today))), Status::Ok);
        assert_eq!(gate.sweep(&store, crate::wire::now() + public::STAGING_KEPT + 60), 0);
        assert!(!store.exists(&at).unwrap());
        assert_eq!(stage(&mine, &ok, Role::Owner), Status::Refused, "no newer than what is signed");
        // a stager the admin drops: its staging goes at the next sweep
        assert_eq!(stage(&mine, &Staged::new(rec("planet.pmtiles", today + 1), &mine).unwrap(), Role::Owner), Status::Ok);
        assert_eq!(put(&gate, &store, public::STAGERS, list(3, &[])), Status::Ok);
        gate.sweep(&store, crate::wire::now());
        assert!(!store.exists(&at).unwrap());
    }

    #[test]
    fn a_piece_of_the_wrong_length_is_refused_even_when_named() {
        let dir = tempfile::tempdir().unwrap();
        let store = DirStore::create(dir.path()).unwrap();
        let key = admin(7);
        let gate = PublicGate::new(vec![key.public_key().to_openssh().unwrap()]);
        // a record that names a hash whose bytes are longer than its chunk's pieces are
        let data = vec![4u8; 1000];
        let mut long = vec![9u8; 5000];
        long[0] = 1;
        let long_hash = hex::encode(blake3::hash(&long).as_bytes());
        let pieces = split(&data).unwrap();
        let rec = Record { name: "map.pmtiles".into(), version: 1, size: data.len() as u64, blake3: hex::encode(blake3::hash(&data).as_bytes()), chunk: CHUNK,
            chunks: vec![Chunk { hash: hex::encode(blake3::hash(&data).as_bytes()), pieces: vec![long_hash.clone(), pieces[1].0.clone(), pieces[2].0.clone()], at: vec!["a".repeat(64); 3] }] };
        assert_eq!(put(&gate, &store, "public/records/map.pmtiles", signed(&key, &rec)), Status::Ok);
        assert_eq!(put(&gate, &store, &format!("public/pieces/{long_hash}"), long), Status::Bad);
        assert_eq!(put(&gate, &store, &format!("public/pieces/{}", pieces[1].0), pieces[1].1.clone()), Status::Ok);
    }

    #[test]
    fn a_stager_list_never_rolls_back_even_on_a_box_that_lost_it_and_dies_unrenewed() {
        use commonty_storage::public::Stagers;
        let dir = tempfile::tempdir().unwrap();
        let store = DirStore::create(dir.path()).unwrap();
        let key = admin(7);
        let gate = PublicGate::new(vec![key.public_key().to_openssh().unwrap()]);
        let list = |version, expires| {
            let text = serde_json::to_string(&Stagers { version, expires, keys: vec!["a".repeat(64)] }).unwrap();
            let signature = key.sign(public::STAGERS_NAMESPACE, HashAlg::Sha512, text.as_bytes()).unwrap().to_pem(LineEnding::LF).unwrap();
            serde_json::to_vec(&Signed { record: text, signature }).unwrap()
        };
        let now = crate::wire::now();
        // out of its time: already expired, or running further ahead than any list may
        assert_eq!(put(&gate, &store, public::STAGERS, list(1, now - 1)), Status::Refused);
        assert_eq!(put(&gate, &store, public::STAGERS, list(1, now + public::MOST_STAGERS_LIFE + 60)), Status::Refused);
        assert_eq!(put(&gate, &store, public::STAGERS, list(5, now + public::STAGERS_LIFE)), Status::Ok);
        // the box loses the list (a disk swapped, a file gone): the old one is still refused
        store.delete(public::STAGERS).unwrap();
        assert_eq!(put(&gate, &store, public::STAGERS, list(4, now + public::STAGERS_LIFE)), Status::Refused);
        assert_eq!(put(&gate, &store, public::STAGERS, list(5, now + public::STAGERS_LIFE)), Status::Ok, "the same version again, once lost");
        // the mark is out of any request's reach, and a sweep leaves it
        assert_eq!(gate.answer(&req(Op::Delete, STAGERS_HIGH, vec![]), Role::Owner, &store).status, Status::Bad);
        assert_eq!(gate.answer(&req(Op::Put, STAGERS_HIGH, b"0".to_vec()), Role::Owner, &store).status, Status::Bad);
        gate.sweep(&store, now);
        assert_eq!(PublicGate::high_water(&store), 5);
        // a list held past its time counts as none
        assert!(gate.stagers(&store).is_some());
        let soon = list(6, now + 2);
        assert_eq!(put(&gate, &store, public::STAGERS, soon), Status::Ok);
        std::thread::sleep(std::time::Duration::from_millis(2100));
        assert!(gate.stagers(&store).is_none());
    }

    #[test]
    fn a_staging_never_gives_a_signed_piece_another_length() {
        use commonty_storage::keys::{FileDeviceKey, KeySigner};
        use commonty_storage::public::{Staged, Stagers};
        let dir = tempfile::tempdir().unwrap();
        let store = DirStore::create(dir.path()).unwrap();
        let key = admin(7);
        let gate = PublicGate::new(vec![key.public_key().to_openssh().unwrap()]);
        let mine = FileDeviceKey::from_secret([1; 32]);
        let text = serde_json::to_string(&Stagers { version: 1, expires: crate::wire::now() + public::STAGERS_LIFE, keys: vec![crate::wire::hex(&mine.public())] }).unwrap();
        let signature = key.sign(public::STAGERS_NAMESPACE, HashAlg::Sha512, text.as_bytes()).unwrap().to_pem(LineEnding::LF).unwrap();
        assert_eq!(put(&gate, &store, public::STAGERS, serde_json::to_vec(&Signed { record: text, signature }).unwrap()), Status::Ok);
        // a signed record with a small chunk
        let small = vec![5u8; 1000];
        let sp = split(&small).unwrap();
        let signed_rec = Record { name: "planet.pmtiles".into(), version: 20261201, size: small.len() as u64, blake3: hex::encode(blake3::hash(&small).as_bytes()), chunk: CHUNK,
            chunks: vec![Chunk { hash: hex::encode(blake3::hash(&small).as_bytes()), pieces: sp.iter().map(|p| p.0.clone()).collect(), at: vec!["a".repeat(64); 3] }] };
        assert_eq!(put(&gate, &store, "public/records/planet.pmtiles", signed(&key, &signed_rec)), Status::Ok);
        // a staging that names one of its pieces in a chunk whose pieces are longer
        let big = vec![6u8; 100_000];
        let bp = split(&big).unwrap();
        let mut staged_rec = Record { name: "planet.pmtiles".into(), version: 20261209, size: big.len() as u64, blake3: hex::encode(blake3::hash(&big).as_bytes()), chunk: CHUNK,
            chunks: vec![Chunk { hash: hex::encode(blake3::hash(&big).as_bytes()), pieces: bp.iter().map(|p| p.0.clone()).collect(), at: vec!["a".repeat(64); 3] }] };
        staged_rec.chunks[0].pieces[2] = sp[0].0.clone();
        let st = Staged::new(staged_rec, &mine).unwrap();
        let mut q = req(Op::Put, &format!("public/staging/planet.pmtiles/{}", crate::wire::hex(&mine.public())), serde_json::to_vec(&st).unwrap());
        q.from = mine.public();
        assert_eq!(gate.answer(&q, Role::Owner, &store).status, Status::Bad);
        // the signed piece keeps its own length
        assert_eq!(put(&gate, &store, &format!("public/pieces/{}", sp[0].0), sp[0].1.clone()), Status::Ok);
    }

    #[test]
    fn staged_pieces_stop_coming_in_when_the_stager_list_expires_cache_or_not() {
        use commonty_storage::keys::{FileDeviceKey, KeySigner};
        use commonty_storage::public::{Staged, Stagers};
        let dir = tempfile::tempdir().unwrap();
        let store = DirStore::create(dir.path()).unwrap();
        let key = admin(7);
        let gate = PublicGate::new(vec![key.public_key().to_openssh().unwrap()]);
        let mine = FileDeviceKey::from_secret([1; 32]);
        let text = serde_json::to_string(&Stagers { version: 1, expires: crate::wire::now() + 2, keys: vec![crate::wire::hex(&mine.public())] }).unwrap();
        let signature = key.sign(public::STAGERS_NAMESPACE, HashAlg::Sha512, text.as_bytes()).unwrap().to_pem(LineEnding::LF).unwrap();
        assert_eq!(put(&gate, &store, public::STAGERS, serde_json::to_vec(&Signed { record: text, signature }).unwrap()), Status::Ok);
        let data = vec![8u8; 20_000];
        let pieces = split(&data).unwrap();
        let rec = Record { name: "planet.pmtiles".into(), version: 20261209, size: data.len() as u64, blake3: hex::encode(blake3::hash(&data).as_bytes()), chunk: CHUNK,
            chunks: vec![Chunk { hash: hex::encode(blake3::hash(&data).as_bytes()), pieces: pieces.iter().map(|p| p.0.clone()).collect(), at: vec!["a".repeat(64); 3] }] };
        let st = Staged::new(rec, &mine).unwrap();
        let mut q = req(Op::Put, &format!("public/staging/planet.pmtiles/{}", crate::wire::hex(&mine.public())), serde_json::to_vec(&st).unwrap());
        q.from = mine.public();
        assert_eq!(gate.answer(&q, Role::Owner, &store).status, Status::Ok);
        // the first piece fills the cache while the list holds
        assert_eq!(put(&gate, &store, &format!("public/pieces/{}", pieces[0].0), pieces[0].1.clone()), Status::Ok);
        std::thread::sleep(std::time::Duration::from_millis(2100));
        // the list has expired: the cached allowlist is not trusted past it
        assert_eq!(put(&gate, &store, &format!("public/pieces/{}", pieces[1].0), pieces[1].1.clone()), Status::Refused);
    }

    fn put(gate: &PublicGate, store: &DirStore, name: &str, body: Vec<u8>) -> Status { gate.answer(&req(Op::Put, name, body), Role::Owner, store).status }

    #[test]
    fn an_older_record_never_replaces_a_newer_one_and_unsigned_fields_are_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let store = DirStore::create(dir.path()).unwrap();
        let key = admin(7);
        let gate = PublicGate::new(vec![key.public_key().to_openssh().unwrap()]);
        let data = vec![5u8; 1000];
        let pieces = split(&data).unwrap();
        let rec = |version| Record { name: "map.pmtiles".into(), version, size: data.len() as u64, blake3: hex::encode(blake3::hash(&data).as_bytes()), chunk: CHUNK,
            chunks: vec![Chunk { hash: hex::encode(blake3::hash(&data).as_bytes()), pieces: pieces.iter().map(|p| p.0.clone()).collect(), at: vec!["a".repeat(64); 3] }] };
        let put = |body: Vec<u8>| gate.answer(&req(Op::Put, "public/records/map.pmtiles", body), Role::Owner, &store).status;
        let (v1, v2) = (signed(&key, &rec(1)), signed(&key, &rec(2)));
        assert_eq!(put(v1.clone()), Status::Ok);
        assert_eq!(put(v2.clone()), Status::Ok);
        // the same bytes again are fine; an older or equal version is not
        assert_eq!(put(v2.clone()), Status::Ok);
        assert_eq!(put(v1), Status::Refused);
        let same_version = signed(&key, &Record { size: data.len() as u64, ..rec(2) });
        assert_eq!(put(same_version), Status::Ok);
        let mut other = rec(2);
        other.chunks[0].at = vec!["b".repeat(64); 3];
        assert_eq!(put(signed(&key, &other)), Status::Refused);
        // a field outside the signed record is refused, and what is kept is the canonical form
        let mut extra: serde_json::Value = serde_json::from_slice(&signed(&key, &rec(3))).unwrap();
        extra["note"] = "unsigned".into();
        assert_eq!(put(serde_json::to_vec(&extra).unwrap()), Status::Bad);
        let mut spaced = b" ".to_vec();
        spaced.extend(signed(&key, &rec(3)));
        assert_eq!(put(spaced), Status::Ok);
        let kept: Signed = serde_json::from_slice(&store.get("public/records/map.pmtiles").unwrap()).unwrap();
        assert_eq!(store.get("public/records/map.pmtiles").unwrap(), serde_json::to_vec(&kept).unwrap());
        assert_eq!(kept.open(&gate.admins).unwrap().version, 3);
    }
}
