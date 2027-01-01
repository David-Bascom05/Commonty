use super::*;
use commonty_storage::{shared_recovery::{Envelope,Certificate,RequiredGroup,Placement},recovery_certificate::{Binding,Receipt as DurableReceipt},keys::{FileDeviceKey,KeySigner}};
use commonty_storage_core::{durable::{Holder,survives_home_loss},place::Place};

// Cached only for one maintenance transaction, never across liveness checks.
#[derive(Default)]
pub(super) struct Checks {
    certificates: Option<CertificateIndex>,
    pieces: BTreeMap<(Key, Key), bool>,
    safe: BTreeMap<Key, bool>,
    remaining: u64,
    requests: usize,
    bindings: Vec<Binding>,
}
#[derive(Clone)]
struct AdmissionMemo {
    at:std::time::Instant,
    anchors:Vec<Binding>,
    witnesses:Vec<commonty_storage::recovery_certificate::ProtectionLatchReceipt>,
    namespace:String,
    known:BTreeSet<String>,
    frontier:BTreeSet<String>,
    sources:BTreeMap<String,String>,
}
impl AdmissionMemo {
    fn bytes(&self)->usize {
        self.namespace.len()+self.known.iter().chain(&self.frontier).map(|n|n.len()+64).sum::<usize>()+
            self.sources.iter().map(|(name,source)|name.len()+source.len()+128).sum::<usize>()+self.anchors.len()*std::mem::size_of::<Binding>()+
            self.witnesses.iter().map(|proof|std::mem::size_of_val(proof)+proof.namespace.len()+proof.signature.len()).sum::<usize>()
    }
}
fn admissions()->&'static std::sync::Mutex<BTreeMap<Key,AdmissionMemo>> {
    static CACHE:std::sync::OnceLock<std::sync::Mutex<BTreeMap<Key,AdmissionMemo>>>=std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}
const RECOVERY_METADATA_BUDGET:usize=16*1024*1024;
struct CertificateIndex {
    scratch:commonty_storage::recovery::Scratch,
    paths:BTreeMap<Key,Vec<std::path::PathBuf>>,
}
fn read_certificate(path:&std::path::Path)->Option<Certificate>{
    let bytes=std::fs::read(path).ok()?;serde_json::from_slice(&bytes).ok()
}
// a group's identity, for set membership instead of list scans
fn group_id(group:&RequiredGroup)->Result<Key,String>{Ok(digest(&serde_json::to_vec(group).map_err(err)?))}
#[derive(Clone,Default,Serialize,Deserialize)]
pub struct ScrubProgress {
    identity:Key,
    next_name:usize,
    group:usize,
    probe:usize,
    holders:Vec<(u64,u64)>,
    started:u64,
    signature:Vec<u8>,
}
pub struct ScrubStep { pub complete:bool, pub progress:ScrubProgress, pub checked_bytes:u64, pub started:u64 }
#[derive(Clone,Default,Serialize,Deserialize)]
pub struct PlainProgress {
    identity:Key,
    name_index:usize,
    version:usize,
    seen_files:usize,
    selected:bool,
    filename:String,
    chunk:usize,
    plain_bytes:u64,
    started:u64,
    signature:Vec<u8>,
}
pub struct PlainStep {pub complete:bool,pub cursor:usize,pub next_cursor:Option<usize>,pub progress:Option<PlainProgress>,pub checked_bytes:u64,pub started:u64}
struct HistoryEntry { path:std::path::PathBuf, sequence:u64, assignment:u64, source:String }
struct History {
    scratch:commonty_storage::recovery::Scratch,
    entries:BTreeMap<String,HistoryEntry>,
    index_bytes:usize,
    // spooled envelopes read back, so passes can be checked to stay linear
    reads:std::cell::Cell<usize>,
}
impl History {
    fn new()->Result<Self,String>{Ok(Self{scratch:commonty_storage::recovery::Scratch::new().map_err(err)?,entries:BTreeMap::new(),index_bytes:0,reads:std::cell::Cell::new(0)})}
    fn insert(&mut self,name:String,bytes:&[u8],envelope:&Envelope)->Result<(),String>{
        if self.entries.contains_key(&name){return Ok(());}
        let cost=name.len()*2+256;
        if self.index_bytes.saturating_add(cost)>RECOVERY_METADATA_BUDGET{return Err("shared recovery name index exceeds bounded capacity; protection remains pending".into());}
        let path=self.scratch.put(bytes).map_err(err)?;
        self.entries.insert(name.clone(),HistoryEntry{path,sequence:envelope.sequence,assignment:envelope.assignment_epoch,source:name});self.index_bytes+=cost;Ok(())
    }
    fn contains_key(&self,name:&str)->bool{self.entries.contains_key(name)}
    fn keys(&self)->impl Iterator<Item=&String>{self.entries.keys()}
    fn raw(&self,name:&str)->Result<Vec<u8>,String>{self.reads.set(self.reads.get()+1);std::fs::read(&self.entries.get(name).ok_or("shared history item unavailable")?.path).map_err(err)}
    fn get(&self,name:&str)->Result<(Vec<u8>,Envelope),String>{let bytes=self.raw(name)?;let envelope=Envelope::parse(&bytes).map_err(err)?;Ok((bytes,envelope))}
    fn iter(&self)->impl Iterator<Item=Result<(String,Vec<u8>,Envelope),String>>+'_ {
        self.keys().map(|name|self.get(name).map(|(bytes,e)|(name.clone(),bytes,e)))
    }
    fn remove(&mut self,name:&str){if self.entries.remove(name).is_some(){self.index_bytes=self.index_bytes.saturating_sub(name.len()*2+256);}}
}

