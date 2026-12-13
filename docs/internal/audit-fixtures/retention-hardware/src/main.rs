use commonty_storage::{boxes::{DirStore,PieceStore},time_evidence as time};
use ed25519_dalek::{SigningKey,Signer};
use sha2::{Digest,Sha512};
use std::{fs,os::unix::fs::MetadataExt};
    fn encode(fields:Vec<([u8;4],Vec<u8>)>)->Vec<u8> {
        let fields:std::collections::BTreeMap<_,_>=fields.into_iter().map(|(k,v)|(u32::from_le_bytes(k),v)).collect();
        let mut out=(fields.len() as u32).to_le_bytes().to_vec();let mut offset=0u32;
        for (i,v) in fields.values().enumerate(){if i>0{out.extend(offset.to_le_bytes());}offset+=v.len() as u32;}
        for key in fields.keys(){out.extend(key.to_le_bytes());}for v in fields.values(){out.extend(v);}out
    }
    fn signed(key:&SigningKey,domain:&[u8],bytes:&[u8])->Vec<u8>{let mut message=domain.to_vec();message.extend(bytes);key.sign(&message).to_bytes().to_vec()}
    fn evidence(policy:&time::Policy,nonce:&[u8;32],mid:u64)->time::Evidence {
        let replies=policy.authorities.iter().enumerate().map(|(i,a)|{
            let root=SigningKey::from_bytes(&[i as u8+1;32]);let online=SigningKey::from_bytes(&[i as u8+21;32]);
            let delegation=encode(vec![(*b"PUBK",online.verifying_key().to_bytes().to_vec()),(*b"MINT",0u64.to_le_bytes().to_vec()),(*b"MAXT",u64::MAX.to_le_bytes().to_vec())]);
            let cert=encode(vec![(*b"SIG\0",signed(&root,b"Roughtime v1 delegation signature\0",&delegation)),(*b"DELE",delegation)]);
            let mut leaf=vec![0];leaf.extend(time::request(a,nonce));
            let response=encode(vec![(*b"VER\0",1u32.to_le_bytes().to_vec()),(*b"VERS",1u32.to_le_bytes().to_vec()),(*b"MIDP",mid.to_le_bytes().to_vec()),(*b"RADI",1u32.to_le_bytes().to_vec()),(*b"ROOT",Sha512::digest(&leaf)[..32].to_vec())]);
            let body=encode(vec![(*b"TYPE",1u32.to_le_bytes().to_vec()),(*b"NONC",nonce.to_vec()),(*b"CERT",cert),(*b"SIG\0",signed(&online,b"Roughtime v1 response signature\0",&response)),(*b"SREP",response),(*b"PATH",vec![]),(*b"INDX",0u32.to_le_bytes().to_vec())]);
            let mut packet=b"ROUGHTIM".to_vec();packet.extend((body.len() as u32).to_le_bytes());packet.extend(body);time::Reply{operator:a.operator.clone(),packet}
        }).collect();time::Evidence{replies}
    }

fn rchar()->u64 { fs::read_to_string("/proc/self/io").unwrap().lines().find_map(|l|l.strip_prefix("rchar: ").map(|s|s.parse().unwrap())).unwrap() }
fn main(){
let dir=tempfile::tempdir().unwrap();
let policy=time::Policy{authorities:(1u8..=3).map(|i|time::Authority{protocol:time::Protocol::Rfc10049,operator:format!("test-{i}"),public_key:SigningKey::from_bytes(&[i;32]).verifying_key().to_bytes(),address:"unused".into()}).collect(),quorum:3,max_faulty:1,max_radius_seconds:10};
let store=DirStore::create_local(dir.path()).unwrap().with_retention_policy(policy).unwrap();
let name="o/test/pieces/file";let data=vec![7u8;262144];store.put(name,&data).unwrap();
let before=rchar();store.put(name,&data).unwrap();let reads=rchar()-before;
println!("identical put payload={} rchar_delta={} payload_multiples={:.2}",data.len(),reads,reads as f64/data.len() as f64);
let object=dir.path().join(format!(".retained-v1/objects/{}",blake3::hash(&data).to_hex()));
println!("before delete canonical links={} length={}",fs::metadata(&object).unwrap().nlink(),fs::metadata(&object).unwrap().len());
store.delete(name).unwrap();
for mid in [1000,1002+90*86400] {let status=commonty_storage::retention_lifecycle::poll_with(&store,|p,n|Ok(evidence(p,n,mid))).unwrap();println!("poll midpoint={mid} status={status:?}");}
assert!(!object.exists(),"authorized final-reference expiry leaked canonical object");println!("after authorized expiry live_exists={} canonical_exists=false",dir.path().join(name).exists());
for _ in 0..1000 {if store.reconcile_accounting().unwrap(){break;}}
println!("retained_usage={:?}",store.retained_usage().unwrap());
let pins=dir.path().join(".retained-v1/pins");fs::create_dir_all(&pins).unwrap();
for count in [0,100,1000] {
 for i in 0..count { let row=serde_json::json!({"name":format!("unrelated/{i}"),"digest":"00".repeat(32),"dependencies":(0..10).map(|j|(format!("dependency/{j}"),[0u8;32])).collect::<Vec<_>>()});fs::write(pins.join(i.to_string()),serde_json::to_vec(&row).unwrap()).unwrap(); }
 let before=rchar();let mut done=false;for _ in 0..1000{match commonty_storage::retention::pins_for_name(dir.path(),"absent"){Ok(pins)=>{assert!(pins.is_empty());done=true;break;},Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>(),Err(e)=>panic!("{e}")}}assert!(done);let bytes=rchar()-before;
 println!("directly modified pin ledgers={count} independent stale-index fallback lookup rchar_delta={bytes}");
}
}
