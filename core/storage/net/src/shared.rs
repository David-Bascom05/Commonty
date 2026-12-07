//! Shared namespaces are not personal account roots. Every box checks the
//! signed access history and the current way, and challenges the names Worker
//! before each operation. Cloudflare outages fail new shared authorization
//! closed; clients retain their previously checked encrypted local cache.
use crate::wire::{Answer, Key, Op, Request, Status};
use commonty_accounts::{transport::Transport, Speaker, Users};
use commonty_accounts_core::{access::{self, Rung, Where}, policy::Purpose, signin};
use commonty_accounts_worker::{content::{Check, Namespace, Proof, View}, orgs::Checker, service::{check_log, State}};
use commonty_storage::boxes::PieceStore;
use std::{collections::BTreeMap, io, sync::{Arc, Mutex}};

#[derive(Clone)]
struct Checked {
    proof: Proof,
    state: State,
    access: access::Access,
}
pub struct SharedGate {
    owner: Key,
    names_key: Key,
    admins: Vec<String>,
    transport: Arc<dyn Transport>,
    checked: Mutex<BTreeMap<(String, Key), Checked>>,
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
    pub fn new(owner: Key, names_key: Key, admins: Vec<String>, transport: Arc<dyn Transport>) -> Self {
        Self { owner, names_key, admins, transport, checked: Mutex::new(BTreeMap::new()) }
    }
    fn fresh(&self, proof: &Proof, now: u64) -> io::Result<View> {
        let mut nonce = [0; 32];
        getrandom::getrandom(&mut nonce).map_err(denied)?;
        let challenge = hex::encode(nonce);
        let check = Check { read: proof.read.clone(), challenge: challenge.clone() };
        let body = serde_json::to_vec(&check).map_err(denied)?;
        let answer = self.transport.call("POST", "/v1/content/check", &body).map_err(denied)?;
        if answer.status != 200 { return Err(denied("shared authorization is unavailable or no longer valid")); }
        let view: View = serde_json::from_slice(&answer.body).map_err(denied)?;
        view.verify_challenged(&self.owner, &self.names_key, &proof.read, &challenge).map_err(|e| denied(e.message()))?;
        if view.at.abs_diff(now) > 120 || view.names != proof.names.len() as u64 || view.access != proof.access.len() as u64 {
            return Err(denied("refresh the shared access proof"));
        }
        Ok(view)
    }
    fn register(&self, namespace: &Namespace, from: &Key, body: &[u8], now: u64) -> io::Result<()> {
        let proof: Proof = serde_json::from_slice(body).map_err(denied)?;
        if &proof.read.namespace != namespace || proof.read.by != hex::encode(from) { return Err(denied("a shared proof belongs to another request")); }
        // Check live membership before spending work replaying an offered log.
        self.fresh(&proof, now)?;
        let state = check_log(self.owner, &self.admins, &proof.names).map_err(|e| denied(e.message()))?;
        let (record, _, _) = namespace.parsed().map_err(|e| denied(e.message()))?;
        let mut checker = Checker::new(&self.owner, Some(&self.admins), &record).attested_by(Some(self.names_key));
        for change in &proof.access { checker.feed(&proof.names, change, now).map_err(|e| denied(e.message()))?; }
        let access = checker.access().cloned().ok_or_else(|| denied("empty shared access history"))?;
        let mut kept = self.checked.lock().unwrap_or_else(|e| e.into_inner());
        while kept.len() >= 256 {
            let Some(first) = kept.keys().next().cloned() else { break };
            kept.remove(&first);
        }
        kept.insert((prefix(namespace), *from), Checked { proof, state, access });
        Ok(())
    }
    fn authorize(&self, namespace: &Namespace, from: &Key, op: Op, now: u64) -> io::Result<()> {
        let checked = self.checked.lock().unwrap_or_else(|e| e.into_inner()).get(&(prefix(namespace), *from)).cloned()
            .ok_or_else(|| denied("offer the shared access proof first"))?;
        self.fresh(&checked.proof, now)?;
        let account = commonty_accounts_worker::wire::hex32(&checked.proof.read.account).map_err(|_| denied("bad account"))?;
        let i = signin::find(&checked.state.signin, &account).ok_or_else(|| denied("not a current account"))?;
        if !signin::listed(&checked.state.signin.accounts[i].ways, from) { return Err(denied("not a current way")); }
        let (_, service, thing) = namespace.parsed().map_err(|e| denied(e.message()))?;
        let (rung, purpose) = match op {
            Op::Get | Op::Range | Op::Exists => (Rung::Read, Purpose::ReadExisting),
            Op::Put => (Rung::Write, Purpose::ContentWrite),
            Op::Delete => (Rung::Owner, Purpose::ManageContent),
            _ => return Err(denied("not a shared content operation")),
        };
        if !checked.state.access(&account, purpose, now) || !access::allows(&checked.access, &account, &Where::Thing(service, thing), rung) {
            return Err(denied("shared content access refused"));
        }
        Ok(())
    }
    pub fn answer(&self, req: &Request, store: &dyn PieceStore, now: u64) -> Answer {
        match self.perform(req, store, now) {
            Ok(bytes) => Answer::ok(bytes),
            Err(e) => Answer::status(match e.kind() { io::ErrorKind::NotFound => Status::NotFound, io::ErrorKind::PermissionDenied => Status::Refused, _ => Status::Failed }, &e.to_string()),
        }
    }
    fn perform(&self, req: &Request, store: &dyn PieceStore, now: u64) -> io::Result<Vec<u8>> {
        let (namespace, rest) = parts(&req.name).ok_or_else(|| denied("not a shared content path"))?;
        if rest == "auth" && req.op == Op::Put {
            self.register(&namespace, &req.from, &req.body, now)?;
            return Ok(Vec::new());
        }
        let (kind, hash) = rest.split_once('/').ok_or_else(|| denied("not a shared blob"))?;
        if !matches!(kind, "manifests" | "pieces") || hex::decode(hash).map_or(true, |b| b.len() != 32) || hash != hash.to_ascii_lowercase() {
            return Err(denied("not a shared blob"));
        }
        self.authorize(&namespace, &req.from, req.op, now)?;
        match req.op {
            Op::Get => store.get(&req.name),
            Op::Range => store.get_range(&req.name, req.a, req.b),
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

/// The ordinary signed PieceStore transport with an access-proof registration.
/// Retry once with a fresh proof if account/access state changed meanwhile.
pub struct SharedStore {
    inner: Arc<dyn PieceStore>,
    users: Arc<Users>,
    account: Key,
    way: Arc<dyn Speaker>,
    namespace: Namespace,
    registered: Mutex<bool>,
}
impl SharedStore {
    pub fn new(inner: Arc<dyn PieceStore>, users: Arc<Users>, account: Key, way: Arc<dyn Speaker>, namespace: Namespace) -> Self {
        Self { inner, users, account, way, namespace, registered: Mutex::new(false) }
    }
    fn register(&self) -> io::Result<()> {
        let proof = self.users.content_proof(&self.namespace, &self.account, self.way.as_ref()).map_err(denied)?;
        self.inner.put(&format!("{}auth", prefix(&self.namespace)), &serde_json::to_vec(&proof).map_err(denied)?)
    }
    fn call<T>(&self, name: &str, f: impl Fn(&dyn PieceStore) -> io::Result<T>) -> io::Result<T> {
        if !name.starts_with(&prefix(&self.namespace)) { return Err(denied("another shared namespace")); }
        let mut registered = self.registered.lock().unwrap_or_else(|e| e.into_inner());
        if !*registered { self.register()?; *registered = true; }
        match f(self.inner.as_ref()) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => { self.register()?; f(self.inner.as_ref()) }
            result => result,
        }
    }
}
impl PieceStore for SharedStore {
    fn get(&self, name: &str) -> io::Result<Vec<u8>> { self.call(name, |s| s.get(name)) }
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> { self.call(name, |s| s.put(name, bytes)) }
    fn get_range(&self, name: &str, at: u64, len: u64) -> io::Result<Vec<u8>> { self.call(name, |s| s.get_range(name, at, len)) }
    fn exists(&self, name: &str) -> io::Result<bool> { self.call(name, |s| s.exists(name)) }
    fn delete(&self, name: &str) -> io::Result<()> { self.call(name, |s| s.delete(name)) }
    fn list(&self, _: &str) -> io::Result<Vec<String>> { Err(denied("shared names are in the encrypted manifest")) }
    fn free(&self) -> io::Result<u64> { self.inner.free() }
}