fn recovery_names(store:&dyn PieceStore,prefix:&str)->Result<Vec<String>,String>{
    let mut names=Vec::new();let mut after=String::new();let mut size=0usize;
    loop {
        let page=match store.list_page(prefix,&after,256){Ok(page)=>page,Err(_) if after.is_empty()=>break,Err(error)=>return Err(format!("shared inventory incomplete: {error}"))};
        if page.is_empty(){break;}
        for name in page {
            if name.as_str()<=after.as_str() || !name.starts_with(prefix){return Err("shared inventory cursor did not advance".into());}
            size=size.checked_add(name.len()).ok_or("shared inventory overflow")?;
            if size>RECOVERY_METADATA_BUDGET{return Err("shared inventory exceeds metadata budget; protection remains pending".into());}
            after=name.clone();names.push(name);
        }
    }
    Ok(names)
}
// Epoch chains may be freshly sealed with different nonces while naming the
// same retained files. Compare their exact metadata and effective chunk keys,
// not randomized chain ciphertext, when indexing already protected history.
fn manifest_identity(manifest:&Manifest,epoch:&KeyId)->Result<Key,String>{
    let mut normalized=manifest.clone();normalized.chain.clear();
    for chunk in normalized.chunks.values_mut(){if chunk.key.is_none() && chunk.epoch.is_none(){chunk.epoch=Some(epoch.clone());}}
    let bytes=Zeroizing::new(serde_json::to_vec(&normalized).map_err(err)?);Ok(digest(&bytes))
}
fn disk_place(disk:&Key)->u64{u64::from_le_bytes(disk[..8].try_into().unwrap())}
#[derive(Serialize,Deserialize)]
struct RootCheckpoint {namespace:String,signer:Key,roots:Vec<String>,signature:Vec<u8>}
fn embedded_value(bytes:Vec<u8>,name:&str)->Option<Vec<u8>> {
    let mut pending=vec![bytes];
    while let Some(bytes)=pending.pop(){
        if commonty_storage::shared_recovery::name(&bytes).ok().as_deref()==Some(name){return Some(bytes);}
        if let Ok(envelope)=Envelope::parse(&bytes){pending.extend(envelope.retained_envelopes);}
    }
    None
}
impl Content<'_> {
    /// A chunk of a long shared list (requirements, placements, receipt
    /// pins) from any box: content-addressed, so any copy will do.
    fn list_chunk(&self,part:&commonty_storage::recovery::MetadataChunk)->Result<Vec<u8>,commonty_storage::Error> {
        let name=format!("{}{}",prefix(&self.namespace),part.name());
        self.boxes.iter().find_map(|b|b.store.get_range(&name,0,part.len as u64+1).ok().filter(|bytes|blake3::hash(bytes).as_bytes()==&part.digest))
            .ok_or_else(||commonty_storage::Error::NotFound(format!("shared list chunk {name}")))
    }
    fn loaded(&self,mut envelope:Envelope)->Result<Envelope,String>{envelope.load(&|part|self.list_chunk(part)).map_err(err)?;Ok(envelope)}
    fn certificate_at(&self,path:&std::path::Path)->Option<Certificate>{let mut c=read_certificate(path)?;c.load(&|part|self.list_chunk(part)).ok()?;Some(c)}
    /// A device-authenticated durable frontier remembers acknowledged history
    /// independently of an untrusted holder's future inventory responses.
    pub fn import_recovery_roots(&mut self,bytes:&[u8])->Result<(),String>{
        if bytes.len()>RECOVERY_METADATA_BUDGET{return Err("shared root checkpoint exceeds bounded capacity".into());}
        let mut checkpoint:RootCheckpoint=serde_json::from_slice(bytes).map_err(err)?;
        let signature=checkpoint.signature.clone();checkpoint.signature.clear();
        if checkpoint.namespace!=prefix(&self.namespace) || checkpoint.signer!=self.way.public(){return Err("shared root checkpoint belongs to another device or namespace".into());}
        let mut message=b"commonty shared remembered roots v1\0".to_vec();message.extend(serde_json::to_vec(&checkpoint).map_err(err)?);
        let signature=<[u8;64]>::try_from(signature.as_slice());
        let signature=signature.map_err(|_|"invalid shared root checkpoint signature")?;
        if !commonty_storage::keys::verify(&checkpoint.signer,&message,&signature){return Err("invalid shared root checkpoint signature".into());}
        let expected=format!("{}recovery/commits/",checkpoint.namespace);
        if checkpoint.roots.iter().map(|n|n.len()+128).sum::<usize>()>RECOVERY_METADATA_BUDGET{return Err("shared root index exceeds bounded capacity".into());}
        for name in &checkpoint.roots {
            if !name.starts_with(&expected) || name.len()!=expected.len()+64 || hex::decode(&name[expected.len()..]).is_err(){return Err("invalid remembered shared root".into());}
        }
        for name in checkpoint.roots {self.recovery_known.insert(name.clone());self.recovery_frontier.insert(name);}
        Ok(())
    }
    /// Whether there is a root to remember: a list of none is not kept, as
    /// one that is missing reads the same.
    pub fn remembers_recovery_roots(&self)->bool{!self.recovery_frontier.is_empty()}
    pub fn export_recovery_roots(&self)->Result<Vec<u8>,String>{
        let mut checkpoint=RootCheckpoint{namespace:prefix(&self.namespace),signer:self.way.public(),roots:self.recovery_frontier.iter().cloned().collect(),signature:vec![]};
        let mut message=b"commonty shared remembered roots v1\0".to_vec();message.extend(serde_json::to_vec(&checkpoint).map_err(err)?);
        checkpoint.signature=self.way.sign(&message).to_vec();let bytes=serde_json::to_vec(&checkpoint).map_err(err)?;
        if bytes.len()>RECOVERY_METADATA_BUDGET{return Err("shared root checkpoint exceeds bounded capacity".into());}Ok(bytes)
    }
    fn verify_inventory_names(&self)->Result<BTreeSet<String>,String>{
        let prefix=format!("{}recovery/commits/",prefix(&self.namespace));
        let mut names=self.recovery_known.clone();let mut size=names.iter().map(|n|n.len()+32).sum::<usize>();
        for b in self.boxes {for name in recovery_names(b.store.as_ref(),&prefix)?{if !names.contains(&name){size=size.saturating_add(name.len()+32);if size>RECOVERY_METADATA_BUDGET{return Err("shared verification inventory exceeds bounded capacity".into());}names.insert(name);}}}
        Ok(names)
    }
    fn read_recovery_value(&self,b:&BoxStore,name:&str,limit:u64,remaining:&mut u64,requests:&mut usize)->Result<Option<Vec<u8>>,String> {
        let mut candidates=vec![name];
        if let Some(source)=self.recovery_sources.get(name).filter(|source|source.as_str()!=name){candidates.push(source);}
        for source in candidates {
            if *remaining<limit || *requests>=256{return Ok(None);}*requests+=1;
            if let Ok(bytes)=b.store.get_range(source,0,limit){
                *remaining=remaining.saturating_sub(bytes.len() as u64);
                if let Some(value)=embedded_value(bytes,name){return Ok(Some(value));}
            }
        }
        Err("remembered shared metadata unavailable".into())
    }
    /// Verify and repair every retained recovery obligation without publishing
    /// a new logical file version. Called by unlocked writer maintenance.
    /// Bound reconstruction traffic per transaction; incomplete repair stays
    /// pending and resumes from the pieces already durably repaired.
    pub fn set_recovery_work_budget(&mut self,bytes:u64){self.recovery_work_budget=bytes;}

    /// Compatibility entry point for a complete small scrub. Applications use
    /// scrub_recovery_page and persist its authenticated continuation token.
    pub fn scrub_recovery(&mut self)->Result<bool,String>{
        let protected=self.maintain_recovery()?;
        let step=self.scrub_recovery_page(None,self.recovery_work_budget)?;
        if !step.complete{return Err("shared scrub work budget exhausted; continuation remains pending".into());}
        Ok(protected)
    }

    fn scrub_token(&self,mut progress:ScrubProgress,complete:bool,checked_bytes:u64)->Result<ScrubStep,String>{
        progress.signature.clear();
        let mut message=b"commonty shared scrub cursor v1\0".to_vec();message.extend(serde_json::to_vec(&progress).map_err(err)?);
        progress.signature=self.recovery_key().sign(&message).to_vec();
        Ok(ScrubStep{complete,checked_bytes,started:progress.started,progress})
    }

    fn expired_with_budget(&self,name:&str,remaining:&mut u64,requests:&mut usize,request_limit:usize)->Result<Option<bool>,String>{
        let cap=commonty_storage::shared_recovery::MAX_ENVELOPE as u64+1;
        let bytes=std::cell::Cell::new(*remaining);let calls=std::cell::Cell::new(*requests);let exhausted=std::cell::Cell::new(false);
        let mut proofs=Vec::new();
        for b in self.boxes {
            if bytes.get()<cap || calls.get()>=request_limit {*remaining=bytes.get();*requests=calls.get();return Ok(None);}
            calls.set(calls.get()+1);
            if let Ok(proof)=b.store.retirement_proof(name){bytes.set(bytes.get().saturating_sub(proof.len() as u64));proofs.push(proof);}
        }
        let expired=commonty_storage::shared_recovery::expired_commit(name,proofs,
            &commonty_storage::time_evidence::Policy::public_default(),!self.recovery_protected(),&|reference|{
                let mut out=Vec::new();
                for b in self.boxes {
                    if bytes.get()<cap || calls.get()>=request_limit{exhausted.set(true);break;}
                    calls.set(calls.get()+1);
                    if let Ok(value)=b.store.get_range(reference,0,cap){bytes.set(bytes.get().saturating_sub(value.len() as u64));out.push(value);}
                }
                out
            });
        *remaining=bytes.get();*requests=calls.get();Ok((!exhausted.get()).then_some(expired))
    }

    /// A bounded physical check, independent of cached custody admission.
    /// Only signed cursors for this exact inventory and pinned topology resume.
    pub fn scrub_recovery_page(&mut self,previous:Option<&ScrubProgress>,budget:u64)->Result<ScrubStep,String>{
        if !self.write{return Err("shared scrub needs an authorized writer".into());}
        let prefix=prefix(&self.namespace);let bindings=self.recovery_bindings();let names=self.verify_inventory_names()?;
        let mut identity=blake3::Hasher::new();identity.update(&serde_json::to_vec(&bindings).map_err(err)?);
        identity.update(&self.recovery_key().public());
        for name in &names{identity.update(name.as_bytes());identity.update(&[0]);}
        let identity=*identity.finalize().as_bytes();
        let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
        let valid=previous.filter(|cursor|cursor.identity==identity && cursor.started<=now && cursor.next_name<=names.len()).filter(|cursor|{
            let mut unsigned=(*cursor).clone();let signature=unsigned.signature.clone();unsigned.signature.clear();
            let mut message=b"commonty shared scrub cursor v1\0".to_vec();let Ok(bytes)=serde_json::to_vec(&unsigned)else{return false};message.extend(bytes);
            let Ok(signature)=<[u8;64]>::try_from(signature.as_slice())else{return false};
            commonty_storage::keys::verify(&self.recovery_key().public(),&message,&signature)
        });
        let mut cursor=valid.cloned().unwrap_or(ScrubProgress{identity,started:now,..Default::default()});
        let mut remaining=budget;let mut checked=0u64;let requests=std::cell::Cell::new(0usize);
        *self.recovery_checks.lock().map_err(err)?=Checks{remaining:budget,bindings:bindings.clone(),..Default::default()};
        let places:Vec<_>=bindings.iter().map(|b|Place{id:b.place,box_id:b.place,home:b.home,region:b.region,free:0,up:true}).collect();
        for name in names.iter().skip(cursor.next_name) {
            let before=remaining;let mut calls=requests.get();
            let expired=self.expired_with_budget(name,&mut remaining,&mut calls,256)?;requests.set(calls);checked=checked.saturating_add(before.saturating_sub(remaining));
            let Some(expired)=expired else{return self.scrub_token(cursor,false,checked);};
            if expired {cursor.next_name+=1;cursor.group=0;cursor.probe=0;cursor.holders.clear();continue;}
            let metadata_limit=commonty_storage::shared_recovery::MAX_ENVELOPE as u64+1;
            let mut found=None;
            for b in self.boxes {
                let before=remaining;let mut calls=requests.get();
                let answer=self.read_recovery_value(b,name,metadata_limit,&mut remaining,&mut calls);
                requests.set(calls);checked=checked.saturating_add(before.saturating_sub(remaining));
                match answer {
                    Ok(None)=>return self.scrub_token(cursor,false,checked),
                    Ok(Some(bytes))=>{if let Ok(envelope)=Envelope::parse(&bytes){if envelope.namespace==prefix{found=Some(envelope);break;}}},
                    Err(_)=>{},
                }
            }
            let Some(envelope)=found else{return Err("shared scrub metadata unavailable".into());};
            // An unchanged group in a live, older predecessor is checked in
            // that predecessor's turn. This avoids rereading unchanged bytes
            // for every retained version without an unbounded seen-piece set.
            let mut covered=BTreeSet::new();
            for predecessor in envelope.predecessors.iter().take(4) {
                if !names.contains(predecessor) || requests.get()>=128{continue;}
                let mut optional=remaining/2;let before=optional;
                if optional<metadata_limit{continue;}
                let mut old=None;
                for b in self.boxes {
                    if optional<metadata_limit || requests.get()>=128{break;}
                    requests.set(requests.get()+1);
                    if let Ok(bytes)=b.store.get_range(predecessor,0,metadata_limit){optional=optional.saturating_sub(bytes.len() as u64);
                        if let Ok(candidate)=Envelope::parse(&bytes){if candidate.namespace==prefix && candidate.sequence<envelope.sequence && commonty_storage::shared_recovery::name(&bytes).ok().as_ref()==Some(predecessor){old=Some(candidate);break;}}
                    }
                }
                if let Some(old)=old {
                    let mut calls=requests.get();let limit=(calls+32).min(128);
                    if self.expired_with_budget(predecessor,&mut optional,&mut calls,limit)?==Some(false){
                        if let Ok(old)=self.loaded(old){for group in old.groups().map_err(err)?{covered.insert(group_id(group)?);}}
                    }
                    requests.set(calls);
                }
                let spent=before.saturating_sub(optional);remaining=remaining.saturating_sub(spent);checked=checked.saturating_add(spent);
            }
            let mut jobs=Vec::new();let mut pending=vec![envelope];let mut seen=BTreeSet::new();
            while let Some(envelope)=pending.pop(){
                let envelope=self.loaded(envelope)?;
                let groups=envelope.groups().map_err(err)?.to_vec();
                let payload=Arc::new(envelope.payload);
                for group in &groups {let hash=group_id(group)?;if seen.insert(hash){jobs.push((group.clone(),envelope.keyset.clone(),envelope.epoch,envelope.generation,payload.clone()));}}
                for bytes in envelope.retained_envelopes {if let Ok(child)=Envelope::parse(&bytes){if child.namespace==prefix{pending.push(child);}}}
            }
            while cursor.group<jobs.len(){
                let (group,keyset,epoch,generation,payload)=&jobs[cursor.group];
                if covered.contains(&digest(&serde_json::to_vec(group).map_err(err)?)){cursor.group+=1;cursor.probe=0;cursor.holders.clear();continue;}
                let probes=group.pieces.len().saturating_mul(self.boxes.len());
                if cursor.probe>probes{return Err("invalid shared scrub cursor".into());}
                while cursor.probe<probes {
                    let holders:Vec<_>=cursor.holders.iter().map(|&(piece,place)|Holder{piece,place,gen:0}).collect();
                    if survives_home_loss(&holders,&places,group.k as u64,group.m as u64){break;}
                    // Shared pieces are at most CHUNK; reserve that entire response
                    // before the request. A short/absent piece refunds the rest.
                    if remaining<CHUNK as u64+1 || requests.get()>=256{return self.scrub_token(cursor,false,checked);}
                    requests.set(requests.get()+1);
                    let b=&self.boxes[cursor.probe/group.pieces.len()];let i=cursor.probe%group.pieces.len();
                    let (piece,hash)=&group.pieces[i];let held=b.store.get_range(&format!("{prefix}{piece}"),0,CHUNK as u64+1).ok();
                    let valid=held.as_ref().is_some_and(|bytes|digest(bytes)==*hash);
                    if let Some(bytes)=held{remaining=remaining.saturating_sub(bytes.len() as u64);checked=checked.saturating_add(bytes.len() as u64);}
                    self.recovery_checks.lock().map_err(err)?.pieces.insert((b.disk,*hash),valid);
                    if valid {cursor.holders.push((i as u64,disk_place(&b.disk)));}
                    cursor.probe+=1;
                }
                let holders:Vec<_>=cursor.holders.iter().map(|&(piece,place)|Holder{piece,place,gen:0}).collect();
                if !survives_home_loss(&holders,&places,group.k as u64,group.m as u64){
                    admissions().lock().map_err(err)?.retain(|_,memo|memo.namespace!=prefix);
                    // Repair only this failed group; verified unrelated chunks do
                    // not get read again. Completed repairs survive continuation.
                    let id=KeyId{place:keyset.clone(),epoch:*epoch,generation:*generation};
                    let plain=Zeroizing::new(crypto::open(self.space_key(&id)?,&aad(&self.namespace),payload).map_err(err)?);
                    let mut manifest:Manifest=serde_json::from_slice(&plain).map_err(err)?;validate(&manifest)?;
                    manifest.chunks.retain(|_,chunk|chunk.pieces.len()==group.pieces.len() && chunk.pieces.iter().zip(&group.pieces).all(|(hash,(name,_))|name==&format!("pieces/{hash}")));
                    if manifest.chunks.is_empty(){return Err("shared failed group has no recoverable chunk metadata".into());}
                    // Rehydrate the signed checkpoint's observations for this
                    // group so continuation does not reread already checked data.
                    for probe in 0..cursor.probe {let b=&self.boxes[probe/group.pieces.len()];let i=probe%group.pieces.len();
                        self.recovery_checks.lock().map_err(err)?.pieces.insert((b.disk,group.pieces[i].1),cursor.holders.contains(&(i as u64,disk_place(&b.disk))));}
                    let needed=manifest.chunks.values().map(|chunk|(chunk.piece_len as u64).saturating_mul(5)).sum::<u64>();
                    if remaining<needed{return self.scrub_token(cursor,false,checked);}
                    {let mut checks=self.recovery_checks.lock().map_err(err)?;checks.remaining=remaining;checks.requests=requests.get();}
                    self.recovery_scrub=true;
                    let repaired=self.repair_recovery_manifest(&manifest,true);
                    self.recovery_scrub=false;
                    requests.set(self.recovery_checks.lock().map_err(err)?.requests);
                    let left=self.recovery_checks.lock().map_err(err)?.remaining;checked=checked.saturating_add(remaining.saturating_sub(left));remaining=left;
                    if let Err(error)=repaired {if error.contains("budget"){return self.scrub_token(cursor,false,checked);}return Err(error);}
                    cursor.probe=0;cursor.holders.clear();continue;
                }
                cursor.group+=1;cursor.probe=0;cursor.holders.clear();
            }
            cursor.next_name+=1;cursor.group=0;
        }
        self.scrub_token(cursor,true,checked)
    }

    pub fn maintain_recovery(&mut self)->Result<bool,String>{
        if !self.write{return Err("shared recovery maintenance needs an authorized writer".into());}
        self.commit_recovery_manifest(&[])?;
        Ok(self.recovery_protected())
    }

    /// Rotate through actual retained/deleted versions, decrypting and checking
    /// plaintext commitments without retaining or logging the plaintext.
    pub fn verify_recovery_sample(&self,cursor:usize)->Result<Option<usize>,String>{
        let step=self.verify_recovery_sample_page(cursor,None,self.recovery_work_budget)?;
        if !step.complete{return Err("shared plaintext sample budget exhausted; continuation remains pending".into());}
        Ok(step.next_cursor)
    }
    fn plain_token(&self,cursor:usize,mut progress:PlainProgress,checked_bytes:u64)->Result<PlainStep,String>{
        progress.signature.clear();let mut message=b"commonty shared plaintext cursor v1\0".to_vec();message.extend(serde_json::to_vec(&progress).map_err(err)?);
        progress.signature=self.recovery_key().sign(&message).to_vec();
        Ok(PlainStep{complete:false,cursor,next_cursor:None,checked_bytes,started:progress.started,progress:Some(progress)})
    }
    /// Continue a full retained-file plaintext check chunk by chunk. A partial
    /// file never advances the sampling cursor or refreshes last-success.
    pub fn verify_recovery_sample_page(&self,cursor:usize,previous:Option<&PlainProgress>,budget:u64)->Result<PlainStep,String>{
        let prefix=prefix(&self.namespace);let names=self.verify_inventory_names()?;
        let mut identity=blake3::Hasher::new();identity.update(&self.recovery_key().public());identity.update(&(cursor as u64).to_be_bytes());
        for name in &names {identity.update(name.as_bytes());identity.update(&[0]);}
        let identity=*identity.finalize().as_bytes();
        let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
        let valid=previous.filter(|p|p.identity==identity && p.started<=now && p.name_index<=names.len()).filter(|p|{
            let mut unsigned=(*p).clone();let signature=unsigned.signature.clone();unsigned.signature.clear();
            let mut message=b"commonty shared plaintext cursor v1\0".to_vec();let Ok(bytes)=serde_json::to_vec(&unsigned)else{return false};message.extend(bytes);
            let Ok(signature)=<[u8;64]>::try_from(signature.as_slice())else{return false};
            commonty_storage::keys::verify(&self.recovery_key().public(),&message,&signature)
        });
        let mut progress=valid.cloned().unwrap_or(PlainProgress{identity,started:now,..Default::default()});
        let mut remaining=budget;let mut requests=0usize;let mut checked_chunks=0usize;
        for name in names.iter().skip(progress.name_index) {
            let Some(expired)=self.expired_with_budget(name,&mut remaining,&mut requests,256)?else{return self.plain_token(cursor,progress,budget-remaining);};
            if expired {progress.name_index+=1;progress.version=0;progress.selected=false;progress.filename.clear();progress.chunk=0;progress.plain_bytes=0;continue;}
            let cap=commonty_storage::shared_recovery::MAX_ENVELOPE as u64+1;let mut found=None;
            for b in self.boxes {
                match self.read_recovery_value(b,name,cap,&mut remaining,&mut requests) {
                    Ok(None)=>return self.plain_token(cursor,progress,budget-remaining),
                    Ok(Some(bytes))=>{if let Ok(envelope)=Envelope::parse(&bytes){if envelope.namespace==prefix{found=Some(envelope);break;}}},
                    Err(_)=>{},
                }
            }
            let Some(envelope)=found else{return Err("retained sample metadata unavailable".into());};
            let mut versions=Vec::new();let mut pending=vec![envelope];
            while let Some(envelope)=pending.pop(){
                for raw in &envelope.retained_envelopes {
                    let Ok(child_name)=commonty_storage::shared_recovery::name(raw)else{continue};
                    if names.contains(&child_name){continue;}
                    if let Ok(child)=Envelope::parse(raw){if child.namespace==prefix{pending.push(child);}}
                }
                versions.push(envelope);
            }
            for envelope in versions.iter().skip(progress.version) {
            let id=KeyId{place:envelope.keyset.clone(),epoch:envelope.epoch,generation:envelope.generation};
            let key=self.space_key(&id)?;let plain=Zeroizing::new(crypto::open(key,&aad(&self.namespace),&envelope.payload).map_err(err)?);
            let manifest:Manifest=serde_json::from_slice(&plain).map_err(err)?;validate(&manifest)?;
            if !progress.selected {
                if let Some(filename)=cursor.checked_sub(progress.seen_files).and_then(|at|manifest.logical.files.keys().nth(at)).cloned(){progress.filename=filename;progress.selected=true;}
                else{progress.seen_files=progress.seen_files.checked_add(manifest.logical.files.len()).ok_or("shared sample cursor overflow")?;progress.version+=1;continue;}
            }
            let mut keys=self.keys.clone();walk_chain(&self.namespace,&manifest.chain,&id,&mut keys)?;
            let file=manifest.logical.files.get(&progress.filename).ok_or("shared sample cursor file unavailable")?;
            if progress.chunk>file.chunks.len(){return Err("invalid shared plaintext cursor".into());}
            for chunk_id in file.chunks.iter().skip(progress.chunk) {
                if checked_chunks>=32{return self.plain_token(cursor,progress,budget-remaining);}
                let chunk=&manifest.chunks[chunk_id];let hash:Key=hex::decode(chunk_id).map_err(err)?.try_into().map_err(|_|"invalid retained shared chunk")?;
                let key=chunk.key.as_ref().or_else(||keys.get(chunk.epoch.as_ref().unwrap_or(&id)).map(|k|&**k)).ok_or("retained shared plaintext key unavailable")?;
                let Some(plain)=read_chunk_budgeted(self.boxes,&prefix,&manifest.logical.salt,&hash,key,chunk,&mut remaining,&mut requests)?else{return self.plain_token(cursor,progress,budget-remaining);};
                progress.plain_bytes=progress.plain_bytes.checked_add(plain.len() as u64).ok_or("shared sample size overflow")?;progress.chunk+=1;checked_chunks+=1;
            }
            if progress.plain_bytes!=file.size{return Err("retained shared plaintext length mismatch".into());}
            return Ok(PlainStep{complete:true,cursor,next_cursor:Some(cursor.saturating_add(1)),progress:None,checked_bytes:budget-remaining,started:progress.started});
            }
            progress.name_index+=1;progress.version=0;
        }
        if cursor>0 && progress.seen_files>0 {
            let mut step=self.verify_recovery_sample_page(0,None,remaining)?;step.checked_bytes=step.checked_bytes.saturating_add(budget-remaining);return Ok(step);
        }
        Ok(PlainStep{complete:true,cursor,next_cursor:None,progress:None,checked_bytes:budget-remaining,started:progress.started})
    }
    pub fn verify_synthetic_recovery(&self)->Result<(),String>{
        let plain=Zeroizing::new(crypto::random_bytes::<4096>().map_err(err)?);
        let salt=crypto::random_bytes::<32>().map_err(err)?;let id=crypto::chunk_id(&salt,&*plain);
        let chunk=self.write_chunk(&id,&*plain)?;let prefix=prefix(&self.namespace);
        let check=(||->Result<(),String>{
            let homes:BTreeSet<_>=self.boxes.iter().filter_map(|b|b.home).collect();
            let omitted:Vec<_>=if self.recovery_protected(){homes.into_iter().map(Some).collect()}else{vec![None]};
            for home in omitted {
                let surviving:Vec<_>=self.boxes.iter().filter(|b|home.is_none() || b.home!=home).cloned().collect();
                let recovered=read_chunk(&surviving,&prefix,&salt,&id,chunk.key.as_ref().ok_or("synthetic key unavailable")?,&chunk)?;
                if recovered.as_slice()!=plain.as_slice(){return Err("shared synthetic recovery mismatch".into());}
            }
            Ok(())
        })();
        for b in self.boxes {for hash in &chunk.pieces{let _=b.store.delete(&format!("{prefix}pieces/{hash}"));}}
        check
    }
    fn recovery_key(&self)->FileDeviceKey {
        FileDeviceKey::from_secret(**self.reader_keys.get(&self.current).expect("current reader key"))
    }
    fn recovery_bindings(&self)->Vec<Binding>{
        let mut bindings:Vec<_>=self.boxes.iter().filter_map(|b|Some(Binding{authority:b.store.authority_key().ok()?,place:disk_place(&b.disk),
            home:b.home.filter(|h|*h!=0)?,region:b.region.unwrap_or(0)})).collect();
        for anchor in &self.bootstrap_anchors{if !bindings.iter().any(|b|b.authority==anchor.authority){bindings.push(anchor.clone());}}
        bindings.sort_by_key(|b|b.authority);bindings
    }
    fn snapshot_requirements(&self,manifest:&Manifest)->Result<Vec<RequiredGroup>,String>{
        manifest.chunks.values().map(|chunk|Ok(RequiredGroup{k:2,m:1,pieces:chunk.pieces.iter().map(|hash|
            Ok((format!("pieces/{hash}"),hex::decode(hash).map_err(err)?.try_into().map_err(|_|"invalid shared piece digest")?))).collect::<Result<_,String>>()?})).collect()
    }
    fn repair_recovery_manifest(&self,manifest:&Manifest,protected:bool)->Result<(),String>{
        if !protected{return Ok(());}
        let targets=self.distinct_boxes()?;
        let homes:BTreeSet<_>=targets.iter().filter_map(|b|b.home).collect();
        if homes.len()<3{return Err("shared recovery needs three pinned homes".into());}
        let prefix=prefix(&self.namespace);
        for chunk in manifest.chunks.values(){
            let hashes:Vec<Key>=chunk.pieces.iter().map(|hash|hex::decode(hash).map_err(err)?.try_into().map_err(|_|"invalid shared digest".to_string())).collect::<Result<_,_>>()?;
            let missing:Vec<_>=chunk.pieces.iter().zip(&hashes).zip(&targets).enumerate().filter_map(|(i,((hash,digest),target))|
                (!(if self.recovery_scrub {self.checked_piece(target,&format!("{prefix}pieces/{hash}"),digest)}else{
                    // Presence is only a scheduling hint. The isolated holder
                    // must verify the exact digest before signing admission.
                    target.store.exists(&format!("{prefix}pieces/{hash}")).unwrap_or(false)
                })).then_some(i)).collect();
            if missing.is_empty(){continue;}
            let cost=(chunk.piece_len as u64).saturating_mul(2+missing.len() as u64).saturating_add(2);
            let mut remaining=self.recovery_checks.lock().map_err(err)?.remaining;
            if cost>remaining{return Err("shared repair work budget exhausted; protected admission remains pending".into());}
            let mut requests=self.recovery_checks.lock().map_err(err)?.requests;
            let gathered=read_pieces_budgeted(self.boxes,&prefix,chunk,&mut remaining,&mut requests);
            {let mut checks=self.recovery_checks.lock().map_err(err)?;checks.remaining=remaining;checks.requests=requests;}
            let pieces=gathered?.ok_or("shared repair work budget exhausted; protected admission remains pending")?;
            let restored=erasure::restore(&pieces,2,1,chunk.piece_len).map_err(err)?;
            for i in missing {
                let bytes=&restored[i];let target=targets[i];let hash=&chunk.pieces[i];
                if digest(bytes)!=hashes[i]{return Err("shared reconstruction digest mismatch".into());}
                let name=format!("{prefix}pieces/{hash}");
                {let mut checks=self.recovery_checks.lock().map_err(err)?;
                    if checks.remaining<bytes.len() as u64 || checks.requests>=256{return Err("shared repair work budget exhausted; protected admission remains pending".into());}
                    checks.remaining-=bytes.len() as u64;checks.requests+=1;
                }
                commonty_storage::recovery::reserve_write(target.store.as_ref(),&name,bytes).map_err(err)?;
                target.store.put(&name,bytes).map_err(err)?;
                self.recovery_checks.lock().map_err(err)?.pieces.insert((target.disk,hashes[i]),true);
            }
        }
        Ok(())
    }
    fn admit_recovery_snapshot(&mut self,manifest:&Manifest,protected:bool,stage_only:bool,sequence:u64,predecessors:Vec<String>,known:&History) ->Result<String,String>{
        let prefix=prefix(&self.namespace);
        let mut bindings=self.recovery_bindings();
        let mut held:Option<(u64,Vec<Binding>)>=None;
        for item in known.iter(){let (_,_,e)=item?;if e.protected && held.as_ref().is_none_or(|h|e.assignment_epoch>h.0){held=Some((e.assignment_epoch,e.bindings.clone()));}}
        if let Some((_,old))=&held {
            let mut homes:Vec<(u64,u64)>=bindings.iter().map(|b|(b.place,b.home)).collect();
            commonty_storage::recovery_certificate::keep_together(old,&mut homes);
            for (b,(_,home)) in bindings.iter_mut().zip(homes) {b.home=home;}
        }
        let previous_assignment=known.entries.values().map(|entry|entry.assignment).max().unwrap_or(0);
        let mut same_assignment=false;
        for item in known.iter(){let (_,_,e)=item?;if e.assignment_epoch==previous_assignment && e.bindings==bindings{same_assignment=true;break;}}
        let assignment_epoch=if same_assignment {previous_assignment}else{previous_assignment.checked_add(1).ok_or("shared assignment epoch exhausted")?};
        let places:Vec<_>=bindings.iter().map(|b|Place{id:b.place,box_id:b.place,home:b.home,region:b.region,free:0,up:true}).collect();
        let requirements=self.snapshot_requirements(manifest)?;
        let plain=Zeroizing::new(serde_json::to_vec(manifest).map_err(err)?);
        let key=self.recovery_key();
        let mut retained_envelopes=Vec::new();let mut retained_bytes=0usize;
        let required:BTreeSet<Key>=requirements.iter().map(group_id).collect::<Result<_,_>>()?;
        for item in known.iter(){let (name,bytes,e)=item?;
            if !predecessors.contains(&name){continue;}
            let e=self.loaded(e)?;
            if (!e.protected || !self.has_placement_certificate(&bytes) || !self.recovery_placement_current(&e))
                && e.groups().map_err(err)?.iter().map(group_id).collect::<Result<Vec<_>,_>>()?.iter().all(|g|required.contains(g)) {
                retained_bytes=retained_bytes.checked_add(bytes.len()).ok_or("shared retained metadata overflow")?;
                if retained_bytes>commonty_storage::shared_recovery::MAX_ENVELOPE{return Err("shared successor metadata exceeds wire budget".into());}
                retained_envelopes.push(bytes);
            }
        }
        let mut existing=None;
        for item in known.iter(){let (_,bytes,e)=item?;
            if e.retained_envelopes==retained_envelopes && e.signer==key.public() && e.protected==protected && e.bindings==bindings && e.bootstrap_anchors==self.bootstrap_anchors
                && crypto::open(&self.key,&aad(&self.namespace),&e.payload).is_ok_and(|p|p==plain.as_slice()) {
                if self.recovery_home_safe(&e){return commonty_storage::shared_recovery::name(&bytes).map_err(err);}
                existing=Some((bytes,e));break;
            }
        }
        self.repair_recovery_manifest(manifest,protected)?;
        // Long lists (requirements, placements, receipt pins) as chunks,
        // stored on every holder beside the metadata that names them.
        let mut lists:BTreeMap<String,Vec<u8>>=BTreeMap::new();
        let (bytes,envelope)=match existing {
            Some(pair)=>pair,
            None=>{
                let mut envelope=Envelope{schema:1,namespace:prefix.clone(),signer:key.public(),keyset:self.current.place.clone(),epoch:self.current.epoch,generation:self.current.generation,
                    sequence,assignment_epoch,protected,payload:crypto::seal(&self.key,&aad(&self.namespace),&plain).map_err(err)?,
                    requirements:requirements.clone(),bindings:bindings.clone(),retained_envelopes,bootstrap_anchors:self.bootstrap_anchors.clone(),protection_witnesses:self.protection_witnesses.clone(),predecessors,continuity:vec![],signature:vec![],requirement_list:None,loaded:None};
                let mut previous_keys=BTreeSet::new();
                for item in known.iter() {
                    let (_,_,previous)=item?;
                    if previous.signer==key.public() || !previous_keys.insert(previous.signer){continue;}
                    let id=KeyId{place:previous.keyset.clone(),epoch:previous.epoch,generation:previous.generation};
                    let previous_key=FileDeviceKey::from_secret(**self.reader_keys.get(&id).ok_or("retained namespace signing key is unavailable")?);
                    if previous_key.public()!=previous.signer{return Err("retained namespace signer differs from recovered MLS key".into());}
                    envelope.sign_continuity(&previous_key).map_err(err)?;
                }
                envelope.externalize(&mut |name,chunk|{lists.insert(name.to_string(),chunk.to_vec());Ok(())}).map_err(err)?;
                let bytes=envelope.sign(&key).map_err(err)?;(bytes,envelope)
            }
        };
        let store_lists=|b:&BoxStore,lists:&BTreeMap<String,Vec<u8>>|->Result<(),String>{
            for (relative,chunk) in lists {
                let name=format!("{prefix}{relative}");
                if b.store.get_range(&name,0,chunk.len() as u64+1).is_ok_and(|held|held==*chunk){continue;}
                commonty_storage::recovery::reserve_write(b.store.as_ref(),&name,chunk).map_err(err)?;b.store.put(&name,chunk).map_err(err)?;
            }
            Ok(())
        };
        let mut sent:BTreeMap<Key,Vec<(String,Key)>>=BTreeMap::new();
        let name=commonty_storage::shared_recovery::name(&bytes).map_err(err)?;
        let mut receipts=Vec::new();let mut placements=Vec::new();let mut admitted=Vec::new();let mut admission_errors=Vec::new();
        for b in self.boxes {
            if !b.store.retention_capability().unwrap_or(false){continue;}
            let authority=b.store.authority_key().map_err(err)?;
            let mut dependencies=Vec::new();let mut local=Vec::new();
            for (group,requirement) in requirements.iter().enumerate(){for (piece,(relative,hash)) in requirement.pieces.iter().enumerate(){
                let full=format!("{prefix}{relative}");
                // A claimed location is a candidate, never a durability proof.
                // Only the holder's independently verified dependency receipt
                // can contribute to the certificate below.
                if b.store.exists(&full).unwrap_or(false){
                    dependencies.push((full,*hash));local.push(Placement{group,piece,authority});
                }
            }}
            commonty_storage::recovery::reserve_write(b.store.as_ref(),&name,&bytes).map_err(err)?;
            if let Err(error)=store_lists(b,&lists){admission_errors.push(error);continue;}
            let challenge=b.store.shared_challenge(&prefix).map_err(err)?;
            let authorization_key=FileDeviceKey::from_secret(crypto::random_bytes::<32>().map_err(err)?);
            let ticket=self.users.content_ticket(&self.namespace,&self.account,self.way,false,&authorization_key.public(),&authority)?;
            let gate=self.users.content_gate_challenge(&self.namespace,&challenge)?;
            let commit=digest(&bytes);
            let authorization=commonty_storage::shared_recovery::Authorization{gate_message:gate.bytes(&self.users.owner()),gate_signature:hex::decode(&gate.signature).map_err(err)?,
                ticket_message:ticket.bytes(&self.users.owner()),ticket_signature:hex::decode(&ticket.signature).map_err(err)?,
                proof:authorization_key.sign(&commonty_storage::shared_recovery::Authorization::proof_message(&commit,&challenge)).to_vec()};
            b.store.authorize_shared(&prefix,commit,&serde_json::to_vec(&authorization).map_err(err)?).map_err(err)?;
            if let Err(error)=commonty_storage::recovery::send_commit(b.store.as_ref(),&name,&bytes,&dependencies){admission_errors.push(error.to_string());continue;}
            sent.insert(authority,dependencies);
            if bindings.iter().any(|binding|binding.authority==authority){
                let receipt:DurableReceipt=serde_json::from_slice(&b.store.recovery_receipt(&name,envelope.assignment_epoch).map_err(err)?).map_err(err)?;
                if receipt.authority!=authority{return Err("shared receipt authority changed".into());}
                receipts.push(receipt);placements.extend(local);admitted.push(b);
            }
        }
        if admitted.is_empty(){return Err(format!("shared recovery admission awaits its pinned isolated holders: {}",admission_errors.join("; ")));}
        if protected {for (i,group) in requirements.iter().enumerate(){
            let holders:Vec<_>=placements.iter().filter(|p|p.group==i).map(|p|Holder{piece:p.piece as u64,place:bindings.iter().find(|b|b.authority==p.authority).unwrap().place,gen:0}).collect();
            if !survives_home_loss(&holders,&places,group.k as u64,group.m as u64){return Err("shared recovery is pending home-loss-safe piece pins".into());}
        }}
        let mut pins_of=BTreeMap::new();
        for receipt in receipts.iter().filter(|r|r.dependency_list.is_some()) {
            // the authority chunks its pins deterministically: recreate them
            let mut pins:Vec<(String,Key)>=sent.get(&receipt.authority).ok_or("shared receipt pins were not sent")?.iter()
                .map(|(n,d)|n.strip_prefix(&prefix).map(|r|(r.to_string(),*d)).ok_or("shared pin outside its namespace")).collect::<Result<_,_>>()?;
            pins.sort();pins.dedup();
            if commonty_storage::recovery_certificate::manifest(&pins)!=receipt.manifest
                || commonty_storage::recovery_list::split(&pins,&mut |n,c|{lists.insert(n.to_string(),c.to_vec());Ok(())}).map_err(err)?!=*receipt.dependency_list.as_ref().unwrap() {
                return Err("shared receipt pins differ from the pins sent".into());
            }
            pins_of.insert(receipt.authority,pins.into_iter().collect::<BTreeSet<_>>());
        }
        let mut certificate=Certificate{schema:1,namespace:prefix.clone(),commit:digest(&bytes),signer:key.public(),protected,upgrade:protected,protection_witnesses:vec![],assignment_epoch:envelope.assignment_epoch,
            requirements,bindings,placements,receipts,signature:vec![],requirement_list:None,placement_list:None,loaded:None};
        certificate.externalize(envelope.requirement_list.as_ref(),&mut |n,c|{lists.insert(n.to_string(),c.to_vec());Ok(())}).map_err(err)?;
        for (authority,pins) in pins_of {certificate.with_receipt_pins(authority,pins);}
        let certificate_bytes=certificate.sign(&key).map_err(err)?;certificate.verify_placement_for_envelope(&bytes).map_err(err)?;
        let certificate_name=certificate.name().map_err(err)?;let mut homes=BTreeSet::new();
        for b in admitted {
            if store_lists(b,&lists).is_ok() && b.store.admit_recovery_certificate(&certificate_name,&certificate_bytes).is_ok()
                && b.store.get_range(&certificate_name,0,commonty_storage::shared_recovery::MAX_ENVELOPE as u64+1).is_ok_and(|b|b==certificate_bytes){if let Some(home)=b.home{homes.insert(home);}}
        }
        if homes.len()<if protected {2}else{1}{return Err("shared admission certificate awaits independent holders".into());}
        self.recovery_checks.lock().map_err(err)?.certificates=None;
        if protected && !stage_only{self.finalize_recovery_certificate(&name)?;}
        self.recovery_checks.lock().map_err(err)?.safe.clear();
        Ok(name)
    }
    fn load_recovery_certificates(&self)->Result<(),String> {
        if self.recovery_checks.lock().map_err(err)?.certificates.is_some(){return Ok(());}
        let prefix=prefix(&self.namespace);let mut index=CertificateIndex{scratch:commonty_storage::recovery::Scratch::new().map_err(err)?,paths:BTreeMap::new()};
        let mut seen=BTreeSet::new();let mut size=0usize;
        for b in self.boxes {for name in recovery_names(b.store.as_ref(),&format!("{prefix}recovery/certificates/"))? {
            if seen.contains(&name){continue;}
            let Ok(bytes)=b.store.get_range(&name,0,commonty_storage::shared_recovery::MAX_ENVELOPE as u64+1)else{continue};
            size=size.checked_add(name.len()+256).ok_or("shared certificate metadata overflow")?;
            if size>RECOVERY_METADATA_BUDGET{return Err("shared certificate maintenance exceeds metadata budget; protection remains pending".into());}
            if bytes.len()>commonty_storage::shared_recovery::MAX_ENVELOPE{return Err("shared certificate exceeds wire budget".into());}
            let Ok(certificate)=serde_json::from_slice::<Certificate>(&bytes)else{continue};
            if certificate.namespace==prefix && certificate.name().is_ok_and(|actual|actual==name) && {let mut c=certificate.clone();c.load(&|part|self.list_chunk(part)).is_ok() && c.verify().is_ok()}{
                seen.insert(name);let path=index.scratch.put(&bytes).map_err(err)?;
                index.paths.entry(certificate.commit).or_default().push(path);
            }
        }}
        self.recovery_checks.lock().map_err(err)?.certificates=Some(index);Ok(())
    }
    fn certificate_paths_for(&self,envelope:&[u8])->Vec<std::path::PathBuf> {
        if self.load_recovery_certificates().is_err(){return vec![];}
        self.recovery_checks.lock().unwrap_or_else(|e|e.into_inner()).certificates.as_ref()
            .and_then(|index|index.paths.get(&digest(envelope))).cloned().unwrap_or_default()
    }
    fn has_placement_certificate(&self,envelope:&[u8])->bool {
        self.certificate_paths_for(envelope).iter().filter_map(|path|self.certificate_at(path)).any(|c|c.protected && c.verify_placement_for_envelope(envelope).is_ok())
    }
    fn has_final_certificate(&self,envelope:&[u8])->bool {
        self.certificate_paths_for(envelope).iter().filter_map(|path|self.certificate_at(path)).any(|c|c.verify_for_envelope(envelope).is_ok())
    }
    fn checked_piece(&self,b:&BoxStore,name:&str,hash:&Key)->bool {
        let cache_key=(b.disk,*hash);
        if let Some(valid)=self.recovery_checks.lock().unwrap_or_else(|e|e.into_inner()).pieces.get(&cache_key){return *valid;}
        let limit=CHUNK as u64+1;
        {let mut checks=self.recovery_checks.lock().unwrap_or_else(|e|e.into_inner());
            if checks.remaining<limit || checks.requests>=256{return false;}checks.requests+=1;
        }
        let bytes=b.store.get_range(name,0,limit);let used=bytes.as_ref().map_or(0,|b|b.len() as u64);
        let valid=bytes.is_ok_and(|bytes|bytes.len()<=CHUNK && digest(&bytes)==*hash);
        let mut checks=self.recovery_checks.lock().unwrap_or_else(|e|e.into_inner());checks.remaining=checks.remaining.saturating_sub(used);checks.pieces.insert(cache_key,valid);valid
    }
    fn finalize_recovery_certificate(&mut self,name:&str)->Result<(),String>{
        let prefix=prefix(&self.namespace);
        let envelope=self.boxes.iter().find_map(|b|b.store.get_range(name,0,commonty_storage::shared_recovery::MAX_ENVELOPE as u64+1).ok()).ok_or("staged shared metadata unavailable")?;
        if self.has_final_certificate(&envelope){return Ok(());}
        let mut certificate=self.certificate_paths_for(&envelope).iter().filter_map(|path|self.certificate_at(path)).find(|certificate|
            certificate.protected && certificate.verify_placement_for_envelope(&envelope).is_ok()).ok_or("shared placement certificate unavailable")?;
        for anchor in &self.bootstrap_anchors {
            if self.protection_witnesses.iter().any(|p|p.authority==anchor.authority && p.verify(&prefix).is_ok()){continue;}
            let holder=self.boxes.iter().find(|b|disk_place(&b.disk)==anchor.place && b.store.authority_key().ok()==Some(anchor.authority)).ok_or("shared protection awaits its pinned bootstrap authority")?;
            holder.store.latch_protection(&prefix).map_err(err)?;
            let proof:commonty_storage::recovery_certificate::ProtectionLatchReceipt=serde_json::from_slice(&holder.store.protection_receipt(&prefix).map_err(err)?).map_err(err)?;
            proof.verify(&prefix).map_err(err)?;
            if proof.authority!=anchor.authority{return Err("another authority signed the bootstrap latch".into());}
            self.protection_witnesses.push(proof);
        }

        certificate.upgrade=false;certificate.protection_witnesses=self.protection_witnesses.clone();
        let admitted=Envelope::parse(&envelope).map_err(err)?;
        let id=KeyId{place:admitted.keyset,epoch:admitted.epoch,generation:admitted.generation};
        let signer=FileDeviceKey::from_secret(**self.reader_keys.get(&id).ok_or("staged shared signing key unavailable")?);
        let bytes=certificate.sign(&signer).map_err(err)?;
        certificate.verify_for_envelope(&envelope).map_err(err)?;
        let certname=certificate.name().map_err(err)?;let mut homes=BTreeSet::new();
        for b in self.boxes {
            if b.store.get_range(name,0,commonty_storage::shared_recovery::MAX_ENVELOPE as u64+1).is_ok_and(|bytes|bytes==envelope) && b.store.admit_recovery_certificate(&certname,&bytes).is_ok(){
                if let Some(home)=b.home{homes.insert(home);}
            }
        }
        if homes.len()<2{return Err("final shared protection certificate awaits independent homes".into());}
        self.recovery_checks.lock().map_err(err)?.certificates=None;
        Ok(())
    }
    fn recovery_home_safe(&self,envelope:&Envelope)->bool {
        let Ok(bytes)=serde_json::to_vec(envelope)else{return false};
        let id=digest(&bytes);
        if let Some(safe)=self.recovery_checks.lock().unwrap_or_else(|e|e.into_inner()).safe.get(&id){return *safe;}
        let safe=self.has_final_certificate(&bytes) && self.recovery_placement_current(envelope);
        self.recovery_checks.lock().unwrap_or_else(|e|e.into_inner()).safe.insert(id,safe);safe
    }
    fn recovery_placement_current(&self,envelope:&Envelope)->bool {
        if !envelope.protected{return false;}
        if envelope.bindings!=self.recovery_checks.lock().unwrap_or_else(|e|e.into_inner()).bindings{return false;}
        let mut metadata=BTreeSet::new();
        let Ok(bytes)=serde_json::to_vec(envelope)else{return false};
        let Ok(name)=commonty_storage::shared_recovery::name(&bytes)else{return false};
        let places:Vec<_>=self.boxes.iter().filter_map(|b|Some(Place{id:disk_place(&b.disk),box_id:disk_place(&b.disk),home:b.home?,region:b.region.unwrap_or(0),free:0,up:true})).collect();
        for b in self.boxes {if b.store.get_range(&name,0,commonty_storage::shared_recovery::MAX_ENVELOPE as u64+1).is_ok_and(|held|held==bytes){if let Some(home)=b.home{metadata.insert(home);}}}
        if metadata.len()<2{return false;}
        if !self.recovery_scrub && self.has_placement_certificate(&bytes){return true;}
        let loaded;let envelope=if envelope.requirement_list.is_some() && envelope.groups().is_err(){
            let Ok(e)=self.loaded(envelope.clone())else{return false};loaded=e;&loaded}else{envelope};
        let Ok(groups)=envelope.groups()else{return false};
        groups.iter().all(|group|{
            let mut holders=Vec::new();
            for (i,(name,hash)) in group.pieces.iter().enumerate(){for b in self.boxes {
                if self.checked_piece(b,&format!("{}{name}",envelope.namespace),hash){holders.push(Holder{piece:i as u64,place:disk_place(&b.disk),gen:0});}
            }}
            survives_home_loss(&holders,&places,group.k as u64,group.m as u64)
        })
    }

    pub(super) fn retire_legacy_manifests(&self,current:&str) {
        let prefix=prefix(&self.namespace);
        if !self.boxes.iter().any(|b|b.store.retention_protected(&prefix).unwrap_or(false)){return;}
        // Admission covered every previous manifest before the Worker moved
        // the live head. Deletion now only schedules ordinary retained expiry.
        for b in self.boxes {for name in recovery_names(b.store.as_ref(),&format!("{prefix}manifests/")).unwrap_or_default(){
            if name!=current {let _=b.store.delete(&name);}
        }}
    }

    pub(super) fn commit_recovery_manifest(&mut self,_sealed:&[u8])->Result<(),String>{
        if !commonty_storage::protection::ON{return Ok(());}
        *self.recovery_checks.lock().map_err(err)?=Checks{remaining:self.recovery_work_budget,..Default::default()};
        let prefix=prefix(&self.namespace);
        let homes:BTreeSet<_>=self.boxes.iter().filter(|b|b.store.retention_capability().unwrap_or(false)).filter_map(|b|b.home).collect();
        let established=self.recovery_protected();
        let protected=established || homes.len()>=3;
        let bindings=self.recovery_bindings();
        self.recovery_checks.lock().map_err(err)?.bindings=bindings.clone();
        // Reuse custody already admitted for exactly this immutable state.
        // This is not a fresh scrub assertion; explicit diagnostics bypass it.
        let state=Zeroizing::new(serde_json::to_vec(&(&self.namespace,&self.current,&self.manifest,&bindings,
            self.recovery_key().public(),self.head.sequence,self.head.ciphertext,self.head.logical,self.head.names,self.head.access,protected)).map_err(err)?);
        let memo_key=digest(&state);
        let reachable=bindings.len()==self.boxes.len() && homes.len()>=3;
        if !self.recovery_scrub && reachable {
            let memo=admissions().lock().map_err(err)?.get(&memo_key).filter(|memo|memo.at.elapsed()<std::time::Duration::from_secs(86400) && self.recovery_frontier.is_subset(&memo.known)).cloned();
            if let Some(memo)=memo {
                self.bootstrap_anchors=memo.anchors;self.protection_witnesses=memo.witnesses;
                self.recovery_known.extend(memo.known);self.recovery_frontier.extend(memo.frontier);self.recovery_sources.extend(memo.sources);return Ok(());
            }
        }
        admissions().lock().map_err(err)?.remove(&memo_key);
        self.load_recovery_certificates()?;
        let mut known=History::new()?;
        for b in self.boxes {for name in recovery_names(b.store.as_ref(),&format!("{prefix}recovery/commits/"))?{
            if known.contains_key(&name){continue;}
            if let Ok(bytes)=b.store.get_range(&name,0,commonty_storage::shared_recovery::MAX_ENVELOPE as u64+1){
                if let Ok(envelope)=Envelope::parse(&bytes){
                if envelope.namespace==prefix && commonty_storage::shared_recovery::name(&bytes).map_err(err)?==name{known.insert(name,&bytes,&envelope)?;}
            }}
        }}
        expand_retained_envelopes(&mut known)?;
        // Inventory is advisory. Walk authenticated predecessor links and the
        // locally remembered acknowledged frontier independently of List.
        let mut pending:std::collections::VecDeque<_>=known.keys().cloned().chain(self.recovery_frontier.iter().cloned()).collect();
        let mut scheduled:BTreeSet<_>=pending.iter().cloned().collect();
        let mut scanned=BTreeSet::new();let mut unresolved=BTreeSet::new();let mut index_bytes=scheduled.iter().map(|n|n.len()+128).sum::<usize>();
        while let Some(name)=pending.pop_front() {
            if !scanned.insert(name.clone()){continue;}
            if index_bytes>RECOVERY_METADATA_BUDGET{return Err("shared predecessor index exceeds bounded capacity".into());}
            let expected=format!("{prefix}recovery/commits/");
            if !name.starts_with(&expected) || name.len()!=expected.len()+64 || hex::decode(&name[expected.len()..]).is_err(){return Err("invalid signed shared predecessor".into());}
            if !known.contains_key(&name) {
                for b in self.boxes {if let Ok(bytes)=b.store.get_range(&name,0,commonty_storage::shared_recovery::MAX_ENVELOPE as u64+1){
                    if let Ok(envelope)=Envelope::parse(&bytes){if envelope.namespace==prefix && commonty_storage::shared_recovery::name(&bytes).map_err(err)?==name {
                        known.insert(name.clone(),&bytes,&envelope)?;break;
                    }}
                }}
            }
            if !known.contains_key(&name){unresolved.insert(name);continue;}
            let (_,envelope)=known.get(&name)?;
            for predecessor in envelope.predecessors {
                if !scheduled.contains(&predecessor){index_bytes=index_bytes.saturating_add(predecessor.len()+128);if index_bytes>RECOVERY_METADATA_BUDGET{return Err("shared predecessor index exceeds bounded capacity".into());}scheduled.insert(predecessor.clone());pending.push_back(predecessor);}
            }
            let source=known.entries[&name].source.clone();
            for bytes in envelope.retained_envelopes {
                let child=commonty_storage::shared_recovery::name(&bytes).map_err(err)?;
                let envelope=Envelope::parse(&bytes).map_err(err)?;
                if envelope.namespace!=prefix{return Err("cross-namespace retained shared history".into());}
                if !known.contains_key(&child){known.insert(child.clone(),&bytes,&envelope)?;known.entries.get_mut(&child).unwrap().source=source.clone();}
                if unresolved.remove(&child){scanned.remove(&child);pending.push_back(child);}
                else if !scheduled.contains(&child){index_bytes=index_bytes.saturating_add(child.len()+128);if index_bytes>RECOVERY_METADATA_BUDGET{return Err("shared predecessor index exceeds bounded capacity".into());}scheduled.insert(child.clone());pending.push_back(child);}
            }
        }
        for name in unresolved.iter().filter(|n|!known.contains_key(n)) {
            if !commonty_storage::shared_recovery::expired_commit(name,self.boxes.iter().filter_map(|b|b.store.retirement_proof(name).ok()).collect(),&commonty_storage::time_evidence::Policy::public_default(),!established,
                &|reference|{let mut found=known.raw(reference).ok().into_iter().collect::<Vec<_>>();found.extend(self.boxes.iter().filter_map(|b|b.store.get_range(reference,0,commonty_storage::shared_recovery::MAX_ENVELOPE as u64+1).ok()));found}) {
                return Err("remembered or signed predecessor shared history is unavailable; protection remains pending".into());
            }
        }
        let certificate_paths:Vec<_>=self.recovery_checks.lock().map_err(err)?.certificates.as_ref().map(|index|
            index.paths.values().flatten().cloned().collect()).unwrap_or_default();
        for path in certificate_paths {if let Some(certificate)=read_certificate(&path){
            for proof in certificate.protection_witnesses {
                if proof.verify(&prefix).is_ok() && !self.protection_witnesses.iter().any(|p|p.authority==proof.authority){self.protection_witnesses.push(proof);}
            }
        }}
        for item in known.iter(){let (_,_,envelope)=item?;
            for proof in &envelope.protection_witnesses {
                if proof.verify(&prefix).is_ok() && !self.protection_witnesses.iter().any(|p|p.authority==proof.authority){self.protection_witnesses.push(proof.clone());}
            }
            for anchor in &envelope.bootstrap_anchors {
            if let Some(old)=self.bootstrap_anchors.iter().find(|a|a.authority==anchor.authority){if !old.same_box(anchor){return Err("shared bootstrap authority assignment changed".into());}}
            else{self.bootstrap_anchors.push(anchor.clone());}
        }}
        self.bootstrap_anchors.sort_by_key(|a|a.authority);
        self.recovery_checks.lock().map_err(err)?.bindings=self.recovery_bindings();
        let expired:Vec<_>=known.keys().filter(|name|commonty_storage::shared_recovery::expired_commit(name,
            self.boxes.iter().filter_map(|b|b.store.retirement_proof(name).ok()).collect(),&commonty_storage::time_evidence::Policy::public_default(),!established,
            &|reference|{let mut found=known.raw(reference).ok().into_iter().collect::<Vec<_>>();found.extend(self.boxes.iter().filter_map(|b|b.store.get_range(reference,0,commonty_storage::shared_recovery::MAX_ENVELOPE as u64+1).ok()));found})).cloned().collect();
        for name in expired{known.remove(&name);}
        let mut sequence=known.entries.values().map(|entry|entry.sequence).max().unwrap_or(0).checked_add(1).ok_or("shared recovery sequence exhausted")?;
        let mut staged=Vec::new();
        // Re-encrypt metadata only under the current backed-up epoch. All
        // retained encoded payloads remain shared and referenced by digest.
        if protected {
            // Legacy immutable manifests are obligations too; a network upgrade
            // cannot protect only the latest head and forget older files.
            let mut manifest_index:BTreeMap<Key,Vec<String>>=BTreeMap::new();
            for item in known.iter(){let (name,_,envelope)=item?;
                let id=KeyId{place:envelope.keyset.clone(),epoch:envelope.epoch,generation:envelope.generation};
                let Ok(key)=self.space_key(&id)else{continue};
                let Ok(plain)=crypto::open(key,&aad(&self.namespace),&envelope.payload)else{continue};let plain=Zeroizing::new(plain);
                let Ok(manifest)=serde_json::from_slice::<Manifest>(&plain)else{continue};
                if validate(&manifest).is_err(){continue;}
                let mut recovered=BTreeMap::from([(id.clone(),Zeroizing::new(**key))]);
                if walk_chain(&self.namespace,&manifest.chain,&id,&mut recovered).is_err(){continue;}
                let recoverable=manifest.chunks.values().all(|chunk|chunk.key.is_some() || {
                    let epoch=chunk.epoch.as_ref().unwrap_or(&id);
                    recovered.get(epoch).is_some_and(|found|self.space_key(epoch).is_ok_and(|expected|**found==**expected))
                });
                if recoverable {manifest_index.entry(manifest_identity(&manifest,&id)?).or_default().push(name);}
            }
            let mut historical=BTreeSet::new();
            for b in self.boxes {for name in recovery_names(b.store.as_ref(),&format!("{prefix}manifests/"))?{
                if !historical.insert(name.clone()){continue;}
                let Some(bytes)=self.boxes.iter().find_map(|b|b.store.get_range(&name,0,commonty_storage::shared_recovery::MAX_ENVELOPE as u64+1).ok())else{continue};
                let Some((id,plain))=self.keys.iter().find_map(|(id,key)|crypto::open(key,&aad(&self.namespace),&bytes).ok().map(|plain|(id.clone(),plain)))else{return Err("a retained shared manifest lacks recoverable epoch keys".into())};
                let mut manifest:Manifest=serde_json::from_slice(&plain).map_err(err)?;validate(&manifest)?;
                let identity=manifest_identity(&manifest,&id)?;
                let mut protected_copy=false;
                for name in manifest_index.get(&identity).into_iter().flatten(){
                    let (_,envelope)=known.get(name)?;
                    if self.recovery_home_safe(&envelope){protected_copy=true;break;}
                }
                if protected_copy{continue;}
                if id!=self.current {
                    let old=self.space_key(&id)?;
                    for chunk in manifest.chunks.values_mut(){if chunk.key.is_none() && chunk.epoch.is_none(){chunk.epoch=Some(id.clone());}}
                    let sealed=crypto::seal(&self.key,&chain_aad(&self.namespace,&self.current,&id),old.as_slice()).map_err(err)?;
                    manifest.chain.insert(0,ChainLink{from:self.current.clone(),to:id,sealed:hex::encode(sealed)});
                }
                staged.push(self.admit_recovery_snapshot(&manifest,true,true,sequence,vec![],&known)?);
                sequence=sequence.checked_add(1).ok_or("shared recovery sequence exhausted")?;
            }}
            let successors=successor_index(&known)?;
            for item in known.iter() {
            let (name,bytes,envelope)=item?;
            if envelope.protected && self.has_placement_certificate(&bytes) && self.recovery_placement_current(&envelope) && !self.has_final_certificate(&bytes){staged.push(name.clone());continue;}
            if self.recovery_home_safe(&envelope){continue;}
            let mut covered=false;
            let mine:Vec<Key>=self.loaded(envelope.clone())?.groups().map_err(err)?.iter().map(group_id).collect::<Result<_,_>>()?;
            for parent in successors.get(&name).into_iter().flatten(){let (_,other)=known.get(parent)?;
                let other=self.loaded(other)?;
                let theirs:BTreeSet<Key>=other.groups().map_err(err)?.iter().map(group_id).collect::<Result<_,_>>()?;
                if mine.iter().all(|g|theirs.contains(g)) && self.recovery_home_safe(&other){covered=true;break;}
            }
            if covered{continue;}
            let id=KeyId{place:envelope.keyset.clone(),epoch:envelope.epoch,generation:envelope.generation};
            let old=self.space_key(&id)?;
            let plain=crypto::open(old,&aad(&self.namespace),&envelope.payload).map_err(err)?;
            let mut manifest:Manifest=serde_json::from_slice(&plain).map_err(err)?;validate(&manifest)?;
            if id!=self.current {
                for chunk in manifest.chunks.values_mut(){if chunk.key.is_none() && chunk.epoch.is_none(){chunk.epoch=Some(id.clone());}}
                let sealed=crypto::seal(&self.key,&chain_aad(&self.namespace,&self.current,&id),old.as_slice()).map_err(err)?;
                manifest.chain.insert(0,ChainLink{from:self.current.clone(),to:id,sealed:hex::encode(sealed)});
            }
            staged.push(self.admit_recovery_snapshot(&manifest,true,true,sequence,vec![name.clone()],&known)?);
            sequence=sequence.checked_add(1).ok_or("shared recovery sequence exhausted")?;
        }}
        let mut superseded=BTreeSet::new();
        for item in known.iter(){let (_,_,envelope)=item?;superseded.extend(envelope.predecessors);}
        let heads=known.keys().filter(|name|!superseded.contains(*name)).cloned().collect();
        let current=self.manifest.clone();
        let name=self.admit_recovery_snapshot(&current,protected,true,sequence,heads,&known)?;
        if protected {
            staged.push(name.clone());
            for prepared in &staged{self.finalize_recovery_certificate(prepared)?;}
            let mut latched=BTreeSet::new();
            for b in self.boxes {if b.store.exists(&name).unwrap_or(false) && b.store.latch_protection(&prefix).is_ok(){if let Some(home)=b.home{latched.insert(home);}}}
            if latched.len()<2{return Err("shared protection policy latch awaits independent homes".into());}
        }
        if !staged.contains(&name){staged.push(name.clone());}
        for emitted in staged {
            let bytes=self.boxes.iter().find_map(|b|b.store.get_range(&emitted,0,commonty_storage::shared_recovery::MAX_ENVELOPE as u64+1).ok()).ok_or("new shared recovery root unavailable")?;
            let envelope=Envelope::parse(&bytes).map_err(err)?;known.insert(emitted,&bytes,&envelope)?;
        }
        expand_retained_envelopes(&mut known)?;
        let mut superseded=BTreeSet::new();for item in known.iter(){superseded.extend(item?.2.predecessors);}
        self.recovery_frontier=known.keys().filter(|n|!superseded.contains(*n)).cloned().collect();
        self.recovery_known=known.keys().cloned().collect();
        self.recovery_sources=known.entries.iter().filter(|(name,entry)|**name!=entry.source).map(|(name,entry)|(name.clone(),entry.source.clone())).collect();
        if protected && reachable {
            let mut cache=admissions().lock().map_err(err)?;
            let memo=AdmissionMemo{at:std::time::Instant::now(),anchors:self.bootstrap_anchors.clone(),witnesses:self.protection_witnesses.clone(),namespace:prefix.clone(),known:self.recovery_known.clone(),frontier:self.recovery_frontier.clone(),sources:self.recovery_sources.clone()};
            if memo.bytes()<=4*1024*1024 {
                while cache.len()>=256 || cache.values().map(AdmissionMemo::bytes).sum::<usize>()+memo.bytes()>4*1024*1024 {
                    if let Some(oldest)=cache.iter().min_by_key(|(_,v)|v.at).map(|(key,_)|*key){cache.remove(&oldest);}else{break;}
                }
                cache.insert(memo_key,memo);
            }
        }
        Ok(())
    }
}

