//! Anonymous shared recovery admissions. Holders see namespace keys and opaque
//! ciphertext names, never a personal account or an MLS exporter secret.
use crate::{Error,keys::{self,KeySigner},recovery_certificate::{Binding,Receipt}};
use commonty_storage_core::{durable::{Holder,survives_home_loss,rebuildable},place::Place};
use serde::{Serialize,Deserialize};
use std::collections::{BTreeMap,BTreeSet};

const ENVELOPE:&[u8]=b"commonty anonymous recovery envelope v1\0";
const CONTINUITY:&[u8]=b"commonty anonymous recovery key continuity v1\0";
const CERTIFICATE:&[u8]=b"commonty anonymous recovery certificate v1\0";
const AUTHORIZE:&[u8]=b"commonty anonymous recovery authorization v1\0";
pub const PREFIX_SUFFIX:&str="recovery/commits/";
fn is_false(value:&bool)->bool{!*value}
fn bad()->Error {Error::Tampered("anonymous recovery admission")}
/// Shared envelopes, certificates and signed statements fit the wire budget.
pub const MAX_ENVELOPE:usize=8*1024*1024;
fn encoded<T:Serialize>(v:&T)->Result<Vec<u8>,Error>{
    struct Bounded(Vec<u8>);
    impl std::io::Write for Bounded {
        fn write(&mut self,bytes:&[u8])->std::io::Result<usize>{
            if bytes.len()>MAX_ENVELOPE.saturating_sub(self.0.len()){return Err(std::io::Error::other("shared recovery metadata exceeds 8 MiB wire budget"));}
            self.0.extend_from_slice(bytes);Ok(bytes.len())
        }
        fn flush(&mut self)->std::io::Result<()>{Ok(())}
    }
    let mut out=Bounded(Vec::new());serde_json::to_writer(&mut out,v).map_err(|_|Error::Refused("shared recovery metadata exceeds its encoding budget".into()))?;Ok(out.0)
}
fn message<T:Serialize>(domain:&[u8],v:&T)->Result<Vec<u8>,Error>{let mut b=domain.to_vec();b.extend(encoded(v)?);Ok(b)}
fn valid_signature(key:&[u8;32],message:&[u8],signature:&[u8])->bool {
    <[u8;64]>::try_from(signature).is_ok_and(|s|keys::verify(key,message,&s))
}
fn namespace_ok(namespace:&str)->bool {
    let parts:Vec<_>=namespace.split('/').collect();parts.len()==5 && parts[0]=="s" && parts[4].is_empty()
        && parts[1..4].iter().all(|p|!p.is_empty() && *p!="." && *p!=".." && !p.contains(['\\','\0']))
}
pub fn owner(namespace:&str)->[u8;32]{*blake3::hash(namespace.as_bytes()).as_bytes()}
pub fn name(bytes:&[u8])->Result<String,Error>{let e=Envelope::parse(bytes)?;Ok(format!("{}{PREFIX_SUFFIX}{}",e.namespace,blake3::hash(bytes).to_hex()))}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct RequiredGroup {pub k:u32,pub m:u32,pub pieces:Vec<(String,[u8;32])>}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {pub signer:[u8;32],pub signature:Vec<u8>}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub schema:u32,pub namespace:String,pub signer:[u8;32],pub keyset:String,pub epoch:u64,pub generation:u64,
    pub sequence:u64,pub assignment_epoch:u64,pub protected:bool,pub payload:Vec<u8>,
    pub requirements:Vec<RequiredGroup>,pub bindings:Vec<Binding>,
    #[serde(default,skip_serializing_if="Vec::is_empty")] pub retained_envelopes:Vec<Vec<u8>>,
    #[serde(default)] pub bootstrap_anchors:Vec<Binding>,
    #[serde(default)] pub protection_witnesses:Vec<crate::recovery_certificate::ProtectionLatchReceipt>,pub predecessors:Vec<String>,
    #[serde(default)] pub continuity:Vec<Transition>,pub signature:Vec<u8>,
}
impl Envelope {
    fn continuity_message(&self)->Result<Vec<u8>,Error>{let mut unsigned=self.clone();unsigned.signature.clear();unsigned.continuity.clear();message(CONTINUITY,&unsigned)}
    pub fn sign_continuity(&mut self,previous:&dyn KeySigner)->Result<(),Error>{
        let signature=previous.sign(&self.continuity_message()?).to_vec();
        self.continuity.push(Transition{signer:previous.public(),signature});Ok(())
    }
    pub fn verify_continuity(&self,previous:[u8;32])->bool {
        self.signer==previous || self.continuity_message().is_ok_and(|message|self.continuity.iter().any(|t|t.signer==previous && valid_signature(&previous,&message,&t.signature)))
    }
    pub fn verify_successor(&self,previous:&Envelope)->bool {
        self.namespace==previous.namespace && (self.keyset!=previous.keyset || (self.epoch,self.generation)>=(previous.epoch,previous.generation))
            && self.sequence>previous.sequence && self.verify_continuity(previous.signer)
    }
    pub fn owner(&self)->[u8;32]{owner(&self.namespace)}
    pub fn sign(&mut self,key:&dyn KeySigner)->Result<Vec<u8>,Error>{
        self.signer=key.public();self.signature.clear();self.signature=key.sign(&message(ENVELOPE,self)?).to_vec();
        let bytes=encoded(self)?;Self::parse(&bytes)?;Ok(bytes)
    }
    pub fn parse(bytes:&[u8])->Result<Self,Error>{
        if bytes.len()>MAX_ENVELOPE{return Err(bad());}
        let e:Self=serde_json::from_slice(bytes).map_err(|_|bad())?;
        if encoded(&e)?.as_slice()!=bytes{return Err(bad());}
        let mut unsigned=e.clone();unsigned.signature.clear();
        if e.schema!=1 || !namespace_ok(&e.namespace) || e.sequence==0 || e.assignment_epoch==0
            || !valid_signature(&e.signer,&message(ENVELOPE,&unsigned)?,&e.signature)
            || e.bindings.iter().any(|b|b.home==0)
            || e.bindings.iter().map(|b|b.authority).collect::<BTreeSet<_>>().len()!=e.bindings.len()
            || e.bindings.iter().map(|b|b.place).collect::<BTreeSet<_>>().len()!=e.bindings.len(){return Err(bad());}
        for group in &e.requirements {
            if group.k==0 || group.pieces.len()!=group.k as usize+group.m as usize || group.pieces.iter().any(|(name,_)|
                !name.starts_with("pieces/") || name.split('/').any(|p|p.is_empty() || p=="." || p=="..")) {return Err(bad());}
        }
        if e.predecessors.iter().any(|p|!p.starts_with(&format!("{}{PREFIX_SUFFIX}",e.namespace))){return Err(bad());}
        Ok(e)
    }
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {pub group:usize,pub piece:usize,pub authority:[u8;32]}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Certificate {
    pub schema:u32,pub namespace:String,pub commit:[u8;32],pub signer:[u8;32],pub protected:bool,
    #[serde(default,skip_serializing_if="is_false")] pub upgrade:bool,
    #[serde(default,skip_serializing_if="Vec::is_empty")] pub protection_witnesses:Vec<crate::recovery_certificate::ProtectionLatchReceipt>,
    pub assignment_epoch:u64,pub requirements:Vec<RequiredGroup>,pub bindings:Vec<Binding>,
    pub placements:Vec<Placement>,pub receipts:Vec<Receipt>,pub signature:Vec<u8>,
}
impl Certificate {
    pub fn owner(&self)->[u8;32]{owner(&self.namespace)}
    pub fn sign(&mut self,key:&dyn KeySigner)->Result<Vec<u8>,Error>{
        self.signer=key.public();self.signature.clear();self.signature=key.sign(&message(CERTIFICATE,self)?).to_vec();self.verify()?;encoded(self)
    }
    pub fn name(&self)->Result<String,Error>{Ok(format!("{}recovery/certificates/{}",self.namespace,blake3::hash(&encoded(self)?).to_hex()))}
    pub fn verify(&self)->Result<(),Error>{
        let mut unsigned=self.clone();unsigned.signature.clear();
        if self.schema!=1 || !namespace_ok(&self.namespace) || !valid_signature(&self.signer,&message(CERTIFICATE,&unsigned)?,&self.signature){return Err(bad());}
        let bindings:BTreeMap<_,_>=self.bindings.iter().map(|b|(b.authority,b)).collect();
        let receipts:BTreeMap<_,_>=self.receipts.iter().map(|r|(r.authority,r)).collect();
        if bindings.len()!=self.bindings.len() || receipts.len()!=self.receipts.len() || self.bindings.iter().any(|b|b.home==0)
            || self.bindings.iter().map(|b|b.place).collect::<BTreeSet<_>>().len()!=self.bindings.len(){return Err(bad());}
        let mut homes=BTreeSet::new();
        for r in &self.receipts {
            let b=bindings.get(&r.authority).ok_or_else(bad)?;
            if !r.verify() || r.owner!=self.owner() || r.commit!=self.commit || r.assignment_epoch!=self.assignment_epoch{return Err(bad());}
            homes.insert(b.home);
        }
        if homes.len()<if self.protected {2}else{1}{return Err(bad());}
        if self.placements.iter().any(|p|p.group>=self.requirements.len()){return Err(bad());}
        let places:Vec<_>=self.bindings.iter().map(|b|Place{id:b.place,box_id:b.place,home:b.home,region:b.region,free:0,up:true}).collect();
        for (i,required) in self.requirements.iter().enumerate(){
            if required.k==0 || required.pieces.len()!=required.k as usize+required.m as usize{return Err(bad());}
            let mut holders=Vec::new();
            for p in self.placements.iter().filter(|p|p.group==i){
                let dependency=required.pieces.get(p.piece).ok_or_else(bad)?;
                if !receipts.get(&p.authority).ok_or_else(bad)?.dependencies.contains(dependency){return Err(bad());}
                holders.push(Holder{piece:p.piece as u64,place:bindings[&p.authority].place,gen:0});
            }
            if !(if self.protected {survives_home_loss(&holders,&places,required.k as u64,required.m as u64)}else{rebuildable(&holders,required.k as u64,required.m as u64,&[])}){return Err(bad());}
        }
        Ok(())
    }
    /// Placement validation only; staged certificates are never final ACKs.
    pub fn verify_placement_for_envelope(&self,bytes:&[u8])->Result<(),Error>{
        self.verify()?;let e=Envelope::parse(bytes)?;
        if self.upgrade && !self.protected{return Err(bad());}
        if self.commit!=*blake3::hash(bytes).as_bytes() || self.namespace!=e.namespace || self.signer!=e.signer
            || self.protected!=e.protected || self.requirements!=e.requirements || self.bindings!=e.bindings || self.assignment_epoch!=e.assignment_epoch{return Err(bad());}
        if !e.protected && (e.bootstrap_anchors.is_empty() || e.bootstrap_anchors.iter().any(|anchor|
            !self.bindings.contains(anchor) || !self.receipts.iter().any(|receipt|receipt.authority==anchor.authority))) {return Err(bad());}
        Ok(())
    }
    pub fn verify_for_envelope(&self,bytes:&[u8])->Result<(),Error>{
        if self.upgrade{return Err(bad());}
        self.verify_placement_for_envelope(bytes)?;let e=Envelope::parse(bytes)?;
        if e.protected && e.bootstrap_anchors.iter().any(|anchor|!e.protection_witnesses.iter().chain(&self.protection_witnesses).any(|proof|
            proof.authority==anchor.authority && proof.verify(&e.namespace).is_ok())){return Err(bad());}
        Ok(())
    }
    /// Exact ciphertext coverage, independently checked by the authority.
    /// Verify one candidate once; upgrade inventory retains only exact ciphertext identities.
    pub fn placement_covered_digests(&self,bytes:&[u8])->Result<Vec<[u8;32]>,Error>{
        if !self.protected{return Ok(vec![]);}self.verify_placement_for_envelope(bytes)?;
        let candidate=Envelope::parse(bytes)?;let mut out=vec![*blake3::hash(bytes).as_bytes()];
        for old in &candidate.retained_envelopes{if self.placement_covers_parsed(&candidate,old){out.push(*blake3::hash(old).as_bytes());}}Ok(out)
    }
    fn placement_covers_parsed(&self,candidate:&Envelope,old:&[u8])->bool{
        let Ok(prior)=Envelope::parse(old)else{return false};
        candidate.verify_successor(&prior)
            && prior.bootstrap_anchors.iter().all(|anchor|candidate.bootstrap_anchors.contains(anchor))
            && prior.requirements.iter().all(|group|self.requirements.contains(group))
    }
    pub fn placement_covers(&self,candidate:&[u8],old:&[u8])->bool{
        if !self.protected || self.verify_placement_for_envelope(candidate).is_err(){return false;}
        let Ok(candidate)=Envelope::parse(candidate)else{return false};candidate.retained_envelopes.iter().any(|bytes|bytes==old) && self.placement_covers_parsed(&candidate,old)
    }

}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct SharedTrust {pub owner:[u8;32],pub names_key:[u8;32],pub box_key:[u8;32]}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Authorization {
    pub gate_message:Vec<u8>,pub gate_signature:Vec<u8>,pub ticket_message:Vec<u8>,pub ticket_signature:Vec<u8>,pub proof:Vec<u8>,
}
impl Authorization {
    pub fn proof_message(commit:&[u8;32],challenge:&[u8;32])->Vec<u8>{let mut b=AUTHORIZE.to_vec();b.extend(commit);b.extend(challenge);b}
    /// The authority challenge this authorization claims to answer. Unverified:
    /// it only selects the outstanding challenge; `verify` checks the signature.
    pub fn challenge(&self)->Option<[u8;32]>{
        let body=self.gate_message.get(b"commonty shared content gate v1\0".len()+32..)?;
        let gate:serde_json::Value=serde_json::from_slice(body).ok()?;
        hex::decode(gate["nonce"].as_str()?).ok()?.try_into().ok()
    }
    pub fn verify(&self,trust:&SharedTrust,challenge:&[u8;32],envelope:&Envelope)->Result<(),Error>{
        let parse=|domain:&[u8],bytes:&[u8],signature:&[u8]|->Result<serde_json::Value,Error>{
            let mut prefix=domain.to_vec();prefix.extend(trust.owner);
            if !bytes.starts_with(&prefix) || !valid_signature(&trust.names_key,bytes,signature){return Err(bad());}
            serde_json::from_slice(&bytes[prefix.len()..]).map_err(|_|bad())
        };
        let gate=parse(b"commonty shared content gate v1\0",&self.gate_message,&self.gate_signature)?;
        let ticket=parse(b"commonty shared content ticket v1\0",&self.ticket_message,&self.ticket_signature)?;
        let namespace=|v:&serde_json::Value|format!("s/{}/{}/{}/",v["record"].as_str().unwrap_or(""),v["service"].as_str().unwrap_or(""),v["thing"].as_str().unwrap_or(""));
        let key:[u8;32]=hex::decode(ticket["key"].as_str().ok_or_else(bad)?).map_err(|_|bad())?.try_into().map_err(|_|bad())?;
        if namespace(&gate)!=envelope.namespace || namespace(&ticket)!=envelope.namespace || gate["deleted"]!=false
            || gate["nonce"]!=hex::encode(challenge) || gate["reader"]!=hex::encode(envelope.signer)
            || gate["keyset"]!=envelope.keyset || gate["epoch"].as_u64()!=Some(envelope.epoch) || gate["generation"].as_u64()!=Some(envelope.generation)
            || gate["epoch"]!=ticket["epoch"] || gate["keyset"]!=ticket["keyset"] || gate["writers"]!=ticket["writers"]
            || ticket["box"]!=hex::encode(trust.box_key) || ticket["until"].as_u64().ok_or_else(bad)?<gate["at"].as_u64().ok_or_else(bad)?
            || !valid_signature(&key,&Self::proof_message(blake3::hash(&encoded(envelope)?).as_bytes(),challenge),&self.proof){return Err(bad());}
        Ok(())
    }
}

pub fn expired_commit(name:&str,proofs:Vec<Vec<u8>>,policy:&crate::time_evidence::Policy,allow_bootstrap:bool,
    read:&dyn Fn(&str)->Vec<Vec<u8>>)->bool {
    let old=read(name).into_iter().find_map(|b|Envelope::parse(&b).ok());
    let Some(old)=old else{return false};
    let mut votes=BTreeMap::<(String,String,bool),BTreeSet<u64>>::new();
    for bytes in proofs {
        let Ok(proof)=serde_json::from_slice::<crate::retention_lifecycle::ExpiryProof>(&bytes)else{continue};
        if proof.predecessor!=name || proof.verify(policy).is_err(){continue;}
        for bytes in read(&proof.certificate){
            let Ok(cert)=serde_json::from_slice::<Certificate>(&bytes)else{continue};
            if cert.namespace!=old.namespace || cert.name().ok().as_deref()!=Some(proof.certificate.as_str()) || cert.verify().is_err(){continue;}
            let Some(binding)=cert.bindings.iter().find(|b|b.authority==proof.authority)else{continue};
            if !cert.receipts.iter().any(|r|r.authority==proof.authority){continue;}
            if read(&proof.successor).iter().any(|bytes|cert.verify_for_envelope(bytes).is_ok() && Envelope::parse(bytes).is_ok_and(|e|e.predecessors.iter().any(|p|p==name))){
                votes.entry((proof.successor.clone(),proof.certificate.clone(),allow_bootstrap && !old.protected && !cert.protected)).or_default().insert(binding.home);
            }
        }
    }
    votes.iter().any(|((_,_,bootstrap),homes)|homes.len()>=if *bootstrap {1}else{2})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{boxes::{MemStore,PieceStore},keys::FileDeviceKey};
    use ed25519_dalek::SigningKey;
    fn authorize(store:&MemStore,e:&Envelope,bytes:&[u8],names:&SigningKey,owner:[u8;32]) {
        let challenge=store.shared_challenge(&e.namespace).unwrap();let writer=FileDeviceKey::from_secret([44;32]);
        let parts:Vec<_>=e.namespace.split('/').collect();
        let gate=serde_json::json!({"record":parts[1],"service":parts[2],"thing":parts[3],"reader":hex::encode(e.signer),"keyset":e.keyset,
            "epoch":e.epoch,"generation":e.generation,"writers":"writers","deleted":false,"nonce":hex::encode(challenge),"at":1000});
        let ticket=serde_json::json!({"record":parts[1],"service":parts[2],"thing":parts[3],"keyset":e.keyset,"epoch":e.epoch,
            "writers":"writers","box":hex::encode(store.authority_key().unwrap()),"key":hex::encode(writer.public()),"until":1600});
        let signed=|domain:&[u8],value:&serde_json::Value|{let mut bytes=domain.to_vec();bytes.extend(owner);bytes.extend(serde_json::to_vec(value).unwrap());let sig=names.sign(&bytes).to_vec();(bytes,sig)};
        let (gate_message,gate_signature)=signed(b"commonty shared content gate v1\0",&gate);
        let (ticket_message,ticket_signature)=signed(b"commonty shared content ticket v1\0",&ticket);
        let commit=*blake3::hash(bytes).as_bytes();
        let auth=Authorization{gate_message,gate_signature,ticket_message,ticket_signature,proof:writer.sign(&Authorization::proof_message(&commit,&challenge)).to_vec()};
        store.authorize_shared(&e.namespace,commit,&serde_json::to_vec(&auth).unwrap()).unwrap();
    }
    #[test]
    fn compromised_names_service_cannot_rotate_retained_namespace_without_old_key() {
        let store=MemStore::retaining(1<<20);let names=SigningKey::from_bytes(&[33;32]);let owner=[34;32];
        store.trust_shared(owner,names.public()).unwrap();
        let old=FileDeviceKey::from_secret([35;32]);let next=FileDeviceKey::from_secret([36;32]);
        let mut e=Envelope{schema:1,namespace:"s/record/git/thing/".into(),signer:old.public(),keyset:"00".into(),epoch:1,generation:0,sequence:1,assignment_epoch:1,
            protected:false,payload:vec![1],requirements:vec![],bindings:vec![],retained_envelopes:vec![],bootstrap_anchors:vec![],protection_witnesses:vec![],predecessors:vec![],continuity:vec![],signature:vec![]};
        let bytes=e.sign(&old).unwrap();authorize(&store,&e,&bytes,&names,owner);let old_name=name(&bytes).unwrap();store.commit_recovery(&old_name,&bytes,&[]).unwrap();
        let mut forged=e.clone();forged.epoch=2;forged.sequence=2;forged.assignment_epoch=2;forged.signer=next.public();forged.predecessors=vec![old_name.clone()];
        let bytes=forged.sign(&next).unwrap();authorize(&store,&forged,&bytes,&names,owner);
        assert!(store.commit_recovery(&name(&bytes).unwrap(),&bytes,&[]).is_err(),"valid forged server authorization cannot change independently pinned reader");
        forged.sign_continuity(&old).unwrap();let bytes=forged.sign(&next).unwrap();authorize(&store,&forged,&bytes,&names,owner);
        store.commit_recovery(&name(&bytes).unwrap(),&bytes,&[]).unwrap();
        assert!(store.get(&old_name).is_ok());assert!(forged.verify_successor(&e));
    }
    fn authorization(store:&dyn PieceStore,challenge:[u8;32],e:&Envelope,bytes:&[u8],names:&SigningKey,owner:[u8;32])->Vec<u8> {
        let writer=FileDeviceKey::from_secret([44;32]);let parts:Vec<_>=e.namespace.split('/').collect();
        let gate=serde_json::json!({"record":parts[1],"service":parts[2],"thing":parts[3],"reader":hex::encode(e.signer),"keyset":e.keyset,
            "epoch":e.epoch,"generation":e.generation,"writers":"writers","deleted":false,"nonce":hex::encode(challenge),"at":1000});
        let ticket=serde_json::json!({"record":parts[1],"service":parts[2],"thing":parts[3],"keyset":e.keyset,"epoch":e.epoch,
            "writers":"writers","box":hex::encode(store.authority_key().unwrap()),"key":hex::encode(writer.public()),"until":1600});
        let signed=|domain:&[u8],value:&serde_json::Value|{let mut b=domain.to_vec();b.extend(owner);b.extend(serde_json::to_vec(value).unwrap());let sig=names.sign(&b).to_vec();(b,sig)};
        let (gate_message,gate_signature)=signed(b"commonty shared content gate v1\0",&gate);
        let (ticket_message,ticket_signature)=signed(b"commonty shared content ticket v1\0",&ticket);
        let proof=writer.sign(&Authorization::proof_message(blake3::hash(bytes).as_bytes(),&challenge)).to_vec();
        serde_json::to_vec(&Authorization{gate_message,gate_signature,ticket_message,ticket_signature,proof}).unwrap()
    }
    // One caller's challenge request must not knock out another's admission.
    fn concurrent_challenges_stay_independent(store:&dyn PieceStore,names:&SigningKey,owner:[u8;32]) {
        let key=FileDeviceKey::from_secret([35;32]);
        let make=|sequence|{let mut e=Envelope{schema:1,namespace:"s/record/git/thing/".into(),signer:key.public(),keyset:"00".into(),epoch:1,generation:0,sequence,assignment_epoch:1,
            protected:false,payload:vec![sequence as u8],requirements:vec![],bindings:vec![],retained_envelopes:vec![],bootstrap_anchors:vec![],protection_witnesses:vec![],predecessors:vec![],continuity:vec![],signature:vec![]};
            let bytes=e.sign(&key).unwrap();(e,bytes)};
        let (a,a_bytes)=make(1);let (b,b_bytes)=make(2);
        let first=store.shared_challenge(&a.namespace).unwrap();
        let second=store.shared_challenge(&b.namespace).unwrap();
        assert_ne!(first,second);
        let forged=authorization(store,[9;32],&a,&a_bytes,names,owner);
        assert!(store.authorize_shared(&a.namespace,*blake3::hash(&a_bytes).as_bytes(),&forged).is_err(),"a challenge nobody received is refused");
        let late=authorization(store,second,&b,&b_bytes,names,owner);
        store.authorize_shared(&b.namespace,*blake3::hash(&b_bytes).as_bytes(),&late).unwrap();
        assert!(store.authorize_shared(&b.namespace,*blake3::hash(&b_bytes).as_bytes(),&late).is_err(),"a challenge is single-use");
        let early=authorization(store,first,&a,&a_bytes,names,owner);
        store.authorize_shared(&a.namespace,*blake3::hash(&a_bytes).as_bytes(),&early).unwrap();
        store.commit_recovery(&name(&a_bytes).unwrap(),&a_bytes,&[]).unwrap();
    }
    #[test]
    fn shared_challenges_are_per_caller_in_memory(){
        let store=MemStore::retaining(1<<20);let names=SigningKey::from_bytes(&[33;32]);let owner=[34;32];
        store.trust_shared(owner,names.public()).unwrap();
        concurrent_challenges_stay_independent(&store,&names,owner);
    }
    #[test]
    fn shared_challenges_are_per_caller_on_disk(){
        let dir=tempfile::tempdir().unwrap();let names=SigningKey::from_bytes(&[33;32]);let owner=[34;32];
        let plain=crate::boxes::DirStore::create(dir.path()).unwrap();let box_key=plain.authority_key().unwrap();
        let store=crate::boxes::DirStore::create(dir.path()).unwrap().with_shared_trust(SharedTrust{owner,names_key:names.public(),box_key});
        concurrent_challenges_stay_independent(&store,&names,owner);
        for _ in 0..crate::shared_authority::MOST_CHALLENGES+8 {store.shared_challenge("s/record/git/thing/").unwrap();}
        let base=dir.path().join(".retained-v1/shared-admissions").join(blake3::hash(b"s/record/git/thing").to_hex().as_str()).join("challenges");
        assert_eq!(std::fs::read_dir(base).unwrap().count(),crate::shared_authority::MOST_CHALLENGES);
    }
    #[test]
    fn shared_encoding_refuses_oversized_frame_before_unbounded_serialization(){
        // JSON's byte-array expansion counts against the limit too.
        assert!(encoded(&vec![0u8;MAX_ENVELOPE/2]).is_err());
        assert!(Envelope::parse(&vec![b' ';MAX_ENVELOPE+1]).is_err());
    }

}
