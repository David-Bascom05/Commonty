//! Shared namespaces are not personal account roots, and a box serving one
//! does not learn who reads or writes it (shared-content.md, Who reads and
//! writes). Reads are signed with the namespace's reader key, made from its
//! current content key; writes carry the users Worker's ticket, which names
//! nobody. The box asks the Worker, without saying for whom, which reader
//! key and key set epoch are current. Cloudflare outages fail new shared
//! authorization closed; clients keep their checked encrypted local cache.
use crate::wire::{Answer, Key, Op, Request, Status};
use commonty_accounts::{transport::Transport, Speaker, Users};
use commonty_accounts_worker::content::{Gate, GateQuery, Namespace, Ticket};
use commonty_storage::boxes::PieceStore;
use commonty_storage::keys::{FileDeviceKey, KeySigner};
use std::{collections::BTreeMap, io, sync::{Arc, Mutex}};

// how long a box trusts the Worker's answer for a namespace: a removed
// member's reader key stops working at most this long after the key moves on
pub const GATE_FOR: u64 = 10;

#[derive(Debug, PartialEq, Eq)]
pub enum FeedDecision { Answer(bool), Ask }

// What the feed does with a namespace's kept word `kept` (its reader, whether
// deleted, when asked) and when it last asked the Worker itself: answer from
// the kept word while it is fresh (GATE_FOR) and names the claimed key the
// same way a follow would; otherwise ask, but never twice within GATE_FOR;
// an old word a failed ask left behind counts as a no
pub fn feed_decision(kept: Option<(Option<Key>, bool, u64)>, last_ask: Option<u64>, now: u64, claimed: &Key, at_follow: bool) -> FeedDecision {
    let recent_ask = last_ask.is_some_and(|t| now >= t && now - t < GATE_FOR);
    match kept {
        Some((r, deleted, when)) if now >= when && now - when < GATE_FOR => {
            let ok = !deleted && r == Some(*claimed);
            if ok || recent_ask || (!at_follow && deleted) { FeedDecision::Answer(ok) } else { FeedDecision::Ask }
        }
        // asked within GATE_FOR and the word is still old or missing: the
        // ask failed, which is a no until the next ask
        _ if recent_ask => FeedDecision::Answer(false),
        _ => FeedDecision::Ask,
    }
}
// per namespace, the tickets a box keeps registered and the nonces it
// remembers, the soonest to expire dropped first; and the namespaces it
// keeps any of this for, the least recent dropped first. A ticket is bound
// to its one-off key and this box, so a nonce dropped early lets nobody else
// use it; one account's tickets only push out tickets of its own namespaces.
const MOST_TICKETS: usize = 1024;
const MOST_NAMESPACES: usize = 4096;

