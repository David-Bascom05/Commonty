//! Offline verification of durable admission receipts and home-loss placement.
//! Physical home truth is the owner's pinned assignment, never a Worker claim.
use crate::{account::Account, keys::{self, KeySigner}, stripe::piece_name, Error};
use commonty_storage_core::{durable::{Holder, survives_home_loss}, place::Place};
use ed25519_dalek::SigningKey;
use serde::{Serialize, Deserialize};
use std::collections::{BTreeMap, BTreeSet};

const RECEIPT: &[u8] = b"commonty durable recovery receipt v1\0";
const ASSIGNMENT: &[u8] = b"commonty pinned recovery homes v1\0";
const CERTIFICATE: &[u8] = b"commonty recovery admission certificate v1\0";

fn message<T: Serialize>(domain: &[u8], value: &T) -> Result<Vec<u8>, Error> {
    let mut out=domain.to_vec();
    out.extend(serde_json::to_vec(value).map_err(|_|Error::Corrupt("recovery certificate encoding"))?);
    Ok(out)
}
fn signature(key:&[u8;32], message:&[u8], sig:&[u8])->bool {
    let Ok(sig)=<[u8;64]>::try_from(sig) else{return false};
    keys::verify(key,message,&sig)
}

pub fn manifest(dependencies:&[(String,[u8;32])])->[u8;32] {
    *blake3::hash(&serde_json::to_vec(dependencies).expect("strings and fixed byte arrays serialize")).as_bytes()
}

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub schema:u32,
    pub owner:[u8;32],
    pub commit:[u8;32],
    pub authority:[u8;32],
    pub assignment_epoch:u64,
    pub dependencies:Vec<(String,[u8;32])>,
    pub manifest:[u8;32],
    pub signature:Vec<u8>,
}

impl Receipt {
    pub fn issue(owner:[u8;32],commit:[u8;32],assignment_epoch:u64,mut dependencies:Vec<(String,[u8;32])>,key:&SigningKey)->Result<Self,Error> {
        dependencies.sort(); dependencies.dedup();
        let mut receipt=Self{schema:1,owner,commit,authority:key.public(),assignment_epoch,
            manifest:manifest(&dependencies),dependencies,signature:Vec::new()};
        receipt.signature=key.sign(&message(RECEIPT,&receipt)?).to_vec();
        Ok(receipt)
    }
    pub fn verify(&self)->bool {
        let mut unsigned=self.clone();unsigned.signature.clear();
        self.schema==1 && self.dependencies.windows(2).all(|p|p[0]<p[1])
            && self.dependencies.iter().map(|d|&d.0).collect::<BTreeSet<_>>().len()==self.dependencies.len()
            && self.manifest==manifest(&self.dependencies)
            && message(RECEIPT,&unsigned).is_ok_and(|m|signature(&self.authority,&m,&self.signature))
    }
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub authority:[u8;32],
    pub place:u64,
    pub home:u64,
    pub region:u64,
}

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub epoch:u64,
    pub account:Vec<u8>,
    pub bindings:Vec<Binding>,
    pub signer:[u8;32],
    pub signature:Vec<u8>,
}

impl Assignment {
    pub fn issue(epoch:u64,account:&Account,mut bindings:Vec<Binding>,key:&dyn KeySigner)->Result<Self,Error> {
        bindings.sort_by_key(|b|b.authority);
        let mut value=Self{epoch,account:account.encode(),bindings,signer:key.public(),signature:Vec::new()};
        value.signature=key.sign(&message(ASSIGNMENT,&value)?).to_vec();
        value.verify(account.owner)?;
        Ok(value)
    }
    pub fn verify(&self,owner:[u8;32])->Result<(),Error> {
        let account=Account::decode(&self.account)?;
        let mut unsigned=self.clone();unsigned.signature.clear();
        if self.epoch==0 || account.owner!=owner || !account.valid() || !account.signers().accepts(&self.signer)
            || !signature(&self.signer,&message(ASSIGNMENT,&unsigned)?,&self.signature)
            || self.bindings.iter().any(|b|b.home==0)
            || self.bindings.iter().map(|b|b.authority).collect::<BTreeSet<_>>().len()!=self.bindings.len()
            || self.bindings.iter().map(|b|b.place).collect::<BTreeSet<_>>().len()!=self.bindings.len() {
            return Err(Error::Tampered("pinned recovery home assignment"));
        }
        Ok(())
    }
}

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Piece {
    pub index:u64,
    pub authority:[u8;32],
    pub digest:[u8;32],
}

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub bundle:[u8;32],
    pub k:u32,
    pub m:u32,
    pub pieces:Vec<Piece>,
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct RequiredGroup {
    pub bundle:[u8;32],
    pub k:u32,
    pub m:u32,
    pub digests:Vec<[u8;32]>,
}

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Certificate {
    pub schema:u32,
    #[serde(default="protected_default")]
    pub protected:bool,
    #[serde(default,skip_serializing_if="is_false")]
    pub upgrade:bool,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub protection_witnesses:Vec<ProtectionLatchReceipt>,
    pub owner:[u8;32],
    pub commit:[u8;32],
    pub assignment:Assignment,
    pub requirements:Vec<RequiredGroup>,
    pub groups:Vec<Group>,
    pub receipts:Vec<Receipt>,
    pub signer:[u8;32],
    pub signature:Vec<u8>,
}

