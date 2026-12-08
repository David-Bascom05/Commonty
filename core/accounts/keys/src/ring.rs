// One device's key sets: its MLS state for every set it holds, the keys
// taken from it, and the steps that keep each group equal to what the access
// record says (docs/design/accounts.md, Keys follow grants).
//
// Each group's log is read in the Worker's order. For each bundle:
// - its commit names, in the clear, the log position it was posted at; the
//   Worker takes a bundle only there, so one shown elsewhere was moved and
//   the device waits rather than read past it.
// - a member reads the commit if it is for its own epoch: an older one is
//   its own read back, a newer one junk (every commit before it was read),
//   refused. The commit's tag names the place in the record and names log it
//   was made at; the group after it must hold only ways of accounts given
//   the set there, each leaf's signature key its credential. A commit that
//   fails is refused and the log read on past it: every honest device judges
//   it alike. A place the device does not hold yet waits.
// - keys are named by record epoch and generation (wire::KeyId): the first
//   commit of a record epoch, and every commit that removes a leaf (a way
//   revoked, an account gone), starts the next key, an MLS exporter secret,
//   so whoever it removed never derives it. Other commits keep the key.
// - someone not in the group joins from a Welcome for one of its packages,
//   checked the same way against the keys message's tag, and takes the older
//   keys that message carries.
// After reading, a member commits when the group differs from the newest
// record (someone to add or remove) or the set has moved to a new epoch, at
// the end of the log as it read it; the Worker takes it only there.

use crate::net::{Mls, Posted};
use crate::truth::Truth;
use crate::wire::{Bundle, KeyId, KeysMsg, Tag};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use commonty_accounts::transport::Transport;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::access::{keys_for, Where};
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::mls::{group_id, place_bytes, place_from, private_head};
use openmls::prelude::tls_codec::{Deserialize as _, Serialize as _};
use openmls::prelude::*;
use openmls_rust_crypto::OpenMlsRustCrypto;
use openmls_traits::signatures::{Signer, SignerError};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use zeroize::Zeroizing;

pub const CIPHERSUITE: Ciphersuite = Ciphersuite::MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519;
pub const KEY_LABEL: &str = "commonty key set v1";
// packages kept published besides the last resort
const PACKAGES: u64 = 4;
// commits tried in one sync when others keep landing first
const TRIES: usize = 4;
// refusals reported from one sync, at most
const MAX_REFUSED: usize = 256;

struct WaySigner<'a>(&'a dyn Speaker);

impl Signer for WaySigner<'_> {
    fn sign(&self, payload: &[u8]) -> Result<Vec<u8>, SignerError> {
        Ok(self.0.sign(payload).to_vec())
    }

    fn signature_scheme(&self) -> SignatureScheme {
        SignatureScheme::ED25519
    }
}

fn create_config() -> MlsGroupCreateConfig {
    MlsGroupCreateConfig::builder()
        .ciphersuite(CIPHERSUITE)
        .use_ratchet_tree_extension(true)
        .wire_format_policy(PURE_CIPHERTEXT_WIRE_FORMAT_POLICY)
        .build()
}

fn join_config() -> MlsGroupJoinConfig {
    MlsGroupJoinConfig::builder()
        .use_ratchet_tree_extension(true)
        .wire_format_policy(PURE_CIPHERTEXT_WIRE_FORMAT_POLICY)
        .build()
}

fn context(record: &Key, at: &Where, id: KeyId) -> Vec<u8> {
    let mut c = record.to_vec();
    c.extend_from_slice(&place_bytes(at));
    c.extend_from_slice(&id.0.to_be_bytes());
    c.extend_from_slice(&id.1.to_be_bytes());
    c
}

// the way a leaf stands for: its credential, which must be its signature key
// every leaf's way, sorted, or None if any leaf is not one: fail closed
fn ways_of(leaves: impl Iterator<Item = Option<Key>>) -> Option<Vec<Key>> {
    let mut ways = leaves.collect::<Option<Vec<Key>>>()?;
    ways.sort();
    ways.dedup();
    Some(ways)
}

fn leaf_way(credential: &Credential, signature_key: &[u8]) -> Option<Key> {
    let b = BasicCredential::try_from(credential.clone()).ok()?;
    let id: Key = b.identity().try_into().ok()?;
    (signature_key == id.as_slice()).then_some(id)
}