pub struct SharedGate {
    // this box's key: tickets name the box they are good at
    me: Key,
    owner: Key,
    names_key: Key,
    transport: Arc<dyn Transport>,
    gates: Mutex<BTreeMap<String, (Gate, u64)>>,
    // per namespace prefix: its tickets by the one-off key that registered
    // each, and the nonces registered (until each ticket expires)
    tickets: Mutex<BTreeMap<String, Registered>>,
    gate_for: u64,
    // when the feed last asked the Worker of each namespace itself
    feed_asked: Mutex<BTreeMap<String, u64>>,
}
#[derive(Default)]
struct Registered {
    by_key: BTreeMap<Key, Ticket>,
    spent: BTreeMap<String, u64>,
    used: u64,
}
// the entry of the map soonest to expire
fn soonest<K: Ord + Clone, V>(map: &BTreeMap<K, V>, expires: impl Fn(&V) -> u64) -> Option<K> {
    map.iter().min_by_key(|(_, v)| expires(v)).map(|(k, _)| k.clone())
}
fn denied(e: impl std::fmt::Display) -> io::Error { io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()) }
fn prefix(n: &Namespace) -> String { format!("s/{}/{}/{}/", n.record, n.service, n.thing) }
fn parts(name: &str) -> Option<(Namespace, &str)> {
    let mut p = name.splitn(5, '/');
    if p.next()? != "s" { return None; }
    let n = Namespace { record: p.next()?.into(), service: p.next()?.into(), thing: p.next()?.into() };
    n.parsed().ok()?;
    Some((n, p.next()?))
}
impl SharedGate {
    pub fn new(me: Key, owner: Key, names_key: Key, transport: Arc<dyn Transport>) -> Self {
        Self { me, owner, names_key, transport, gates: Mutex::new(BTreeMap::new()), tickets: Mutex::new(BTreeMap::new()),
            gate_for: GATE_FOR, feed_asked: Mutex::new(BTreeMap::new()) }
    }
    /// How long the Worker's answer is kept (tests: 0, asked every time).
    pub fn remembering_for(mut self, seconds: u64) -> Self {
        self.gate_for = seconds.min(GATE_FOR);
        self
    }
    // The Worker's current word on a namespace, asked with a fresh challenge
    // and kept GATE_FOR seconds. The question carries no requester.
    fn gate(&self, namespace: &Namespace, now: u64, fresh: bool) -> io::Result<Gate> {
        self.gate_for_object(namespace, None, now, fresh)
    }
    // the same, with whether the namespace references one object of a
    // personal space ("<storage>/<object>") now
    fn gate_for_object(&self, namespace: &Namespace, object: Option<&str>, now: u64, fresh: bool) -> io::Result<Gate> {
        let key = match object { None => prefix(namespace), Some(o) => format!("{}ref/{o}", prefix(namespace)) };
        if let Some((gate, when)) = self.gates.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            if !fresh && now >= *when && now - when < self.gate_for { return Ok(gate.clone()); }
        }
        let mut nonce = [0; 32];
        getrandom::getrandom(&mut nonce).map_err(denied)?;
        let query = GateQuery { namespace: namespace.clone(), challenge: hex::encode(nonce), object: object.map(str::to_owned) };
        let body = serde_json::to_vec(&query).map_err(denied)?;
        let answer = self.transport.call("POST", "/v1/content/gate", &body).map_err(denied)?;
        if answer.status != 200 { return Err(denied("shared authorization is unavailable")); }
        let gate: Gate = serde_json::from_slice(&answer.body).map_err(denied)?;
        gate.verify(&self.owner, &self.names_key, &query, now).map_err(|e| denied(e.message()))?;
        let mut gates = self.gates.lock().unwrap_or_else(|e| e.into_inner());
        if !gates.contains_key(&key) && gates.len() >= MOST_NAMESPACES {
            if let Some(old) = soonest(&gates, |(_, when)| *when) { gates.remove(&old); }
        }
        gates.insert(key, (gate.clone(), now));
        Ok(gate)
    }
    // The feed's rule for a shared space (docs/design/feed.md, Following):
    // `reader` must be its current reader key. The Worker's word is taken as
    // reads take it, for GATE_FOR seconds; a follow, or a reader key the kept
    // word does not name (a rotated key: the access record changed), asks
    // afresh, but each namespace at most once in GATE_FOR, so a flood of
    // follows costs the Worker nothing more.
    pub fn feed_reads(&self, prefix_: &str, reader: &Key, now: u64, at_follow: bool) -> bool {
        let Some((n, _)) = parts(&format!("{prefix_}x")) else { return false };
        if prefix(&n) != prefix_ { return false; }
        let kept = self.gates.lock().unwrap_or_else(|e| e.into_inner()).get(prefix_).map(|(g, when)| (g.reader(), g.deleted, *when));
        let last = self.feed_asked.lock().unwrap_or_else(|e| e.into_inner()).get(prefix_).copied();
        match feed_decision(kept, last, now, reader, at_follow) {
            FeedDecision::Answer(ok) => ok,
            FeedDecision::Ask => {
                {
                    let mut asked = self.feed_asked.lock().unwrap_or_else(|e| e.into_inner());
                    if asked.len() >= MOST_NAMESPACES { asked.clear(); }
                    asked.insert(prefix_.to_string(), now);
                }
                match self.gate(&n, now, true) { Ok(g) => !g.deleted && g.reader() == Some(*reader), Err(_) => false }
            }
        }
    }
    // The two-second sweep: the kept word only, never the Worker (a signal
    // is checked with feed_reads before it goes); an unknown namespace is
    // kept until a signal asks
    pub fn feed_keeps(&self, prefix_: &str, reader: &Key) -> bool {
        match self.gates.lock().unwrap_or_else(|e| e.into_inner()).get(prefix_) {
            Some((g, _)) => !g.deleted && g.reader() == Some(*reader),
            None => true,
        }
    }
    fn register(&self, namespace: &Namespace, from: &Key, body: &[u8], now: u64) -> io::Result<()> {
        let ticket: Ticket = serde_json::from_slice(body).map_err(denied)?;
        if &ticket.namespace != namespace { return Err(denied("a ticket for another namespace")); }
        ticket.verify(&self.owner, &self.names_key).map_err(|e| denied(e.message()))?;
        if ticket.until <= now { return Err(denied("the write ticket has expired")); }
        if ticket.key != hex::encode(from) || ticket.to != hex::encode(self.me) {
            return Err(denied("a ticket for another key or box"));
        }
        let mut all = self.tickets.lock().unwrap_or_else(|e| e.into_inner());
        let key = prefix(namespace);
        if !all.contains_key(&key) && all.len() >= MOST_NAMESPACES {
            if let Some(old) = soonest(&all, |r| r.used) { all.remove(&old); }
        }
        let r = all.entry(key).or_default();
        r.used = now;
        r.spent.retain(|_, expires| *expires > now);
        r.by_key.retain(|_, t| t.until > now);
        if r.spent.contains_key(&ticket.nonce) { return Err(denied("this ticket was registered already")); }
        if r.spent.len() >= MOST_TICKETS {
            if let Some(old) = soonest(&r.spent, |e| *e) { r.spent.remove(&old); }
        }
        if !r.by_key.contains_key(from) && r.by_key.len() >= MOST_TICKETS {
            if let Some(old) = soonest(&r.by_key, |t| t.until) { r.by_key.remove(&old); }
        }
        r.spent.insert(ticket.nonce.clone(), ticket.until);
        r.by_key.insert(*from, ticket);
        Ok(())
    }
    fn authorize(&self, namespace: &Namespace, from: &Key, op: Op, now: u64) -> io::Result<()> {
        match op {
            Op::Get | Op::Range | Op::Exists | Op::List | Op::ListPage => {
                if self.gate(namespace, now, false)?.reader() != Some(*from) { return Err(denied("not signed with the current reader key")); }
            }
            Op::Put | Op::Delete => {
                let ticket = self.tickets.lock().unwrap_or_else(|e| e.into_inner()).get(&prefix(namespace))
                    .and_then(|r| r.by_key.get(from)).cloned().ok_or_else(|| denied("offer a write ticket first"))?;
                if ticket.until <= now { return Err(denied("the write ticket has expired")); }
                if op == Op::Delete && !ticket.delete { return Err(denied("the ticket does not allow deleting")); }
                let current = |g: &Gate| !g.deleted && ticket.keyset == g.keyset && ticket.epoch == g.epoch && ticket.writers == g.writers;
                // a ticket newer than the remembered gate asks the Worker again
                if !current(&self.gate(namespace, now, false)?) && !current(&self.gate(namespace, now, true)?) {
                    return Err(denied("the write ticket is no longer current"));
                }
            }
            _ => return Err(denied("not a shared content operation")),
        }
        Ok(())
    }
    // A read of an object of a personal space an album points at
    // (shared-content.md, Who reads and writes, rule 8): signed with the
    // album's current reader key, of a bundle the album's references name
    // now, and only its pieces and stripe record. Nothing else of that space.
    fn read_ref(&self, namespace: &Namespace, rest: &str, req: &Request, store: &dyn PieceStore, now: u64) -> io::Result<Vec<u8>> {
        let (storage, name) = rest.split_once('/').ok_or_else(|| denied("not a referenced object"))?;
        let storage: Key = hex::decode(storage).ok().and_then(|b| b.try_into().ok()).ok_or_else(|| denied("not a referenced object"))?;
        let bundle = referenced_bundle(name).ok_or_else(|| denied("only a referenced bundle's pieces and stripe"))?;
        if !matches!(req.op, Op::Get | Op::Range | Op::Exists) { return Err(denied("references are read only")); }
        let object = format!("{}/{}", hex::encode(storage), hex::encode(bundle));
        let gate = self.gate_for_object(namespace, Some(&object), now, false)?;
        if gate.deleted || gate.reader() != Some(req.from) || !gate.granted {
            return Err(denied("not a current reader of an album that references this"));
        }
        let full = format!("{}{name}", commonty_storage::boxes::owner_prefix(&storage));
        match req.op {
            Op::Get => crate::resource::get(store, &full),
            Op::Range => store.get_range(&full, req.a, req.b.min(crate::wire::MOST_FRAME as u64 / 2)),
            _ => Ok(vec![u8::from(store.exists(&full)?)]),
        }
    }
    pub fn answer(&self, req: &Request, store: &dyn PieceStore, now: u64) -> Answer {
        match self.perform(req, store, now) {
            Ok(bytes) => Answer::ok(bytes),
            Err(e) => Answer::status(match e.kind() { io::ErrorKind::NotFound => Status::NotFound, io::ErrorKind::PermissionDenied => Status::Refused, _ => Status::Failed }, &e.to_string()),
        }
    }
    fn perform(&self, req: &Request, store: &dyn PieceStore, now: u64) -> io::Result<Vec<u8>> {
        let (namespace, rest) = parts(&req.name).ok_or_else(|| denied("not a shared content path"))?;
        if rest == "ticket" && req.op == Op::Put {
            self.register(&namespace, &req.from, &req.body, now)?;
            return Ok(Vec::new());
        }
        if let Some(r) = rest.strip_prefix("ref/") { return self.read_ref(&namespace, r, req, store, now); }
        if rest.starts_with("recovery/") || (matches!(req.op,Op::List|Op::ListPage) && rest=="manifests/") {
            let reading=matches!(req.op,Op::Get|Op::Range|Op::Exists|Op::List|Op::ListPage|Op::ProtectionState|Op::RecoveryReceipt|Op::RetirementProof|Op::CapacityGrant|Op::ChargedUsage|Op::ProtectionReceipt);
            self.authorize(&namespace,&req.from,if reading {Op::Get}else{Op::Put},now)?;
            let scoped=prefix(&namespace);
            return match req.op {
                Op::Get=>crate::resource::get(store,&req.name),Op::Range=>store.get_range(&req.name,req.a,req.b.min(crate::wire::MOST_FRAME as u64 / 2)),
                Op::Exists=>store.exists(&req.name).map(|v|vec![v as u8]),
                Op::List => {
                    let page = store.list_page(&req.name, "", 1024)?;
                    if page.len() == 1024 { return Err(denied("inventory requires ListPage")); }
                    Ok(crate::wire::names_body(&page))
                },
                Op::ListPage => {
                    let after = std::str::from_utf8(&req.body).map_err(denied)?;
                    if req.a == 0 || req.a > 1024 || after.len() > crate::wire::MOST_NAME
                        || (!after.is_empty() && (!after.starts_with(&req.name) || !crate::server::name_ok(after))) {
                        return Err(denied("invalid inventory cursor or page size"));
                    }
                    store.list_page(&req.name, after, req.a as usize).map(|v| crate::wire::names_body(&v))
                },
                Op::ProtectionReceipt=>store.protection_receipt(&scoped),
                Op::ProtectionState=>store.retention_protected(&scoped).map(|v|vec![v as u8]),
                Op::ProtectionLatch=>store.latch_protection(&scoped).map(|_|vec![]),
                Op::CapacityGrant=>store.capacity_grant(&scoped).map(|v|v.to_le_bytes().to_vec()),
                Op::ChargedUsage=>store.charged_usage(&scoped).map(|v|v.to_le_bytes().to_vec()),
                Op::ReserveCapacity=>store.reserve_capacity(&scoped,req.a).map(|v|v.to_le_bytes().to_vec()),
                Op::RecoveryReceipt=>store.recovery_receipt(&req.name,req.a),
                Op::RetirementProof=>store.retirement_proof(&req.name),
                Op::SharedChallenge=>store.shared_challenge(&scoped).map(|v|v.to_vec()),
                Op::SharedAuthorization=>{
                    let commit=req.body.get(..32).ok_or_else(||denied("short shared authorization"))?.try_into().map_err(denied)?;
                    store.authorize_shared(&scoped,commit,&req.body[32..]).map(|_|vec![])
                },
                Op::RecoveryCommit=>{
                    let mut reader=commonty_storage::codec::Reader::new(&req.body);
                    let bytes=reader.bytes().map_err(denied)?.to_vec();
                    let envelope=commonty_storage::shared_recovery::Envelope::parse(&bytes).map_err(denied)?;
                    if envelope.namespace!=scoped {return Err(denied("recovery commit belongs to another namespace"));}
                    let count=reader.count(40).map_err(denied)?;let mut deps=Vec::with_capacity(count);
                    for _ in 0..count {
                        let name=reader.string().map_err(denied)?;
                        let relative=name.strip_prefix(&scoped).unwrap_or(&name);
                        if !relative.starts_with("pieces/") || relative.split('/').any(|s|s.is_empty() || s=="." || s=="..") {return Err(denied("invalid shared recovery dependency"));}
                        deps.push((format!("{scoped}{relative}"),reader.hash().map_err(denied)?));
                    }
                    if !reader.done(){return Err(denied("trailing recovery request"));}
                    store.commit_recovery(&req.name,&bytes,&deps).map(|_|vec![])
                },
                Op::RecoveryCommitListed=>{
                    let mut reader=commonty_storage::codec::Reader::new(&req.body);
                    let bytes=reader.bytes().map_err(denied)?.to_vec();
                    let envelope=commonty_storage::shared_recovery::Envelope::parse(&bytes).map_err(denied)?;
                    if envelope.namespace!=scoped {return Err(denied("recovery commit belongs to another namespace"));}
                    let list:commonty_storage::recovery_list::ListRef=serde_json::from_slice(reader.bytes().map_err(denied)?).map_err(denied)?;
                    if !reader.done(){return Err(denied("trailing recovery request"));}
                    commonty_storage::recovery_list::each_pin(store,&scoped,&list,&mut |(name,_)|{
                        if !name.starts_with("pieces/") || name.split('/').any(|s|s.is_empty() || s=="." || s==".."){return Err(commonty_storage::Error::Refused("invalid shared recovery dependency".into()));}
                        Ok(())
                    }).map_err(denied)?;
                    store.commit_recovery_listed(&req.name,&bytes,&list).map(|_|vec![])
                },
                // long recovery lists: content-addressed chunks, nothing else
                Op::Put if rest.strip_prefix(commonty_storage::recovery::METADATA_PREFIX).is_some_and(|h|h.len()==64 && hex::encode(blake3::hash(&req.body).as_bytes())==h)=>
                    store.put(&req.name,&req.body).map(|_|vec![]),
                Op::RecoveryCertificate=>store.admit_recovery_certificate(&req.name,&req.body).map(|_|vec![]),
                _=>Err(denied("not a recovery operation")),
            };
        }
        let (kind, hash) = rest.split_once('/').ok_or_else(|| denied("not a shared blob"))?;
        if !matches!(kind, "manifests" | "pieces" | "notes") || hex::decode(hash).map_or(true, |b| b.len() != 32) || hash != hash.to_ascii_lowercase() {
            return Err(denied("not a shared blob"));
        }
        // a preview a writer's app sealed for the readers' phones (feed.md,
        // Notify-only key): small, and only ever written whole
        if kind == "notes" && (req.op == Op::Put && req.body.len() > commonty_feed::notify::MOST_NOTE || matches!(req.op, Op::Range)) {
            return Err(denied("not a preview"));
        }
        self.authorize(&namespace, &req.from, req.op, now)?;
        match req.op {
            Op::Get => crate::resource::get(store, &req.name),
            Op::Range => store.get_range(&req.name, req.a, req.b.min(crate::wire::MOST_FRAME as u64 / 2)),
            Op::Exists => Ok(vec![u8::from(store.exists(&req.name)?)]),
            Op::Put => {
                if hex::encode(blake3::hash(&req.body).as_bytes()) != hash { return Err(denied("shared ciphertext digest mismatch")); }
                store.put(&req.name, &req.body)?;
                Ok(Vec::new())
            }
            Op::Delete => { store.delete(&req.name)?; Ok(Vec::new()) }
            _ => Err(denied("not a shared content operation")),
        }
    }
}