fn protected_default()->bool {true}
fn is_false(value:&bool)->bool{!*value}

impl Certificate {
    pub fn issue(owner:[u8;32],commit:[u8;32],assignment:Assignment,requirements:Vec<RequiredGroup>,groups:Vec<Group>,receipts:Vec<Receipt>,key:&dyn KeySigner)->Result<Self,Error> {
        Self::issue_mode(true,owner,commit,assignment,requirements,groups,receipts,key)
    }
    pub fn issue_mode(protected:bool,owner:[u8;32],commit:[u8;32],assignment:Assignment,requirements:Vec<RequiredGroup>,groups:Vec<Group>,receipts:Vec<Receipt>,key:&dyn KeySigner)->Result<Self,Error> {
        let mut value=Self{schema:1,protected,upgrade:false,protection_witnesses:vec![],owner,commit,assignment,requirements,groups,receipts,signer:key.public(),signature:Vec::new()};
        value.signature=key.sign(&message(CERTIFICATE,&value)?).to_vec();
        value.verify()?;
        Ok(value)
    }

    pub fn verify(&self)->Result<(),Error> {
        self.assignment.verify(self.owner)?;
        let account=Account::decode(&self.assignment.account)?;
        let mut unsigned=self.clone();unsigned.signature.clear();
        if self.schema!=1 || !account.signers().accepts(&self.signer)
            || !signature(&self.signer,&message(CERTIFICATE,&unsigned)?,&self.signature) {
            return Err(Error::Tampered("recovery admission certificate signature"));
        }
        let bindings:BTreeMap<_,_>=self.assignment.bindings.iter().map(|b|(b.authority,b)).collect();
        let receipts:BTreeMap<_,_>=self.receipts.iter().map(|r|(r.authority,r)).collect();
        if receipts.len()!=self.receipts.len() {return Err(Error::Tampered("duplicate recovery authority receipt"));}
        let mut homes=BTreeSet::new();
        for receipt in &self.receipts {
            let binding=bindings.get(&receipt.authority).ok_or(Error::Tampered("unassigned retention authority"))?;
            if !receipt.verify() || receipt.owner!=self.owner || receipt.commit!=self.commit
                || receipt.assignment_epoch!=self.assignment.epoch {return Err(Error::Tampered("replayed or invalid recovery receipt"));}
            homes.insert(binding.home);
        }
        if homes.len()<if self.protected {2}else{1} {return Err(Error::Refused("recovery metadata cannot survive a home loss".into()));}
        let places:Vec<_>=self.assignment.bindings.iter().map(|b|Place{id:b.place,home:b.home,region:b.region,box_id:b.place,free:0,up:true}).collect();
        let mut bundles=BTreeSet::new();
        let required:BTreeMap<_,_>=self.requirements.iter().map(|r|(r.bundle,r)).collect();
        if required.len()!=self.requirements.len() || self.groups.len()!=required.len() {
            return Err(Error::Tampered("missing or duplicate required recovery group"));
        }
        for group in &self.groups {
            if !bundles.insert(group.bundle) {return Err(Error::Tampered("duplicate dependency group"));}
            let requirement=required.get(&group.bundle).ok_or(Error::Tampered("unexpected recovery group"))?;
            if requirement.k!=group.k || requirement.m!=group.m
                || requirement.digests.len()!=group.k as usize+group.m as usize {
                return Err(Error::Tampered("recovery group changed encoding"));
            }
            let mut holders=Vec::new();
            for piece in &group.pieces {
                if piece.index>=group.k as u64+group.m as u64 {return Err(Error::Tampered("recovery piece index"));}
                if requirement.digests[piece.index as usize]!=piece.digest {return Err(Error::Tampered("recovery piece differs from immutable dependency manifest"));}
                let receipt=receipts.get(&piece.authority).ok_or(Error::Tampered("piece has no durable admission receipt"))?;
                let name=piece_name(&group.bundle,group.k,group.m,piece.index as u32);
                if !receipt.dependencies.contains(&(name,piece.digest)) {return Err(Error::Tampered("piece not pinned by receipt"));}
                holders.push(Holder{piece:piece.index,place:bindings[&piece.authority].place,gen:0});
            }
            if !(if self.protected {survives_home_loss(&holders,&places,group.k as u64,group.m as u64)}else{commonty_storage_core::durable::rebuildable(&holders,group.k as u64,group.m as u64,&[])}) {
                return Err(Error::Refused("recovery dependency group cannot survive a home loss".into()));
            }
        }
        Ok(())
    }

    pub fn sign(&mut self,key:&dyn KeySigner)->Result<(),Error>{
        self.signer=key.public();self.signature.clear();
        self.signature=key.sign(&message(CERTIFICATE,self)?).to_vec();self.verify()
    }

