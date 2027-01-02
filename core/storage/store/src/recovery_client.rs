use super::*;
use crate::recovery::{self, Envelope, Snapshot};
use crate::recovery_certificate::{Anchors, keep_together, ASSIGNMENT_NAME, Assignment, Binding, Certificate, Group, Piece, Receipt, RequiredGroup, ProtectionLatchReceipt};
use serde::{Deserialize, Serialize};

const JOURNAL: &str = "recovery-journal";
const POLICY: &str = "recovery-protected";
const ACK: &str = "recovery-ack";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protection {
    BestEffort,
    // a box of the account could not be asked, and nothing signed settles it
    Unknown,
    Established,
}

// whether some of a file's chunks have no place known yet (arrival.rs): its
// device named it before sending it, as a shared catalog names every file and
// only the places of chunks already stored
fn coming(cat: &Catalog, content: &Hash) -> bool {
    cat.manifests.get(content).is_some_and(|refs| refs.iter().any(|r| !cat.chunks.get(&r.id).is_some_and(|l| cat.bundles.contains_key(&l.bundle))))
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ProtectionStatus {
    pub established: bool,
    pub current_protected: bool,
    /// files another device has listed and not finished sending: the rest is
    /// protected without them, and they once they arrive
    pub on_their_way: usize,
    pub pending: bool,
    pub granted_bytes:u64,
    pub charged_bytes:u64,
    pub capacity_unavailable:usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct VerificationStatus {
    pub checked_at: u64,
    pub checked_versions: usize,
    pub cursor: usize,
    pub success: bool,
    pub last_success: u64,
    pub skipped: bool,
    #[serde(default)]
    pub pending: bool,
}

#[derive(Clone, Serialize, Deserialize, Default)]
struct Homes {
    homes: BTreeMap<u64, (String, String)>,
    signer: String,
    signature: String,
    // which pinning this is, counted by the owner's devices: the newest a
    // device has seen wins (absent in pins from before it was counted)
    #[serde(default, skip_serializing_if = "is_zero")]
    seq: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

// where the owner's signed home pins are kept on each box, for the owner's
// other devices
const HOMES_NAME: &str = "recovery/homes";
// pins numbered further past a device's own than this are not taken: one
// pinning a box, a few hundred boxes over a fleet's life
const MOST_PIN_JUMP: u64 = 1 << 16;
// the highest pin number this device ever took or made
const PIN_FLOOR: &str = "recovery-homes-floor";

// whether these are home pins at all, whoever signed them
fn is_pins(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Homes>(bytes).is_ok()
}

fn home_message(h: &Homes) -> Result<Vec<u8>, Error> {
    let mut h = h.clone(); h.signature.clear();
    let mut out = b"commonty recovery home pins v1\0".to_vec();
    out.extend(serde_json::to_vec(&h).map_err(|_| Error::Corrupt("home pins"))?);
    Ok(out)
}

#[derive(Default)]
pub(super) struct RecoveryFacts {
    /// per stripe as signed: the copies read and found right
    pieces: HashMap<Hash,Vec<PieceFact>>,
    requirements: HashMap<Hash,RequiredGroup>,
    plaintext: HashSet<Hash>,
    /// metadata chunks a box (by its key) has answered for
    chunks: HashSet<(Hash,Hash)>,
    /// certificates looked through for protection witnesses
    certificates: HashSet<String>,
    records: BTreeMap<String,Arc<Record>>,
    /// every metadata chunk a record of this session has needed
    required: HashSet<Hash>,
    bytes: usize,
    key_state:Option<Hash>,
    /// what this device's last commit proved has been taken up
    primed: bool,
}
// The facts are a cache: past this many bytes they start again
const FACT_BYTES:usize=if cfg!(test) {1<<20} else {128<<20};
/// A copy read and found right: which piece, where, by whose key, its digest
#[derive(Clone)]
struct PieceFact {piece:u64,place:u64,authority:Hash,digest:Hash}
impl RecoveryFacts {
    fn charge(&mut self,bytes:usize) {
        if self.bytes.saturating_add(bytes)>FACT_BYTES {
            self.pieces=HashMap::new();self.requirements=HashMap::new();self.plaintext=HashSet::new();self.chunks=HashSet::new();self.bytes=0;
        }
        self.bytes+=bytes;
    }
    fn note_piece(&mut self,key:Hash,fact:PieceFact) {
        self.charge(size_of::<PieceFact>()+48);
        let known=self.pieces.entry(key).or_default();
        known.retain(|f|(f.piece,f.place)!=(fact.piece,fact.place));
        known.push(fact);
    }
    fn note_group(&mut self,key:Hash,group:RequiredGroup) {
        self.charge(group.digests.len()*32+160);
        self.requirements.insert(key,group);
    }
}

const ANCHORS:&str="recovery-bootstrap-anchors";
/// What this device holds of the account's `Anchors`, and since when it has
/// not reached which of them.
#[derive(Default,PartialEq,Serialize,Deserialize)]
struct BootstrapPins {anchors:Option<Anchors>,away:Vec<(u64,u64)>}

// `have` filled up from `live`, homes not there yet first
fn more(have:&[Binding],live:&[Binding])->Vec<Binding> {
    let mut set=have.to_vec();
    while set.len()<Anchors::MOST {
        let Some(next)=live.iter().filter(|b|!set.iter().any(|h|h.authority==b.authority || h.place==b.place))
            .min_by_key(|b|(set.iter().filter(|h|h.home==b.home).count(),b.authority)) else {break};
        set.push(next.clone());
    }
    set
}

fn witnessed(anchors:&Anchors,witnesses:&[ProtectionLatchReceipt])->bool {
    anchors.quorum(|a|witnesses.iter().any(|w|w.authority==a.authority))
}

// Old saves brought under the protection, kept over restarts: each with the
// boxes it was brought under. It stands while those boxes are there, so a box
// off for an hour does not have every old save gone through again
#[derive(Clone,Default,Serialize,Deserialize)]
struct Brought {
    key_state:Option<Hash>,
    seen:BTreeMap<u64,(LivePlace,u64)>,
    sets:Vec<Vec<LivePlace>>,
    // final certificates are out
    done:BTreeMap<String,usize>,
    // pinned and certified; the final certificate waits for the others
    staged:BTreeMap<String,(usize,String)>,
}
#[derive(Clone,PartialEq,Eq,Serialize,Deserialize)]
struct LivePlace {place:u64,home:u64,region:u64,authority:Hash}
const BROUGHT:&str="recovery-brought";
const STAGED:&str="recovery-staged";
// the last commit's certificate, for what it proved (take_up_last_commit)
const LAST_CERTIFICATE:&str="recovery-last-certificate";
// a box that has not answered for this long no longer counts
const AWAY:u64=24*3600;
impl Brought {
    // the boxes that count now, and their index in `sets`
    fn live(&mut self,client:&Client,places:&[Place],now:u64)->usize {
        for p in places.iter().filter(|p|p.up) {
            let Some(authority)=client.stores.get(&p.id).and_then(|s|s.authority_key().ok()) else {continue};
            self.seen.insert(p.id,(LivePlace{place:p.id,home:p.home,region:p.region,authority},now));
        }
        self.seen.retain(|id,(was,at)|places.iter().any(|p|p.id==*id && p.home==was.home && p.region==was.region) && now.saturating_sub(*at)<AWAY);
        let set:Vec<_>=self.seen.values().map(|(p,_)|p.clone()).collect();
        self.sets.iter().position(|s|*s==set).unwrap_or_else(||{self.sets.push(set);self.sets.len()-1})
    }
    fn stands(&self,under:usize,live:usize)->bool {
        under==live || self.sets.get(under).zip(self.sets.get(live)).is_some_and(|(was,is)|was.iter().all(|p|is.contains(p)))
    }
    fn is_done(&self,name:&str,live:usize)->bool {self.done.get(name).is_some_and(|u|self.stands(*u,live))}
    fn is_staged(&self,name:&str,live:usize)->Option<&str> {
        self.staged.get(name).filter(|(u,_)|self.stands(*u,live)).map(|(_,c)|c.as_str())
    }
    // only what is still there, and only the sets still named
    fn tidy(&mut self,names:&BTreeSet<String>,live:usize) {
        self.done.retain(|n,_|names.contains(n));
        self.staged.retain(|n,_|names.contains(n));
        let used:BTreeSet<usize>=self.done.values().copied().chain(self.staged.values().map(|s|s.0)).chain([live]).collect();
        let new:BTreeMap<usize,usize>=used.iter().enumerate().map(|(i,u)|(*u,i)).collect();
        self.sets=used.iter().map(|u|self.sets[*u].clone()).collect();
        for u in self.done.values_mut() {*u=new[u];}
        for (u,_) in self.staged.values_mut() {*u=new[u];}
    }
}
// how many older saves one plaintext sample draws from, and about how many
// versions it lists
const SAMPLED:usize=32;
const SAMPLED_VERSIONS:usize=1<<18;
// how long a sync spends on a ciphertext verification batch before it
// leaves the rest for the next
const VERIFY_SLICE:std::time::Duration=std::time::Duration::from_secs(1);
const AUX_MANIFEST_SUFFIX:&str=".manifest";
const AUX_MANIFEST_DOMAIN:&[u8]=b"commonty recovery auxiliary manifest v1\0";
fn aux_manifest_name(device:&[u8;32])->String{format!("shared-keys/{}{AUX_MANIFEST_SUFFIX}",hex::encode(device))}
/// One flat entry under shared-keys/: no further '/', '.', '..' or control bytes.
pub(crate) fn auxiliary_name_ok(name:&str)->bool {
    name.strip_prefix("shared-keys/").is_some_and(|rest|!rest.is_empty() && rest!="." && rest!=".." && !rest.contains(['/','\\','\0']))
}
/// A device's signed list of its auxiliary archives and their exact digests.
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct AuxiliaryManifest {signer:[u8;32],sequence:u64,entries:BTreeMap<String,[u8;32]>,signature:Vec<u8>}
impl AuxiliaryManifest {
    fn message(&self)->Result<Vec<u8>,Error>{
        let mut unsigned=AuxiliaryManifest{signer:self.signer,sequence:self.sequence,entries:self.entries.clone(),signature:vec![]};
        unsigned.signature.clear();let mut out=AUX_MANIFEST_DOMAIN.to_vec();
        out.extend(crate::recovery::bounded_json(&unsigned,recovery::MAX_ENVELOPE/8)?);Ok(out)
    }
    fn verified(bytes:&[u8],device:&[u8;32],signers:&crate::keys::Signers)->Option<Self>{
        let manifest:Self=serde_json::from_slice(bytes).ok()?;
        let signature=<[u8;64]>::try_from(manifest.signature.as_slice()).ok()?;
        (manifest.signer==*device && signers.accepts(device) && crate::keys::verify(device,&manifest.message().ok()?,&signature)
            && manifest.entries.keys().all(|n|auxiliary_name_ok(n) && !n.ends_with(AUX_MANIFEST_SUFFIX))).then_some(manifest)
    }
}


struct Checked {
    dependencies: HashMap<u64, Vec<(String, Hash)>>,
    holders: BTreeMap<Hash, Vec<Holder>>,
    rebuildable: bool,
    home_safe: bool,
}

#[derive(Serialize,Deserialize)]
struct RecordSummary {
    envelope:Envelope,
    retained:BTreeSet<String>,
    state:Hash,
}
#[derive(Serialize,Deserialize)]
struct SignedSummary {name:String,summary:RecordSummary,signature:Vec<u8>}
fn snapshot_state(snapshot:&Snapshot)->Result<Hash,Error> {
    let mut hash=blake3::Hasher::new();hash.update(&quiet_hash(&snapshot.catalog));
    hash.update(&snapshot.account.encode());hash.update(&snapshot.ring.encode());
    hash.update(&serde_json::to_vec(&snapshot.auxiliary).map_err(|_|Error::Corrupt("recovery state"))?);
    Ok(*hash.finalize().as_bytes())
}

struct Record {
    name: String,
    path: PathBuf,
    envelope: Envelope,
    retained: BTreeSet<String>,
    state:Hash,
}
impl Record {
    fn bytes(&self) -> Result<Vec<u8>, Error> {
        let bytes=recovery::read_envelope(&self.path)?;
        if recovery::name(&bytes)!=self.name {return Err(Error::Tampered("local immutable recovery journal"));}
        Ok(bytes)
    }
    fn snapshot(&self,client:&Client)->Result<Snapshot,Error> {
        let bytes=self.bytes()?;
        Envelope::open_member_with(&bytes,&client.ring,&|part|client.recovery_metadata_chunk(part))
            .or_else(|_|Envelope::open_device_with(&bytes,client.device.as_ref(),&|part|client.recovery_metadata_chunk(part)))
    }
}

// what a stripe's facts are kept under: what its pieces are, not where they
// are listed to be (each fact names its own place)
fn stripe_fact(st:&Stripe)->Hash {
    let mut hash=blake3::Hasher::new();hash.update(&st.bundle);hash.update(&st.k.to_le_bytes());hash.update(&st.m.to_le_bytes());
    for f in &st.fingerprints {hash.update(f.as_ref());}
    for r in &st.roots {hash.update(r.as_ref());}
    *hash.finalize().as_bytes()
}
// a version as restored and found right: its content, and all it is opened by
fn version_fact(snapshot:&Snapshot,ring:&[u8],v:&Version)->Hash {
    let mut hash=blake3::Hasher::new();hash.update(&v.content);hash.update(&v.size.to_le_bytes());hash.update(ring);
    if let Some(refs)=snapshot.catalog.manifests.get(&v.content) {for r in refs.iter() {
        hash.update(&r.id);hash.update(&r.len.to_le_bytes());
        if let Some(loc)=snapshot.catalog.chunks.get(&r.id){hash.update(format!("{loc:?}").as_bytes());}
    }}
    *hash.finalize().as_bytes()
}

// whether assignment `old` says all that `new` would: the same boxes in the
// same places and, where homes count, the same of them together
fn serves(old:&[Binding],new:&[Binding],homes:bool)->bool {
    let (mut there,mut back)=(BTreeMap::new(),BTreeMap::new());
    old.len()==new.len() && old.iter().zip(new).all(|(a,b)|a.same_box(b) && (!homes
        || (*there.entry(a.home).or_insert(b.home)==b.home && *back.entry(b.home).or_insert(a.home)==a.home)))
}

impl Client {
    fn recovery_metadata_chunk(&self,part:&recovery::MetadataChunk)->Result<Vec<u8>,Error> {
        use std::io::Read;
        let name=part.name();
        let valid=|bytes:&[u8]|bytes.len()==part.len as usize && blake3::hash(bytes).as_bytes()==&part.digest;
        if let Ok(file)=File::open(self.dir.join(&name)) {
            let mut bytes=Vec::new();file.take(part.len as u64+1).read_to_end(&mut bytes)?;
            if valid(&bytes){return Ok(bytes);}
        }
        for store in self.stores.values() {
            if let Ok(bytes)=store.get_range(&name,0,part.len as u64+1) {
                if valid(&bytes){atomic_write(&self.dir,&name,&bytes,self.faults.as_deref())?;return Ok(bytes);}
            }
        }
        Err(Error::NotFound(format!("missing recovery metadata chunk {name}")))
    }
    fn recovery_sequence(&self,observed:u64)->Result<u64,Error> {
        let stored=match fs::read_to_string(self.dir.join("recovery-sequence")) {
            Ok(s)=>Some(s.parse::<u64>().map_err(|_|Error::Corrupt("recovery sequence"))?),
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>None,
            Err(e)=>return Err(e.into()),
        };
        let mut last=stored.unwrap_or(0).max(observed);
        if stored.is_none() {if let Ok(entries)=fs::read_dir(self.dir.join(JOURNAL)) {
            for entry in entries {
                let bytes=recovery::read_envelope(&entry?.path())?;
                let (envelope,account)=Envelope::parse(&bytes)?;
                if account.owner==self.owner() {last=last.max(envelope.sequence);}
            }
        }
        }
        let next=last.checked_add(1).ok_or(Error::Refused("recovery sequence exhausted".into()))?;
        atomic_write(&self.dir,"recovery-sequence",next.to_string().as_bytes(),self.faults.as_deref())?;
        Ok(next)
    }

    /// The account's newest home assignment: this device's, or a newer one a
    /// box holds, kept here from then on. And the number the next one goes
    /// above, where it may not stand: another says otherwise under the same
    /// number (two devices made one at once), or a device since removed
    /// signed a higher one. Of such a device only the number counts, for an
    /// honest box that took it goes no lower. A number far above ours is a
    /// box's invention (keeps.rs, `NEAR`)
    fn newest_assignment(&self)->Result<(Option<Assignment>,Option<u64>),Error> {
        let mut newest:Option<Assignment>=kept::read(&self.dir.join("recovery-assignment"))?
            .map(|b|serde_json::from_slice(&b).map_err(|_|Error::Corrupt("recovery assignment"))).transpose()?;
        if let Some(old)=&newest {old.verify(self.owner())?;}
        let near=newest.as_ref().map_or(0,|n|n.epoch).saturating_add(crate::keeps::NEAR);
        let (mut alone,mut taken,mut removed)=(true,false,0);
        for store in self.stores.values() {
            let Ok(bytes)=store.get(ASSIGNMENT_NAME) else {continue};
            let Ok(found)=serde_json::from_slice::<Assignment>(&bytes) else {continue};
            // signed by a device of this account, as it was or as it is now
            if found.epoch>near || found.verify(self.owner()).is_err() {continue;}
            let Ok(then)=Account::decode(&found.account) else {continue};
            if self.account.extends(&then) {
                if !self.account.signers().accepts(&found.signer) {removed=removed.max(found.epoch);continue;}
            } else if !then.extends(&self.account) {continue;}
            match newest.as_ref() {
                Some(n) if found.epoch<n.epoch => {}
                Some(n) if found.epoch==n.epoch => alone&=found.bindings==n.bindings && found.account==n.account,
                _ => {newest=Some(found);alone=true;taken=true;}
            }
        }
        if let Some(n)=newest.as_ref().filter(|_|taken) {
            atomic_write(&self.dir,"recovery-assignment",&serde_json::to_vec(n).unwrap(),self.faults.as_deref())?;
        }
        let same=newest.as_ref().filter(|_|!alone).map(|n|n.epoch);
        let above=Some(removed).filter(|r|*r>=newest.as_ref().map_or(1,|n|n.epoch)).max(same);
        Ok((newest,above))
    }

    fn recovery_assignment(&self,places:&[Place])->Result<Assignment,Error> {
        let (previous,above)=self.newest_assignment()?;
        // Observed homes merge and split (homes.rs): a binding issued before
        // protection promised nothing, so a box's binding follows its home;
        // one issued under it waits for a migration, never best effort
        let established=previous.as_ref().is_some_and(|old|Account::decode(&old.account).map_or(true,|a|a.protected()));
        let mut bindings=Vec::new();
        for p in places.iter().filter(|p|p.up && p.home!=0) {
            let Some(store)=self.stores.get(&p.id) else{continue};
            if !store.retention_capability().unwrap_or(false){continue;}
            let authority=store.authority_key()?;
            let binding=Binding{authority,place:p.id,home:p.home,region:p.region};
            if established && previous.as_ref().is_some_and(|old|old.bindings.iter().any(|b|b.place==p.id && b.authority!=authority)) {
                return Err(Error::Refused("retention authority changed; explicit safe migration required".into()));
            }
            bindings.push(binding);
        }
        // Keep identities of temporarily offline holders in the signed map;
        // failure consumes redundancy, it does not rewrite home assignments.
        if let Some(old)=&previous {for binding in &old.bindings {
            if bindings.iter().any(|b|b.place==binding.place){continue;}
            let mut kept=binding.clone();
            // under protection it goes on in the home of those it shares one with
            if established {
                if let Some(mate)=old.bindings.iter().filter(|m|m.home==binding.home).find_map(|m|bindings.iter().find(|n|n.authority==m.authority)) {kept.home=mate.home;}
            }
            bindings.push(kept);
        }}
        bindings.sort_by_key(|b|b.authority);
        // Two devices may see different homes, or other names for the same:
        // the one that stands is kept where it serves, else each would sign
        // over the other's at every commit. Best effort counts no homes;
        // protection counts which boxes share one, not what it is called
        let counts=established || self.account.protected() || self.can_protect()?;
        if let Some(old)=previous.as_ref().filter(|old|above.is_none() && old.account==self.account.encode() && serves(&old.bindings,&bindings,counts)) {return Ok(old.clone());}
        let epoch=previous.map_or(0,|a|a.epoch).max(above.unwrap_or(0)).checked_add(1).ok_or(Error::Corrupt("home assignment epoch exhausted"))?;
        let assignment=Assignment::issue(epoch,&self.account,bindings,self.device.as_ref())?;
        atomic_write(&self.dir,"recovery-assignment",&serde_json::to_vec(&assignment).unwrap(),self.faults.as_deref())?;
        Ok(assignment)
    }

    fn bootstrap_pins(&self)->Result<BootstrapPins,Error> {
        let pins:BootstrapPins=self.read_checkpoint(ANCHORS);
        // never inferred: pins that do not read are not pins that are not there
        if pins.anchors.is_none() && self.dir.join(ANCHORS).exists() {return Err(Error::Corrupt("bootstrap authority pins"));}
        Ok(pins)
    }

    /// Three witnesses as soon as there are boxes for it, one until then, and
    /// another in the place of one that has not answered for a day.
    fn better_anchors(&self,known:Option<Anchors>,places:&[Place],pins:&mut BootstrapPins)->Result<Anchors,Error> {
        let now=self.now();
        let assignment=self.recovery_assignment(places)?;
        let live:Vec<Binding>=assignment.bindings.into_iter().filter(|b|places.iter().any(|p|p.id==b.place && p.up)
            && self.stores.get(&b.place).is_some_and(|s|s.authority_key().is_ok_and(|k|k==b.authority))).collect();
        let Some(known)=known else {
            let mut set=more(&[],&live);
            if set.len()<Anchors::MOST {set.truncate(1);}
            if set.is_empty() {return Err(Error::Refused("best-effort admission needs a reachable pinned bootstrap authority".into()));}
            return Ok(Anchors::first(&set));
        };
        pins.away.retain(|(place,_)|known.set.iter().any(|b|b.place==*place && !live.iter().any(|l|l.same_box(b))));
        for b in known.set.iter().filter(|b|!live.iter().any(|l|l.same_box(b))) {
            if !pins.away.iter().any(|(place,_)|*place==b.place) {pins.away.push((b.place,now));}
        }
        let gone=|b:&&Binding|pins.away.iter().any(|(place,since)|*place==b.place && now.saturating_sub(*since)>=AWAY);
        let here:Vec<Binding>=known.set.iter().filter(|b|!gone(b)).cloned().collect();
        let set=more(&here,&live);
        // only for a full set, and only where the change itself can stand
        if set.len()<Anchors::MOST || (here.len()==known.set.len() && known.set.len()==Anchors::MOST) {return Ok(known);}
        let next=known.next(set);
        Ok(if next.sound() && next.quorum(|b|live.iter().any(|l|l.same_box(b))) {next} else {known})
    }

    /// Bootstrap is witnessed by pinned authorities, not inferred from missing
    /// remote policy (`Anchors`). Their exact-commit receipts serialize every
    /// early admission against the permanent transition, even for a stale
    /// creator. With `latch`, the commit that protects, they witness that.
    fn bootstrap_policy(&self,places:&[Place],protected:bool,latch:Option<&str>,records:&[Arc<Record>])->Result<(Anchors,Vec<ProtectionLatchReceipt>),Error> {
        let mut pins=self.bootstrap_pins()?;
        let mut anchors=Anchors::newest(pins.anchors.iter().cloned().chain(records.iter().map(|r|r.envelope.anchors())));
        let mut witnesses:Vec<ProtectionLatchReceipt>=match fs::read(self.dir.join("recovery-bootstrap-witnesses")) {
            Ok(bytes)=>serde_json::from_slice(&bytes).map_err(|_|Error::Corrupt("bootstrap protection witnesses"))?,
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Vec::new(),Err(e)=>return Err(e.into()),
        };
        for witness in records.iter().flat_map(|r|&r.envelope.protection_witnesses) {
            if !witnesses.iter().any(|w|w.authority==witness.authority){witnesses.push(witness.clone());}
        }
        // Finalization adds latch proofs to certificates over unchanged staged
        // envelope bytes. A recovered device must be able to find those proofs
        // after the original bootstrap home itself has been lost.
        if anchors.as_ref().is_some_and(|a|!witnessed(a,&witnesses)) {
        for store in self.stores.values() {
            for name in store.list("recovery/certificates/").unwrap_or_default() {
                if self.recovery_facts.lock().unwrap().certificates.contains(&name) {continue;}
                let Some(certificate)=store.get(&name).ok().and_then(|bytes|serde_json::from_slice::<Certificate>(&bytes).ok())else{continue};
                self.recovery_facts.lock().unwrap().certificates.insert(name);
                if certificate.owner!=self.owner() || certificate.verify().is_err(){continue;}
                for witness in certificate.protection_witnesses {
                    if !witnesses.iter().any(|w|w.authority==witness.authority){witnesses.push(witness);}
                }
            }
        }
        }
        if !protected && witnesses.is_empty() {anchors=Some(self.better_anchors(anchors,places,&mut pins)?);}
        let anchors=anchors.unwrap_or_default();
        if !anchors.set.is_empty() {
            pins.anchors=Some(anchors.clone());
            if self.read_checkpoint::<BootstrapPins>(ANCHORS)!=pins {self.write_checkpoint(ANCHORS,&pins)?;}
        }
        let namespace=format!("o/{}",hex::encode(self.owner()));
        for witness in &witnesses {witness.verify(&namespace)?;}
        if !protected && !witnesses.is_empty() {
            self.latch_local()?;
            return Err(Error::Refused("a bootstrap authority has permanently established protection; retry protected admission".into()));
        }
        if let Some(commit)=latch.filter(|_|!anchors.set.is_empty()) {
            let all:BTreeMap<Hash,Binding>=anchors.set.iter().chain(anchors.before.iter().flat_map(|(_,set)|set)).map(|b|(b.authority,b.clone())).collect();
            for anchor in all.values() {
                if witnesses.iter().any(|w|w.authority==anchor.authority){continue;}
                // one that is off is not needed while most are there. It has
                // to hold the commit, and so to know of no newer set
                let Some(store)=self.stores.get(&anchor.place).filter(|s|s.free().is_ok() && s.exists(commit).unwrap_or(false)) else {continue};
                if store.authority_key()?!=anchor.authority {return Err(Error::Tampered("bootstrap authority identity changed"));}
                store.latch_protection("")?;
                let witness:ProtectionLatchReceipt=serde_json::from_slice(&store.protection_receipt("")?)
                    .map_err(|_|Error::Corrupt("bootstrap protection receipt"))?;
                witness.verify(&namespace)?;
                if witness.authority!=anchor.authority {return Err(Error::Tampered("bootstrap protection receipt authority"));}
                witnesses.push(witness);
            }
            if !witnessed(&anchors,&witnesses) {return Err(Error::Refused("protection is pending most of the pinned bootstrap authorities".into()));}
        }
        let witness_bytes=serde_json::to_vec(&witnesses).unwrap();
        if fs::read(self.dir.join("recovery-bootstrap-witnesses")).ok().as_deref()!=Some(witness_bytes.as_slice()) {
            atomic_write(&self.dir,"recovery-bootstrap-witnesses",&witness_bytes,self.faults.as_deref())?;
        }
        Ok((anchors,witnesses))
    }

    fn recovery_piece(&self,stripe:&Stripe,name:&str,budget:Option<&std::cell::Cell<u64>>)->Vec<Vec<u8>> {
        let Some(index)=name.rsplit('.').next().and_then(|i|i.parse::<usize>().ok())else{return vec![]};
        if index>=stripe.n() as usize || name!=piece_name(&stripe.bundle,stripe.k,stripe.m,index as u32)
            || crate::shared::check_stripe(stripe).is_err(){return vec![];}
        let size=stripe.piece_len.saturating_add(piece::header_size_for(stripe.piece_len) as u64);
        for store in self.stores.values() {
            if budget.is_some_and(|b|b.get()<size){if let Some(b)=budget{b.set(0);}return vec![];}
            if let Some(budget)=budget{budget.set(budget.get()-size);}
            let received=std::cell::Cell::new(0u64);
            let read=(||->Result<Vec<u8>,Error>{
                let mut bytes=Vec::with_capacity(size as usize);
                while (bytes.len() as u64)<size {
                    let part=store.get_range(name,bytes.len() as u64,(size-bytes.len() as u64).min(4<<20))?;
                    received.set(received.get().saturating_add(part.len() as u64));
                    if part.is_empty() || part.len() as u64>size-bytes.len() as u64 {return Err(Error::Corrupt("recovery piece range"));}
                    bytes.extend(part);
                }
                recovery::verified_piece(stripe,index,&bytes)?;Ok(bytes)
            })();
            if let Some(budget)=budget {budget.set(budget.get().saturating_add(size.saturating_sub(received.get())));}
            if let Ok(bytes)=read{return vec![bytes];}
        }
        vec![]
    }
    fn recovery_snapshot_piece(&self,snapshot:&Snapshot,name:&str,budget:Option<&std::cell::Cell<u64>>)->Vec<Vec<u8>> {
        snapshot.piece_stripe(name).map_or_else(Vec::new,|(stripe,_)|self.recovery_piece(stripe,name,budget))
    }

    /// What the commit asks of each bundle, and that every version restores: a
    /// bundle not checked before is rebuilt once, as an emergency restore
    /// would, its encoding recomputed and each chunk wanted of it opened.
    fn recovery_requirements(&self,snapshot:&Snapshot,checked:&Checked)->Result<Vec<RequiredGroup>,Error> {
        let ring=snapshot.ring.encode();
        let mut fresh=Vec::new();let mut wanted:BTreeMap<Hash,BTreeMap<Hash,u64>>=BTreeMap::new();
        for v in snapshot.catalog.index.versions.iter().filter(|v| !v.deleted) {
            let fact=version_fact(snapshot,&ring,v);
            if self.recovery_facts.lock().unwrap().plaintext.contains(&fact) {continue;}
            for r in snapshot.catalog.manifests.get(&v.content).ok_or(Error::Corrupt("recovery manifest"))?.iter() {
                let loc=snapshot.catalog.chunks.get(&r.id).ok_or(Error::Corrupt("recovery chunk"))?;
                if wanted.entry(loc.bundle).or_default().insert(r.id,r.len).is_some_and(|l|l!=r.len) {return Err(Error::Corrupt("recovery chunk size"));}
            }
            fresh.push(fact);
        }
        let mut required=Vec::new();
        for id in checked.holders.keys() {
            let st=snapshot.catalog.bundles[id].stripe.as_ref().unwrap();
            let key=stripe_fact(st);
            let chunks=wanted.remove(id);
            let known=self.recovery_facts.lock().unwrap().requirements.get(&key).cloned();
            if let (Some(known),None)=(&known,&chunks) {required.push(known.clone());continue;}
            let bytes=recovery::rebuild(st,&|name|self.recovery_piece(st,name,None))?;
            for (chunk,len) in chunks.iter().flatten() {snapshot.open_from(&bytes,chunk,*len)?;}
            if let Some(known)=known {required.push(known);continue;}
            let (mut fingerprints,mut digests)=(Vec::new(),Vec::new());
            crate::erasure::each_piece(bytes,st.k as usize,st.m as usize,&mut |i,data|{
                let (fingerprint,digest)=piece::digests(id,i as u32,st.k,st.m,data);
                fingerprints.push(fingerprint);digests.push(digest);
            })?;
            if fingerprints!=st.fingerprints {
                return Err(Error::Tampered("reconstructed immutable piece manifest"));
            }
            let group=RequiredGroup{bundle:*id,k:st.k,m:st.m,digests};
            self.recovery_facts.lock().unwrap().note_group(key,group.clone());
            required.push(group);
        }
        // every version's chunks are in the bundles the check went through
        if !wanted.is_empty() {return Err(Error::Corrupt("recovery bundle missing"));}
        let mut facts=self.recovery_facts.lock().unwrap();
        for fact in fresh {facts.charge(48);facts.plaintext.insert(fact);}
        Ok(required)
    }
    /// Pin the owner's physical-home assignment. Worker claims are never a
    /// source of authority for protected admission. Physical truth remains an
    /// explicit owner responsibility; crypto cannot establish an address.
    pub fn pin_recovery_home(&mut self, box_name: &str, region: &str, home: &str) -> Result<(), Error> {
        if region.is_empty() || home.is_empty() || region == locate::UNKNOWN || home == locate::UNKNOWN {
            return Err(Error::Refused("a protected home needs explicit region and home names".into()));
        }
        let place = self.cat.boxes.iter().find(|b| b.name == box_name).ok_or_else(|| Error::NotFound(box_name.into()))?.place;
        // the newest pins another device of the owner made first, so none of
        // theirs is lost
        self.adopt_home_pins();
        // pins whose signer was revoked are replaced, not built on; pins
        // that do not read are neither
        let mut pins = match kept::read(&self.dir.join("recovery-homes"))? {
            Some(bytes) if !is_pins(&bytes) => {
                return Err(Error::Refused("the list of your boxes' homes on this device is damaged, and no box gave it back yet: try again when your boxes are reached".into()));
            }
            Some(bytes) => self.checked_pins(&bytes).unwrap_or_default(),
            None => self.home_pins().unwrap_or_default(),
        };
        pins.homes.insert(place, (region.into(), home.into()));
        self.keeps_protected_homes(&pins)?;
        self.sign_and_share_pins(pins)
    }

    // the pins, numbered above any this device has taken or seen accepted,
    // signed by this device, kept here and put on every box that does not
    // hold newer accepted ones
    fn sign_and_share_pins(&mut self, mut pins: Homes) -> Result<(), Error> {
        // above any accepted pins a box holds, within the bound adopt_home_pins
        // keeps (a copy numbered far ahead is out of range, and replaced)
        let base = self.pinned_seq().max(self.pin_floor());
        let in_range = |h: &Homes| h.seq <= base.saturating_add(MOST_PIN_JUMP);
        let seen = self.stores.values()
            .filter_map(|s| s.get(HOMES_NAME).ok().and_then(|b| self.checked_pins(&b)))
            .filter(|h| in_range(h))
            .map(|h| h.seq).max().unwrap_or(0);
        pins.seq = base.max(seen).max(pins.seq.min(base.saturating_add(MOST_PIN_JUMP)))
            .checked_add(1).ok_or(Error::Corrupt("home pin number exhausted"))?;
        pins.signer = hex(&self.device.public());
        pins.signature.clear();
        pins.signature = hex(&self.device.sign(&home_message(&pins)?));
        let bytes = serde_json::to_vec(&pins).map_err(|_| Error::Corrupt("home pins"))?;
        atomic_write(&self.dir, "recovery-homes", &bytes, self.faults.as_deref())?;
        self.raise_pin_floor(pins.seq)?;
        // the owner's other devices take them from the boxes (adopt_home_pins)
        for store in self.stores.values() {
            if store.get(HOMES_NAME).ok().and_then(|b| self.checked_pins(&b)).is_some_and(|h| h.seq >= pins.seq && in_range(&h)) {
                continue;
            }
            let _ = store.put(HOMES_NAME, &bytes);
        }
        Ok(())
    }

    // the highest pin number this device ever took or made, whoever signed
    // them: box pins below it are a replay, never taken
    fn pin_floor(&self) -> u64 {
        fs::read_to_string(self.dir.join(PIN_FLOOR)).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
    }
    fn raise_pin_floor(&self, seq: u64) -> Result<(), Error> {
        if seq > self.pin_floor() {
            atomic_write(&self.dir, PIN_FLOOR, seq.to_string().as_bytes(), self.faults.as_deref())?;
        }
        Ok(())
    }

    /// Before a revoke, hand-over or take-back changes who signs: the newest
    /// pins the boxes hold, while their signer is still accepted. After it
    /// (`resign_home_pins`): the pins this device holds, signed again by it
    /// when their signer is no longer accepted. Pins a device removed as
    /// hostile (`hostile`, a take-back's removed devices) signed are not
    /// carried over: they are set aside, and the owner pins those homes again.
    pub(crate) fn resign_home_pins(&mut self, extra: &[Key]) -> Result<(), Error> {
        // every device ever taken out as hostile, whatever the caller knows
        let mut hostile = self.hostile_devices();
        hostile.extend(extra.iter().copied());
        self.adopt_home_pins();
        let Some(bytes) = kept::read(&self.dir.join("recovery-homes"))? else { return Ok(()) };
        if self.checked_pins(&bytes).is_some() {
            return Ok(());
        }
        let pins: Homes = serde_json::from_slice(&bytes).map_err(|_| Error::Corrupt("home pins"))?;
        let signer: [u8; 32] = hex::decode(&pins.signer).ok().and_then(|b| b.try_into().ok()).ok_or(Error::Corrupt("home signer"))?;
        let sig: [u8; 64] = hex::decode(&pins.signature).ok().and_then(|b| b.try_into().ok()).ok_or(Error::Corrupt("home signature"))?;
        if !crate::keys::verify(&signer, &home_message(&pins)?, &sig) {
            return Err(Error::Tampered("home assignments"));
        }
        if hostile.contains(&signer) {
            atomic_write(&self.dir, "recovery-homes.unconfirmed", &bytes, self.faults.as_deref())?;
            self.dir.remove(self.dir.join("recovery-homes"))?;
            return Err(Error::Refused("the boxes' homes were pinned by a device taken out of the account: pin each box's home again (protect-home)".into()));
        }
        self.sign_and_share_pins(pins)
    }

    // Once protection is established, no pins may move or drop a pinned
    // home: every place pinned now keeps its value. What is pinned now is
    // this device's pins as verified when taken, or the signed recovery
    // assignment. Pins that are damaged are judged by the assignment alone;
    // either not read refuses, neither there (a device just recovered,
    // nothing pinned yet) keeps nothing
    fn keeps_protected_homes(&self, new: &Homes) -> Result<(), Error> {
        if !self.protection_established() {
            return Ok(());
        }
        let refused = || Error::Refused("a protected home assignment cannot be silently changed; migrate its commitments first".into());
        let pins = kept::read(&self.dir.join("recovery-homes")).map_err(|_| refused())?;
        if let Some(old) = pins.as_ref().and_then(|b| serde_json::from_slice::<Homes>(b).ok()) {
            if old.homes.iter().any(|(p, v)| new.homes.get(p) != Some(v)) {
                return Err(refused());
            }
            return Ok(());
        }
        let Some(bytes) = kept::read(&self.dir.join("recovery-assignment")).map_err(|_| refused())? else {
            // nothing pinned here yet (a device just recovered): nothing to keep
            return if pins.is_none() { Ok(()) } else { Err(refused()) };
        };
        let assignment: Assignment = serde_json::from_slice(&bytes).map_err(|_| refused())?;
        assignment.verify(self.owner()).map_err(|_| refused())?;
        for b in &assignment.bindings {
            match new.homes.get(&b.place) {
                Some((region, home)) if hash64(region) == b.region && hash64(home) == b.home => {}
                _ => return Err(refused()),
            }
        }
        Ok(())
    }

    // the seq of the pins this device holds that a device of the account
    // signed; 0 for none (a revoked signer's pins set no bar)
    fn pinned_seq(&self) -> u64 {
        fs::read(self.dir.join("recovery-homes")).ok()
            .and_then(|b| self.checked_pins(&b))
            .map_or(0, |h| h.seq)
    }

    // pins signed by a device of this account, else none
    fn checked_pins(&self, bytes: &[u8]) -> Option<Homes> {
        let pins: Homes = serde_json::from_slice(bytes).ok()?;
        let signer: [u8; 32] = hex::decode(&pins.signer).ok()?.try_into().ok()?;
        let sig: [u8; 64] = hex::decode(&pins.signature).ok()?.try_into().ok()?;
        (self.account.signers().accepts(&signer) && crate::keys::verify(&signer, &home_message(&pins).ok()?, &sig)).then_some(pins)
    }

    /// The owner's home pins, as another of their devices signed them: taken
    /// from the boxes when newer than this device's, and this device's put
    /// back where a box lacks them. A box can withhold newer pins, never make
    /// up any: only pins a device of the account signed count, numbered at
    /// most MOST_PIN_JUMP past this device's, never moving or dropping a
    /// protected home.
    pub(crate) fn adopt_home_pins(&mut self) {
        // pins below the floor are a replay; the floor never takes part in
        // choosing which boxes are behind (only pins this device holds and
        // the account accepts are ever put)
        let local = match kept::read(&self.dir.join("recovery-homes")) {
            Ok(l) => l,
            // what this device holds is not known now: nothing takes its place
            Err(e) => {
                eprintln!("storage: this device's home pins not read, so left as they are: {e}");
                return;
            }
        };
        let held = local.as_ref().and_then(|b| self.checked_pins(b)).map_or(0, |h| h.seq);
        let floor = held.max(self.pin_floor());
        // damaged here: the boxes' copy of the very same pins mends it
        let damaged = local.as_ref().is_some_and(|b| !is_pins(b));
        // held pins the account no longer accepts (their signer was revoked
        // elsewhere): accepted pins keeping every home they name are a way
        // back, whatever their number
        let unaccepted: Option<Homes> = local.as_ref().filter(|_| held == 0).and_then(|b| serde_json::from_slice(b).ok());
        let keeps_all = |h: &Homes| unaccepted.as_ref().is_some_and(|u| u.homes.iter().all(|(p, v)| h.homes.get(p) == Some(v)));
        let mut newest: Option<(Homes, Vec<u8>)> = None;
        let mut behind = Vec::new();
        for (place, store) in &self.stores {
            match store.get(HOMES_NAME).ok().and_then(|b| self.checked_pins(&b).map(|h| (h, b))) {
                Some((h, b)) if h.seq <= floor.saturating_add(MOST_PIN_JUMP) => {
                    if h.seq < held {
                        behind.push(*place);
                    }
                    if (h.seq > floor || (damaged && h.seq == floor) || keeps_all(&h)) && newest.as_ref().is_none_or(|(n, _)| h.seq > n.seq) {
                        newest = Some((h, b));
                    }
                }
                // none, made up, or numbered past any plausible pinning
                _ => behind.push(*place),
            }
        }
        if let Some((h, bytes)) = newest {
            let aside = local.as_ref().filter(|_| damaged).map(|b| kept::set_aside(&self.dir.join("recovery-homes"), b)).transpose();
            if let Err(e) = self.keeps_protected_homes(&h).and_then(|_| Ok(aside?)) {
                eprintln!("storage: newer home pins not taken: {e}");
                return;
            }
            if atomic_write(&self.dir, "recovery-homes", &bytes, self.faults.as_deref()).is_ok() {
                let _ = self.raise_pin_floor(h.seq);
            }
        } else if let Some(bytes) = local.filter(|b| self.checked_pins(b).is_some()) {
            for place in behind {
                if let Some(store) = self.stores.get(&place) {
                    let _ = store.put(HOMES_NAME, &bytes);
                }
            }
        }
    }

    fn home_pins(&self) -> Result<Homes, Error> {
        match fs::read(self.dir.join("recovery-homes")) {
            Ok(bytes) => {
                let pins: Homes = serde_json::from_slice(&bytes).map_err(|_| Error::Corrupt("home pins"))?;
                let signer: [u8;32] = hex::decode(&pins.signer).ok().and_then(|b| b.try_into().ok()).ok_or(Error::Corrupt("home signer"))?;
                let sig: [u8;64] = hex::decode(&pins.signature).ok().and_then(|b| b.try_into().ok()).ok_or(Error::Corrupt("home signature"))?;
                if !self.account.signers().accepts(&signer) || !crate::keys::verify(&signer, &home_message(&pins)?, &sig) {
                    return Err(Error::Tampered("home assignments"));
                }
                Ok(pins)
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // No coordination service: attach/add_box arguments are the
                // owner's explicit local configuration, including test fleets.
                let homes = if self.worker_key.is_none() {
                    self.cat.boxes.iter().map(|b| (b.place, (b.region.clone(), b.home.clone()))).collect()
                } else { BTreeMap::new() };
                Ok(Homes { homes, ..Homes::default() })
            },
            Err(e) => Err(e.into()),
        }
    }

    // Each place's home for protection: the owner's pin where there is one
    // (an override), else the home the boxes worked out from what they saw
    // of each other (homes.rs, set_observed_homes), never the Worker's. A
    // place with neither is down for protection; the region is the Worker's
    // signed word, unknown if it has none
    pub(super) fn protection_places(&self) -> Result<Vec<Place>, Error> {
        Ok(self.protection_homes()?.into_iter().map(|mut p| {
            let space=self.stores.get(&p.id).and_then(|s|s.space().ok());
            p.free=space.map_or(0,|s|s.0);
            p.up&=space.is_some();
            p
        }).collect())
    }

    /// The same without asking any box for its room (`up`: its home is
    /// known): from memory and this device's files, so it can run while the
    /// client is held
    pub(super) fn protection_homes(&self) -> Result<Vec<Place>, Error> {
        let mut pins = self.home_pins()?;
        if self.worker_key.is_some() {
            let located = self.located();
            let observed: BTreeMap<u64, &String> = self.observed_homes().iter().map(|(k, h)| (locate::box_place(k), h)).collect();
            for b in &self.cat.boxes {
                if pins.homes.contains_key(&b.place) {
                    continue;
                }
                let Some(home) = observed.get(&b.place).filter(|h| h.as_str() != locate::UNKNOWN) else { continue };
                let region = located.get(&b.place).map_or(locate::UNKNOWN.to_string(), |(r, _)| r.clone());
                pins.homes.insert(b.place, (region, (*home).clone()));
            }
        }
        let all = self.cat.boxes.iter().map(|b|(b.place,b.place))
            .chain(self.disk_places.iter().copied());
        let mut places:Vec<Place> = all.map(|(id,base)| {
            let mut p=Place{id,box_id:base,region:0,home:0,free:0,up:true};
            match pins.homes.get(&base) {
                Some((region, home)) if !region.is_empty() && !home.is_empty() && home != locate::UNKNOWN => {
                    p.region = hash64(region);
                    // Home ids are global, not salted with a region claim.
                    p.home = hash64(home);
                },
                _ => p.up = false,
            }
            p
        }).collect();
        // a save that counted them as one home goes on counting them so
        let kept:Option<Assignment>=fs::read(self.dir.join("recovery-assignment")).ok().and_then(|b|serde_json::from_slice(&b).ok());
        if let Some(old)=kept.filter(|a|a.verify(self.owner()).is_ok() && Account::decode(&a.account).is_ok_and(|a|a.protected())) {
            let mut homes:Vec<(u64,u64)>=places.iter().map(|p|(p.id,p.home)).collect();
            keep_together(&old.bindings,&mut homes);
            for (p,(_,home)) in places.iter_mut().zip(homes) {p.home=home;}
        }
        Ok(places)
    }

    pub fn pinned_recovery_locations(&self)->Result<BTreeMap<u64,(u64,u64)>,Error> {
        Ok(self.protection_places()?.into_iter().filter(|p|p.home!=0).map(|p|(p.id,(p.home,p.region))).collect())
    }

    // a recovered or joined device: best effort until its signed account says
    // protected, or a box holds the latch (or a record a witness,
    // bootstrap_policy); the first seen is kept. Until its chain is confirmed
    // (Client::confirm_account), a box that cannot be asked leaves it unknown,
    // and unknown writes wait as protected ones do. The chain kept only ever moves forward
    // (refresh_account, Account::replaces), so an older unmarked one never wins.
    pub fn protection_state(&self) -> Result<Protection, Error> {
        // off: not asked of any box, so none away holds anything up
        if !crate::protection::ON { return Ok(Protection::BestEffort); }
        if self.dir.join(POLICY).exists() { return Ok(Protection::Established); }
        if self.account.protected() {
            self.latch_local()?;
            return Ok(Protection::Established);
        }
        let mut unknown = false;
        for s in self.stores.values() {
            match s.retention_protected("") {
                Ok(true) => {
                    self.latch_local()?;
                    return Ok(Protection::Established);
                }
                Ok(false) => {}
                Err(_) => unknown = true,
            }
        }
        // the mark decides only on a chain this device made or once read with
        // every box answering; otherwise a box away may hold a latch
        Ok(if unknown && !(self.account_confirmed() && !self.account.links.is_empty()) { Protection::Unknown } else { Protection::BestEffort })
    }

    // protected, or not known not to be: never best effort by mistake
    pub fn protection_established(&self) -> bool {
        !matches!(self.protection_state(), Ok(Protection::BestEffort))
    }

    fn recovery_ack_hash(&self)->Result<String,Error> {
        let mut hash=blake3::Hasher::new();
        hash.update(b"commonty complete recovery acknowledgement v1\0");
        hash.update(&quiet_hash(&self.cat));
        for bytes in [self.ring.encode(),self.account.encode(),serde_json::to_vec(&self.local_recovery_auxiliary()?).map_err(|_|Error::Corrupt("recovery acknowledgement"))?] {
            hash.update(&(bytes.len() as u64).to_le_bytes());hash.update(&bytes);
        }
        Ok(hash.finalize().to_hex().to_string())
    }

    /// Whether what this device has taken in is held as safely as the rest of
    /// the account, so another service's copy of it (mail waiting in its
    /// hold) may be let go: every bundle on the boxes and, for an account
    /// that is protected, the recovery commitment over it verified. A box
    /// that cannot say whether the account is protected, among boxes that
    /// keep retention, counts as protected
    pub fn holds_safely(&self) -> bool {
        if self.waiting_uploads() > 0 { return false; }
        let protected = (crate::protection::ON && self.account.protected()) || match self.protection_state() {
            Ok(Protection::Established) => true,
            Ok(Protection::BestEffort) => false,
            _ => self.stores.values().any(|s| s.retention_capability().unwrap_or(false)),
        };
        !protected || { let s = self.protection_status(); s.current_protected && s.on_their_way == 0 }
    }

    pub fn protection_status(&self) -> ProtectionStatus {
        let established = self.protection_established();
        let expected=self.recovery_ack_hash().ok();
        let diagnostics_ok=["recovery-verification","recovery-ciphertext-verification"].iter().all(|name| {
            let status=self.verification_record(name);status.checked_at==0 || status.success || status.skipped || status.pending
        });
        let current_protected=established && diagnostics_ok && !self.recovery_revalidation_failed && expected.is_some()
            && fs::read_to_string(self.dir.join(ACK)).ok()==expected;
        let mut granted_bytes=0u64;let mut charged_bytes=0u64;let mut capacity_unavailable=0;
        for store in self.stores.values() {
            match (store.capacity_grant(""),store.charged_usage("")) {
                (Ok(grant),Ok(used))=>{granted_bytes=granted_bytes.saturating_add(grant);charged_bytes=charged_bytes.saturating_add(used);},
                _=>capacity_unavailable+=1,
            }
        }
        let on_their_way = self.cat.index.versions.iter().filter(|v| !v.deleted && !contains_id(&self.cat.index.forgotten, &v.id) && coming(&self.cat, &v.content)).count();
        ProtectionStatus { established, current_protected, on_their_way, pending: !current_protected || on_their_way > 0,granted_bytes,charged_bytes,capacity_unavailable }
    }

    pub(super) fn latch_local(&self) -> Result<(), Error> {
        if !crate::protection::ON { return Ok(()); }
        if !self.dir.join(POLICY).exists() {atomic_write(&self.dir, POLICY, b"commonty home-loss policy v1\n", self.faults.as_deref())?;}
        Ok(())
    }

    fn journal(&self, bytes: &[u8]) -> Result<(), Error> {
        let id = blake3::hash(bytes).to_hex();
        let name = format!("{JOURNAL}/{id}");
        if !self.dir.join(&name).exists() {
            atomic_write(&self.dir, &name, bytes, self.faults.as_deref())?;
        }
        Ok(())
    }

    /// Explicit local trust configuration; never learned from a storage box.
    pub fn set_recovery_time_policy(&self,policy:&crate::time_evidence::Policy)->Result<(),Error> {
        policy.validate()?;
        atomic_write(&self.dir,"recovery-time-policy",&serde_json::to_vec(policy).unwrap(),None)?;
        Ok(())
    }

    fn recovery_time_policy(&self)->Result<crate::time_evidence::Policy,Error> {
        match fs::read(self.dir.join("recovery-time-policy")) {
            Ok(bytes)=>{let policy:crate::time_evidence::Policy=serde_json::from_slice(&bytes).map_err(|_|Error::Corrupt("trusted recovery time policy"))?;policy.validate()?;Ok(policy)},
            Err(error) if error.kind()==std::io::ErrorKind::NotFound=>Ok(crate::time_evidence::Policy::public_default()),
            Err(error)=>Err(error.into()),
        }
    }

    fn summary_message(&self,name:&str,summary:&RecordSummary)->Result<Vec<u8>,Error> {
        let mut bytes=b"commonty local recovery summary v1\0".to_vec();bytes.extend(self.owner());bytes.extend(name.as_bytes());
        bytes.extend(serde_json::to_vec(summary).map_err(|_|Error::Corrupt("recovery summary"))?);Ok(bytes)
    }
    fn load_summary(&self,name:&str)->Option<RecordSummary> {
        let digest=name.strip_prefix(recovery::PREFIX)?;
        if digest.len()!=64 || !digest.bytes().all(|b|b.is_ascii_hexdigit()){return None;}
        let raw=recovery::read_envelope(&self.dir.join("recovery-index").join(digest)).ok()?;
        let value:SignedSummary=serde_json::from_slice(&raw).ok()?;
        let signature:[u8;64]=value.signature.try_into().ok()?;
        if value.name!=name || !crate::keys::verify(&self.device.public(),&self.summary_message(name,&value.summary).ok()?,&signature){return None;}
        Some(value.summary)
    }
    fn make_summary(&self,name:&str,bytes:&[u8])->Result<RecordSummary,Error> {
        if recovery::name(bytes)!=name{return Err(Error::Tampered("recovery summary identity"));}
        let (mut envelope,account)=Envelope::parse(bytes)?;
        if account.owner!=self.owner(){return Err(Error::Tampered("another owner's recovery commit"));}
        let snapshot=Envelope::open_member_with(bytes,&self.ring,&|part|self.recovery_metadata_chunk(part)).or_else(|_|Envelope::open_device_with(bytes,self.device.as_ref(),&|part|self.recovery_metadata_chunk(part)))?;
        let state=snapshot_state(&snapshot)?;
        let retained=envelope.retained_envelopes.iter().map(|b|recovery::name(b)).collect();
        envelope.recovery=String::new();envelope.device=String::new();envelope.shared=String::new();
        envelope.metadata_chunks=envelope.all_metadata_chunks();
        envelope.account=String::new();envelope.signature=String::new();envelope.retained_envelopes=Vec::new();
        let summary=RecordSummary{envelope,retained,state};
        let signature=self.device.sign(&self.summary_message(name,&summary)?).to_vec();
        let value=SignedSummary{name:name.into(),summary,signature};
        let raw=serde_json::to_vec(&value).map_err(|_|Error::Corrupt("recovery summary"))?;
        atomic_write(&self.dir,&format!("recovery-index/{}",name.strip_prefix(recovery::PREFIX).unwrap()),&raw,self.faults.as_deref())?;
        Ok(value.summary)
    }

    fn recovery_records(&self) -> Result<Vec<Arc<Record>>, Error> {
        // Spool immutable envelopes before discovering their children. Only
        // one encrypted catalog and one decoded catalog need be resident;
        // the inventory holds paths and bounded signed placement summaries.
        let mut all = BTreeMap::<String, PathBuf>::new();
        match fs::read_dir(self.dir.join(JOURNAL)) {
            Ok(entries) => for entry in entries {
                let entry=entry?;
                let digest=entry.file_name().to_string_lossy().into_owned();
                if digest.len()!=64 || !digest.bytes().all(|b|b.is_ascii_hexdigit()) {return Err(Error::Corrupt("recovery journal name"));}
                if all.len()>=65536 {return Err(Error::Refused("recovery inventory exceeds 65536 entries".into()));}
                all.insert(format!("{}{digest}",recovery::PREFIX),entry.path());
            },
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},
            Err(e)=>return Err(e.into()),
        }
        // what each box that listed all of its commits has; a retired commit
        // leaves the list, so its box is asked for the proof only then
        let mut listed=Vec::new();
        for store in self.stores.values() {
            let mut cursor=String::new();let mut has=HashSet::new();
            while let Ok(names)=store.list_page(recovery::PREFIX,&cursor,256) {
                if names.is_empty(){listed.push((store.clone(),std::mem::take(&mut has)));break;}
                has.extend(names.iter().cloned());
                let next=names.last().unwrap().clone();
                if next<=cursor {return Err(Error::Tampered("recovery inventory cursor"));}
                cursor=next;
                for name in names {
                    if all.contains_key(&name){continue;}
                    if let Ok(bytes)=store.get(&name) {
                        if name!=recovery::name(&bytes){continue;}
                        let (_,account)=Envelope::parse(&bytes)?;
                        if account.owner!=self.owner(){continue;}
                        if all.len()>=65536 {return Err(Error::Refused("recovery inventory exceeds 65536 entries".into()));}
                        self.journal(&bytes)?;
                        all.insert(name,self.dir.join(JOURNAL).join(blake3::hash(&bytes).to_hex().as_str()));
                    }
                }
            }
        }
        let mut pending:Vec<_>=all.keys().filter(|n|!self.recovery_facts.lock().unwrap().records.contains_key(*n)).cloned().collect();
        while let Some(name)=pending.pop() {
            if self.load_summary(&name).is_some_and(|summary|summary.retained.iter().all(|n|all.contains_key(n))){continue;}
            let bytes=recovery::read_envelope(&all[&name])?;
            if recovery::name(&bytes)!=name{return Err(Error::Tampered("local immutable recovery journal"));}
            let (envelope,account)=Envelope::parse(&bytes)?;
            if account.owner!=self.owner(){return Err(Error::Tampered("another owner's recovery commit"));}
            for retained in envelope.retained_envelopes {
                if !Envelope::parse(&retained).is_ok_and(|(_,account)|account.owner==self.owner()){continue;}
                let name=recovery::name(&retained);
                if all.contains_key(&name){continue;}
                if all.len()>=65536 {return Err(Error::Refused("recovery inventory exceeds 65536 entries".into()));}
                self.journal(&retained)?;
                all.insert(name.clone(),self.dir.join(JOURNAL).join(blake3::hash(&retained).to_hex().as_str()));
                pending.push(name);
            }
        }
        let policy=self.recovery_time_policy()?;
        let bootstrap=!self.protection_established();
        let mut records=Vec::new();
        let mut expired_paths=Vec::new();
        for (name,path) in &all {
            let proofs:Vec<_>=listed.iter().filter(|(_,has)|!has.contains(name)).filter_map(|(s,_)|s.retirement_proof(name).ok()).collect();
            if !proofs.is_empty() && recovery::expired_commit_mode(name,self.owner(),proofs,&policy,bootstrap,&|reference| {
                let relative=reference.strip_prefix(&format!("o/{}/",hex(&self.owner()))).unwrap_or(reference);
                // the journal's copy is the commit itself (named by its hash):
                // the boxes are asked only for what it does not hold. Asking
                // every box for every commit, every pass, was most of a
                // device's catch-up (storage-speed-net)
                let found=all.get(relative).and_then(|p|fs::read(p).ok()).into_iter().collect::<Vec<_>>();
                if !found.is_empty() {return found;}
                self.stores.values().filter_map(|s|s.get(relative).ok()).collect()
            }) {expired_paths.push(path.clone());continue;}
            if let Some(record)=self.recovery_facts.lock().unwrap().records.get(name).cloned() {records.push(record);continue;}
            let summary=match self.load_summary(name) {Some(summary)=>summary,None=>self.make_summary(name,&recovery::read_envelope(path)?)?};
            let mut envelope=summary.envelope;
            let chunks:BTreeSet<Hash>=std::mem::take(&mut envelope.metadata_chunks).iter().map(|part|part.digest).collect();
            // read again from the commit itself where they are needed
            (envelope.requirements,envelope.requirement_list)=(Vec::new(),None);
            let record=Arc::new(Record{name:name.clone(),path:path.clone(),envelope,retained:summary.retained,state:summary.state});
            let mut facts=self.recovery_facts.lock().unwrap();
            facts.required.extend(chunks);facts.records.insert(name.clone(),record.clone());
            records.push(record);
        }
        // All graph validation finishes before deleting any source envelope.
        // Only independently authenticated expiry permits this local compaction;
        // a crash can leave extra journal records, never remove an obligation.
        if !expired_paths.is_empty() {
            for path in expired_paths {
                if let Some(digest)=path.file_name(){self.recovery_facts.lock().unwrap().records.remove(&format!("{}{}",recovery::PREFIX,digest.to_string_lossy()));let _=self.dir.remove(self.dir.join("recovery-index").join(digest));}
                self.dir.remove(path)?;
            }
            crate::boxes::sync_dir(&self.dir.join(JOURNAL))?;
        }
        // This is only a reconstructible client cache. Journal roots, including
        // every unexpired embedded original, remain the reference authority.
        // A complete validated inventory precedes any cache reclamation.
        let cache=self.dir.join(recovery::METADATA_PREFIX);
        let mut cursor=self.recovery_metadata_gc.lock().unwrap();
        if cursor.is_none() {match fs::read_dir(&cache){Ok(entries)=>*cursor=Some(entries),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>(),Err(e)=>return Err(e.into())}}
        let mut removed=false;
        for _ in 0..256 {
            let Some(entry)=cursor.as_mut().and_then(Iterator::next)else{*cursor=None;break;};let entry=entry?;
            let name=entry.file_name().to_string_lossy().into_owned();
            if name.len()==64 && name.bytes().all(|b|b.is_ascii_hexdigit()) && hex::decode(&name).ok().and_then(|n|Hash::try_from(n).ok()).is_some_and(|n|!self.recovery_facts.lock().unwrap().required.contains(&n)) && entry.file_type()?.is_file() {
                self.dir.remove(entry.path())?;removed=true;
            }
        }
        if removed {crate::boxes::sync_dir(&cache)?;}
        Ok(records)
    }

    fn check_recovery(&self, snapshot: &Snapshot, places: &[Place], require_authority: bool, reuse:bool) -> Result<Checked, Error> {
        let mut checked = Checked { dependencies: HashMap::new(), holders: BTreeMap::new(), rebuildable: true, home_safe: true };
        let mut needed = BTreeSet::new();
        for v in snapshot.catalog.index.versions.iter().filter(|v| !v.deleted) {
            let refs = snapshot.catalog.manifests.get(&v.content).ok_or(Error::Corrupt("recovery manifest missing"))?;
            if refs.iter().try_fold(0u64, |n, r| n.checked_add(r.len)) != Some(v.size) { return Err(Error::Corrupt("recovery manifest length")); }
            for r in refs.iter() {
                let loc = snapshot.catalog.chunks.get(&r.id).ok_or(Error::Corrupt("recovery chunk missing"))?;
                needed.insert(loc.bundle);
            }
        }
        // whose key answers at each place now: a copy found right before stands
        // for the box it was read from, no other, and only while it answers
        let authorities:HashMap<u64,Hash>=self.stores.iter().filter_map(|(place,s)|Some((*place,s.authority_key().ok()?))).collect();
        for id in needed {
            let rec = snapshot.catalog.bundles.get(&id).ok_or(Error::Corrupt("recovery bundle missing"))?;
            let Some(st) = &rec.stripe else { checked.rebuildable = false; checked.home_safe = false; continue };
            // The owner's own record of where each piece is kept: a copy it
            // lets go (kept at a higher place, whose copy is whole now, as
            // repair::give_way_to has the box drop it) is no longer pinned, so
            // a copy retention keeps for an older commit expires with it
            let keep=self.last_keep(st).0;
            // (and the record saw the rebuild that made the copy, as the box requires)
            let let_go=|h:&Holder|keep.as_ref().filter(|kp|kp.seen.get(h.piece as usize).copied().unwrap_or(0)>=h.gen)
                .and_then(|kp|commonty_storage_core::repair::give_way_to(&kp.kept,h.piece,h.place))
                .is_some_and(|y|self.stores.get(&y).is_some_and(|s|crate::repair::good_piece(s.as_ref(),st,h.piece as u32).is_some()));
            let key=stripe_fact(st);
            let cached=if reuse {self.recovery_facts.lock().unwrap().pieces.get(&key).cloned().unwrap_or_default()}else{Vec::new()};
            let mut holders = Vec::new();
            let mut dependencies=Vec::new();
            // A copy let go stands for the one kept in its place: that is the
            // copy the box keeps, which the list in this catalog may not name
            let mut candidates:Vec<Holder>=Vec::new();
            for h in &st.holders {
                let h=if let_go(h) {
                    let Some(y)=keep.as_ref().and_then(|kp|commonty_storage_core::repair::give_way_to(&kp.kept,h.piece,h.place)) else {continue};
                    Holder{place:y,gen:0,..*h}
                } else {*h};
                if !candidates.iter().any(|c|c.piece==h.piece&&c.place==h.place) {candidates.push(h);}
            }
            for h in &candidates {
                let Some(store) = self.stores.get(&h.place) else { continue };
                if require_authority && !store.retention_capability().unwrap_or(false) { continue; }
                let name = piece_name(&st.bundle, st.k, st.m, h.piece as u32);
                // Facts certify immutable bytes checked before; fresh
                // diagnostics bypass them. Authority admission still pins the
                // exact digest for every new commitment.
                let authority=authorities.get(&h.place);
                if let Some(f)=cached.iter().find(|f|f.piece==h.piece&&f.place==h.place&&Some(&f.authority)==authority) {
                    dependencies.push((h.place,name,f.digest));holders.push(*h);continue;
                }
                let Ok(bytes) = store.get(&name) else { continue };
                if recovery::verified_piece(st, h.piece as usize, &bytes).is_err() { continue; }
                let digest=*blake3::hash(&bytes).as_bytes();
                if let (true,Some(authority))=(reuse,authority) {
                    self.recovery_facts.lock().unwrap().note_piece(key,PieceFact{piece:h.piece,place:h.place,authority:*authority,digest});
                }
                dependencies.push((h.place,name,digest));
                holders.push(*h);
            }
            for (place,name,digest) in dependencies {checked.dependencies.entry(place).or_default().push((name,digest));}
            checked.rebuildable &= commonty_storage_core::durable::rebuildable(&holders, st.k as u64, st.m as u64, &[]);
            checked.home_safe &= commonty_storage_core::durable::survives_home_loss(&holders, places, st.k as u64, st.m as u64);
            checked.holders.insert(id, holders);
        }
        Ok(checked)
    }

    fn repair_recovery(&mut self, snapshot: &mut Snapshot, places: &[Place]) -> Result<(), Error> {
        let mut eligible = places.to_vec();
        for p in &mut eligible {
            p.up &= self.stores.get(&p.id).is_some_and(|s| s.retention_capability().unwrap_or(false));
        }
        // where an earlier part of this move already put them
        for (id, rec) in snapshot.catalog.bundles.clone().iter() {
            let Some(now) = self.cat.bundles.get(id).and_then(|b| b.stripe.as_ref()) else { continue };
            if rec.stripe.as_ref().is_some_and(|old| old.fingerprints == now.fingerprints && old.rev < now.rev) {
                snapshot.catalog.bundles.insert(*id, BundleRec { stripe: Some(now.clone()), ..rec.clone() });
            }
        }
        let checked = self.check_recovery(snapshot, &eligible, true,true)?;
        for (id, holders) in checked.holders {
            let rec = snapshot.catalog.bundles.get(&id).unwrap().clone();
            let st = rec.stripe.as_ref().unwrap();
            if commonty_storage_core::durable::survives_home_loss(&holders, &eligible, st.k as u64, st.m as u64) { continue; }
            eprintln!("commonty-storage: {} short of home-loss spread: pinned {:?}, listed {:?}, up {:?}",crate::stripe::hex(&id),
                holders.iter().map(|h|(h.piece,h.place)).collect::<Vec<_>>(),st.holders.iter().map(|h|(h.piece,h.place)).collect::<Vec<_>>(),
                eligible.iter().filter(|p|p.up).map(|p|p.id).collect::<Vec<_>>());
            let bytes = recovery::rebuild(st, &|name| self.recovery_piece(st,name,None))?;
            // Retained ciphertext keeps its original encoding identity. An
            // authority can verify exact old dependencies without trusting a
            // claimed plaintext-equivalent re-encoding.
            let (k,m)=(st.k as u64,st.m as u64);
            let (plen,files)=pipeline::pieces(&id,&bytes,k as usize,m as usize)?;
            if files.iter().map(|f|f.fingerprint).collect::<Vec<_>>()!=st.fingerprints
                || files.iter().map(|f|f.root).collect::<Vec<_>>()!=st.roots{return Err(Error::Tampered("retained encoding changed"));}
            let size=files.first().map_or(0,|file|file.file.len() as u64);
            let mut available:Vec<_>=eligible.iter().filter(|p|p.up && p.home!=0 && p.free>=size).collect();
            available.sort_by_key(|p|(p.home,p.id));
            let mut seen=BTreeSet::new();let homes:Vec<_>=available.iter().copied().filter(|p|seen.insert(p.home)).collect();
            if homes.len()<2{return Err(Error::NoRoom{pieces:k+m});}
            // Pieces stay where a verified copy already is, one per box and
            // home; only the others are placed. Placing every piece afresh
            // moved pieces between boxes that both held the stripe, and each
            // kept its old copy too (b1 with pieces 1 and 2, storage-expiry)
            let home_of=|place:u64|eligible.iter().find(|p|p.id==place&&p.up).map(|p|p.home);
            let mut next_holders:Vec<Holder>=Vec::new();
            for piece in 0..k+m {
                let used=|h:&Holder|next_holders.iter().any(|o|o.place==h.place||home_of(o.place)==home_of(h.place));
                let mut copies:Vec<&Holder>=holders.iter().filter(|h|h.piece==piece&&home_of(h.place).is_some()).collect();
                copies.sort_by_key(|h|std::cmp::Reverse(h.place));
                if let Some(h)=copies.into_iter().find(|h|!used(h)) {next_holders.push(Holder{gen:0,..*h});}
            }
            for piece in 0..k+m {
                if next_holders.iter().any(|h|h.piece==piece) {continue;}
                let taken:BTreeSet<u64>=next_holders.iter().map(|h|h.place).collect();
                let homes_taken:BTreeSet<u64>=next_holders.iter().filter_map(|h|home_of(h.place)).collect();
                let place=available.iter().find(|p|!taken.contains(&p.id)&&!homes_taken.contains(&p.home))
                    .or_else(||available.iter().find(|p|!taken.contains(&p.id))).map(|p|p.id);
                match place {Some(place)=>next_holders.push(Holder{piece,place,gen:0}),None=>return Err(Error::NoRoom{pieces:k+m})}
            }
            next_holders.sort_by_key(|h|h.piece);
            for piece in 0..k+m {
                if commonty_storage_core::durable::survives_home_loss(&next_holders,&eligible,k,m){break;}
                let home=eligible.iter().find(|p|p.id==next_holders.iter().find(|h|h.piece==piece).unwrap().place).unwrap().home;
                let copy=homes.iter().find(|p|p.home!=home).ok_or(Error::NoRoom{pieces:k+m})?;
                next_holders.push(Holder{piece,place:copy.id,gen:0});
            }
            // never a copy the owner's keep record lets go: its box drops it
            // again, and the next commit writes it back (storage-expiry)
            let keep=self.last_keep(st).0;
            let candidates:Vec<(u64,u64)>=eligible.iter().filter(|p|p.up && p.home!=0 && p.free>=size).map(|p|(p.id,p.home)).collect();
            let spread=next_holders.clone();
            respect_let_go(&mut next_holders,keep.as_ref(),&candidates,&|piece,place|self.stores.get(&place).is_some_and(|s|crate::repair::good_piece(s.as_ref(),st,piece as u32).is_some()));
            // but the spread wins over the old record: it may let go the very
            // copy that now goes to another house, and the record signed below
            // keeps that one, so its box does not drop it
            if !commonty_storage_core::durable::survives_home_loss(&next_holders,&eligible,k,m){next_holders=spread;}
            if !commonty_storage_core::durable::survives_home_loss(&next_holders,&eligible,k,m){return Err(Error::Refused("retained encoding needs more independent capacity".into()));}
            let mut next=st.clone();next.rev=st.rev.checked_add(1).ok_or(Error::Corrupt("stripe revision exhausted"))?;
            next.holders=next_holders;next.sign(self.device.as_ref());
            // a verified copy already there (pinned, or written for another
            // record of the same stripe) is not written again
            let to_write:Vec<&Holder>=next.holders.iter().filter(|holder|
                !holders.iter().any(|h|h.piece==holder.piece&&h.place==holder.place)
                && crate::repair::good_piece(self.stores[&holder.place].as_ref(),st,holder.piece as u32).is_none()).collect();
            // at least one group a commit, then no longer than a flush's
            // budget: the rest with the next one, so a whole store is never
            // moved at once
            if !to_write.is_empty() {
                match (self.respread_began, self.flush_budget) {
                    (None, _) => self.respread_began = Some(std::time::Instant::now()),
                    (Some(began), Some(budget)) if began.elapsed() >= budget => {
                        self.respread_left = true;
                        continue;
                    }
                    _ => {}
                }
            }
            for holder in to_write {
                let file=&files[holder.piece as usize];let name=piece_name(&id,st.k,st.m,holder.piece as u32);
                eprintln!("commonty-storage: placing {name} again at place {} for home-loss spread",holder.place);
                recovery::reserve_write(self.stores[&holder.place].as_ref(),&name,&file.file)?;
                self.stores[&holder.place].put(&name,&file.file)?;
            }
            debug_assert_eq!(plen,st.piece_len);
            // The recovery commit includes this signed stripe, so it does not
            // depend on overwriting the live stripe/keep records.
            // The boxes and the owner's keep record learn the new placement
            // too: left to the commit alone, the record still let the new
            // copies go (storage-expiry)
            self.put_stripe_records(&next)?;
            // The record keeps the copies it kept on boxes that do not answer
            // as well (as sign_keeps does): one that comes back whole can be
            // kept again, and the new copy let go. Copies on boxes that answer
            // follow the new placement, which is the one with the spread
            let (last,top)=self.last_keep(&next);
            let mut kept=next.holders.clone();
            for h in last.iter().flat_map(|k|k.kept.iter()) {
                let away=self.stores.get(&h.place).is_none_or(|s|s.free().is_err());
                if away && !kept.iter().any(|x|x.piece==h.piece&&x.place==h.place){kept.push(*h);}
            }
            let seen=last.map(|k|k.seen).filter(|s|s.len()==next.n() as usize).unwrap_or_else(||vec![0;next.n() as usize]);
            // past any record a pass is on its way to the boxes with (keeps.rs)
            self.put_keep(&next,&kept,top.saturating_add(2),seen);
            self.set_stripe(&id,next.clone());
            snapshot.catalog.bundles.get_mut(&id).unwrap().stripe = Some(next);
        }
        if self.respread_left {
            self.save()?;
            return Err(Error::Refused("stored data is still being moved to other homes; the next flush goes on".into()));
        }
        Ok(())
    }

    fn publish_snapshot(&self, snapshot: &Snapshot, protected: bool, covers: Vec<String>, places: &[Place], existing: Option<&[u8]>,records:&[Arc<Record>]) -> Result<(Vec<u8>,Certificate), Error> {
        let checked = self.check_recovery(snapshot, places, protected,true)?;
        if !checked.rebuildable || (protected && !checked.home_safe) {
            return Err(Error::Refused("recovery commitment is pending verified data placement".into()));
        }
        let requirements=self.recovery_requirements(snapshot,&checked)?;
        let (anchors,witnesses)=self.bootstrap_policy(places,protected,None,records)?;
        let predecessors=if covers.is_empty() {
            let superseded:BTreeSet<_>=records.iter().flat_map(|r|r.envelope.predecessors.iter().cloned()).collect();
            records.iter().filter(|r|!superseded.contains(&r.name)).map(|r|r.name.clone()).collect()
        } else {covers.clone()};
        let retained=records.iter().filter(|r|covers.contains(&r.name)).map(|r|r.bytes()).collect::<Result<Vec<_>,_>>()?;
        let bytes = match existing {
            Some(bytes) if (protected && self.protection_established()) || Envelope::parse(bytes)?.0.anchors().same_set(&anchors) => bytes.to_vec(),
            _ => Envelope::create_retaining_chunked(&snapshot.catalog, &snapshot.ring, &self.account, self.device.as_ref(), protected,
                covers,predecessors,self.recovery_sequence(records.iter().map(|r|r.envelope.sequence).max().unwrap_or(0))?,requirements.clone(),&snapshot.auxiliary,&anchors,&witnesses,retained,&mut |name,chunk|Ok(atomic_write(&self.dir,name,chunk,self.faults.as_deref())?))?,
        };
        let metadata=Envelope::parse(&bytes)?.0.all_metadata_chunks();
        self.journal(&bytes)?;
        let name = recovery::name(&bytes);
        let mut admitted = BTreeSet::new();let mut sent=BTreeMap::new();
        for p in places.iter().filter(|p|p.up || !protected) {
            let Some(store) = self.stores.get(&p.id) else { continue };
            if !store.retention_capability().unwrap_or(false) { continue; }
            let Ok(authority) = store.authority_key() else { continue };
            let mut deps = checked.dependencies.get(&p.id).cloned().unwrap_or_default();
            deps.extend(metadata.iter().map(|part|(part.name(),part.digest)));
            // the chunks this box has answered for are neither read nor sent
            // again. It checks that it has them all; where it says no, all
            // are sent once more
            let mut known:HashSet<Hash>=self.recovery_facts.lock().unwrap().chunks.iter().filter(|(a,_)|*a==authority).map(|(_,d)|*d).collect();
            for again in [false,true] {
                if again {known.clear();}
                let mut ready=true;
                for part in &metadata {
                    if known.contains(&part.digest) {continue;}
                    let chunk=self.recovery_metadata_chunk(part)?;let chunk_name=part.name();
                    if recovery::reserve_write(store.as_ref(),&chunk_name,&chunk).and_then(|_|store.put(&chunk_name,&chunk).map_err(Error::from)).is_err(){ready=false;break;}
                    known.insert(part.digest);
                }
                if ready && recovery::reserve_write(store.as_ref(),&name,&bytes).is_ok() && recovery::send_commit_knowing(store.as_ref(),&name,&bytes,&deps,&mut known).is_ok() && store.get(&name).ok().as_deref()==Some(bytes.as_slice()) {
                    admitted.insert(p.id);sent.insert(p.id,deps);
                    self.note_chunks(authority,known);
                    break;
                }
                // a box that cannot be reached is not asked twice
                if store.free().is_err() {break;}
            }
        }
        if admitted.is_empty() { return Err(Error::Refused("no retention authority accepted the recovery metadata".into())); }
        if !protected && !anchors.quorum(|a|admitted.contains(&a.place)) {
            return Err(Error::Refused("best-effort save is pending its pinned bootstrap authority".into()));
        }
        {
            let homes:BTreeSet<_> = places.iter().filter(|p|admitted.contains(&p.id)).map(|p|p.home).collect();
            if homes.len()<if protected {2}else{1} { return Err(Error::Refused("recovery metadata lacks home-loss protection".into())); }
            for (id, holders) in &checked.holders {
                let st = snapshot.catalog.bundles[id].stripe.as_ref().unwrap();
                let pinned:Vec<_> = holders.iter().copied().filter(|h|admitted.contains(&h.place)).collect();
                if !(if protected {commonty_storage_core::durable::survives_home_loss(&pinned, places,st.k as u64,st.m as u64)}else{commonty_storage_core::durable::rebuildable(&pinned,st.k as u64,st.m as u64,&[])}) {
                    return Err(Error::Refused("pieces are pending durable retention pins".into()));
                }
            }
            let assignment=self.recovery_assignment(places)?;
            let mut receipts=Vec::new();
            // Long lists live beside the certificate: chunks written here and
            // stored on every metadata home before admission.
            let mut lists:BTreeMap<String,recovery::MetadataChunk>=BTreeMap::new();
            let mut keep=|name:&str,chunk:&[u8]|->Result<(),Error>{
                atomic_write(&self.dir,name,chunk,self.faults.as_deref())?;
                lists.insert(name.to_string(),recovery::MetadataChunk{digest:*blake3::hash(chunk).as_bytes(),len:chunk.len() as u32});Ok(())
            };
            for place in &admitted {
                let data=self.stores[place].recovery_receipt(&name,assignment.epoch)?;
                let receipt:Receipt=serde_json::from_slice(&data).map_err(|_|Error::Corrupt("retention receipt"))?;
                let expected=assignment.bindings.iter().find(|b|b.place==*place).ok_or(Error::Corrupt("receipt authority assignment"))?;
                if receipt.authority!=expected.authority {return Err(Error::Tampered("receipt from another retention authority"));}
                if let Some(list)=&receipt.dependency_list {
                    // The authority chunks its pins deterministically; recreate
                    // the exact chunks from the pins this client sent.
                    let mut pins=sent.remove(place).unwrap_or_default();pins.sort();pins.dedup();
                    if crate::recovery_list::split(&pins,&mut keep)?!=*list {return Err(Error::Tampered("receipt pin list differs from the pins sent"));}
                }
                receipts.push(receipt);
            }
            let mut groups=Vec::new();
            for (id,holders) in &checked.holders {
                let st=snapshot.catalog.bundles[id].stripe.as_ref().unwrap();
                let required=requirements.iter().find(|r|r.bundle==*id).unwrap();
                let pieces=holders.iter().filter(|h|admitted.contains(&h.place)).map(|h| {
                    let authority=assignment.bindings.iter().find(|b|b.place==h.place).unwrap().authority;
                    Piece{index:h.piece,authority,digest:required.digests[h.piece as usize]}
                }).collect();
                groups.push(Group{bundle:*id,k:st.k,m:st.m,pieces});
            }
            let fetch=|part:&recovery::MetadataChunk|self.recovery_metadata_chunk(part);
            let mut certificate=Certificate::issue_mode_with(protected,self.owner(),*blake3::hash(&bytes).as_bytes(),assignment,requirements,groups,receipts,self.device.as_ref(),&fetch)?;
            certificate.externalize(Envelope::parse(&bytes)?.0.requirement_list.as_ref(),&mut keep)?;
            certificate.upgrade=protected;
            certificate.sign_with(self.device.as_ref(),&fetch)?;
            certificate.verify_placement_for_envelope_with(&bytes,&fetch)?;
            let certificate_bytes=serde_json::to_vec(&certificate).unwrap();
            let certificate_name=certificate.name()?;
            let mut certificate_homes=BTreeSet::new();
            for p in places.iter().filter(|p|admitted.contains(&p.id)) {
                let store=&self.stores[&p.id];
                let mut stored=true;
                let authority=store.authority_key().unwrap_or_default();
                for (chunk_name,part) in &lists {
                    if self.recovery_facts.lock().unwrap().chunks.contains(&(authority,part.digest)) {continue;}
                    let chunk=self.recovery_metadata_chunk(part)?;
                    if store.get_range(chunk_name,0,chunk.len() as u64+1).ok().as_deref()==Some(chunk.as_slice()) {continue;}
                    if recovery::reserve_write(store.as_ref(),chunk_name,&chunk).and_then(|_|store.put(chunk_name,&chunk).map_err(Error::from)).is_err(){stored=false;break;}
                    self.note_chunks(authority,[part.digest]);
                }
                if stored && store.admit_recovery_certificate(&certificate_name,&certificate_bytes).is_ok()
                    && store.get(&certificate_name).ok().as_deref()==Some(certificate_bytes.as_slice()) {
                    certificate_homes.insert(p.home);
                } else {
                    // one of them may have gone there since: sent again next time
                    self.recovery_facts.lock().unwrap().chunks.retain(|(a,d)|*a!=authority||!lists.values().any(|part|part.digest==*d));
                }
            }
            if certificate_homes.len()<if protected {2}else{1} {return Err(Error::Refused("distributed admission certificate pending independent homes".into()));}
            // the set stands: what it replaced is no longer asked
            if !protected && !anchors.before.is_empty() {
                let mut pins=self.bootstrap_pins()?;
                pins.anchors=Some(Anchors{before:vec![],..anchors});
                self.write_checkpoint(ANCHORS,&pins)?;
            }
            Ok((bytes,certificate))
        }
    }

    /// Complete the data+metadata recovery commitment. A local save or a piece
    /// upload is never itself a protected acknowledgment.
    pub fn retain_recovery_auxiliary(&self,name:&str,bytes:&[u8])->Result<(),Error> {
        let limit=recovery::MAX_ENVELOPE/8;
        if !auxiliary_name_ok(name) || name.ends_with(AUX_MANIFEST_SUFFIX) {
            return Err(Error::Refused("not an auxiliary recovery key archive".into()));
        }
        if bytes.len().saturating_add(name.len())>limit{return Err(Error::Refused("auxiliary recovery archive exceeds metadata budget".into()));}
        let mut existing=self.local_recovery_auxiliary()?;
        if existing.get(name).is_some_and(|old|old.as_slice()==bytes){return Ok(());}
        existing.insert(name.to_string(),bytes.to_vec());
        let own=aux_manifest_name(&self.device.public());
        let previous=existing.remove(&own).and_then(|b|serde_json::from_slice::<AuxiliaryManifest>(&b).ok()).map_or(0,|m|m.sequence);
        let mut manifest=AuxiliaryManifest{signer:self.device.public(),sequence:previous.saturating_add(1),
            entries:existing.iter().filter(|(n,_)|!n.ends_with(AUX_MANIFEST_SUFFIX)).map(|(n,b)|(n.clone(),*blake3::hash(b).as_bytes())).collect(),signature:vec![]};
        manifest.signature=self.device.sign(&manifest.message()?).to_vec();
        let signed=crate::recovery::bounded_json(&manifest,limit)?;
        existing.insert(own.clone(),signed.clone());
        crate::recovery::bounded_json(&existing,limit)?;
        // the next flush commits it, whatever the last one said
        self.commit_again()?;
        atomic_write(&self.dir,&format!("recovery-auxiliary/{name}"),bytes,self.faults.as_deref())?;
        atomic_write(&self.dir,&format!("recovery-auxiliary/{own}"),&signed,self.faults.as_deref())?;
        // Other devices merge this device's archives only through its signed
        // manifest. Publishing is best effort: this device's own commits carry
        // the local copies regardless.
        for store in self.stores.values() {let _=store.put(&own,&signed);}
        Ok(())
    }
    fn local_recovery_auxiliary(&self)->Result<BTreeMap<String,Vec<u8>>,Error> {
        use std::io::Read;
        let mut found=BTreeMap::new();let mut remaining=recovery::MAX_ENVELOPE/8;
        let entries=match fs::read_dir(self.dir.join("recovery-auxiliary/shared-keys")) {
            Ok(entries)=>entries,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(found),Err(e)=>return Err(e.into()),
        };
        for entry in entries {
            let entry=entry?;if !entry.file_type()?.is_file(){continue;}
            let name=format!("shared-keys/{}",entry.file_name().to_string_lossy());
            if !auxiliary_name_ok(&name){continue;}
            let file=fs::File::open(entry.path())?;
            if name.len().saturating_add(file.metadata()?.len().try_into().unwrap_or(usize::MAX))>remaining{return Err(Error::Refused("auxiliary recovery archives exceed metadata budget".into()));}
            remaining-=name.len();let mut bytes=Vec::new();file.take(remaining as u64+1).read_to_end(&mut bytes)?;
            if bytes.len()>remaining{return Err(Error::Refused("auxiliary recovery archive grew beyond metadata budget".into()));}
            remaining-=bytes.len();found.insert(name,bytes);
        }
        Ok(found)
    }
    /// Local archives plus other account devices' archives. A holder's listing
    /// never chooses what enters the signed snapshot: a remote entry is merged
    /// only when a manifest signed by an account device names its exact digest.
    fn recovery_auxiliary(&self)->Result<BTreeMap<String,Vec<u8>>,Error> {
        let mut found=self.local_recovery_auxiliary()?;
        let mut remaining=(recovery::MAX_ENVELOPE/8).saturating_sub(found.iter().map(|(n,b)|n.len()+b.len()).sum::<usize>());
        let signers=self.account.signers();
        for device in self.account.devices().iter().map(|d|d.sign) {
            let name=aux_manifest_name(&device);
            if name.len()>remaining{return Err(Error::Refused("auxiliary inventory exceeds metadata budget".into()));}
            let mut newest:Option<(AuxiliaryManifest,Vec<u8>)>=found.get(&name).and_then(|b|AuxiliaryManifest::verified(b,&device,&signers).map(|m|(m,b.clone())));
            for store in self.stores.values() {
                let Ok(bytes)=store.get_range(&name,0,remaining as u64+1)else{continue};
                if bytes.len()>remaining{return Err(Error::Refused("auxiliary recovery archives exceed metadata budget".into()));}
                if let Some(manifest)=AuxiliaryManifest::verified(&bytes,&device,&signers) {
                    if newest.as_ref().is_none_or(|(old,_)|manifest.sequence>old.sequence){newest=Some((manifest,bytes));}
                }
            }
            let Some((manifest,bytes))=newest else{continue};
            if found.get(&name)!=Some(&bytes) {
                let old=found.insert(name.clone(),bytes.clone()).map_or(0,|b|b.len()+name.len());
                remaining=remaining.saturating_add(old).checked_sub(bytes.len()+name.len()).ok_or(Error::Refused("auxiliary recovery archives exceed metadata budget".into()))?;
            }
            for (entry,digest) in manifest.entries {
                if found.contains_key(&entry){continue;}
                if entry.len()>remaining{return Err(Error::Refused("auxiliary inventory exceeds metadata budget".into()));}
                for store in self.stores.values() {
                    let Ok(bytes)=store.get_range(&entry,0,(remaining-entry.len()) as u64+1)else{continue};
                    if bytes.len()>remaining-entry.len(){return Err(Error::Refused("auxiliary recovery archives exceed metadata budget".into()));}
                    if blake3::hash(&bytes).as_bytes()==&digest {remaining-=entry.len()+bytes.len();found.insert(entry,bytes);break;}
                }
            }
        }
        crate::recovery::bounded_json(&found,recovery::MAX_ENVELOPE/8)?;
        Ok(found)
    }
    pub fn commit_recovery(&mut self) -> Result<ProtectionStatus, Error> {
        if !crate::protection::ON || self.account.links.is_empty(){return Ok(self.protection_status());}
        self.first_tries_gone();
        // the account says so before anything is hashed or staged, so this
        // commit carries the marked account and the next rereads nothing
        self.mark_when_protecting()?;
        // A successful immutable admission remains an admission, not a fresh
        // scrub. Reuse it only within this client session for the exact state
        // and the exact reachable, authenticated home topology. Failure,
        // restart, edits and topology changes all force the admission path.
        let ack = self.recovery_ack_hash()?;
        let mut topology = Vec::new();
        for p in self.protection_places()? {
            let authority = self.stores.get(&p.id).and_then(|s| s.authority_key().ok()).unwrap_or([0;32]);
            topology.push((p.id, p.home, p.region, p.up, authority,self.stores.get(&p.id).is_some_and(|s|s.retention_protected("").unwrap_or(false))));
        }
        topology.sort();
        let diagnostics_ok=["recovery-verification","recovery-ciphertext-verification"].iter().all(|name| {
            let record=self.verification_record(name);record.checked_at==0 || record.success || record.skipped || record.pending
        });
        if diagnostics_ok && !self.recovery_revalidation_failed
            && self.recovery_admission.as_ref() == Some(&(ack.clone(), topology.clone())) {
            return Ok(self.protection_status());
        }
        let mut key_state=blake3::Hasher::new();key_state.update(&self.ring.encode());key_state.update(&self.account.encode());
        let key_state=*key_state.finalize().as_bytes();
        {
            let mut facts=self.recovery_facts.lock().unwrap();
            if facts.key_state!=Some(key_state){*facts=RecoveryFacts::default();facts.key_state=Some(key_state);}
        }
        self.take_up_last_commit();
        // failed checks run again for boxes or homes they did not run with
        let checked=self.recovery_checked.take();
        self.recovery_admission = None;
        // what another device held together counts so here too
        self.newest_assignment()?;
        // Revalidation covers retained history as well as the current catalog.
        // Persist pending before work so a failed attempt or restart cannot
        // keep advertising a stale successful acknowledgement.
        self.recovery_revalidation_failed=true;
        atomic_write(&self.dir,ACK,b"pending revalidation",self.faults.as_deref())?;
        self.commit_recovery_inner()?;
        self.recovery_revalidation_failed=false;
                let mut topology:Vec<_>=self.protection_places()?.into_iter().map(|p|(p.id,p.home,p.region,p.up,
            self.stores.get(&p.id).and_then(|s|s.authority_key().ok()).unwrap_or([0;32]),
            self.stores.get(&p.id).is_some_and(|s|s.retention_protected("").unwrap_or(false)))).collect();
        topology.sort();
        if checked.as_ref()!=Some(&topology) { self.check_failed_anew(); }
        self.recovery_checked = Some(topology.clone());
        self.recovery_admission = Some((self.recovery_ack_hash()?, topology));
        Ok(self.protection_status())
    }

    // protected already, or enough independent homes to become so now
    pub(super) fn can_protect(&self) -> Result<bool, Error> {
        if self.protection_state()? == Protection::Established { return Ok(true); }
        let places = self.protection_places()?;
        let homes:BTreeSet<_> = places.iter().filter(|p|p.up && self.stores.get(&p.id).is_some_and(|s|s.retention_capability().unwrap_or(false))).map(|p|p.home).collect();
        Ok(homes.len()>=3)
    }

    fn mark_when_protecting(&mut self) -> Result<(), Error> {
        if !self.account.protected() && self.can_protect()? { self.mark_account_protected()?; }
        Ok(())
    }

    fn commit_recovery_inner(&mut self) -> Result<ProtectionStatus, Error> {
        self.respread_began = None;
        self.respread_left = false;
        if self.account.links.is_empty() { return Ok(self.protection_status()); }
        self.cat.check_encoded_budget(recovery::MAX_METADATA)?;
        // unknown waits as protected does, but marks and latches nothing
        let state = self.protection_state()?;
        let established = state != Protection::BestEffort;
        if state == Protection::Established { self.latch_local()?; }
        let places = self.protection_places()?;
        let eligible_homes:BTreeSet<_> = places.iter().filter(|p|p.up && self.stores.get(&p.id).is_some_and(|s|s.retention_capability().unwrap_or(false))).map(|p|p.home).collect();
        let protect = established || eligible_homes.len()>=3;

        let records = self.recovery_records()?;
        let key_state=self.recovery_facts.lock().unwrap().key_state;
        let mut brought:Brought=self.read_checkpoint(BROUGHT);
        if brought.key_state!=key_state {brought=Brought{key_state,..Brought::default()};}
        let live=brought.live(self,&places,self.now());
        let bytes=self.commit_current(&places,protect,&records)?;
        let current=recovery::name(&bytes.0);
        if protect {
            self.stage(&mut brought,&current,live,&bytes.1)?;
            let began=std::time::Instant::now();
            for record in &records {
                if record.name==current || brought.is_done(&record.name,live)
                    || brought.is_staged(&record.name,live).is_some_and(|c|self.dir.join(STAGED).join(c).exists()) {continue;}
                // Only byte-exact signed coverage may replace an old obligation.
                // Prepared candidates are processed below too, so a crash before
                // final admission cannot turn this skip into an acknowledgement.
                let covered=records.iter().any(|other|other.envelope.protected
                    && other.envelope.covers.contains(&record.name)
                    && other.retained.contains(&record.name)
                    && self.keeps_all_of(record,other).unwrap_or(false)
                    && other.envelope.anchors().succeeds(&record.envelope.anchors()));
                if covered {continue;}
                // at least one a commit, then no longer than a flush's budget
                if self.respread_began.is_some() && self.flush_budget.is_some_and(|b|began.elapsed()>=b) {
                    self.respread_left=true;break;
                }
                self.respread_began.get_or_insert_with(std::time::Instant::now);
                let original=record.snapshot(self)?;
                let mut snapshot=Snapshot{catalog:original.catalog.clone(),ring:original.ring.clone(),
                    account:original.account.clone(),auxiliary:original.auxiliary.clone()};
                snapshot.ring.gens.extend(self.ring.gens.clone());
                self.repair_recovery(&mut snapshot,&places)?;
                if !snapshot.covers(&original){return Err(Error::Tampered("recovery migration lost a version"));}
                let (bytes,certificate)=if record.envelope.protected {
                    self.publish_snapshot(&snapshot,true,Vec::new(),&places,Some(&record.bytes()?),&records)?
                }else{
                    self.publish_snapshot(&snapshot,true,vec![record.name.clone()],&places,None,&records)?
                };
                self.stage(&mut brought,&recovery::name(&bytes),live,&certificate)?;
            }
            if self.respread_left {
                self.save()?;
                return Err(Error::Refused("earlier saves are still being brought under the protection; the next flush goes on".into()));
            }
            self.finish_protection(&places,&records,&mut brought,live,&current)?;
        }
        Ok(self.protection_status())
    }

    // whether `other` pins all that `record` does
    fn keeps_all_of(&self,record:&Record,other:&Record)->Result<bool,Error> {
        let (old,_)=Envelope::parse(&record.bytes()?)?;let (new,_)=Envelope::parse(&other.bytes()?)?;
        crate::recovery_certificate::requirements_subset(&old,&new.requirements,new.requirement_list.as_ref(),&|part|self.recovery_metadata_chunk(part))
    }

    // pinned and certified under the boxes of set `live`: kept over a restart
    // until its final certificate is out
    fn stage(&self,brought:&mut Brought,name:&str,live:usize,certificate:&Certificate)->Result<(),Error> {
        if brought.is_done(name,live) {return Ok(());}
        let raw=serde_json::to_vec(certificate).map_err(|_|Error::Corrupt("staged certificate"))?;
        let file=blake3::hash(&raw).to_hex().to_string();
        atomic_write(&self.dir,&format!("{STAGED}/{file}"),&raw,self.faults.as_deref())?;
        if let Some((_,old))=brought.staged.insert(name.to_string(),(live,file.clone())).filter(|(_,old)|*old!=file) {
            let _=self.dir.remove(self.dir.join(STAGED).join(old));
        }
        self.write_checkpoint(BROUGHT,brought)
    }

    // Every old and current obligation now has home-safe placement. Each
    // anchor independently checks its full retained inventory, then the final
    // certificates go out and the boxes latch
    fn finish_protection(&mut self,places:&[Place],records:&[Arc<Record>],brought:&mut Brought,live:usize,current:&str)->Result<(),Error> {
        let (_,witnesses)=self.bootstrap_policy(places,true,Some(current),records)?;
        let mut names:BTreeSet<String>=records.iter().map(|r|r.name.clone()).collect();
        names.extend(brought.staged.iter().filter(|(_,(under,_))|*under==live).map(|(n,_)|n.clone()));
        brought.tidy(&names,live);
        let waiting:Vec<(String,(usize,String))>=brought.staged.clone().into_iter().collect();
        for (name,(under,file)) in waiting {
            let envelope=recovery::read_envelope(&self.dir.join(JOURNAL).join(name.trim_start_matches(recovery::PREFIX)))?;
            let mut certificate:Certificate=serde_json::from_slice(&fs::read(self.dir.join(STAGED).join(&file))?).map_err(|_|Error::Corrupt("staged certificate"))?;
            certificate.upgrade=false;certificate.protection_witnesses=witnesses.clone();
            let fetch=|part:&recovery::MetadataChunk|self.recovery_metadata_chunk(part);
            certificate.sign_with(self.device.as_ref(),&fetch)?;certificate.verify_for_envelope_with(&envelope,&fetch)?;
            let certificate_name=certificate.name()?;let raw=serde_json::to_vec(&certificate).unwrap();
            let mut homes=BTreeSet::new();
            for p in places.iter().filter(|p|p.up) {
                let Some(store)=self.stores.get(&p.id)else{continue};
                if store.admit_recovery_certificate(&certificate_name,&raw).is_ok()
                    && store.get(&certificate_name).ok().as_deref()==Some(raw.as_slice()){homes.insert(p.home);}
            }
            if homes.len()<2{return Err(Error::Refused("final recovery admission is pending independent homes".into()));}
            brought.staged.remove(&name);brought.done.insert(name,under);
            self.write_checkpoint(BROUGHT,brought)?;
            let _=self.dir.remove(self.dir.join(STAGED).join(&file));
        }
        let mut latched = BTreeSet::new();
        for p in places.iter().filter(|p|p.up) {
            let Some(store)=self.stores.get(&p.id) else {continue};
            let on=||store.retention_protected("").unwrap_or(false);
            // latching has the box go through all it retains: once is enough
            if store.exists(current).unwrap_or(false) && (on() || (store.latch_protection("").is_ok() && on())) { latched.insert(p.home); }
        }
        if latched.len()<2 { return Err(Error::Refused("protected policy is pending durable home-diverse latches".into())); }
        self.latch_local()?;
        self.mark_account_protected()?;
        atomic_write(&self.dir, ACK, self.recovery_ack_hash()?.as_bytes(),self.faults.as_deref())?;
        Ok(())
    }

    // The newest state first: an old save's turn never leaves it unpinned
    fn commit_current(&mut self,places:&[Place],protect:bool,records:&[Arc<Record>])->Result<(Vec<u8>,Certificate),Error> {
        let mut snapshot = Snapshot { catalog:(*self.cat).clone(),ring:self.ring.clone(),account:self.account.clone(),auxiliary:self.recovery_auxiliary()? };
        // a file listed by a device that has not finished sending it has
        // nothing here to hold on to yet: the rest is committed without it,
        // and it is covered by the commit after it arrives
        // A version gone for good (purged, or thinned out of the history) is
        // no longer held on to: the commits before this one keep it for their
        // 90 days, and named again here it would stay on the boxes for ever
        let gone=snapshot.catalog.index.forgotten.clone();
        snapshot.catalog.index.versions.retain(|v|!contains_id(&gone,&v.id));
        let waiting: BTreeSet<Hash> = snapshot.catalog.index.versions.iter().filter(|v| !v.deleted && coming(&snapshot.catalog, &v.content)).map(|v| v.content).collect();
        snapshot.catalog.index.versions.retain(|v| v.deleted || !waiting.contains(&v.content));
        if protect { self.repair_recovery(&mut snapshot,places)?; }
        let current_state=snapshot_state(&snapshot)?;
        let existing=records.iter().find(|r|r.envelope.protected==protect && r.state==current_state).map(|r|r.bytes()).transpose()?;
        let (bytes,certificate)=self.publish_snapshot(&snapshot,protect,Vec::new(),places,existing.as_deref(),records)?;
        atomic_write(&self.dir,"recovery-current",recovery::name(&bytes).as_bytes(),self.faults.as_deref())?;
        self.write_checkpoint(LAST_CERTIFICATE,&Some(certificate.clone()))?;
        Ok((bytes,certificate))
    }

    fn note_chunks(&self,authority:Hash,chunks:impl IntoIterator<Item=Hash>) {
        let mut facts=self.recovery_facts.lock().unwrap();
        for digest in chunks {
            if facts.chunks.contains(&(authority,digest)) {continue;}
            facts.charge(96);facts.chunks.insert((authority,digest));
        }
    }

    // What this device's last commit proved holds after a restart: the boxes
    // it names have pinned those pieces and chunks, and its versions were
    // restored before it was signed. Only this device's own signed word counts.
    // Anything amiss here only has the next commit read more
    fn take_up_last_commit(&self) {
        {
            let mut facts=self.recovery_facts.lock().unwrap();
            if std::mem::replace(&mut facts.primed,true) {return;}
        }
        let _=self.last_commit_facts();
    }
    fn last_commit_facts(&self)->Result<(),Error> {
        let name=fs::read_to_string(self.dir.join("recovery-current"))?;
        let digest=name.strip_prefix(recovery::PREFIX).ok_or(Error::Corrupt("last commit"))?;
        let bytes=recovery::read_envelope(&self.dir.join(JOURNAL).join(digest))?;
        if recovery::name(&bytes)!=name {return Err(Error::Corrupt("last commit"));}
        let Some(certificate)=self.read_checkpoint::<Option<Certificate>>(LAST_CERTIFICATE) else {return Ok(())};
        let (envelope,account)=Envelope::parse(&bytes)?;
        if account.owner!=self.owner() || envelope.signer!=hex::encode(self.device.public()) || certificate.commit!=*blake3::hash(&bytes).as_bytes() {return Ok(());}
        let fetch=|part:&recovery::MetadataChunk|self.recovery_metadata_chunk(part);
        certificate.verify_placement_for_envelope_with(&bytes,&fetch)?;
        let snapshot=Envelope::open_member_with(&bytes,&self.ring,&fetch)?;
        let ring=snapshot.ring.encode();
        let held=envelope.all_metadata_chunks();
        for receipt in &certificate.receipts {self.note_chunks(receipt.authority,held.iter().map(|c|c.digest));}
        let places:HashMap<Hash,u64>=certificate.assignment.bindings.iter().map(|b|(b.authority,b.place)).collect();
        let mut facts=self.recovery_facts.lock().unwrap();
        for v in snapshot.catalog.index.versions.iter().filter(|v|!v.deleted) {
            facts.charge(48);facts.plaintext.insert(version_fact(&snapshot,&ring,v));
        }
        let mut groups=crate::recovery_list::Items::of(&certificate.groups,certificate.group_list.as_ref(),&fetch)?;
        while let Some(group)=groups.read()? {
            let Some(st)=snapshot.catalog.bundles.get(&group.bundle).and_then(|b|b.stripe.as_ref()) else {continue};
            let key=stripe_fact(st);
            for piece in group.pieces {
                let Some(place)=places.get(&piece.authority) else {continue};
                facts.note_piece(key,PieceFact{piece:piece.index,place:*place,authority:piece.authority,digest:piece.digest});
            }
        }
        let mut required=envelope.requirement_items(&fetch)?;
        while let Some(group)=required.read()? {
            let Some(st)=snapshot.catalog.bundles.get(&group.bundle).and_then(|b|b.stripe.as_ref()) else {continue};
            facts.note_group(stripe_fact(st),group);
        }
        Ok(())
    }

    /// Authorized unlocked-device sampling. Reports only counts and status;
    /// recovered plaintext goes straight to a sink and is never sent to boxes.
    pub fn verify_recovery_sample(&self,limit:usize)->Result<VerificationStatus,Error> {
        match self.verify_sample_batch(limit) {
            Ok(status)=>Ok(status),Err(error)=>{
                *self.recovery_facts.lock().unwrap()=RecoveryFacts::default();
                let mut status=self.verification_record("recovery-verification");status.pending=false;status.success=false;
                atomic_write(&self.dir,"recovery-verification",&serde_json::to_vec(&status).unwrap(),None)?;Err(error)
            }
        }
    }
    fn verify_sample_batch(&self, limit: usize) -> Result<VerificationStatus, Error> {
        let previous:VerificationStatus = fs::read(self.dir.join("recovery-verification")).ok()
            .and_then(|b|serde_json::from_slice(&b).ok()).unwrap_or_default();
        let pending=VerificationStatus{checked_at:self.now(),last_success:previous.last_success,cursor:previous.cursor,skipped:limit==0,pending:limit>0,..Default::default()};
        atomic_write(&self.dir,"recovery-verification",&serde_json::to_vec(&pending).unwrap(),None)?;
        let records=self.recovery_records()?;
        // Store only identities and candidate record indices, never every
        // decoded catalog. The selected snapshot is decoded on demand.
        // The newest save and a few of the others in turn: decoding all of a
        // long history would take longer than the sample
        let mut unique=BTreeMap::new();
        let newest=(0..records.len()).max_by_key(|i|records[*i].envelope.sequence);
        let turn=(previous.cursor/limit.max(1)).wrapping_mul(SAMPLED)%records.len().max(1);
        let others=(0..records.len()).cycle().skip(turn).take(records.len()).filter(|i|Some(*i)!=newest).take(SAMPLED);
        let mut entries=0usize;
        for i in newest.into_iter().chain(others) {
            if i!=newest.unwrap_or(i) && entries>=SAMPLED_VERSIONS {break;}
            let snapshot=records[i].snapshot(self)?;
            for version in snapshot.catalog.index.versions.iter().filter(|v|!v.deleted) {
                entries+=1;
                unique.entry(version.id).or_insert_with(Vec::new).push(i);
            }
        }
        let versions:Vec<_>=unique.into_iter().collect();
        #[derive(Default,Serialize,Deserialize)]
        struct Cursor {device:u64,seq:u64,chunk:usize,fingerprint:String,remaining:usize,started:u64}
        let mut cursor:Cursor=self.read_checkpoint("recovery-plaintext-cursor");
        let mut position=if cursor.remaining>0 {versions.iter().position(|(id,_)|id.device==cursor.device && id.seq==cursor.seq).unwrap_or(previous.cursor%versions.len().max(1))}else{previous.cursor%versions.len().max(1)};
        let mut result=VerificationStatus {checked_at:self.now(),cursor:position,
            last_success:previous.last_success,success:false,skipped:limit==0 || versions.is_empty(),..VerificationStatus::default()};
        if result.skipped {
            atomic_write(&self.dir,"recovery-verification",&serde_json::to_vec(&result).unwrap(),None)?;return Ok(result);
        }
        if cursor.remaining==0 {cursor.remaining=limit.min(versions.len());cursor.chunk=0;cursor.fingerprint.clear();cursor.started=self.now();}
        let budget=std::cell::Cell::new(256u64<<20);
        // one pack at a time, kept from file to file: many lie in the same
        let mut chunks=0usize;let mut cached=None;
        while cursor.remaining>0 && chunks<32 && budget.get()>0 {
            let (id,candidates)=&versions[position];
            cursor.device=id.device;cursor.seq=id.seq;
            let mut progressed=false;let mut deferred=false;
            for index in candidates {
                let snapshot=records[*index].snapshot(self)?;
                let Some(version)=snapshot.catalog.index.versions.iter().find(|v|v.id==*id)else{continue};
                let refs=snapshot.catalog.manifests.get(&version.content).ok_or(Error::Corrupt("sample manifest"))?;
                let mut identity=blake3::Hasher::new();identity.update(&version.content);identity.update(&version.size.to_le_bytes());
                for r in refs.iter() {identity.update(&r.id);identity.update(&r.len.to_le_bytes());}
                let fingerprint=identity.finalize().to_hex().to_string();
                if cursor.fingerprint!=fingerprint {cursor.chunk=0;cursor.fingerprint=fingerprint;}
                if cursor.chunk>refs.len(){cursor.chunk=0;}
                let take=(32-chunks).min(refs.len()-cursor.chunk);
                let mut failed=false;
                // Partial chunks are authenticated, but aren't a restored version.
                for _ in 0..take {
                    match snapshot.restore_chunks(version,&|name|self.recovery_snapshot_piece(&snapshot,name,Some(&budget)),&mut std::io::sink(),&mut cached,cursor.chunk,1) {
                        Ok(())=>{cursor.chunk+=1;chunks+=1;progressed=true;},
                        Err(_) if budget.get()==0=>{deferred=true;break;},
                        Err(_)=>{failed=true;cached=None;break;},
                    }
                }
                if deferred {break;}
                if !failed && cursor.chunk==refs.len() {
                    if refs.is_empty(){snapshot.restore_chunks(version,&|_|vec![],&mut std::io::sink(),&mut cached,0,0)?;}
                    result.checked_versions+=1;cursor.remaining-=1;cursor.chunk=0;cursor.fingerprint.clear();
                    position=(position+1)%versions.len();progressed=true;break;
                }
                if !failed {break;}
            }
            if deferred {break;}
            if !progressed {
                *self.recovery_facts.lock().unwrap()=RecoveryFacts::default();
                atomic_write(&self.dir,"recovery-verification",&serde_json::to_vec(&result).unwrap(),None)?;
                return Err(Error::Refused("no retained recovery placement restored the sampled version".into()));
            }
        }
        let (next,_)=&versions[position];cursor.device=next.device;cursor.seq=next.seq;
        result.cursor=position;result.pending=cursor.remaining>0;result.success= !result.pending;
        if result.success {result.last_success=cursor.started;}
        self.write_checkpoint("recovery-plaintext-cursor",&cursor)?;
        atomic_write(&self.dir,"recovery-verification",&serde_json::to_vec(&result).unwrap(),None)?;

        Ok(result)
    }

    pub fn recovery_verification_status(&self)->VerificationStatus {
        fs::read(self.dir.join("recovery-verification")).ok().and_then(|b|serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Full ciphertext validation uses authenticated immutable stripe hashes;
    /// timestamps here schedule diagnostics only, never permit destruction.
    pub fn verify_recovery_ciphertext(&self)->Result<VerificationStatus,Error> {
        match self.verify_ciphertext_batch(64) {
            Ok(status)=>Ok(status),Err(error)=>{
                *self.recovery_facts.lock().unwrap()=RecoveryFacts::default();
                let mut status=self.verification_record("recovery-ciphertext-verification");status.pending=false;status.success=false;
                atomic_write(&self.dir,"recovery-ciphertext-verification",&serde_json::to_vec(&status).unwrap(),None)?;
                Err(error)
            }
        }
    }

    fn verify_ciphertext_batch(&self,max_objects:usize)->Result<VerificationStatus,Error> {
        // what was last found right, and the bytes read since this check began
        #[derive(Default,Serialize,Deserialize)]
        struct Cursor {after:String,store:usize,started:u64,read:u64}
        // one check's share of the library: the next goes on from there, so a
        // large one is gone through over days and no device reads it all daily
        const SHARE:u64=256<<20;
        const MAX_OBJECT:u64=80<<20;
        const BATCH_BYTES:u64=128<<20;
        const BLOCK:u64=4<<20;
        let previous=self.verification_record("recovery-ciphertext-verification");
        let mut result=VerificationStatus{checked_at:self.now(),last_success:previous.last_success,pending:true,..Default::default()};
        atomic_write(&self.dir,"recovery-ciphertext-verification",&serde_json::to_vec(&result).unwrap(),None)?;
        let records=self.recovery_records()?;
        let mut stores:Vec<_>=self.stores.iter().collect();stores.sort_by_key(|(id,_)|**id);
        // Signed envelope requirements already bind exact ciphertext digests.
        // The next objects by name are picked out of the records' lists, read
        // one chunk at a time and each chunk once: what a save adds is met in
        // its turn and does not start the check over. Memory is the window
        // plus one id per bundle, however large the library.
        // with a piece goes its group: one that no box has any more is no
        // fault while the others still make the whole
        type What=(Hash,Option<PathBuf>,Option<Arc<RequiredGroup>>);
        type Push<'a>=&'a mut dyn FnMut(String,Hash,Option<PathBuf>,Option<&Arc<RequiredGroup>>);
        let plan=|after:&str|->Result<Vec<(String,What)>,Error> {
            let mut window=BTreeMap::<String,What>::new();
            let mut push=|name:String,digest:Hash,local:Option<PathBuf>,group:Option<&Arc<RequiredGroup>>|{
                if name.as_str()<=after || (window.len()>=max_objects && window.last_key_value().is_some_and(|(last,_)|name>*last)) {return;}
                window.insert(name,(digest,local,group.cloned()));
                if window.len()>max_objects {window.pop_last();}
            };
            let mut bundles=HashMap::<Hash,Hash>::new();let mut seen=HashSet::<Hash>::new();
            let mut group=|group:RequiredGroup,push:Push|->Result<(),Error> {
                let mut all=blake3::Hasher::new();for d in &group.digests{all.update(d);}
                let all=*all.finalize().as_bytes();
                match bundles.insert(group.bundle,all) {
                    Some(old) if old!=all => return Err(Error::Tampered("conflicting ciphertext requirements")),
                    Some(_) => return Ok(()),
                    None => {}
                }
                let group=Arc::new(group);
                for (piece,digest) in group.digests.iter().enumerate() {push(piece_name(&group.bundle,group.k,group.m,piece as u32),*digest,None,Some(&group));}
                Ok(())
            };
            for record in &records {
                let digest:Hash=hex::decode(record.name.strip_prefix(recovery::PREFIX).unwrap()).map_err(|_|Error::Corrupt("commit digest"))?.try_into().map_err(|_|Error::Corrupt("commit digest"))?;
                push(record.name.clone(),digest,Some(record.path.clone()),None);
                // the lists are in the commit, not in the record kept of it
                let (envelope,_)=Envelope::parse(&record.bytes()?)?;
                for (name,digest) in envelope.metadata_dependencies() {push(name,digest,None,None);}
                for g in envelope.requirements {group(g,&mut push)?;}
                for part in envelope.requirement_list.iter().flat_map(|l|&l.chunks) {
                    if !seen.insert(part.digest) {continue;}
                    let groups:Vec<RequiredGroup>=serde_json::from_slice(&self.recovery_metadata_chunk(part)?).map_err(|_|Error::Corrupt("recovery list chunk"))?;
                    for g in groups {group(g,&mut push)?;}
                }
            }
            Ok(window.into_iter().collect())
        };
        let mut cursor:Cursor=self.read_checkpoint("recovery-ciphertext-cursor");
        if cursor.started==0 || previous.success {(cursor.started,cursor.read,cursor.store)=(self.now(),0,0);}
        let mut items=plan(&cursor.after)?;
        let whole=items.len()<max_objects;
        items.reverse();
        let mut spent=0u64;let mut objects=0usize;let mut failure=None;
        // a slice of a sync's time, the rest at the next (a sync is the
        // owner's catch-up first: storage-speed-net)
        let until=std::time::Instant::now()+VERIFY_SLICE;
        while !items.is_empty() && cursor.read<SHARE && objects<max_objects && BATCH_BYTES.saturating_sub(spent)>=MAX_OBJECT+(30<<20)
            && (objects==0 || std::time::Instant::now()<until) {
            let Some((name,(expected,local,group)))=items.last() else {break};
            if local.is_none() && cursor.store>=stores.len() {
                cursor.store=0;
                // as many of the others as make the whole, each read
                if let Some(group)=group {
                    let mut good=0;
                    for (piece,digest) in group.digests.iter().enumerate() {
                        if good>=group.k {break;}
                        let other=piece_name(&group.bundle,group.k,group.m,piece as u32);
                        if other==*name {continue;}
                        for (_,store) in &stores {
                            let Ok(bytes)=store.get(&other) else {continue};
                            spent=spent.saturating_add(bytes.len() as u64);cursor.read=cursor.read.saturating_add(bytes.len() as u64);
                            if blake3::hash(&bytes).as_bytes()==digest {good+=1;break;}
                        }
                    }
                    objects+=1;
                    if good>=group.k {cursor.after=name.clone();items.pop();result.checked_versions+=1;continue;}
                }
                failure=Some(Error::Refused("no holder supplied the expected ciphertext".into()));break;
            }
            let mut hash=blake3::Hasher::new();let mut hashed=0u64;let mut valid=false;
            let read=(||->Result<(),Error>{
                let mut file=local.as_ref().map(File::open).transpose()?;
                loop {
                    let bytes=if let Some(file)=file.as_mut() {
                        let mut bytes=vec![0;BLOCK as usize];let n=file.read(&mut bytes)?;bytes.truncate(n);bytes
                    } else {stores[cursor.store].1.get_range(name,hashed,BLOCK)?};
                    spent=spent.saturating_add(bytes.len() as u64);
                    if bytes.len() as u64>BLOCK || hashed.saturating_add(bytes.len() as u64)>MAX_OBJECT {return Err(Error::Corrupt("ciphertext object exceeds work budget"));}
                    hash.update(&bytes);hashed+=bytes.len() as u64;
                    if bytes.is_empty(){valid=hash.finalize().as_bytes()==expected;break;}
                }
                Ok(())
            })();
            objects+=1;
            if read.is_ok() && valid {
                cursor.read=cursor.read.saturating_add(hashed);cursor.after=name.clone();cursor.store=0;items.pop();result.checked_versions+=1;
            }
            else if local.is_some() {failure=Some(Error::Tampered("local recovery journal ciphertext"));break;}
            else {cursor.store+=1;}
        }
        // the last of the library was read: the next check begins again at its
        // first
        let end=items.is_empty() && whole;
        if end && failure.is_none() {cursor.after.clear();}
        result.cursor=result.checked_versions;
        result.pending=failure.is_none() && !end && cursor.read<SHARE;
        result.success=failure.is_none() && !result.pending;
        if result.success {result.last_success=cursor.started;}
        if failure.is_some(){*self.recovery_facts.lock().unwrap()=RecoveryFacts::default();}
        self.write_checkpoint("recovery-ciphertext-cursor",&cursor)?;
        atomic_write(&self.dir,"recovery-ciphertext-verification",&serde_json::to_vec(&result).unwrap(),None)?;
        match failure {Some(error)=>Err(error),None=>Ok(result)}
    }

    fn checkpoint_message<T:Serialize>(&self,name:&str,value:&T)->Result<Vec<u8>,Error> {
        let mut bytes=b"commonty diagnostic checkpoint v1\0".to_vec();bytes.extend(self.owner());bytes.extend(name.as_bytes());
        bytes.extend(serde_json::to_vec(value).map_err(|_|Error::Corrupt("verification checkpoint"))?);Ok(bytes)
    }
    fn read_checkpoint<T:serde::de::DeserializeOwned+Serialize+Default>(&self,name:&str)->T {
        #[derive(Deserialize)] struct Checkpoint<T>{value:T,signature:Vec<u8>}
        let load=(||->Option<T>{
            let bytes=recovery::read_envelope(&self.dir.join(name)).ok()?;
            let value:Checkpoint<T>=serde_json::from_slice(&bytes).ok()?;
            let signature:[u8;64]=value.signature.try_into().ok()?;
            if !crate::keys::verify(&self.device.public(),&self.checkpoint_message(name,&value.value).ok()?,&signature){return None;}
            Some(value.value)
        })();load.unwrap_or_default()
    }
    fn write_checkpoint<T:Serialize>(&self,name:&str,value:&T)->Result<(),Error> {
        let signature=self.device.sign(&self.checkpoint_message(name,value)?).to_vec();
        let bytes=serde_json::to_vec(&serde_json::json!({"value":value,"signature":signature})).map_err(|_|Error::Corrupt("verification checkpoint"))?;
        atomic_write(&self.dir,name,&bytes,None)?;Ok(())
    }

    // A check that failed runs again now, not after its period: after a commit
    // to other boxes or homes than the last, what failed for want of them may
    // pass. What it finds is recorded as any check's is
    fn check_failed_anew(&self) {
        let failed=|name| {let r=self.verification_record(name);r.checked_at!=0 && !r.success && !r.skipped && !r.pending};
        // a failure is in its record, which the status reads
        if failed("recovery-ciphertext-verification") {let _=self.verify_recovery_ciphertext();}
        if failed("recovery-verification") {let _=self.verify_recovery_sample(16);}
        if failed("recovery-synthetic-verification") {let _=self.verify_recovery_synthetic();}
    }

    pub(super) fn verification_record(&self,name:&str)->VerificationStatus {
        fs::read(self.dir.join(name)).ok().and_then(|b|serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// A generated round trip exercises fresh encryption, encoded writes and
    /// verified reconstruction without reading user plaintext.
    pub fn verify_recovery_synthetic(&self)->Result<VerificationStatus,Error> {
        let previous=self.verification_record("recovery-synthetic-verification");
        let mut result=VerificationStatus{checked_at:self.now(),last_success:previous.last_success,..Default::default()};
        atomic_write(&self.dir,"recovery-synthetic-verification",&serde_json::to_vec(&result).unwrap(),None)?;
        let run=(||->Result<(),Error>{
            let plain=crypto::random_bytes::<65536>()?;
            let key=crypto::random_bytes::<32>()?;
            let id=crypto::random_bytes::<32>()?;
            let sealed=crypto::seal(&key,&id,&plain)?;
            let protected=self.protection_established();
            let (k,m)=if protected {(2,1)}else{(1,0)};
            let places=self.protection_places()?;
            let (piece_len,files)=pipeline::pieces(&id,&sealed,k,m)?;
            let chosen=choose(&places,&[],(k+m) as u64,files[0].file.len() as u64).ok_or(Error::NoRoom{pieces:(k+m) as u64})?;
            let holders:Vec<_>=chosen.iter().enumerate().map(|(i,p)|Holder{piece:i as u64,place:*p,gen:0}).collect();
            if protected && !commonty_storage_core::durable::survives_home_loss(&holders,&places,k as u64,m as u64) {
                return Err(Error::Refused("synthetic recovery check lacks independent homes".into()));
            }
            let mut stripe=Stripe{bundle:id,k:k as u32,m:m as u32,piece_len,len:sealed.len() as u64,
                fingerprints:files.iter().map(|f|f.fingerprint).collect(),roots:files.iter().map(|f|f.root).collect(),
                signer:[0;32],signature:[0;64],rev:1,holders};
            stripe.sign(self.device.as_ref());
            for (i,(place,file)) in chosen.iter().zip(&files).enumerate() {
                let name=piece_name(&id,k as u32,m as u32,i as u32);
                recovery::reserve_write(self.stores[place].as_ref(),&name,&file.file)?;
                self.stores[place].put(&name,&file.file)?;
            }
            let homes:BTreeSet<_>=if protected {places.iter().filter(|p|chosen.contains(&p.id)).map(|p|p.home).collect()}else{BTreeSet::from([0])};
            for lost in homes {
                let bytes=recovery::rebuild(&stripe,&|name|chosen.iter().filter(|p|places.iter().any(|x|x.id==**p && x.home!=lost)).filter_map(|p|self.stores[p].get(name).ok()).collect())?;
                if crypto::open(&key,&id,&bytes)?!=plain {return Err(Error::Tampered("synthetic recovery plaintext mismatch"));}
            }
            for (i,place) in chosen.iter().enumerate() {self.stores[place].delete(&piece_name(&id,k as u32,m as u32,i as u32))?;}
            Ok(())
        })();
        result.success=run.is_ok();result.checked_versions=usize::from(result.success);
        if result.success {result.last_success=self.now();}
        atomic_write(&self.dir,"recovery-synthetic-verification",&serde_json::to_vec(&result).unwrap(),None)?;
        run?;Ok(result)
    }

    // The checks read stored data back, and after a week away all are due at
    // once, when someone waits for the sync: one that took something in puts
    // them off. Not for ever, where something new arrives every time: a check
    // put off for longer than its limit then runs, one a sync, once what was
    // taken in is told. The first sync after a gap is a person's catch-up and
    // puts off still, unless five such have passed.
    pub(super) fn verify_recovery_if_due(&self,took_in:bool)->Result<(),Error> {
        if !crate::protection::ON {return Ok(());}
        const DAY:u64=86_400;
        const WEEK:u64=7*DAY;
        // A diagnostic failure stays visible but is retried at most hourly.
        // Wall clock only schedules work; it never authorizes reclamation.
        let due=|status:VerificationStatus,period| {
            let now=self.now();
            if status.pending {return now<status.checked_at || now.saturating_sub(status.checked_at)>=60;}
            let retry_due=status.checked_at==0 || now<status.checked_at || now-status.checked_at>=3600;
            retry_due && (status.last_success==0 || now<status.last_success || now-status.last_success>=period)
        };
        let mut failure=None;
        let checks=[("recovery-ciphertext-verification",DAY,DAY),("recovery-verification",WEEK,2*DAY),
            ("recovery-synthetic-verification",WEEK,2*DAY)];
        for (name,period,limit) in checks {
            let put_off=self.dir.join(format!("{name}-put-off"));
            let waiting=due(self.verification_record(name),period);
            if waiting && took_in && !self.put_off_long_enough(&put_off,limit)? {continue;}
            match self.dir.remove(&put_off) {
                Err(e) if e.kind()!=std::io::ErrorKind::NotFound=>return Err(e.into()),
                _=>{}
            }
            if !waiting {continue;}
            let ran=match name {
                "recovery-ciphertext-verification"=>self.verify_recovery_ciphertext().map(drop),
                "recovery-verification"=>self.verify_recovery_sample(16).map(drop),
                _=>self.verify_recovery_synthetic().map(drop),
            };
            if let Err(error)=ran {failure=Some(error);}
            if took_in {break;}
        }
        match failure {Some(error)=>Err(error),None=>Ok(())}
    }

    // Notes that a sync put a check off: when the first one did, when the last
    // did, and how many came more than an hour after the one before
    fn put_off_long_enough(&self,note:&std::path::Path,limit:u64)->Result<bool,Error> {
        let now=self.now();
        // no note is no check put off yet; one that cannot be read is said
        let old:Vec<u64>=crate::kept::read(note)?.map(|b|String::from_utf8_lossy(&b).split_whitespace().filter_map(|n|n.parse().ok()).collect()).unwrap_or_default();
        let (since,last,gaps)=match old[..] {[since,last,gaps] if since<=now=>(since,last,gaps),_=>(now,now,0)};
        let after_gap=now.saturating_sub(last)>3600;
        let gaps=gaps+u64::from(after_gap);
        if now-since>=limit && (!after_gap || gaps>=5) {return Ok(true);}
        atomic_write(&self.dir,note.file_name().and_then(|n|n.to_str()).unwrap_or_default(),format!("{since} {now} {gaps}").as_bytes(),None)?;
        Ok(false)
    }
}

/// A placement the device writes never puts a piece where the owner's keep
/// record lets that piece go (kept at a higher place, whose copy is whole):
/// that copy goes to the kept place instead, or, when the placement already
/// has the piece there, it is left out. When the kept place already holds
/// another piece of the placement, the copy goes to another candidate
/// (`places`, with their homes), one in a home the placement does not use
/// first, that the record does not let it go from.
pub(crate) fn respect_let_go(holders:&mut Vec<Holder>,keep:Option<&crate::stripe::Keep>,places:&[(u64,u64)],whole:&dyn Fn(u64,u64)->bool) {
    let Some(kp)=keep else {return};
    let lets_go=|piece:u64,place:u64|commonty_storage_core::repair::give_way_to(&kp.kept,piece,place).filter(|y|whole(piece,*y));
    let home=|place:u64|places.iter().find(|(p,_)|*p==place).map(|(_,h)|*h);
    let original=holders.clone();
    let mut out:Vec<Holder>=Vec::with_capacity(holders.len());
    for h in &original {
        let Some(y)=lets_go(h.piece,h.place) else {
            if !out.iter().any(|o|o.piece==h.piece&&o.place==h.place) {out.push(*h);}
            continue;
        };
        if out.iter().any(|o|o.piece==h.piece&&o.place==y) {continue;}
        let taken=|place:u64|out.iter().chain(original.iter()).any(|o|o.place==place&&o.piece!=h.piece);
        let place=if !taken(y) {Some(y)} else {
            let homes:BTreeSet<u64>=out.iter().chain(original.iter()).filter(|o|o.piece!=h.piece).filter_map(|o|home(o.place)).collect();
            let free=|p:&&(u64,u64)|!taken(p.0)&&lets_go(h.piece,p.0).is_none()&&p.0!=h.place;
            places.iter().filter(free).find(|(_,hm)|!homes.contains(hm)).or_else(||places.iter().find(free)).map(|(p,_)|*p)
        };
        match place {
            Some(place)=>out.push(Holder{place,..*h}),
            // nowhere else: the placement keeps it, and the commit check
            // decides; the box will not drop a copy that is listed
            None=>out.push(*h),
        }
    }
    *holders=out;
}

#[cfg(test)]
mod let_go_tests {
    use super::*;
    fn keep(kept:&[(u64,u64)])->crate::stripe::Keep {
        crate::stripe::Keep{bundle:[0;32],k:2,m:1,rev:1,seen:vec![0;3],kept:kept.iter().map(|&(piece,place)|Holder{piece,place,gen:0}).collect(),signer:[0;32],signature:[0;64]}
    }
    fn h(piece:u64,place:u64)->Holder {Holder{piece,place,gen:0}}
    #[test]
    fn a_placement_never_writes_where_the_keep_record_lets_the_piece_go() {
        // piece 0 kept at 9 (higher), whole: a placement at 5 goes to 9
        let kp=keep(&[(0,9),(1,7),(2,8)]);
        let mut hs=vec![h(0,5),h(1,7),h(2,8)];
        respect_let_go(&mut hs,Some(&kp),&[],&|_,_|true);
        assert_eq!(hs,vec![h(0,9),h(1,7),h(2,8)]);
        // the placement already has piece 0 at 9 too: the copy at 5 is left out
        let mut hs=vec![h(0,5),h(0,9),h(1,7),h(2,8)];
        respect_let_go(&mut hs,Some(&kp),&[],&|_,_|true);
        assert_eq!(hs,vec![h(0,9),h(1,7),h(2,8)]);
        // the kept copy is not whole: the record lets nothing go there, the placement stands
        let mut hs=vec![h(0,5),h(1,7),h(2,8)];
        respect_let_go(&mut hs,Some(&kp),&[],&|piece,place|!(piece==0&&place==9));
        assert_eq!(hs,vec![h(0,5),h(1,7),h(2,8)]);
        // a place above the kept one, or kept itself, is not let go
        let mut hs=vec![h(0,12),h(1,7),h(2,8)];
        respect_let_go(&mut hs,Some(&kp),&[],&|_,_|true);
        assert_eq!(hs,vec![h(0,12),h(1,7),h(2,8)]);
        // the kept place holds another piece of the placement: another
        // candidate, in a home the placement does not use, takes it
        let kp=keep(&[(0,9),(1,9),(2,8)]);
        let mut hs=vec![h(0,5),h(1,9),h(2,8)];
        respect_let_go(&mut hs,Some(&kp),&[(5,1),(6,1),(8,3),(9,2),(11,4)],&|_,_|true);
        assert_eq!(hs,vec![h(0,11),h(1,9),h(2,8)]);
        // no record: nothing changes
        let mut hs=vec![h(0,5)];
        respect_let_go(&mut hs,None,&[],&|_,_|true);
        assert_eq!(hs,vec![h(0,5)]);
    }
}

#[cfg(test)]
mod resource_tests {
    use super::*;
    use crate::boxes::MemStore;
    // a commit in the journal is never asked of the boxes again: every pass
    // asked every box for every commit, most of a device's catch-up
    // (storage-speed-net)
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn journaled_commits_are_not_read_from_the_boxes_again() {
        let dir=tempfile::tempdir().unwrap();let (mut client,_)=Client::init(dir.path(),"journal").unwrap();
        let boxes:Vec<Arc<MemStore>>=(0..3).map(|_|Arc::new(MemStore::retaining(256<<20))).collect();
        // one home: best effort, whose commits are read as bootstrap ones
        for (i,b) in boxes.iter().enumerate() {client.attach(100+i as u64,"r","h0",&format!("b{i}"),b.clone());}
        for i in 0..3 {client.put(&format!("file{i}"),b"retained").unwrap();client.flush().unwrap();}
        assert!(!client.protection_established());
        let records=client.recovery_records().unwrap();
        assert!(!records.is_empty());
        for b in &boxes {b.reads.store(0,std::sync::atomic::Ordering::SeqCst);}
        client.recovery_records().unwrap();
        let reads:u64=boxes.iter().map(|b|b.reads.load(std::sync::atomic::Ordering::SeqCst)).sum();
        assert_eq!(reads,0,"journaled commits read from the boxes again");
    }

    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn signed_history_index_is_rebuilt_after_tampering_and_never_masks_scrub_corruption() {
        let dir=tempfile::tempdir().unwrap();let (mut client,_)=Client::init(dir.path(),"index").unwrap();
        for i in 0..3 {client.attach(100+i,"r",&format!("h{i}"),&format!("b{i}"),Arc::new(MemStore::retaining(256<<20)));}
        client.put("file",b"retained").unwrap();client.flush().unwrap();
        let records=client.recovery_records().unwrap();let record=&records[0];
        let path=dir.path().join("recovery-index").join(record.name.strip_prefix(recovery::PREFIX).unwrap());
        let mut value:serde_json::Value=serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        value["summary"]["envelope"]["protected"]=serde_json::Value::Bool(false);
        fs::write(&path,serde_json::to_vec(&value).unwrap()).unwrap();
        assert!(client.load_summary(&record.name).is_none());
        // as after a restart: within a session the notes are not read again
        *client.recovery_facts.lock().unwrap()=RecoveryFacts::default();
        client.recovery_records().unwrap();assert!(client.load_summary(&record.name).is_some());
        fs::write(&record.path,b"corrupt encrypted journal").unwrap();
        assert!(client.verify_recovery_ciphertext().is_err());
        assert!(!client.protection_status().current_protected);
    }

    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn plaintext_sampling_resumes_a_bounded_cycle_without_early_success() {
        let dir=tempfile::tempdir().unwrap();let (mut client,_)=Client::init(dir.path(),"plaintext cursor").unwrap();
        for i in 0..3 {client.attach(100+i,"r",&format!("h{i}"),&format!("b{i}"),Arc::new(MemStore::retaining(256<<20)));}
        for i in 0..40 {client.put(&format!("file{i}"),b"retained plaintext").unwrap();}
        client.flush().unwrap();client.clock=Some(100);
        let first=client.verify_recovery_sample(40).unwrap();assert!(first.pending);assert!(!first.success);assert_eq!(first.checked_versions,32);assert_eq!(first.last_success,0);
        let second=client.verify_recovery_sample(40).unwrap();assert!(second.success);assert!(!second.pending);assert_eq!(second.checked_versions,8);assert_eq!(second.last_success,100);
    }

    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn ciphertext_scrub_resumes_without_reporting_partial_success() {
        let dir=tempfile::tempdir().unwrap();let (mut client,_)=Client::init(dir.path(),"cursor").unwrap();
        for i in 0..3 {client.attach(100+i,"r",&format!("h{i}"),&format!("b{i}"),Arc::new(MemStore::retaining(256<<20)));}
        client.put("file",b"retained").unwrap();client.flush().unwrap();client.clock=Some(100);
        let first=client.verify_ciphertext_batch(1).unwrap();assert!(first.pending);assert!(!first.success);assert_eq!(first.last_success,0);
        assert!(client.protection_status().current_protected);
        let path=dir.path().join("recovery-ciphertext-cursor");
        let mut corrupt:serde_json::Value=serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        corrupt["value"]["after"]=serde_json::json!("~");fs::write(path,serde_json::to_vec(&corrupt).unwrap()).unwrap();
        assert!(client.verify_ciphertext_batch(1).unwrap().pending,"forged progress must not claim completion");
        let mut complete=false;
        for _ in 0..16 {let next=client.verify_ciphertext_batch(1).unwrap();if next.success {assert!(!next.pending);assert_eq!(next.last_success,100);complete=true;break;}}
        assert!(complete,"bounded passes must make progress to full coverage");
    }

    // one box gone with its pieces: what the others can make again is no
    // fault, what they cannot is
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn a_piece_only_a_lost_box_had_is_no_fault_while_the_others_make_the_whole() {
        let dir=tempfile::tempdir().unwrap();let (mut client,_)=Client::init(dir.path(),"lost").unwrap();
        let stores:Vec<_>=(0..3).map(|i|{let s=Arc::new(MemStore::retaining(256<<20));client.attach(100+i,"r","one",&format!("b{i}"),s.clone());s}).collect();
        client.put("file",&[7;30_000]).unwrap();client.flush().unwrap();
        let whole=client.verify_recovery_ciphertext().unwrap();assert!(whole.success);
        stores[0].offline.store(true,std::sync::atomic::Ordering::SeqCst);
        let less=client.verify_recovery_ciphertext().unwrap();assert!(less.success);assert_eq!(less.checked_versions,whole.checked_versions);
        stores[1].offline.store(true,std::sync::atomic::Ordering::SeqCst);
        assert!(client.verify_recovery_ciphertext().is_err());
    }

    // The plan used to stop at 65,536 objects, leaving a large library pending
    // forever. 25,000 bundles are 75,000 pieces in one signed record.
    #[test]
    fn ciphertext_verification_covers_libraries_past_65536_objects() {
        let dir=tempfile::tempdir().unwrap();let (mut client,_)=Client::init(dir.path(),"large").unwrap();
        // in memory: what is counted is passes, each cut by the clock
        let store=Arc::new(MemStore::modelled(1<<30));client.attach(100,"r","h0","b0",store.clone());
        let mut requirements=Vec::new();
        for i in 0..25_000u32 {
            let bundle=*blake3::hash(&i.to_le_bytes()).as_bytes();
            let digests=(0..3u32).map(|p|{let bytes=[i.to_le_bytes(),p.to_le_bytes()].concat();store.put(&piece_name(&bundle,2,1,p),&bytes).unwrap();*blake3::hash(&bytes).as_bytes()}).collect();
            requirements.push(RequiredGroup{bundle,k:2,m:1,digests});
        }
        requirements.sort_by_key(|r|r.bundle);
        let bytes=Envelope::create_retaining_chunked(&client.cat,&client.ring,&client.account,client.device.as_ref(),false,vec![],vec![],1,requirements,
            &BTreeMap::new(),&Anchors::default(),&[],vec![],&mut |name,chunk|{atomic_write(&client.dir,name,chunk,None)?;store.put(name,chunk)?;Ok(())}).unwrap();
        client.journal(&bytes).unwrap();
        let mut checked=0;let mut passes=0;
        loop {
            let status=client.verify_ciphertext_batch(20_000).unwrap();checked+=status.checked_versions;passes+=1;
            if status.success {break;}
            assert!(status.pending && passes<8,"{status:?}");
        }
        assert!(checked>75_000,"{checked} objects verified");
    }

    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn a_failed_check_runs_again_after_a_commit_to_other_boxes() {
        let dir=tempfile::tempdir().unwrap();let (mut client,_)=Client::init(dir.path(),"again").unwrap();
        let mut stores=Vec::new();
        for i in 0..3 {let store=Arc::new(MemStore::retaining(256<<20));client.attach(100+i,"r",&format!("h{i}"),&format!("b{i}"),store.clone());stores.push(store);}
        client.put("file",b"retained").unwrap();client.flush().unwrap();client.clock=Some(100);
        client.verify_recovery_if_due(false).unwrap();
        for store in &stores{store.offline.store(true,std::sync::atomic::Ordering::SeqCst);}
        client.clock=Some(100+7*86400);assert!(client.verify_recovery_if_due(false).is_err());
        for store in &stores{store.offline.store(false,std::sync::atomic::Ordering::SeqCst);}
        assert!(!client.recovery_verification_status().success);
        client.attach(103,"r","h3","b3",Arc::new(MemStore::retaining(256<<20)));
        assert!(client.commit_recovery().unwrap().current_protected);
        assert!(client.recovery_verification_status().success);
    }

    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn failed_verification_is_visible_without_retrying_each_sync() {
        let dir=tempfile::tempdir().unwrap();let (mut client,_)=Client::init(dir.path(),"retry").unwrap();
        let mut stores=Vec::new();
        for i in 0..3 {let store=Arc::new(MemStore::retaining(256<<20));client.attach(100+i,"r",&format!("h{i}"),&format!("b{i}"),store.clone());stores.push(store);}
        client.put("file",b"retained").unwrap();client.flush().unwrap();client.clock=Some(100);
        client.verify_recovery_if_due(false).unwrap();
        for store in &stores{store.offline.store(true,std::sync::atomic::Ordering::SeqCst);}
        client.clock=Some(100+7*86400);assert!(client.verify_recovery_if_due(false).is_err());
        let failed=client.recovery_verification_status();assert!(!failed.success);assert_eq!(failed.last_success,100);
        client.clock=Some(101+7*86400);client.verify_recovery_if_due(false).unwrap();
        assert_eq!(client.recovery_verification_status().checked_at,failed.checked_at);
        assert!(!client.protection_status().current_protected);
    }
}

#[cfg(test)]
mod pin_tests {
    use crate::boxes::{MemStore, PieceStore};
    use crate::client::Client;
    use std::sync::Arc;

    fn stores() -> Vec<Arc<MemStore>> {
        (0..3).map(|_| Arc::new(MemStore::retaining(256 << 20))).collect()
    }
    fn attach(c: &mut Client, stores: &[Arc<MemStore>]) {
        for (i, s) in stores.iter().enumerate() {
            c.attach(100 + i as u64, "eu", &format!("home{i}"), &format!("box{i}"), s.clone());
        }
        c.set_worker_key([5; 32]).unwrap();
    }

    // Pins a device removed as hostile signed are not signed again: they are
    // set aside and the owner pins those homes again
    #[test]
    fn a_hostile_signers_pins_are_not_carried_over() {
        let t = tempfile::TempDir::new().unwrap();
        let s = stores();
        let (mut laptop, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
        attach(&mut laptop, &s);
        laptop.sync().unwrap();
        laptop.pin_recovery_home("box0", "eu", "home0").unwrap();
        let mut phone = Client::recover(&t.path().join("phone"), "phone", &key).unwrap();
        attach(&mut phone, &s);
        phone.sync().unwrap();
        assert_eq!(phone.pinned_recovery_locations().unwrap().len(), 1);
        let hostile = laptop.device_key().public();
        phone.revoke("laptop").unwrap_or_else(|e| panic!("{e}"));
        // the revoke signed them again: a plain revoke carries them over
        assert_eq!(phone.pinned_recovery_locations().unwrap().len(), 1);
        // pins the hostile device signed are set aside instead
        std::fs::copy(t.path().join("laptop/recovery-homes"), t.path().join("phone/recovery-homes")).unwrap();
        for st in &s {
            let _ = st.delete("recovery/homes");
        }
        assert!(phone.resign_home_pins(&[hostile]).is_err());
        assert!(!t.path().join("phone/recovery-homes").exists());
        assert!(t.path().join("phone/recovery-homes.unconfirmed").exists());
    }
}