// The bundle a personal space's piece or stripe record belongs to, for the
// names a reference may read: "pieces/<xx>/<bundle>.<k>-<m>.<i>" or
// "stripes/<bundle>.<k>-<m>", nothing else.
pub(crate) fn referenced_bundle(name: &str) -> Option<[u8; 32]> {
    if let Some((bundle, k, m)) = commonty_storage::stripe::parse_stripe_name(name) {
        return (commonty_storage::stripe::stripe_name(&bundle, k, m) == name).then_some(bundle);
    }
    let rest = name.strip_prefix("pieces/")?;
    let (dir, file) = rest.split_once('/')?;
    let (h, ratio) = file.split_once('.')?;
    let (km, i) = ratio.split_once('.')?;
    let (k, m) = km.split_once('-')?;
    let (k, m, i): (u32, u32, u32) = (k.parse().ok()?, m.parse().ok()?, i.parse().ok()?);
    let bundle: [u8; 32] = hex::decode(h).ok()?.try_into().ok()?;
    (dir.len() == 2 && h.starts_with(dir) && commonty_storage::stripe::piece_name(&bundle, k, m, i) == name).then_some(bundle)
}

/// A box's store, opened by the key that signs requests to it.
pub type Opener = Arc<dyn Fn(Arc<dyn KeySigner>) -> Arc<dyn PieceStore> + Send + Sync>;