    pub fn verify_placement_for_envelope(&self,bytes:&[u8])->Result<(),Error> {
        if self.upgrade && !self.protected{return Err(Error::Tampered("unprotected upgrade certificate"));}
        self.verify()?;
        let (envelope,account)=crate::recovery::Envelope::parse(bytes)?;
        if self.commit!=*blake3::hash(bytes).as_bytes() || self.owner!=account.owner
            || self.requirements!=envelope.requirements || self.protected!=envelope.protected {
            return Err(Error::Tampered("certificate not bound to complete immutable recovery envelope"));
        }
        let metadata=envelope.metadata_dependencies();
        if self.receipts.iter().any(|receipt|metadata.iter().any(|part|!receipt.dependencies.contains(part))) {
            return Err(Error::Tampered("recovery metadata chunks not pinned by every metadata holder"));
        }
        if !envelope.protected && (envelope.bootstrap_anchors.is_empty() || envelope.bootstrap_anchors.iter().any(|anchor|
            !self.assignment.bindings.contains(anchor) || !self.receipts.iter().any(|r|r.authority==anchor.authority))) {
            return Err(Error::Refused("best-effort admission requires every pinned bootstrap authority".into()));
        }
        Ok(())
    }

    pub fn verify_for_envelope(&self,bytes:&[u8])->Result<(),Error>{
        if self.upgrade{return Err(Error::Refused("prepared recovery is not final admission".into()));}
        self.verify_placement_for_envelope(bytes)?;
        let (e,account)=crate::recovery::Envelope::parse(bytes)?;
        let namespace=format!("o/{}",hex::encode(account.owner));
        if e.protected && e.bootstrap_anchors.iter().any(|anchor|!e.protection_witnesses.iter().chain(&self.protection_witnesses).any(|proof|
            proof.authority==anchor.authority && proof.verify(&namespace).is_ok())) {
            return Err(Error::Refused("protection transition lacks a bootstrap authority latch witness".into()));
        }
        Ok(())
    }

    /// Verify one candidate once; upgrade inventory retains only exact ciphertext identities.
    pub fn placement_covered_digests(&self,bytes:&[u8])->Result<Vec<[u8;32]>,Error>{
        if !self.protected{return Ok(vec![]);}self.verify_placement_for_envelope(bytes)?;
        let(candidate,account)=crate::recovery::Envelope::parse(bytes)?;let mut out=vec![*blake3::hash(bytes).as_bytes()];
        for old in &candidate.retained_envelopes{if self.placement_covers_parsed(&candidate,&account.owner,old){out.push(*blake3::hash(old).as_bytes());}}Ok(out)
    }
    fn placement_covers_parsed(&self,candidate:&crate::recovery::Envelope,owner:&[u8;32],old:&[u8])->bool{
        let Ok((prior,old_account))=crate::recovery::Envelope::parse(old)else{return false};
        *owner==old_account.owner && candidate.sequence>prior.sequence
            && candidate.covers.contains(&crate::recovery::name(old))
            && prior.bootstrap_anchors.iter().all(|anchor|candidate.bootstrap_anchors.contains(anchor))
            && prior.requirements.iter().all(|group|self.requirements.contains(group))
    }
    pub fn placement_covers(&self,candidate:&[u8],old:&[u8])->bool{
        if !self.protected || self.verify_placement_for_envelope(candidate).is_err(){return false;}
        let Ok((candidate,account))=crate::recovery::Envelope::parse(candidate)else{return false};
        candidate.retained_envelopes.iter().any(|bytes|bytes==old) && self.placement_covers_parsed(&candidate,&account.owner,old)
    }

    pub fn name(&self)->Result<String,Error> {
        let bytes=serde_json::to_vec(self).map_err(|_|Error::Corrupt("recovery certificate encoding"))?;
        Ok(format!("recovery/certificates/{}",blake3::hash(&bytes).to_hex()))
    }
}

/// A permanent authority-owned latch, reusable after that home disappears.
/// This never certifies current bytes: each new commit still needs its own
/// independently verified placement certificate.
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct ProtectionLatchReceipt {
    pub schema:u32,pub namespace:String,pub authority:[u8;32],pub signature:Vec<u8>,
}
impl ProtectionLatchReceipt {
    const DOMAIN:&'static [u8]=b"commonty permanent protection latch v1\0";
    pub fn issue(namespace:&str,key:&SigningKey)->Result<Self,Error>{
        let mut value=Self{schema:1,namespace:namespace.trim_end_matches('/').into(),authority:key.public(),signature:vec![]};
        value.signature=key.sign(&message(Self::DOMAIN,&value)?).to_vec();Ok(value)
    }
    pub fn verify(&self,namespace:&str)->Result<(),Error>{
        let mut unsigned=self.clone();unsigned.signature.clear();
        if self.schema!=1 || self.namespace!=namespace.trim_end_matches('/')
            || !signature(&self.authority,&message(Self::DOMAIN,&unsigned)?,&self.signature){return Err(Error::Tampered("permanent protection latch receipt"));}
        Ok(())
    }
}
