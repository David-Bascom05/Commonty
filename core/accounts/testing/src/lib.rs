//! A users Worker, three boxes and what they are asked, for the tests of key
//! sets and of what is shared under them (core/accounts/keys, core/photos/store)
use commonty_accounts::transport::{Answer, Local, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::access::Where;
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_core::signin::DEVICE;
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

pub fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

pub fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

// how a device's view of the group logs is bent: 0 honest, 1 withhold the
// newest entry, 2 the newest two swapped
pub struct Liar {
    pub real: Local,
    pub mode: Arc<AtomicU8>,
}

impl Transport for Liar {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        let mode = self.mode.load(Ordering::SeqCst);
        let Some(rest) = path.strip_prefix("/v1/mls/log/").filter(|_| mode != 0) else {
            return self.real.call(method, path, body);
        };
        let group = rest.split('?').next().unwrap_or_default();
        let whole = self.real.call("GET", &format!("/v1/mls/log/{group}?from=0"), b"")?;
        let mut v: Value = serde_json::from_slice(&whole.body).unwrap();
        let mut all: Vec<Value> = v["bundles"].as_array().unwrap().clone();
        if mode == 1 {
            all.pop();
        } else if all.len() >= 2 {
            let n = all.len();
            all.swap(n - 1, n - 2);
        }
        let from: usize = rest.split("from=").nth(1).and_then(|f| f.parse().ok()).unwrap_or(0);
        v["count"] = json!(all.len());
        v["bundles"] = json!(all.iter().skip(from).cloned().collect::<Vec<_>>());
        Ok(Answer {
            status: 200,
            body: v.to_string().into_bytes(),
        })
    }
}

pub struct World {
    pub local: Local,
    pub fleet: Key,
    pub admins: Vec<String>,
    pub u: Users,
    pub record: Key,
    pub david: Key,
    pub david_dev: SigningKey,
    /// each person's device
    pub ways: std::sync::Mutex<Vec<(Key, SigningKey)>>,
}

impl World {
    pub fn change(&self, op: Value) {
        let (_, next) = self.u.access_state(&self.record, &self.david, &self.david_dev).unwrap();
        // nobody comes in without their own yes
        let ways = self.ways.lock().unwrap();
        if let Some((k, way)) = ways.iter().find(|(k, _)| op["do"] == "add" && op["key"].as_str().and_then(|s| commonty_accounts::users::hex32(s).ok()) == Some(*k)) {
            return self.u.comes_in(&self.record, (&self.david, &self.david_dev), (k, way), &op).unwrap();
        }
        self.u.access_change(&self.record, next, &self.david, &self.david_dev, &op).unwrap();
    }

    pub fn revoke_second(&self) {
        let target = Speaker::public(&key(3));
        self.u.remove_way(&self.david, &key(2), &target).unwrap();
        let waiting = self.u.state().unwrap();
        let a = waiting.signin.accounts.iter().find(|a| a.account == self.david).unwrap();
        assert!(a.ways.iter().any(|w| w.key == target));
        assert!(a.pending.iter().any(|p| p.key == target));
        // A device asks first. The recovery key may finish that device's
        // ask immediately, without advancing clocks or resetting quotas.
        self.u.remove_way(&self.david, &key(5), &target).unwrap();
        let removed = self.u.state().unwrap();
        let a = removed.signin.accounts.iter().find(|a| a.account == self.david).unwrap();
        assert!(!a.ways.iter().any(|w| w.key == target));
    }

    pub fn epoch(&self, at: &Where) -> u64 {
        let (a, _) = self.u.access_state(&self.record, &self.david, &self.david_dev).unwrap();
        a.keys.iter().find(|k| k.at == *at).unwrap().epoch
    }

    pub fn person(&self, invite: u8, name: &str, root: u8, dev: u8) -> Key {
        self.u
            .invite(&self.david, &self.david_dev, &Speaker::public(&key(invite)), None, None)
            .unwrap();
        let k = self.u.sign_up(&key(invite), name, &key(root), &key(dev), None).unwrap();
        self.ways.lock().unwrap().push((k, key(dev)));
        k
    }
}

pub fn retaining_store(w: &World, capacity:u64) -> Arc<commonty_storage::boxes::MemStore> {
    let store=Arc::new(commonty_storage::boxes::MemStore::retaining(capacity));
    if commonty_storage::protection::ON { store.trust_shared(w.fleet,Speaker::public(&key(77))).unwrap(); }
    store
}

