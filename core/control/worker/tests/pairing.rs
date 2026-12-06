use commonty_control_worker::pairing::*;
use commonty_accounts_worker::{admission::{self,Action,Challenge,Operation,Submission},ownership::Context};
use base64::{Engine,engine::general_purpose::STANDARD};
use ed25519_dalek::{Signer,SigningKey};
fn key(n:u8)->SigningKey{SigningKey::from_bytes(&[n;32])}
fn code()->PairCode{PairCode{version:1,endpoint:"https://box.example/v1/enroll".into(),fleet:hex::encode([9;32]),box_key:hex::encode(key(2).verifying_key().to_bytes()),box_epoch:1,expires:400,secret:hex::encode([3;32])}}
fn submission(scope:u8)->Submission{
    let action=Action{operation:Operation::EnrollBox,subject:key(2).verifying_key().to_bytes(),scope:[scope;32]};
    let context=Context{fleet:[9;32],roster_revision:3,admin_epoch:1,box_key:action.subject,box_revision:0,purpose:admission::action_digest(&[9;32],&action),nonce:[4;32],expires_at:400};
    let signature=hex::encode(key(1).sign(&admission::context_bytes(&context)).to_bytes());
    // Opaque fixed-length proof syntax. Its membership proof is independently
    // checked by the users authority; this test exercises physical co-consent.
    Submission{action,challenge:Challenge{context,signature},proof:STANDARD.encode([0;160]),signature:String::new()}
}
#[test]
fn physical_consent_is_one_use_and_exact_retry_survives_restart(){
    let code=code();let request=code.request(submission(8)).unwrap();let mut state=code.state().unwrap();
    let reply=state.cosign(&request,&hex::encode(key(1).verifying_key().to_bytes()),&key(2),100).unwrap();
    let disk=serde_json::to_vec(&state).unwrap();assert!(serde_json::from_slice::<serde_json::Value>(&disk).unwrap().get("secret").is_none());
    let mut restored:PairState=serde_json::from_slice(&disk).unwrap();assert_eq!(reply.signature,restored.cosign(&request,&hex::encode(key(1).verifying_key().to_bytes()),&key(2),101).unwrap().signature);
    let different=code.request(submission(7)).unwrap();assert!(restored.cosign(&different,&hex::encode(key(1).verifying_key().to_bytes()),&key(2),101).is_err());
    let sig=ed25519_dalek::Signature::from_slice(&hex::decode(reply.signature).unwrap()).unwrap();key(2).verifying_key().verify_strict(&admission::participation_bytes(&request.submission.challenge.context,&[0;160]),&sig).unwrap();
}
#[test]
fn wrong_secret_authority_box_or_expiry_cannot_consume(){
    let code=code();let authority=hex::encode(key(1).verifying_key().to_bytes());
    let mut wrong=code.clone();wrong.secret=hex::encode([5;32]);let request=wrong.request(submission(8)).unwrap();let mut state=code.state().unwrap();
    assert!(state.cosign(&request,&authority,&key(2),100).is_err());assert!(state.used.is_none());
    let request=code.request(submission(8)).unwrap();assert!(state.cosign(&request,&hex::encode(key(6).verifying_key().to_bytes()),&key(2),100).is_err());
    assert!(state.cosign(&request,&authority,&key(7),100).is_err());assert!(state.cosign(&request,&authority,&key(2),400).is_err());assert!(state.used.is_none());
}
#[test]
fn pairing_response_binds_the_scanned_endpoint_and_enrollment_purpose(){
    let code=code();let mut other=code.clone();other.endpoint="https://other.example/v1/enroll".into();let request=other.request(submission(8)).unwrap();
    let mut state=code.state().unwrap();assert!(state.cosign(&request,&hex::encode(key(1).verifying_key().to_bytes()),&key(2),100).is_err());
    let mut different=submission(8);different.action.operation=Operation::EnrollJob;let context=&mut different.challenge.context;context.purpose=admission::action_digest(&[9;32],&different.action);different.challenge.signature=hex::encode(key(1).sign(&admission::context_bytes(context)).to_bytes());
    assert!(state.cosign(&code.request(different).unwrap(),&hex::encode(key(1).verifying_key().to_bytes()),&key(2),100).is_err());
}
