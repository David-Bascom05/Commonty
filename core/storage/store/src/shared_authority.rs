//! Authority-owned admission challenges for anonymous shared recovery.
//! A network service may carry these messages but cannot select trust pins.
use crate::{boxes::{DirStore, atomic_write}, retention, shared_recovery::{Authorization, Envelope}};
use serde::{Deserialize, Serialize};
use std::{fs, io};
fn bad(e: impl ToString) -> io::Error { io::Error::new(io::ErrorKind::PermissionDenied,e.to_string()) }
fn scope(namespace:&str)->io::Result<String> {
    let p:Vec<_>=namespace.trim_end_matches('/').split('/').collect();
    if p.len()!=4 || p[0]!="s" || p.iter().any(|p|p.is_empty() || *p=="." || *p==".." || p.contains(['\\','\0'])) {return Err(bad("invalid shared namespace"));}
    Ok(format!(".retained-v1/shared-admissions/{}",blake3::hash(namespace.trim_end_matches('/').as_bytes()).to_hex()))
}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Pending { namespace:String, commit:[u8;32], challenge:[u8;32], authorization:Vec<u8> }
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Admitted { namespace:String, commit:[u8;32], epoch:u64, generation:u64, sequence:u64, signer:[u8;32], keyset:String, anchors:Vec<crate::recovery_certificate::Binding> }
fn write(store:&DirStore,name:&str,bytes:&[u8])->io::Result<()> {
    atomic_write(store.root(),name,bytes,store.faults.as_deref())?;
    retention::sync_parents(store.root(),store.root().join(name).parent().unwrap())
}
pub(crate) fn challenge(store:&DirStore,namespace:&str)->io::Result<[u8;32]> {
    if store.shared_trust.is_none() {return Err(bad("shared retention trust is not configured"));}
    let base=scope(namespace)?;
    write(store,&format!("{base}/namespace"),namespace.trim_end_matches('/').as_bytes())?;
    let path=format!("{base}/challenge");
    let nonce=crate::crypto::random_bytes::<32>().map_err(|_|bad("secure randomness unavailable"))?;
    write(store,&path,&nonce)?; Ok(nonce)
}
pub(crate) fn authorize(store:&DirStore,namespace:&str,commit:[u8;32],authorization:&[u8])->io::Result<()> {
    if store.shared_trust.is_none() {return Err(bad("shared retention trust is not configured"));}
    if authorization.len()>1024*1024 {return Err(bad("shared authorization too large"));}
    // Parse now to reject malformed requests before reserving durable state.
    let _:Authorization=serde_json::from_slice(authorization).map_err(bad)?;
    let base=scope(namespace)?;
    let challenge=fs::read(retention::checked(store.root(),&format!("{base}/challenge"))?)?.try_into().map_err(|_|bad("invalid authority challenge"))?;
    let pending=Pending{namespace:namespace.trim_end_matches('/').into(),commit,challenge,authorization:authorization.to_vec()};
    write(store,&format!("{base}/pending/{}",hex::encode(commit)),&serde_json::to_vec(&pending).map_err(bad)?)?;
    fs::remove_file(retention::checked(store.root(),&format!("{base}/challenge"))?)?;
    retention::sync_parents(store.root(),&store.root().join(base))
}
pub(crate) fn admit(store:&DirStore,bytes:&[u8],envelope:&Envelope)->io::Result<()> {
    let commit=*blake3::hash(bytes).as_bytes();
    let namespace=envelope.namespace.trim_end_matches('/');
    let base=scope(namespace)?;
    let path=format!("{base}/admitted/{}",hex::encode(commit));
    match fs::read(retention::checked(store.root(),&path)?) {
        Ok(bytes)=>{
            let admitted:Admitted=serde_json::from_slice(&bytes).map_err(bad)?;
            if admitted.namespace!=namespace || admitted.commit!=commit || admitted.epoch!=envelope.epoch || admitted.generation!=envelope.generation || admitted.signer!=envelope.signer || admitted.sequence!=envelope.sequence || admitted.keyset!=envelope.keyset {return Err(bad("shared admission identity mismatch"));}
            return Ok(());
        },
        Err(e) if e.kind()==io::ErrorKind::NotFound=>{},
        Err(e)=>return Err(e),
    }
    let trust=store.shared_trust.as_ref().ok_or_else(||bad("shared retention trust is not configured"))?;
    let pending_path=format!("{base}/pending/{}",hex::encode(commit));
    let pending:Pending=serde_json::from_slice(&fs::read(retention::checked(store.root(),&pending_path)?)?).map_err(bad)?;
    if pending.namespace!=namespace || pending.commit!=commit {return Err(bad("shared authorization belongs to another commitment"));}
    let authorization:Authorization=serde_json::from_slice(&pending.authorization).map_err(bad)?;
    authorization.verify(trust,&pending.challenge,envelope).map_err(bad)?;
    let head_path=format!("{base}/current");
    match fs::read(retention::checked(store.root(),&head_path)?) {
        Ok(bytes)=>{
            let previous:Admitted=serde_json::from_slice(&bytes).map_err(bad)?;
            if previous.namespace!=namespace || (envelope.keyset==previous.keyset && (envelope.epoch,envelope.generation)<(previous.epoch,previous.generation)) || envelope.sequence<=previous.sequence || !envelope.verify_continuity(previous.signer) || previous.anchors.iter().any(|a|!envelope.bootstrap_anchors.contains(a)) {return Err(bad("shared authorization epoch or generation cannot roll back"));}
        },
        Err(e) if e.kind()==io::ErrorKind::NotFound=>{},
        Err(e)=>return Err(e),
    }
    let admitted=Admitted{namespace:namespace.into(),commit,epoch:envelope.epoch,generation:envelope.generation,sequence:envelope.sequence,signer:envelope.signer,keyset:envelope.keyset.clone(),anchors:envelope.bootstrap_anchors.clone()};
    let admitted=serde_json::to_vec(&admitted).map_err(bad)?;
    write(store,&head_path,&admitted)?;
    write(store,&path,&admitted)?;
    fs::remove_file(retention::checked(store.root(),&pending_path)?)?;
    retention::sync_parents(store.root(),&store.root().join(base))
}