pub fn world() -> World {
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let local = Local::new(Worker::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    local.service.lock().unwrap().set_names_key(key(77));
    let u = Users::new(Box::new(local.clone()), fleet, admins.clone());
    u.set_names_key(Some(Speaker::public(&key(77))));
    let (david, david_dev) = (key(1), key(2));
    let st = u.state().unwrap();
    let act = Act::Names(Entry {
        signer: fleet,
        seq: Users::next_names_seq(&st, &fleet),
        action: Action::Invite(Speaker::public(&david)),
        at: 0,
    });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let d = u.sign_up(&david, "david", &key(5), &david_dev, None).unwrap();
    u.add_way(&d, &david_dev, &key(3), DEVICE, None).unwrap();
    let acme = u.found(&d, &david_dev, "acme").unwrap();
    let record = u.access_create(&d, &david_dev, &acme, commonty_accounts_core::access::Kind::Work).unwrap();
    World {
        local,
        fleet,
        admins,
        u,
        record,
        david: d,
        david_dev, ways: Default::default() }
}

// The real shared request gate, with only its physical wire transport replaced
// by a local call. Outer wire signatures are covered by storage-net's tests;
// here the request's signer is the key the device's store was opened with.
// Every signer a box sees is kept, to show it never sees who.
pub struct GatedStore {
    pub gate: Arc<commonty_storage_net::shared::SharedGate>,
    pub disk: Arc<commonty_storage::boxes::MemStore>,
    pub by: Key,
    pub seen: Arc<std::sync::Mutex<Vec<Key>>>,
}

impl GatedStore {
    fn ok(&self,op:commonty_storage_net::wire::Op,name:&str,a:u64,b:u64,body:Vec<u8>)->std::io::Result<Vec<u8>>{self.request(op,name,a,b,&body)}
    fn request(&self, op: commonty_storage_net::wire::Op, name: &str, a: u64, b: u64, body: &[u8]) -> std::io::Result<Vec<u8>> {
        use commonty_storage_net::wire::{Request, Status, Op};
        use commonty_storage::boxes::PieceStore;
        if name.is_empty(){match op {
            Op::RetentionCapability=>return self.disk.retention_capability().map(|v|vec![u8::from(v)]),
            Op::RetentionAuthority=>return self.disk.authority_key().map(|v|v.to_vec()),
            _=>{}
        }}
        self.seen.lock().unwrap().push(self.by);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let answer = self.gate.answer(&Request { op, name: name.into(), a, b, to: [0;32], from: self.by, time: now, nonce: [0;16], disk: 0, body: body.to_vec() }, self.disk.as_ref(), now);
        if answer.status == Status::Ok { Ok(answer.body) }
        else { Err(std::io::Error::new(if answer.status == Status::NotFound { std::io::ErrorKind::NotFound } else { std::io::ErrorKind::PermissionDenied }, String::from_utf8_lossy(&answer.body).to_string())) }
    }
}

impl commonty_storage::boxes::PieceStore for GatedStore {
    fn protection_receipt(&self,namespace:&str)->std::io::Result<Vec<u8>>{self.ok(commonty_storage_net::wire::Op::ProtectionReceipt,&format!("{namespace}recovery/policy"),0,0,vec![])}
    fn shared_challenge(&self, namespace: &str) -> std::io::Result<[u8;32]> {
        self.ok(commonty_storage_net::wire::Op::SharedChallenge, &format!("{namespace}recovery/challenge"), 0, 0, vec![])?.try_into().map_err(|_|std::io::Error::other("invalid shared retention challenge"))
    }
    fn authorize_shared(&self, namespace: &str, commit: [u8;32], authorization: &[u8]) -> std::io::Result<()> {
        let mut body=commit.to_vec(); body.extend_from_slice(authorization);
        self.ok(commonty_storage_net::wire::Op::SharedAuthorization, &format!("{namespace}recovery/authorization"), 0, 0, body).map(|_|())
    }
    fn retirement_proof(&self,name:&str)->std::io::Result<Vec<u8>> {self.ok(commonty_storage_net::wire::Op::RetirementProof,name,0,0,vec![])}
    fn reserve_capacity(&self,namespace:&str,desired:u64)->std::io::Result<u64> {
        let bytes=self.ok(commonty_storage_net::wire::Op::ReserveCapacity,&format!("{namespace}recovery/policy"),desired,0,vec![])?;
        Ok(u64::from_le_bytes(bytes.try_into().map_err(|_|std::io::Error::other("invalid capacity grant"))?))
    }
    fn capacity_grant(&self,namespace:&str)->std::io::Result<u64> {
        let bytes=self.ok(commonty_storage_net::wire::Op::CapacityGrant,&format!("{namespace}recovery/policy"),0,0,vec![])?;
        Ok(u64::from_le_bytes(bytes.try_into().map_err(|_|std::io::Error::other("invalid capacity grant"))?))
    }
    fn charged_usage(&self,namespace:&str)->std::io::Result<u64> {
        let bytes=self.ok(commonty_storage_net::wire::Op::ChargedUsage,&format!("{namespace}recovery/policy"),0,0,vec![])?;
        Ok(u64::from_le_bytes(bytes.try_into().map_err(|_|std::io::Error::other("invalid charged usage"))?))
    }
    fn authority_key(&self)->std::io::Result<[u8;32]> {
        self.ok(commonty_storage_net::wire::Op::RetentionAuthority,"",0,0,vec![])?.try_into().map_err(|_|std::io::Error::other("invalid retention authority key"))
    }

    fn recovery_receipt(&self,name:&str,epoch:u64)->std::io::Result<Vec<u8>> {
        self.ok(commonty_storage_net::wire::Op::RecoveryReceipt,name,epoch,0,vec![])
    }

    fn admit_recovery_certificate(&self,name:&str,bytes:&[u8])->std::io::Result<()> {
        self.ok(commonty_storage_net::wire::Op::RecoveryCertificate,name,0,0,bytes.to_vec()).map(|_|())
    }

    fn retention_capability(&self) -> std::io::Result<bool> {
        self.ok(commonty_storage_net::wire::Op::RetentionCapability, "", 0, 0, vec![]).map(|b| b == [1])
    }

    fn retention_protected(&self, namespace: &str) -> std::io::Result<bool> {
        self.ok(commonty_storage_net::wire::Op::ProtectionState, &format!("{namespace}recovery/policy"), 0, 0, vec![]).map(|b| b == [1])
    }

    fn latch_protection(&self, namespace: &str) -> std::io::Result<()> {
        self.ok(commonty_storage_net::wire::Op::ProtectionLatch, &format!("{namespace}recovery/policy"), 0, 0, vec![]).map(|_| ())
    }

    fn commit_recovery(&self, name: &str, bytes: &[u8], dependencies: &[(String, [u8;32])]) -> std::io::Result<()> {
        let mut w = commonty_storage::codec::Writer::default();
        w.bytes(bytes);
        w.u64(dependencies.len() as u64);
        let prefix="";
        for (dependency,digest) in dependencies {
            let relative=dependency.strip_prefix(prefix).ok_or_else(||std::io::Error::other("dependency outside authenticated namespace"))?;
            w.str(relative); w.raw(digest);
        }
        self.ok(commonty_storage_net::wire::Op::RecoveryCommit, name, 0, 0, w.buf).map(|_| ())
    }


    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> { self.request(commonty_storage_net::wire::Op::Put, name, 0, 0, bytes).map(|_| ()) }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> { self.request(commonty_storage_net::wire::Op::Get, name, 0, 0, &[]) }
    fn get_range(&self, name: &str, at: u64, len: u64) -> std::io::Result<Vec<u8>> { self.request(commonty_storage_net::wire::Op::Range, name, at, len, &[]) }
    fn exists(&self, name: &str) -> std::io::Result<bool> { self.request(commonty_storage_net::wire::Op::Exists, name, 0, 0, &[]).map(|b| b == [1]) }
    fn delete(&self, name: &str) -> std::io::Result<()> { self.request(commonty_storage_net::wire::Op::Delete, name, 0, 0, &[]).map(|_| ()) }
    fn list(&self,prefix:&str)->std::io::Result<Vec<String>>{Ok(commonty_storage_net::wire::names_of(&self.request(commonty_storage_net::wire::Op::List,prefix,0,0,&[])?))}
    fn free(&self) -> std::io::Result<u64> { commonty_storage::boxes::PieceStore::free(self.disk.as_ref()) }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        self.free().map(|f| (f, 0))
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    fn takes_checkpoints(&self) -> std::io::Result<bool> {
        Ok(true)
    }
    fn commit_recovery_listed(&self, _: &str, _: &[u8], _: &commonty_storage::recovery_list::ListRef) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

pub struct Boxes {
    pub gates: Vec<Arc<commonty_storage_net::shared::SharedGate>>,
    pub disks: Vec<Arc<commonty_storage::boxes::MemStore>>,
    pub seen: Arc<std::sync::Mutex<Vec<Key>>>,
}

impl Boxes {
    pub fn new(w: &World) -> Boxes {
        use commonty_storage_net::shared::SharedGate;
        // a box asks the Worker every time here, so a moved key shows at once
        let gates = (0..3u8).map(|i| Arc::new(SharedGate::new([i + 1; 32], w.fleet, Speaker::public(&key(77)), Arc::new(w.local.clone())).remembering_for(0))).collect();
        Boxes { gates, disks: (0..3).map(|_| retaining_store(w,32 << 20)).collect(), seen: Default::default() }
    }
}