// every leaf a way given the set, each way once
fn members_ok(group: &MlsGroup, allowed: &BTreeSet<Key>) -> bool {
    let mut seen = BTreeSet::new();
    group.members().all(|m| match leaf_way(&m.credential, &m.signature_key) {
        Some(w) => allowed.contains(&w) && seen.insert(w),
        None => false,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetState {
    // the set's key for the record's epoch is held
    Ready(u64),
    // not yet: why
    Waiting(String),
}

#[derive(Clone, Debug, Default)]
pub struct Synced {
    pub sets: Vec<(Where, SetState)>,
    // bundles refused, as (group, sequence, why)
    pub refused: Vec<(Key, u64, String)>,
}

#[derive(Clone, Debug)]
struct Group {
    record: Key,
    at: Where,
    // the next log entry to read
    next: u64,
    // the last commit taken
    tag: Option<Tag>,
    // by record epoch and generation (wire::KeyId)
    keys: BTreeMap<KeyId, Zeroizing<[u8; 32]>>,
    // ways the log last said are too far behind, to be added again
    behind: BTreeSet<Key>,
    // a joiner that found the log's start gone, until it asks to be added
    lost: bool,
    // evicted entries read past since the last commit taken
    gap: u64,
    // a commit at this device's epoch that would not apply, since the last
    // taken, at the place of one of its own: lost before it saved
    stuck: bool,
    // this device's last commit of its own: (MLS epoch it was made at, log
    // position), kept before it was posted
    own: Option<(u64, u64)>,
}

enum Step {
    Next,
    Wait(String),
    // an entry the Worker evicted to make room (mls.rs)
    Evicted,
    // a commit past this device's epoch after an evicted entry: what it
    // missed was real
    Missing,
}

type Snapshot = HashMap<Vec<u8>, Vec<u8>>;

// keeps a saved ring (`KeyRing::save`) sealed at rest
pub type Persist = Arc<dyn Fn(Zeroizing<Vec<u8>>) -> Result<(), String> + Send + Sync>;

pub struct KeyRing {
    owner: Key,
    account: Key,
    way: Arc<dyn Speaker>,
    provider: OpenMlsRustCrypto,
    groups: BTreeMap<Key, Group>,
    // called with the ring as saved just before this device posts a commit
    // of its own, so a crash after cannot lose the mark of it
    persist: Option<Persist>,
}

impl KeyRing {
    // `owner`: the fleet's key; `account` and `way`: whose device this is,
    // and its way key, which signs everything it says in MLS
    pub fn new(owner: Key, account: Key, way: Arc<dyn Speaker>) -> KeyRing {
        KeyRing {
            owner,
            account,
            way,
            provider: OpenMlsRustCrypto::default(),
            groups: BTreeMap::new(),
            persist: None,
        }
    }

    // where the ring is kept just before each commit of its own goes out
    pub fn set_persist(&mut self, p: Persist) {
        self.persist = Some(p);
    }

    pub fn way(&self) -> Key {
        self.way.public()
    }

    fn net<'a>(&'a self, t: &'a dyn Transport) -> Mls<'a> {
        Mls {
            t,
            owner: self.owner,
            account: self.account,
            way: self.way.as_ref(),
        }
    }

    fn credential(&self) -> CredentialWithKey {
        let me = self.way.public();
        CredentialWithKey {
            credential: BasicCredential::new(me.to_vec()).into(),
            signature_key: me.to_vec().into(),
        }
    }

    fn snapshot(&self) -> Snapshot {
        self.provider.storage().values.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn restore(&self, s: Snapshot) {
        *self.provider.storage().values.write().unwrap_or_else(|e| e.into_inner()) = s;
    }

    fn load(&self, gid: &Key) -> Option<MlsGroup> {
        MlsGroup::load(self.provider.storage(), &GroupId::from_slice(gid)).ok().flatten()
    }

    /// The ways in this device's MLS group for a set now: everyone who holds
    /// its newest key (adds keep the key, removals start the next one).
    /// None when the group is not here, or when any leaf is not a way (as
    /// `members_ok` refuses): such a leaf still holds the key, and a list
    /// without it could never be checked against who may read.
    pub fn members(&self, record: &Key, at: &Where) -> Option<Vec<Key>> {
        let group = self.load(&group_id(record, at))?;
        ways_of(group.members().map(|m| leaf_way(&m.credential, &m.signature_key)))
    }

    // the set's newest key for a record epoch, if this device holds it: the
    // one new data is sealed under
    pub fn key(&self, record: &Key, at: &Where, epoch: u64) -> Option<[u8; 32]> {
        self.newest(record, at, epoch).map(|(_, k)| k)
    }

    // the same, with its generation, which a sealed thing names
    pub fn newest(&self, record: &Key, at: &Where, epoch: u64) -> Option<(KeyId, [u8; 32])> {
        let g = self.groups.get(&group_id(record, at))?;
        g.keys.range((epoch, 0)..=(epoch, u64::MAX)).next_back().map(|(id, k)| (*id, **k))
    }

    // the set's key of one generation, to open what was sealed under it
    pub fn key_at(&self, record: &Key, at: &Where, id: KeyId) -> Option<[u8; 32]> {
        self.groups.get(&group_id(record, at))?.keys.get(&id).map(|k| **k)
    }

    // Keeps this way's packages published: a few to be taken one each, and a
    // last resort the Worker never gives away.
    pub fn publish(&mut self, t: &dyn Transport) -> Result<(), String> {
        let net = self.net(t);
        let (count, last) = net.publish(&[], None)?;
        let signer = WaySigner(self.way.as_ref());
        let make = |resort: bool| -> Result<Vec<u8>, String> {
            let mut b = KeyPackage::builder();
            if resort {
                // the extension must be among the leaf's capabilities, or no
                // one can validate the package to add it
                b = b
                    .mark_as_last_resort()
                    .leaf_node_capabilities(Capabilities::builder().extensions(vec![ExtensionType::LastResort]).build());
            }
            let kp = b
                .build(CIPHERSUITE, &self.provider, &signer, self.credential())
                .map_err(|e| format!("no key package: {e:?}"))?;
            kp.key_package().tls_serialize_detached().map_err(|e| format!("{e:?}"))
        };
        let kps = (count..PACKAGES).map(|_| make(false)).collect::<Result<Vec<_>, _>>()?;
        let resort = if last { None } else { Some(make(true)?) };
        if !kps.is_empty() || resort.is_some() {
            // Publishing makes these packages usable by other devices. Keep
            // their private halves before anyone can encrypt a Welcome to
            // them; a crash must not strand the only recovery device.
            if let Some(p) = &self.persist {
                p(self.save())?;
            }
            net.publish(&kps, resort.as_deref())?;
        }
        Ok(())
    }

    // Brings every set of `record` this device's account holds up to the
    // record as `users` checks it now.
    pub fn sync(&mut self, users: &Users, t: &dyn Transport, record: &Key) -> Result<Synced, String> {
        // someone no longer in the record is not let read it: they hold no set
        let chain = match users.access_read(record, &self.account, self.way.as_ref()) {
            Err(e) if e.ends_with("(409): refused: NotHolder") => return Ok(Synced::default()),
            other => other?,
        };
        let names = users.records();
        let mut truth = Truth::new(self.owner, &names, *record, &chain.changes);
        let mut out = Synced::default();
        for set in keys_for(&chain.access, &self.account) {
            let state = self.sync_set(t, &mut truth, record, &set.at, set.epoch, &mut out.refused)?;
            out.sets.push((set.at, state));
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    fn sync_set(
        &mut self,
        t: &dyn Transport,
        truth: &mut Truth,
        record: &Key,
        at: &Where,
        epoch: u64,
        refused: &mut Vec<(Key, u64, String)>,
    ) -> Result<SetState, String> {
        let gid = group_id(record, at);
        self.groups.entry(gid).or_insert_with(|| Group {
            record: *record,
            at: *at,
            next: 0,
            tag: None,
            keys: BTreeMap::new(),
            behind: BTreeSet::new(),
            lost: false,
            gap: 0,
            stuck: false,
            own: None,
        });
        for _ in 0..TRIES {
            if let Step::Wait(why) = self.read_log(t, truth, &gid, refused)? {
                return Ok(SetState::Waiting(why));
            }
            match self.commit_if_needed(t, truth, &gid, epoch, &[])? {
                Some(true) => continue,
                Some(false) => break,
                None => {
                    return Ok(SetState::Waiting("not yet added to the set's group".into()));
                }
            }
        }
        Ok(match self.key(record, at, epoch) {
            Some(_) => SetState::Ready(epoch),
            None => SetState::Waiting("the set's newest epoch is not committed yet".into()),
        })
    }

    fn read_log(
        &mut self,
        t: &dyn Transport,
        truth: &mut Truth,
        gid: &Key,
        refused: &mut Vec<(Key, u64, String)>,
    ) -> Result<Step, String> {
        loop {
            let from = self.groups[gid].next;
            let page = self.net(t).read(gid, from)?;
            if page.count < from {
                return Ok(Step::Wait("the users service's log got shorter".into()));
            }
            self.group_mut(gid).behind = page.behind.iter().copied().collect();
            if from < page.base {
                // what this device needed of the log is gone: a joiner looks
                // for its Welcome in what is kept, and asks to be added if
                // none is there; a member asks now
                if !self.load(gid).is_some_and(|g| g.is_active()) {
                    self.group_mut(gid).next = page.base;
                    self.group_mut(gid).lost = true;
                    continue;
                }
                return self.fall_behind(t, gid, page.count);
            }
            // never past the log's length, whatever a page holds
            let room = page.count.saturating_sub(from) as usize;
            if page.bundles.is_empty() || room == 0 {
                // a device the group holds but cannot read asks at every
                // sync until a Welcome comes
                if self.groups[gid].lost && !self.load(gid).is_some_and(|g| g.is_active()) {
                    let (record, at) = (self.groups[gid].record, self.groups[gid].at);
                    self.net(t).behind(&record, &at)?;
                }
                return Ok(Step::Next);
            }
            for (i, b) in page.bundles.iter().take(room).enumerate() {
                let seq = from + i as u64;
                match self.entry(truth, gid, seq, b, refused)? {
                    Step::Next => self.group_mut(gid).next = seq + 1,
                    Step::Wait(why) => return Ok(Step::Wait(why)),
                    // read past: a member learns at the next commit whether it
                    // was real (that commit is then past its epoch); a joiner
                    // asks to be added if no Welcome comes
                    Step::Evicted => {
                        let member = self.load(gid).is_some_and(|g| g.is_active());
                        let g = self.group_mut(gid);
                        if member {
                            g.gap += 1;
                        } else {
                            g.lost = true;
                        }
                        g.next = seq + 1;
                    }
                    Step::Missing => return self.fall_behind(t, gid, page.count),
                }
            }
        }
    }

    // what this member needed of the log is gone: it asks to be removed and
    // added again, and reads on from the log's end
    fn fall_behind(&mut self, t: &dyn Transport, gid: &Key, count: u64) -> Result<Step, String> {
        if let Some(mut old) = self.load(gid) {
            let _ = old.delete(self.provider.storage());
        }
        let (record, at) = (self.groups[gid].record, self.groups[gid].at);
        self.net(t).behind(&record, &at)?;
        let g = self.group_mut(gid);
        g.next = count;
        // it keeps asking at every sync until a Welcome comes
        g.lost = true;
        g.gap = 0;
        g.stuck = false;
        Ok(Step::Wait("too far behind the group: asked to be added again".into()))
    }

    fn group_mut(&mut self, gid: &Key) -> &mut Group {
        self.groups.get_mut(gid).expect("a group being synced is kept")
    }

    // one log entry
    fn entry(
        &mut self,
        truth: &mut Truth,
        gid: &Key,
        seq: u64,
        b: &[u8],
        refused: &mut Vec<(Key, u64, String)>,
    ) -> Result<Step, String> {
        let mut refuse = |why: &str| {
            if refused.len() < MAX_REFUSED {
                refused.push((*gid, seq, why.to_string()))
            }
        };
        if b.is_empty() {
            return Ok(Step::Evicted);
        }
        let Some(bundle) = Bundle::decode(b) else {
            refuse("not a bundle");
            return Ok(Step::Next);
        };
        let Some(mut group) = self.load(gid).filter(|g| g.is_active()) else {
            return self.join(truth, gid, seq, &bundle, &mut refuse);
        };
        let msg = match MlsMessageIn::tls_deserialize_exact(&bundle.commit).map(|m| m.try_into_protocol_message()) {
            Ok(Ok(m)) if m.group_id().as_slice() == gid.as_slice() => m,
            _ => {
                refuse("not a message of this group");
                return Ok(Step::Next);
            }
        };
        // the position its sender posted it at, in the clear: the Worker
        // takes a bundle only there, so one shown anywhere else was moved
        // by the Worker, and nothing after it is read until it is in place
        let Some(said) = private_head(&bundle.commit).and_then(|(_, aad)| Tag::parse(aad)) else {
            refuse("a commit without its place in the record");
            return Ok(Step::Next);
        };
        if said.after != seq {
            return Ok(Step::Wait(format!("entry {seq} is out of its place in the group's log")));
        }
        let (theirs, mine) = (msg.epoch().as_u64(), group.epoch().as_u64());
        if theirs < mine {
            // a group started anew (its key's generation is its position):
            // a member that was still in the old one joins it from its
            // Welcome
            if said.starts && said.gen == said.after && said.after > 0 && bundle.welcome.is_some() {
                return self.join(truth, gid, seq, &bundle, &mut refuse);
            }
            // this device's own, read back
            return Ok(Step::Next);
        }
        if theirs > mine {
            // after evicted entries, a commit as far past this device's
            // epoch as they were many: they were commits it needed (junk
            // claiming as much only gets this device added again)
            let gap = self.groups[gid].gap;
            if gap > 0 && theirs - mine <= gap {
                return Ok(Step::Missing);
            }
            // after a commit at its own epoch that would not apply, the next
            // epoch's: that one was this device's own, lost before it saved
            // (it cannot read its own commits); it asks to be added again
            if self.groups[gid].stuck && theirs == mine + 1 {
                return Ok(Step::Missing);
            }
            // every commit in its place before it was read, so nobody
            // honest made this one: junk a holder posted
            refuse("a commit for an epoch the group has not reached");
            return Ok(Step::Next);
        }
        let snap = self.snapshot();
        let processed = match group.process_message(&self.provider, msg) {
            Ok(p) => p,
            Err(_) => {
                self.restore(snap);
                // not a commit this device can read: perhaps it was left on a
                // branch others refused, and the bundle welcomes it back
                if bundle.welcome.is_some() {
                    let step = self.join(truth, gid, seq, &bundle, &mut refuse)?;
                    if !self.load(gid).is_some_and(|g| g.is_active()) || matches!(step, Step::Wait(_)) {
                        return Ok(step);
                    }
                }
                // only its own commit, by the mark it kept before posting,
                // makes it think it lost something; junk changes nothing
                if self.groups[gid].own == Some((theirs, seq)) {
                    self.group_mut(gid).stuck = true;
                }
                refuse("a commit that does not apply");
                return Ok(Step::Next);
            }
        };
        let aad = processed.aad().to_vec();
        let ProcessedMessageContent::StagedCommitMessage(staged) = processed.into_content() else {
            self.restore(snap);
            refuse("not a commit");
            return Ok(Step::Next);
        };
        let Some(tag) = Tag::parse(&aad) else {
            self.restore(snap);
            refuse("a commit without its place in the record");
            return Ok(Step::Next);
        };
        let g = &self.groups[gid];
        let (record, at) = (g.record, g.at);
        if g.tag.is_some_and(|p| !tag.follows(&p)) {
            self.restore(snap);
            refuse("a commit judged at an older place than the last");
            return Ok(Step::Next);
        }
        let (epoch, allowed) = match truth.holders(tag.record, tag.names, &at) {
            Ok(Some(h)) => h,
            Ok(None) => {
                self.restore(snap);
                return Ok(Step::Wait("the record or names log the commit names is not here yet".into()));
            }
            Err(e) => {
                self.restore(snap);
                refuse(&e);
                return Ok(Step::Next);
            }
        };
        if epoch != tag.epoch {
            self.restore(snap);
            refuse("a commit for an epoch the record does not give there");
            return Ok(Step::Next);
        }
        // the key it starts, if any, follows from what it does: a new
        // epoch, or a leaf removed, starts the next key; nothing else does
        let removes = staged.remove_proposals().next().is_some();
        let want = Tag::next(g.tag.as_ref(), tag.record, tag.names, tag.epoch, removes, seq);
        if want != tag {
            self.restore(snap);
            refuse("a commit naming a key it does not start");
            return Ok(Step::Next);
        }
        if group.merge_staged_commit(&self.provider, *staged).is_err() {
            self.restore(snap);
            refuse("a commit that does not merge");
            return Ok(Step::Next);
        }
        if !group.is_active() {
            // removed; and added again in the same commit (a way that fell
            // behind): it joins from the Welcome
            if bundle.welcome.is_some() {
                let step = self.join(truth, gid, seq, &bundle, &mut refuse)?;
                if self.load(gid).is_some_and(|g| g.is_active()) {
                    return Ok(step);
                }
            }
            // removed: the keys held so far stay
            self.group_mut(gid).tag = Some(tag);
            return Ok(Step::Next);
        }
        if !members_ok(&group, &allowed) {
            self.restore(snap);
            refuse("a commit leaving someone in the group the record does not give the set to");
            return Ok(Step::Next);
        }
        // only a commit that starts a key gives it: the group's own,
        // whatever anyone offers; a later commit's key is the one it keeps
        let own = if tag.starts {
            let k = group
                .export_secret(self.provider.crypto(), KEY_LABEL, &context(&record, &at, tag.id()), 32)
                .map_err(|e| format!("no exporter secret: {e:?}"))?;
            Some(<[u8; 32]>::try_from(k).map_err(|_| "an exporter secret of the wrong size")?)
        } else {
            None
        };
        // its keys message must open and agree, or a joiner it adds could
        // never take its keys: the whole commit is refused
        let Some(msg) = self.open_keys(&mut group, &bundle.keys, &tag) else {
            self.restore(snap);
            refuse("a commit whose keys message does not open or agree");
            return Ok(Step::Next);
        };
        let g = self.group_mut(gid);
        let wrong = |(id, k): &(KeyId, [u8; 32])| {
            *id > tag.id() || g.keys.get(id).is_some_and(|h| **h != *k) || (*id == tag.id() && own.is_some_and(|o| o != *k))
        };
        if msg.keys.iter().any(wrong) {
            self.restore(snap);
            refuse("a commit whose keys message does not open or agree");
            return Ok(Step::Next);
        }
        let g = self.group_mut(gid);
        g.tag = Some(tag);
        g.gap = 0;
        g.stuck = false;
        if let Some(k) = own {
            g.keys.insert(tag.id(), Zeroizing::new(k));
        }
        for (id, k) in &msg.keys {
            g.keys.entry(*id).or_insert_with(|| Zeroizing::new(*k));
        }
        Ok(Step::Next)
    }

    // the keys message of a bundle, opened in the epoch its commit started,
    // with the commit's own tag
    fn open_keys(&self, group: &mut MlsGroup, keys: &[u8], tag: &Tag) -> Option<KeysMsg> {
        let m = MlsMessageIn::tls_deserialize_exact(keys).ok()?.try_into_protocol_message().ok()?;
        let p = group.process_message(&self.provider, m).ok()?;
        let ProcessedMessageContent::ApplicationMessage(a) = p.into_content() else {
            return None;
        };
        KeysMsg::decode(&a.into_bytes()).filter(|msg| msg.tag == *tag)
    }

    // a Welcome for one of this way's packages, if the bundle has one: the
    // group joined is checked like a commit, at its keys message's tag
    fn join(&mut self, truth: &mut Truth, gid: &Key, seq: u64, bundle: &Bundle, refuse: &mut dyn FnMut(&str)) -> Result<Step, String> {
        let Some(w) = &bundle.welcome else {
            return Ok(Step::Next);
        };
        let Some(welcome) = MlsMessageIn::tls_deserialize_exact(w).ok().and_then(|m| match m.extract() {
            MlsMessageBodyIn::Welcome(w) => Some(w),
            _ => None,
        }) else {
            refuse("a Welcome that is not one");
            return Ok(Step::Next);
        };
        let snap = self.snapshot();
        if let Some(mut old) = self.load(gid) {
            let _ = old.delete(self.provider.storage());
        }
        let joined = StagedWelcome::new_from_welcome(&self.provider, &join_config(), welcome, None)
            .and_then(|s| s.into_group(&self.provider));
        let mut group = match joined {
            Ok(g) if g.group_id().as_slice() == gid.as_slice() => g,
            // not for this device
            _ => {
                self.restore(snap);
                return Ok(Step::Next);
            }
        };
        let keys = MlsMessageIn::tls_deserialize_exact(&bundle.keys)
            .ok()
            .and_then(|m| m.try_into_protocol_message().ok())
            .and_then(|m| group.process_message(&self.provider, m).ok())
            .and_then(|p| match p.into_content() {
                ProcessedMessageContent::ApplicationMessage(a) => KeysMsg::decode(&a.into_bytes()),
                _ => None,
            });
        // a Welcome for this device that does not check: refused, and since
        // the group now holds this way, it asks to be added again
        let said = private_head(&bundle.commit).and_then(|(_, aad)| Tag::parse(aad));
        let Some(msg) = keys.filter(|m| said == Some(m.tag)) else {
            self.restore(snap);
            self.group_mut(gid).lost = true;
            refuse("a Welcome without its keys");
            return Ok(Step::Next);
        };
        let at = self.groups[gid].at;
        if msg.tag.after != seq {
            self.restore(snap);
            return Ok(Step::Wait(format!("entry {seq} is out of its place in the group's log")));
        }
        if self.groups[gid].tag.is_some_and(|p| !msg.tag.follows(&p)) {
            self.restore(snap);
            refuse("a Welcome judged at an older place than the last");
            return Ok(Step::Next);
        }
        let ok = match truth.holders(msg.tag.record, msg.tag.names, &at) {
            Ok(Some((epoch, allowed))) => epoch == msg.tag.epoch && members_ok(&group, &allowed),
            Ok(None) => {
                self.restore(snap);
                return Ok(Step::Wait("the record or names log the Welcome names is not here yet".into()));
            }
            Err(_) => false,
        };
        // the key the commit started is the group's own, derived here;
        // older ones come from its sender, a holder of them there; no key
        // past it is ever taken
        let own = if msg.tag.starts {
            let record = self.groups[gid].record;
            group
                .export_secret(self.provider.crypto(), KEY_LABEL, &context(&record, &at, msg.tag.id()), 32)
                .ok()
                .and_then(|k| <[u8; 32]>::try_from(k).ok())
        } else {
            None
        };
        let g = &self.groups[gid];
        let wrong = |(id, k): &(KeyId, [u8; 32])| {
            *id > msg.tag.id() || g.keys.get(id).is_some_and(|h| **h != *k) || (*id == msg.tag.id() && own.is_some_and(|o| o != *k))
        };
        if !ok || msg.keys.iter().any(wrong) || (msg.tag.starts && own.is_none()) {
            self.restore(snap);
            self.group_mut(gid).lost = true;
            refuse("a Welcome into a group the record does not make");
            return Ok(Step::Next);
        }
        let g = self.group_mut(gid);
        g.tag = Some(msg.tag);
        g.lost = false;
        g.gap = 0;
        g.stuck = false;
        if let Some(k) = own {
            g.keys.insert(msg.tag.id(), Zeroizing::new(k));
        }
        for (id, k) in &msg.keys {
            g.keys.entry(*id).or_insert_with(|| Zeroizing::new(*k));
        }
        Ok(Step::Next)
    }

    // Some(true): a commit landed (or lost a race), read again; Some(false):
    // nothing to do; None: not a member and the group already exists
    fn commit_if_needed(
        &mut self,
        t: &dyn Transport,
        truth: &mut Truth,
        gid: &Key,
        epoch: u64,
        extra: &[Key],
    ) -> Result<Option<bool>, String> {
        // whatever fails on the way leaves the device as it was
        let snap = self.snapshot();
        let before = self.groups[gid].clone();
        let r = self.commit_inner(t, truth, gid, epoch, extra);
        if r.is_err() {
            self.restore(snap);
            self.groups.insert(*gid, before);
        }
        r
    }

    fn commit_inner(
        &mut self,
        t: &dyn Transport,
        truth: &mut Truth,
        gid: &Key,
        epoch: u64,
        extra: &[Key],
    ) -> Result<Option<bool>, String> {
        let me = self.way.public();
        let g = self.groups[gid].clone();
        let (record_len, names_len) = truth.newest();
        let Some((now_epoch, allowed)) = truth.holders(record_len, names_len, &g.at)? else {
            return Ok(Some(false));
        };
        if now_epoch != epoch || !allowed.contains(&me) {
            return Ok(Some(false));
        }
        let signer = WaySigner(self.way.as_ref());
        let snap = self.snapshot();
        let mut restart = false;
        let mut group = match self.load(gid).filter(|g| g.is_active()) {
            Some(group) => group,
            // the first holder starts the group; and when every holder has
            // fallen behind it, nobody is left to add the others again: the
            // first of them by way starts it anew at the log's end
            None if g.next == 0 || (g.behind.contains(&me) && allowed.iter().all(|w| g.behind.contains(w)) && allowed.first() == Some(&me)) => {
                restart = g.next > 0;
                if let Some(mut old) = self.load(gid) {
                    let _ = old.delete(self.provider.storage());
                }
                MlsGroup::new_with_group_id(&self.provider, &signer, &create_config(), GroupId::from_slice(gid), self.credential())
                    .map_err(|e| format!("no group: {e:?}"))?
            }
            None => return Ok(None),
        };
        let mut have = BTreeSet::new();
        let mut removes = Vec::new();
        // a way too far behind is removed and added again, never this one
        let mut readd = Vec::new();
        for m in group.members() {
            match leaf_way(&m.credential, &m.signature_key) {
                Some(w) if allowed.contains(&w) && (w == me || !g.behind.contains(&w)) && have.insert(w) => {}
                Some(w) if allowed.contains(&w) && g.behind.contains(&w) && !readd.iter().any(|(x, _)| *x == w) => {
                    readd.push((w, m.index));
                    removes.push(m.index);
                }
                _ => removes.push(m.index),
            }
        }
        let mut missing: Vec<Key> = allowed.difference(&have).copied().collect();
        missing.extend_from_slice(extra);
        let mut adds = Vec::new();
        if !missing.is_empty() {
            let mut added = BTreeSet::new();
            for (way, kp) in self.net(t).take(&g.record, &g.at, &missing)? {
                let Ok(kp) = KeyPackageIn::tls_deserialize_exact(&kp) else { continue };
                let Ok(kp) = kp.validate(self.provider.crypto(), ProtocolVersion::Mls10) else { continue };
                let leaf = kp.leaf_node();
                if kp.ciphersuite() == CIPHERSUITE
                    && leaf_way(leaf.credential(), leaf.signature_key().as_slice()) == Some(way)
                    && missing.contains(&way)
                    && added.insert(way)
                {
                    adds.push(kp);
                }
            }
        }
        // a way behind is only taken out when it can be put back in
        let mut added_now = BTreeSet::new();
        for kp in &adds {
            if let Some(w) = leaf_way(kp.leaf_node().credential(), kp.leaf_node().signature_key().as_slice()) {
                added_now.insert(w);
            }
        }
        for (w, i) in &readd {
            if !added_now.contains(w) {
                removes.retain(|r| r != i);
            }
        }
        let new_epoch = g.tag.map(|t| t.epoch) != Some(epoch);
        if removes.is_empty() && adds.is_empty() && !new_epoch && g.next > 0 {
            self.restore(snap);
            return Ok(Some(false));
        }
        // a group started anew starts a key no generation before it can
        // have had: generations only ever move one a commit, so none
        // reached this log position yet
        let tag = if restart {
            Tag { record: record_len, names: names_len, epoch, gen: g.next, after: g.next, starts: true }
        } else {
            Tag::next(g.tag.as_ref(), record_len, names_len, epoch, !removes.is_empty(), g.next)
        };
        group.set_aad(tag.bytes());
        let made = group
            .commit_builder()
            .propose_adds(adds)
            .propose_removals(removes)
            .force_self_update(true)
            .load_psks(self.provider.storage())
            .map_err(|e| format!("{e:?}"))?
            .build(self.provider.rand(), self.provider.crypto(), &signer, |_| true)
            .map_err(|e| format!("no commit: {e:?}"))?
            .stage_commit(&self.provider)
            .map_err(|e| format!("no commit: {e:?}"))?;
        let (commit, welcome, _) = made.into_messages();
        group.merge_pending_commit(&self.provider).map_err(|e| format!("{e:?}"))?;
        let mut keys = g.keys.clone();
        if tag.starts {
            let k = group
                .export_secret(self.provider.crypto(), KEY_LABEL, &context(&g.record, &g.at, tag.id()), 32)
                .map_err(|e| format!("no exporter secret: {e:?}"))?;
            keys.insert(tag.id(), Zeroizing::new(k.try_into().map_err(|_| "an exporter secret of the wrong size")?));
        }
        let msg = KeysMsg {
            tag,
            keys: keys.iter().map(|(id, k)| (*id, **k)).collect(),
        };
        let sealed = group
            .create_message(&self.provider, &signer, &msg.encode())
            .map_err(|e| format!("{e:?}"))?;
        let ser = |m: MlsMessageOut| m.tls_serialize_detached().map_err(|e| format!("{e:?}"));
        let bundle = Bundle {
            commit: ser(commit)?,
            welcome: welcome.map(ser).transpose()?,
            keys: ser(sealed)?,
        };
        // the mark of it kept before it goes out
        let made_at = group.epoch().as_u64().saturating_sub(1);
        self.group_mut(gid).own = Some((made_at, g.next));
        // (the MLS state from before the commit: after a crash the device
        // reads its own commit back as one it cannot open)
        if let Some(p) = &self.persist {
            p(self.save_with(snap.clone()))?;
        }
        match self.net(t).post(&g.record, &g.at, g.next, &bundle.encode()) {
            Ok(Posted::At(seq)) if seq != g.next => {
                Err(format!("the users service placed a commit at {seq}, not {}", g.next))
            }
            Ok(Posted::At(seq)) => {
                let gm = self.group_mut(gid);
                gm.next = seq + 1;
                gm.tag = Some(tag);
                gm.keys = keys;
                Ok(Some(true))
            }
            Ok(Posted::Behind(_)) => {
                self.restore(snap);
                Ok(Some(true))
            }
            Err(e) => {
                self.restore(snap);
                Err(e)
            }
        }
    }

    // A member misbehaving, for tests: one commit that also adds `extra`
    // ways, whoever's they are. Every honest device refuses it.
    #[doc(hidden)]
    pub fn commit_adding(&mut self, users: &Users, t: &dyn Transport, record: &Key, at: &Where, extra: &[Key]) -> Result<bool, String> {
        let chain = users.access_read(record, &self.account, self.way.as_ref())?;
        let names = users.records();
        let mut truth = Truth::new(self.owner, &names, *record, &chain.changes);
        let epoch = keys_for(&chain.access, &self.account)
            .iter()
            .find(|k| commonty_accounts_core::access::same_where(&k.at, at))
            .ok_or("this account does not hold the set")?
            .epoch;
        let gid = group_id(record, at);
        let mut refused = Vec::new();
        if let Step::Wait(why) = self.read_log(t, &mut truth, &gid, &mut refused)? {
            return Err(why);
        }
        Ok(self.commit_if_needed(t, &mut truth, &gid, epoch, extra)? == Some(true))
    }

    // A member misbehaving, for tests: a key it claims for a set's epoch,
    // sent with its next commit. Honest devices never take one past the
    // commit's epoch.
    #[doc(hidden)]
    pub fn plant(&mut self, record: &Key, at: &Where, epoch: u64, key: [u8; 32]) {
        if let Some(g) = self.groups.get_mut(&group_id(record, at)) {
            g.keys.insert((epoch, 0), Zeroizing::new(key));
        }
    }

    // Everything this device holds, for it to keep sealed at rest (the
    // app's key store): MLS state, and each set's keys and place in its log.
    pub fn save(&self) -> Zeroizing<Vec<u8>> {
        self.save_with(self.snapshot())
    }

    /// Recovery material only: exporter keys, without a device's MLS private
    /// state or authority to speak as its leaf. The app seals this again with
    /// a dedicated personal-storage-generation key before backing it up.
    pub fn export_keys(&self) -> Zeroizing<Vec<u8>> {
        let groups: Vec<Value> = self.groups.values().map(|g| json!({
            "record": hex::encode(g.record), "place": hex::encode(place_bytes(&g.at)),
            "keys": g.keys.iter().map(|(id, k)| json!([id.0, id.1, hex::encode(**k)])).collect::<Vec<_>>()
        })).collect();
        Zeroizing::new(json!({"owner": hex::encode(self.owner), "account": hex::encode(self.account), "groups": groups}).to_string().into_bytes())
    }

    /// Merge authenticated recovery material. Conflicting known keys reject
    /// the whole archive. A recovered group still has to join/restart through
    /// the live names/access checks before it can be Ready for new writes.
    pub fn import_keys(&mut self, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() > 16 * 1024 * 1024 { return Err("shared recovery archive too large".into()); }
        let bad = || "not this account's shared recovery archive".to_string();
        let value: Value = serde_json::from_slice(bytes).map_err(|_| bad())?;
        if value["owner"] != hex::encode(self.owner) || value["account"] != hex::encode(self.account) { return Err(bad()); }
        let mut groups = self.groups.clone();
        for item in value["groups"].as_array().ok_or_else(bad)? {
            let mut record = [0; 32];
            hex::decode_to_slice(item["record"].as_str().ok_or_else(bad)?, &mut record).map_err(|_| bad())?;
            let place = hex::decode(item["place"].as_str().ok_or_else(bad)?).map_err(|_| bad())?;
            let at = place_from(&place).ok_or_else(bad)?;
            let group = groups.entry(group_id(&record, &at)).or_insert_with(|| Group {
                record, at, next: 0, tag: None, keys: BTreeMap::new(),
                behind: BTreeSet::new(), lost: true, gap: 0, stuck: false, own: None,
            });
            for key in item["keys"].as_array().ok_or_else(bad)? {
                let id = (key[0].as_u64().ok_or_else(bad)?, key[1].as_u64().ok_or_else(bad)?);
                let mut secret = Zeroizing::new([0; 32]);
                hex::decode_to_slice(key[2].as_str().ok_or_else(bad)?, secret.as_mut()).map_err(|_| bad())?;
                if group.keys.get(&id).is_some_and(|old| **old != *secret) { return Err("shared recovery keys disagree".into()); }
                group.keys.insert(id, secret);
            }
        }
        self.groups = groups;
        Ok(())
    }

    fn save_with(&self, snap: Snapshot) -> Zeroizing<Vec<u8>> {
        let storage: Vec<Value> = snap
            .iter()
            .map(|(k, v)| json!([B64.encode(k), B64.encode(v)]))
            .collect();
        let groups: Vec<Value> = self
            .groups
            .values()
            .map(|g| {
                json!({
                    "record": hex::encode(g.record), "place": hex::encode(place_bytes(&g.at)), "next": g.next,
                    "tag": g.tag.map(|t| hex::encode(t.bytes())),
                    "keys": g.keys.iter().map(|(id, k)| json!([id.0, id.1, hex::encode(**k)])).collect::<Vec<_>>(),
                    "own": g.own.map(|(e, p)| json!([e, p])),
                })
            })
            .collect();
        Zeroizing::new(json!({ "storage": storage, "groups": groups }).to_string().into_bytes())
    }

    pub fn load_saved(owner: Key, account: Key, way: Arc<dyn Speaker>, saved: &[u8]) -> Result<KeyRing, String> {
        let bad = || "not a saved key ring".to_string();
        let v: Value = serde_json::from_slice(saved).map_err(|_| bad())?;
        let ring = KeyRing::new(owner, account, way);
        let mut storage = HashMap::new();
        for e in v["storage"].as_array().ok_or_else(bad)? {
            let k = B64.decode(e[0].as_str().ok_or_else(bad)?).map_err(|_| bad())?;
            let val = B64.decode(e[1].as_str().ok_or_else(bad)?).map_err(|_| bad())?;
            storage.insert(k, val);
        }
        ring.restore(storage);
        let mut ring = ring;
        for g in v["groups"].as_array().ok_or_else(bad)? {
            let mut record = [0u8; 32];
            hex::decode_to_slice(g["record"].as_str().ok_or_else(bad)?, &mut record).map_err(|_| bad())?;
            let at = place_from(&hex::decode(g["place"].as_str().ok_or_else(bad)?).map_err(|_| bad())?).ok_or_else(bad)?;
            let tag = match g["tag"].as_str() {
                Some(t) => Some(Tag::parse(&hex::decode(t).map_err(|_| bad())?).ok_or_else(bad)?),
                None => None,
            };
            let mut keys = BTreeMap::new();
            for k in g["keys"].as_array().ok_or_else(bad)? {
                let mut key = Zeroizing::new([0u8; 32]);
                hex::decode_to_slice(k[2].as_str().ok_or_else(bad)?, key.as_mut()).map_err(|_| bad())?;
                keys.insert((k[0].as_u64().ok_or_else(bad)?, k[1].as_u64().ok_or_else(bad)?), key);
            }
            ring.groups.insert(
                group_id(&record, &at),
                Group {
                    record,
                    at,
                    next: g["next"].as_u64().ok_or_else(bad)?,
                    tag,
                    keys,
                    behind: BTreeSet::new(),
                    lost: false,
                    gap: 0,
                    stuck: false,
                    own: g["own"].as_array().and_then(|a| Some((a.first()?.as_u64()?, a.get(1)?.as_u64()?))),
                },
            );
        }
        Ok(ring)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leaf_that_is_not_a_way_fails_the_whole_list() {
        assert_eq!(ways_of([Some([2; 32]), Some([1; 32]), Some([2; 32])].into_iter()), Some(vec![[1; 32], [2; 32]]));
        assert_eq!(ways_of([Some([1; 32]), None, Some([2; 32])].into_iter()), None);
    }

    #[test]
    fn a_malformed_credential_is_not_a_way() {
        let id = [7u8; 32];
        let good: Credential = BasicCredential::new(id.to_vec()).into();
        assert_eq!(leaf_way(&good, &id), Some(id));
        // an identity that is not a 32-byte key, or a leaf signing with another key
        let short: Credential = BasicCredential::new(vec![1, 2, 3]).into();
        assert_eq!(leaf_way(&short, &id), None);
        assert_eq!(leaf_way(&good, &[8u8; 32]), None);
        assert_eq!(ways_of([leaf_way(&good, &id), leaf_way(&short, &id)].into_iter()), None);
    }
}