/// Successors that embed a predecessor's exact signed bytes, by predecessor,
/// built in one pass over the spooled history rather than a scan per entry.
fn successor_index(known:&History)->Result<BTreeMap<String,Vec<String>>,String> {
    let mut successors:BTreeMap<String,Vec<String>>=BTreeMap::new();let mut size=0usize;
    for item in known.iter(){let (parent,_,envelope)=item?;
        let retained:BTreeSet<String>=envelope.retained_envelopes.iter().filter_map(|b|commonty_storage::shared_recovery::name(b).ok()).collect();
        for predecessor in envelope.predecessors.iter().filter(|p|retained.contains(*p)) {
            size=size.saturating_add(predecessor.len()+parent.len()+64);
            if size>RECOVERY_METADATA_BUDGET{return Err("shared successor index exceeds bounded capacity; protection remains pending".into());}
            successors.entry(predecessor.clone()).or_default().push(parent.clone());
        }
    }
    Ok(successors)
}

fn expand_retained_envelopes(known:&mut History)->Result<(),String> {
    let mut pending:Vec<_>=known.keys().cloned().collect();
    while let Some(name)=pending.pop() {
        let (_,envelope)=known.get(&name)?;
        let source=known.entries[&name].source.clone();
        for raw in envelope.retained_envelopes {
            let Ok(name)=commonty_storage::shared_recovery::name(&raw)else{continue};
            if known.contains_key(&name){continue;}
            let Ok(old)=Envelope::parse(&raw)else{continue};
            if old.namespace!=envelope.namespace{continue;}
            known.insert(name.clone(),&raw,&old)?;known.entries.get_mut(&name).unwrap().source=source.clone();pending.push(name);
        }
    }
    Ok(())
}

