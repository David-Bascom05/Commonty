//! Physical one-time enrollment consent. The secret is an Ed25519 seed shown
//! only on the box console; its public half is all the box persists. Requests
//! reveal the encrypted membership proof, never a named account session.
use crate::{authority::key, wire::digest};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use commonty_accounts_worker::{admission::{self, Operation, Submission}, ownership};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};

// Deliberately no Debug: logging a PairCode would disclose the physical secret.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairCode {
    pub version:u32, pub endpoint:String, pub fleet:String, pub box_key:String,
    pub box_epoch:u64, pub expires:u64, pub secret:String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairRequest { pub submission:Submission, pub response:String }
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairResponse { pub signature:String }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Consumed { pub request:String, pub signature:String }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairState {
    pub endpoint:String, pub fleet:String, pub box_key:String, pub box_epoch:u64,
    pub expires:u64, pub one_time_public:String, pub used:Option<Consumed>,
}
impl PairCode {
    pub fn validate(&self)->Result<(),String>{
        if self.version!=1||self.box_epoch!=1||!self.endpoint.starts_with("https://")||!self.endpoint.ends_with("/v1/enroll")
            ||self.endpoint.len()>512||self.endpoint.contains(['@','?','#','\\','\r','\n']) {return Err("invalid physical pairing code".into())}
        key(&self.fleet)?;key(&self.box_key)?;key(&self.secret)?;Ok(())
    }
    pub fn request(&self,submission:Submission)->Result<PairRequest,String>{
        self.validate()?;
        let bytes=response_bytes(self,&submission)?;
        let response=hex::encode(SigningKey::from_bytes(&key(&self.secret)?).sign(&bytes).to_bytes());
        Ok(PairRequest{submission,response})
    }
    pub fn state(&self)->Result<PairState,String>{
        self.validate()?;
        Ok(PairState{endpoint:self.endpoint.clone(),fleet:self.fleet.clone(),box_key:self.box_key.clone(),box_epoch:self.box_epoch,
            expires:self.expires,one_time_public:hex::encode(SigningKey::from_bytes(&key(&self.secret)?).verifying_key().to_bytes()),used:None})
    }
}
pub fn response_bytes(code:&PairCode,submission:&Submission)->Result<Vec<u8>,String>{
    response_for(&code.endpoint,&code.fleet,&code.box_key,code.box_epoch,code.expires,submission)
}
fn response_for(endpoint:&str,fleet:&str,box_key:&str,epoch:u64,expires:u64,submission:&Submission)->Result<Vec<u8>,String>{
    let proof=decode_proof(&submission.proof)?;
    let mut bytes=b"commonty physical enrollment consent v1\0".to_vec();
    for value in [endpoint,fleet,box_key] {bytes.extend_from_slice(&(value.len()as u64).to_be_bytes());bytes.extend_from_slice(value.as_bytes());}
    bytes.extend_from_slice(&epoch.to_be_bytes());bytes.extend_from_slice(&expires.to_be_bytes());
    bytes.extend_from_slice(&admission::participation_bytes(&submission.challenge.context,&proof));
    Ok(bytes)
}
fn decode_proof(encoded:&str)->Result<Vec<u8>,String>{
    if encoded.len()>admission::REQUEST_MAX{return Err("ownership proof bounds".into())}
    let bytes=B64.decode(encoded).map_err(|_|"ownership proof encoding")?;
    if bytes.len()<160||(bytes.len()-64)%96!=0{return Err("ownership proof shape".into())}
    let count=(bytes.len()-64)/96;
    if count>ownership::MAX_ROSTER{return Err("ownership roster bounds".into())}
    ownership::Proof::from_bytes(&bytes,count).map_err(|_|"noncanonical ownership proof")?;
    if B64.encode(&bytes)!=encoded{return Err("noncanonical ownership encoding".into())}Ok(bytes)
}
fn verify(public:&str,bytes:&[u8],signature:&str)->Result<(),String>{
    let sig=Signature::from_slice(&hex::decode(signature).map_err(|_|"signature encoding")?).map_err(|_|"signature size")?;
    VerifyingKey::from_bytes(&key(public)?).map_err(|_|"invalid public key")?.verify_strict(bytes,&sig).map_err(|_|"signature invalid".into())
}
impl PairState {
    /// The caller MUST durably persist the returned state before sending its
    /// signature. Exact retries return the same signature, never new consent.
    pub fn cosign(&mut self,request:&PairRequest,authority:&str,box_signer:&SigningKey,now:u64)->Result<PairResponse,String>{
        let submission=&request.submission;let context=&submission.challenge.context;
        let proof=decode_proof(&submission.proof)?;
        let own=hex::encode(box_signer.verifying_key().to_bytes());
        let same_box=self.box_key==own&&context.box_key==box_signer.verifying_key().to_bytes()&&submission.action.subject==context.box_key;
        let same_epoch=context.box_revision.checked_add(1)==Some(self.box_epoch)&&self.box_epoch==1;
        let purpose=matches!(submission.action.operation,Operation::EnrollBox)&&context.fleet==key(&self.fleet)?
            &&context.purpose==admission::action_digest(&context.fleet,&submission.action);
        let fresh=now<self.expires&&now<context.expires_at&&context.expires_at.saturating_sub(now)<=admission::CHALLENGE_SECONDS;
        let challenge=verify(authority,&admission::context_bytes(context),&submission.challenge.signature).is_ok();
        let bytes=response_for(&self.endpoint,&self.fleet,&self.box_key,self.box_epoch,self.expires,submission)?;
        let response=verify(&self.one_time_public,&bytes,&request.response).is_ok();
        let fingerprint=digest(&bytes);let reusable=self.used.as_ref().is_none_or(|old|old.request==fingerprint);
        if !commonty_control_core::pairing_allowed(response,challenge,same_box,same_epoch,purpose,fresh,reusable){return Err("physical pairing proof refused".into())}
        if let Some(old)=&self.used{return Ok(PairResponse{signature:old.signature.clone()})}
        let signature=hex::encode(box_signer.sign(&admission::participation_bytes(context,&proof)).to_bytes());
        self.used=Some(Consumed{request:fingerprint,signature:signature.clone()});Ok(PairResponse{signature})
    }
}