/// A device's view of one box for one shared namespace. Reads go signed with
/// the namespace's reader key; writes with a fresh key of their own carrying
/// a write ticket. Neither is the device's or the account's key.
pub struct SharedStore {
    // the box this store reaches: tickets are asked for it
    to: Key,
    reads: Arc<dyn PieceStore>,
    open: Opener,
    users: Arc<Users>,
    account: Key,
    way: Arc<dyn Speaker>,
    namespace: Namespace,
    writes: Mutex<Option<Writer>>,
}
// the write side: the store opened with the ticket's own key, when the
// ticket expires, and whether it deletes too
type Writer = (Arc<dyn PieceStore>, u64, bool);
impl SharedStore {
    #[allow(clippy::too_many_arguments)]
    pub fn new(to: Key, open: Opener, reader: &[u8; 32], users: Arc<Users>, account: Key, way: Arc<dyn Speaker>, namespace: Namespace) -> Self {
        let reads = open(Arc::new(FileDeviceKey::from_secret(*reader)));
        Self { to, reads, open, users, account, way, namespace, writes: Mutex::new(None) }
    }
    fn writer(&self, delete: bool, fresh: bool) -> io::Result<Arc<dyn PieceStore>> {
        let now = crate::wire::now();
        let mut writes = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((store, until, may_delete)) = writes.as_ref() {
            if !fresh && *until > now + 30 && (*may_delete || !delete) { return Ok(store.clone()); }
        }
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).map_err(denied)?;
        let key = Arc::new(FileDeviceKey::from_secret(seed));
        let ticket = self.users.content_ticket(&self.namespace, &self.account, self.way.as_ref(), delete, &key.public(), &self.to).map_err(denied)?;
        let store = (self.open)(key);
        store.put(&format!("{}ticket", prefix(&self.namespace)), &serde_json::to_vec(&ticket).map_err(denied)?)?;
        // the box's clock decides; leave room for skew
        let until = ticket.until.min(now + commonty_accounts_worker::content::TICKET_FOR);
        *writes = Some((store.clone(), until, ticket.delete));
        Ok(store)
    }
    fn check(&self, name: &str) -> io::Result<()> {
        if name.starts_with(&prefix(&self.namespace)) { Ok(()) } else { Err(denied("another shared namespace")) }
    }
    fn write<T>(&self, name: &str, delete: bool, f: impl Fn(&dyn PieceStore) -> io::Result<T>) -> io::Result<T> {
        self.check(name)?;
        match f(self.writer(delete, false)?.as_ref()) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => f(self.writer(delete, true)?.as_ref()),
            result => result,
        }
    }
}
impl PieceStore for SharedStore {
    fn protection_receipt(&self,_:&str)->io::Result<Vec<u8>>{self.reads.protection_receipt(&prefix(&self.namespace))}
    fn retention_capability(&self)->io::Result<bool>{self.reads.retention_capability()}
    fn authority_key(&self)->io::Result<[u8;32]>{self.reads.authority_key()}
    fn retention_protected(&self,_:&str)->io::Result<bool>{self.reads.retention_protected(&prefix(&self.namespace))}
    fn latch_protection(&self,_:&str)->io::Result<()>{let ns=prefix(&self.namespace);self.write(&format!("{ns}recovery/policy"),false,|s|s.latch_protection(&ns))}
    fn capacity_grant(&self,_:&str)->io::Result<u64>{self.reads.capacity_grant(&prefix(&self.namespace))}
    fn charged_usage(&self,_:&str)->io::Result<u64>{self.reads.charged_usage(&prefix(&self.namespace))}
    fn reserve_capacity(&self,_:&str,desired:u64)->io::Result<u64>{let ns=prefix(&self.namespace);self.write(&format!("{ns}recovery/policy"),false,|s|s.reserve_capacity(&ns,desired))}
    fn recovery_receipt(&self,name:&str,epoch:u64)->io::Result<Vec<u8>>{self.check(name)?;self.reads.recovery_receipt(name,epoch)}
    fn retirement_proof(&self,name:&str)->io::Result<Vec<u8>>{self.check(name)?;self.reads.retirement_proof(name)}
    fn admit_recovery_certificate(&self,name:&str,bytes:&[u8])->io::Result<()>{self.write(name,false,|s|s.admit_recovery_certificate(name,bytes))}
    fn shared_challenge(&self,namespace:&str)->io::Result<[u8;32]>{
        if namespace!=prefix(&self.namespace){return Err(denied("another namespace"));}
        self.write(&format!("{namespace}recovery/challenge"),false,|s|s.shared_challenge(namespace))
    }
    fn authorize_shared(&self,namespace:&str,commit:[u8;32],authorization:&[u8])->io::Result<()> {
        if namespace!=prefix(&self.namespace){return Err(denied("another namespace"));}
        self.write(&format!("{namespace}recovery/authorization"),false,|s|s.authorize_shared(namespace,commit,authorization))
    }
    fn commit_recovery(&self,name:&str,bytes:&[u8],deps:&[(String,[u8;32])])->io::Result<()> {
        self.write(name,false,|s|s.commit_recovery(name,bytes,deps))
    }
    fn commit_recovery_listed(&self,name:&str,bytes:&[u8],list:&commonty_storage::recovery_list::ListRef)->io::Result<()> {
        self.write(name,false,|s|s.commit_recovery_listed(name,bytes,list))
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> { self.check(name)?; self.reads.get(name) }
    fn get_range(&self, name: &str, at: u64, len: u64) -> io::Result<Vec<u8>> { self.check(name)?; self.reads.get_range(name, at, len) }
    fn exists(&self, name: &str) -> io::Result<bool> { self.check(name)?; self.reads.exists(name) }
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> { self.write(name, false, |s| s.put(name, bytes)) }
    fn delete(&self, name: &str) -> io::Result<()> { self.write(name, true, |s| s.delete(name)) }
    fn list(&self,name:&str)->io::Result<Vec<String>> {
        self.check(name)?;let ns=prefix(&self.namespace);
        if name.starts_with(&format!("{ns}recovery/")) || name==format!("{ns}manifests/"){self.reads.list(name)}
        else{Err(denied("shared names are in the encrypted manifest"))}
    }
    fn list_page(&self, name: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        self.check(name)?;
        let ns = prefix(&self.namespace);
        if name.starts_with(&format!("{ns}recovery/")) || name == format!("{ns}manifests/") {
            self.reads.list_page(name, after, limit)
        } else { Err(denied("shared names are in the encrypted manifest")) }
    }
    fn free(&self) -> io::Result<u64> { self.reads.free() }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.reads.space()
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        self.reads.disks()
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        self.reads.takes_checkpoints()
    }
    fn takes_records(&self) -> io::Result<bool> {
        self.reads.takes_records()
    }
    fn takes_later_kinds(&self) -> io::Result<bool> {
        self.reads.takes_later_kinds()
    }
}