/// Restore shared plaintext from personal recovery envelopes and surviving
/// read-only disks. No MLS device state, Worker, app or account service runs.
pub fn export_shared(disks:&commonty_storage::recovery::Disks,
    personal:&[(String,commonty_storage::recovery::Snapshot)],destination:&std::path::Path)->Result<usize,String> {
    disks.validate_destination(destination).map_err(err)?;
    let mut exporters=Exporters::new();let mut roots=BTreeSet::new();
    for (_,snapshot) in personal {collect_exporters(&mut exporters,snapshot)?;collect_roots(&mut roots,snapshot)?;}
    export_with_keys(disks,&exporters,&roots,destination)
}

fn collect_roots(roots:&mut BTreeSet<String>,snapshot:&commonty_storage::recovery::Snapshot)->Result<(),String>{
    let mut total=roots.iter().map(|n|n.len()+128).sum::<usize>();
    for (_,bytes) in snapshot.auxiliary.iter().filter(|(path,_)|path.starts_with("shared-keys/") && path.ends_with(".roots")) {
        if bytes.len()>RECOVERY_METADATA_BUDGET{return Err("shared root checkpoint exceeds capacity".into());}
        // Older snapshots may carry entries a holder injected: skip anything an
        // account device did not sign rather than let it block recovery.
        let Ok(mut checkpoint)=serde_json::from_slice::<RootCheckpoint>(bytes)else{continue};
        let signature=std::mem::take(&mut checkpoint.signature);let Ok(signature)=<[u8;64]>::try_from(signature.as_slice())else{continue};
        let mut message=b"commonty shared remembered roots v1\0".to_vec();message.extend(serde_json::to_vec(&checkpoint).map_err(err)?);
        if !commonty_storage::keys::verify(&checkpoint.signer,&message,&signature) || !snapshot.account.signers().accepts(&checkpoint.signer){continue;}
        let expected=format!("{}recovery/commits/",checkpoint.namespace);
        for name in checkpoint.roots {
            if !name.starts_with(&expected) || name.len()!=expected.len()+64 || hex::decode(&name[expected.len()..]).is_err(){return Err("invalid shared recovery root name".into());}
            if !roots.contains(&name){total=total.saturating_add(name.len()+128);if total>RECOVERY_METADATA_BUDGET{return Err("shared root index exceeds capacity".into());}roots.insert(name);}
        }
    }
    Ok(())
}

type Exporters=BTreeMap<(String,String,u64,u64),Zeroizing<Key>>;
fn collect_exporters(exporters:&mut Exporters,snapshot:&commonty_storage::recovery::Snapshot)->Result<(),String>{
        for (path,bytes) in snapshot.auxiliary.iter().filter(|(path,_)|path.starts_with("shared-keys/") && path.ends_with(".sealed")) {
            if bytes.len()<16 || &bytes[..8]!=b"CTYKEYS1"{continue;}
            let account:Key=snapshot.auxiliary.get(&format!("{path}.account")).and_then(|b|b.as_slice().try_into().ok()).unwrap_or(snapshot.account.owner);
            let generation=u64::from_be_bytes(bytes[8..16].try_into().unwrap());
            let key=snapshot.ring.gen(generation).map_err(err)?;
            let key=Zeroizing::new(blake3::derive_key("commonty shared recovery archive v1",&key.data));
            let mut aad=b"commonty shared recovery archive v1\0".to_vec();aad.extend(account);aad.extend(path.as_bytes());
            let plain=Zeroizing::new(crypto::open(&key,&aad,&bytes[16..]).map_err(err)?);
            let archive:serde_json::Value=serde_json::from_slice(&plain).map_err(err)?;
            if archive["account"]!=hex::encode(account){return Err("shared key archive account mismatch".into());}
            for group in archive["groups"].as_array().ok_or("invalid shared recovery key groups")? {
                let record=group["record"].as_str().ok_or("invalid archive record")?.to_owned();
                let place=group["place"].as_str().ok_or("invalid archive keyset")?.to_owned();
                for entry in group["keys"].as_array().ok_or("invalid archive keys")? {
                    let id=(record.clone(),place.clone(),entry[0].as_u64().ok_or("invalid archive epoch")?,entry[1].as_u64().ok_or("invalid archive generation")?);
                    let key:Key=hex::decode(entry[2].as_str().ok_or("invalid archive key")?).map_err(err)?.try_into().map_err(|_|"invalid archive key length")?;
                    if exporters.get(&id).is_some_and(|old|**old!=key){return Err("conflicting shared recovery keys".into());}
                    exporters.insert(id,Zeroizing::new(key));
                }
            }
        }
    if exporters.len()>65536{return Err("shared recovery key index exceeds bounded capacity".into());}
    Ok(())
}