#[cfg(test)]
mod feed_tests {
    use super::*;

    #[test]
    fn the_feed_asks_the_worker_at_most_once_a_namespace_in_gate_for() {
        let (a, b) = ([1u8; 32], [2u8; 32]);
        // a fresh word naming the key: no question
        assert_eq!(feed_decision(Some((Some(a), false, 100)), None, 105, &a, true), FeedDecision::Answer(true));
        // a fresh word naming another key: the record may have changed, ask
        assert_eq!(feed_decision(Some((Some(b), false, 100)), None, 105, &a, true), FeedDecision::Ask);
        assert_eq!(feed_decision(Some((Some(b), false, 100)), None, 105, &a, false), FeedDecision::Ask, "a rotated key ends it at once");
        // asked within GATE_FOR: a flood of follows asks nothing more
        assert_eq!(feed_decision(Some((Some(b), false, 100)), Some(103), 105, &a, true), FeedDecision::Answer(false));
        assert_eq!(feed_decision(None, Some(103), 105, &a, true), FeedDecision::Answer(false));
        // an old word is not taken for a signal: ask, as reads do
        assert_eq!(feed_decision(Some((Some(a), false, 100)), None, 100 + GATE_FOR, &a, false), FeedDecision::Ask);
        // an ask that failed leaves an old word: never taken, a no until the next ask
        assert_eq!(feed_decision(Some((Some(a), false, 100)), Some(100 + GATE_FOR - 1), 100 + GATE_FOR, &a, false), FeedDecision::Answer(false));
        assert_eq!(feed_decision(Some((Some(a), false, 100)), Some(100 + GATE_FOR - 1), 100 + 2 * GATE_FOR, &a, false), FeedDecision::Ask, "asked again after GATE_FOR");
        assert_eq!(feed_decision(None, None, 5, &a, true), FeedDecision::Ask);
        assert_eq!(feed_decision(Some((Some(a), true, 100)), None, 101, &a, false), FeedDecision::Answer(false), "deleted");
    }
}