/// Stream personal snapshots one at a time, retaining only unique shared keys.
pub fn export_shared_streaming(disks:&commonty_storage::recovery::Disks,keys:&commonty_storage::keys::Keys,destination:&std::path::Path)->Result<usize,String>{
    disks.validate_destination(destination).map_err(err)?;
    let mut exporters=Exporters::new();let mut roots=BTreeSet::new();
    disks.visit_snapshots_with_policy(keys,&commonty_storage::time_evidence::Policy::public_default(),&mut |_,snapshot|{
        collect_exporters(&mut exporters,&snapshot).and_then(|_|collect_roots(&mut roots,&snapshot)).map_err(commonty_storage::Error::Refused)
    }).map_err(err)?;
    export_with_keys(disks,&exporters,&roots,destination)
}
fn export_with_keys(disks:&commonty_storage::recovery::Disks,exporters:&Exporters,roots:&BTreeSet<String>,destination:&std::path::Path)->Result<usize,String>{
    use std::{fs,io::Write};
    fs::create_dir(destination).map_err(err)?;
    #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;fs::set_permissions(destination,fs::Permissions::from_mode(0o700)).map_err(err)?;}
    let mut restored=BTreeSet::new();let mut opened=0;
    let mut known=History::new()?;
    for name in disks.names_bounded("s/",RECOVERY_METADATA_BUDGET).map_err(err)?.into_iter().filter(|name|name.contains("/recovery/commits/")) {
        if let Some(bytes)=disks.first_valid(&name,&|bytes|Envelope::parse(bytes).is_ok() && commonty_storage::shared_recovery::name(bytes).ok().as_ref()==Some(&name)) {
            let envelope=Envelope::parse(&bytes).map_err(err)?;known.insert(name,&bytes,&envelope)?;
        }
    }
    expand_retained_envelopes(&mut known)?;
    let mut pending:std::collections::VecDeque<_>=known.keys().cloned().chain(roots.iter().cloned()).collect();
    let mut scheduled:BTreeSet<_>=pending.iter().cloned().collect();let mut size=scheduled.iter().map(|n|n.len()+128).sum::<usize>();let mut missing=BTreeSet::new();
    while let Some(name)=pending.pop_front() {
        if size>RECOVERY_METADATA_BUDGET{return Err("shared offline history index exceeds capacity".into());}
        if !known.contains_key(&name) {
            if let Some(bytes)=disks.first_valid(&name,&|bytes|Envelope::parse(bytes).is_ok() && commonty_storage::shared_recovery::name(bytes).ok().as_ref()==Some(&name)) {
                let envelope=Envelope::parse(&bytes).map_err(err)?;known.insert(name.clone(),&bytes,&envelope)?;
            }
        }
        if !known.contains_key(&name){missing.insert(name);continue;}
        let (_,envelope)=known.get(&name)?;let mut next=envelope.predecessors;
        for raw in envelope.retained_envelopes {
            let child=commonty_storage::shared_recovery::name(&raw).map_err(err)?;let child_envelope=Envelope::parse(&raw).map_err(err)?;
            if child_envelope.namespace!=envelope.namespace{return Err("cross-namespace shared history".into());}
            known.insert(child.clone(),&raw,&child_envelope)?;
            if missing.remove(&child){scheduled.remove(&child);}next.push(child);
        }
        for child in next {if !scheduled.contains(&child){size=size.saturating_add(child.len()+128);if size>RECOVERY_METADATA_BUDGET{return Err("shared offline history index exceeds capacity".into());}scheduled.insert(child.clone());pending.push_back(child);}}
    }
    for name in missing.iter().filter(|name|!known.contains_key(name)) {
        let namespace=name.split("recovery/commits/").next().ok_or("invalid shared root name")?;
        if !commonty_storage::shared_recovery::expired_commit(name,disks.retirement_proofs(name),&commonty_storage::time_evidence::Policy::public_default(),!disks.protected_namespace(namespace),&|name|{let mut bytes=disks.read(name);if let Ok(raw)=known.raw(name){bytes.push(raw);}bytes}) {
            return Err("remembered shared recovery history is unavailable".into());
        }
    }
    for item in known.iter() {
            let (name,_,envelope)=item?;
            if commonty_storage::shared_recovery::expired_commit(&name,disks.retirement_proofs(&name),&commonty_storage::time_evidence::Policy::public_default(),!disks.protected_namespace(&envelope.namespace),&|name|{
                let mut bytes=disks.read(name);if let Ok(retained)=known.raw(name){bytes.push(retained);}bytes
            }){continue;}
            let parts:Vec<_>=envelope.namespace.split('/').collect();
            let namespace=Namespace{record:parts[1].into(),service:parts[2].into(),thing:parts[3].into()};namespace.parsed().map_err(|e|e.message())?;
            let Some(exporter)=exporters.get(&(namespace.record.clone(),envelope.keyset.clone(),envelope.epoch,envelope.generation))else{continue};
            let id=KeyId{place:envelope.keyset.clone(),epoch:envelope.epoch,generation:envelope.generation};let at=id.place().ok_or("invalid recovery keyset")?;
            let key=Zeroizing::new(derived(exporter,&namespace,&at,envelope.epoch,envelope.generation));
            let Ok(plain)=crypto::open(&key,&aad(&namespace),&envelope.payload)else{continue};let plain=Zeroizing::new(plain);
            let Ok(manifest)=serde_json::from_slice::<Manifest>(&plain)else{continue};if validate(&manifest).is_err(){continue;}
            let mut keys=BTreeMap::from([(id.clone(),key)]);walk_chain(&namespace,&manifest.chain,&id,&mut keys)?;
            opened+=1;
            for (filename,file) in &manifest.logical.files {
                let version=hex::encode(digest(&serde_json::to_vec(file).map_err(err)?));
                if !restored.insert((envelope.namespace.clone(),filename.clone(),version.clone())){continue;}
                if !valid_name(filename){return Err("unsafe recovered shared filename".into());}
                let target=destination.join(&namespace.record).join(&namespace.service).join(&namespace.thing).join(version).join(filename);
                fs::create_dir_all(target.parent().unwrap()).map_err(err)?;
                let mut options=fs::OpenOptions::new();options.write(true).create_new(true);
                #[cfg(unix)]{use std::os::unix::fs::OpenOptionsExt;options.mode(0o600);}
                let mut output=options.open(&target).map_err(err)?;let mut size=0u64;
                let restore=(||->Result<(),String>{for chunk_id in &file.chunks {
                    let chunk=manifest.chunks.get(chunk_id).ok_or("missing recovered shared chunk")?;
                    let mut pieces=vec![None;3];let mut have=0;
                    for (i,hash) in chunk.pieces.iter().enumerate(){
                        pieces[i]=disks.first_valid(&format!("{}pieces/{hash}",envelope.namespace),&|bytes|bytes.len()==chunk.piece_len && hex::encode(digest(bytes))==*hash);
                        have+=usize::from(pieces[i].is_some());if have==2{break;}
                    }
                    let data=erasure::restore_data(&pieces,2,1,chunk.piece_len).map_err(err)?;
                    let mut sealed=erasure::join(&data,2,chunk.sealed);let mut plain=Zeroizing::new(vec![0;chunk.size]);
                    let key=match chunk.key.as_ref(){Some(key)=>key,None=>keys.get(chunk.epoch.as_ref().unwrap_or(&id)).map(|k|&**k).ok_or("missing recovered shared epoch")?};
                    let id:Key=hex::decode(chunk_id).map_err(err)?.try_into().map_err(|_|"invalid recovered chunk identity")?;
                    if chunk.commit.is_some_and(|expected|expected!=crypto::key_commit(key)){return Err("recovered shared key commitment mismatch".into());}
                    crypto::open_chunk(key,&manifest.logical.salt,&id,&mut sealed,&mut plain).map_err(err)?;
                    output.write_all(&plain).map_err(err)?;size=size.checked_add(plain.len() as u64).ok_or("shared recovery length overflow")?;
                }if size!=file.size{return Err("shared recovery file size mismatch".into());}Ok(())})();
                if let Err(error)=restore{drop(output);let _=fs::remove_file(target);return Err(error);}
                output.sync_all().map_err(err)?;
            }
    }
    if !exporters.is_empty() && opened==0{return Err("shared recovery keys found but no complete shared commitment is available".into());}
    Ok(restored.len())
}

#[cfg(test)]
mod resource_tests {
    use super::*;
    #[test]
    fn shared_history_spools_payloads_beyond_the_old_aggregate_limit(){
        let signer=FileDeviceKey::from_secret([91;32]);
        let mut history=History::new().unwrap();let mut total=0usize;
        for sequence in 1..=24 {
            let mut envelope=Envelope{schema:1,namespace:"s/record/files/thing/".into(),signer:signer.public(),keyset:"00".into(),epoch:1,generation:0,
                sequence,assignment_epoch:1,protected:false,payload:vec![0;400*1024],requirements:vec![],bindings:vec![],
                retained_envelopes:vec![],bootstrap_anchors:vec![],protection_witnesses:vec![],predecessors:vec![],continuity:vec![],signature:vec![],requirement_list:None,loaded:None};
            let bytes=envelope.sign(&signer).unwrap();total+=bytes.len();
            history.insert(commonty_storage::shared_recovery::name(&bytes).unwrap(),&bytes,&envelope).unwrap();
        }
        assert!(total>RECOVERY_METADATA_BUDGET,"fixture exceeds the old aggregate payload ceiling");
        assert!(history.index_bytes<16*1024,"only compact names/paths stay in the index");
        let mut count=0;
        for row in history.iter(){let (_,_,e)=row.unwrap();assert_eq!(e.payload.len(),400*1024);count+=1;}
        assert_eq!(count,24,"all obligations survive the bounded-memory walk");
    }
    #[test]
    fn successor_coverage_reads_each_spooled_envelope_once(){
        let signer=FileDeviceKey::from_secret([92;32]);
        let make=|sequence:u64,predecessors:Vec<String>,retained:Vec<Vec<u8>>|{let mut envelope=Envelope{schema:1,namespace:"s/record/files/thing/".into(),signer:signer.public(),keyset:"00".into(),epoch:1,generation:0,
            sequence,assignment_epoch:1,protected:false,payload:vec![sequence as u8],requirements:vec![],bindings:vec![],
            retained_envelopes:retained,bootstrap_anchors:vec![],protection_witnesses:vec![],predecessors,continuity:vec![],signature:vec![],requirement_list:None,loaded:None};
            let bytes=envelope.sign(&signer).unwrap();(envelope,bytes)};
        let mut history=History::new().unwrap();
        const N:u64=40;
        for sequence in 1..=N {
            let (_,old)=make(sequence,vec![],vec![]);let old_name=commonty_storage::shared_recovery::name(&old).unwrap();
            let (envelope,bytes)=make(N+sequence,vec![old_name],vec![old]);
            history.insert(commonty_storage::shared_recovery::name(&bytes).unwrap(),&bytes,&envelope).unwrap();
        }
        history.reads.set(0);
        let index=successor_index(&history).unwrap();
        assert_eq!(history.reads.get(),N as usize,"one read per envelope, not one scan per entry");
        assert_eq!(index.len(),N as usize);
        assert!(index.values().all(|parents|parents.len()==1));
    }
}
